//! A model file in, a package directory out.
//!
//! The work is reading what Litor already knows and writing it down in the
//! package's terms: the importer places the parts, the catalog has their
//! geometry, the connection engine and the rig say how they hold together and
//! where they bend, ANALYZE weighs them. Nothing here computes anything those
//! do not — a second opinion in the exporter would be a second place for the
//! two to disagree.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use glam::{Mat4, Vec3};
use litor_build::{Workspace, connect, import, posed, project, rig, stability};
use litor_model::{PartId, PartInstanceId};
use litor_parts::Catalog;
use litor_parts::joints::Port;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::format::*;
use crate::{diff, glb, visibility};

/// Millimetres per LDU — the one conversion the package exists to have made.
pub const MM_PER_LDU: f32 = 0.4;

/// What nobody sees is drawn simply. Parts with any surface seen from
/// outside keep their whole shape, underside tubes and all, so a model turned
/// over on Lefa is still bricks. Parts no ray from outside reaches (visibility
/// 0, measured on the whole shapes) keep only their body — no studs, no
/// tubes, so a plain brick is a box — at a fraction of the triangles.
const HIDDEN_LOD: usize = 2;

/// Above this many triangles once the hidden parts are simplified, the parts
/// that show drop their underside tubes too (level 1), as every part used to.
const FULL_DETAIL_TRIANGLES: u64 = 2_000_000;

/// A part's shape at a level of detail, in millimetres, with only the
/// vertices its triangles use.
fn part_mesh(catalog: &Catalog, part: PartId, kind: u32, lod: usize) -> glb::Part {
    let mesh = catalog.mesh(part);
    let count = (mesh.indices_for(lod) as usize).min(mesh.indices.len());
    let mut remap: HashMap<u32, u32> = HashMap::new();
    let (mut positions, mut normals, mut indices) = (Vec::new(), Vec::new(), Vec::with_capacity(count));
    for &old in &mesh.indices[..count] {
        let new = *remap.entry(old).or_insert_with(|| {
            let v = mesh.vertices[old as usize];
            positions.push((Vec3::from(v.position) * MM_PER_LDU).to_array());
            normals.push(v.normal);
            (positions.len() - 1) as u32
        });
        indices.push(new);
    }
    glb::Part { designation: catalog.designation(part).to_owned(), positions, normals, indices, kind, prefix_of: None }
}

/// Draw hidden instances with their body only, and — when even that is over
/// [`FULL_DETAIL_TRIANGLES`] — the visible ones without underside tubes. A
/// simpler shape is added to `geometry` once per part kind and level; a part
/// whose simpler level has no triangles keeps the shape it has.
fn simplify(catalog: &Catalog, kinds: &[PartId], geometry: &mut Vec<glb::Part>, drawn: &mut [glb::Instance], share: &[Option<f32>]) {
    let hidden = |slot: usize| share.get(slot).copied().flatten() == Some(0.0);
    let tris = |p: u32, lod: usize| {
        let m = catalog.mesh(kinds[p as usize]);
        (m.indices_for(lod) as usize).min(m.indices.len()) as u64 / 3
    };
    let total: u64 = drawn.iter().enumerate().map(|(slot, d)| tris(d.part, if hidden(slot) { HIDDEN_LOD } else { 0 })).sum();
    let shown = if total > FULL_DETAIL_TRIANGLES { 1 } else { 0 };
    let mut variants: HashMap<(u32, usize), u32> = HashMap::new();
    for (slot, d) in drawn.iter_mut().enumerate() {
        let lod = if hidden(slot) { HIDDEN_LOD } else { shown };
        if lod == 0 {
            continue;
        }
        let p = d.part;
        d.part = *variants.entry((p, lod)).or_insert_with(|| {
            let g = part_mesh(catalog, kinds[p as usize], p, lod);
            if g.indices.is_empty() {
                return p;
            }
            geometry.push(g);
            (geometry.len() - 1) as u32
        });
    }
    // Every level is the start of the whole shape's triangles, in the same vertex order, so a kind's smaller levels
    // share the vertices of its largest level that is drawn; a level nothing draws is emptied, so model.glb doesn't carry it
    let mut used = vec![false; geometry.len()];
    for d in drawn.iter() {
        used[d.part as usize] = true;
    }
    let mut levels: HashMap<u32, Vec<(usize, u32)>> = HashMap::new();
    for p in 0..kinds.len() as u32 {
        levels.entry(p).or_default().push((0, p));
    }
    for (&(p, lod), &g) in &variants {
        if g != p {
            levels.entry(p).or_default().push((lod, g));
        }
    }
    for (_, mut ls) in levels {
        ls.retain(|&(_, g)| used[g as usize]);
        ls.sort_unstable();
        if let Some(&(_, base)) = ls.first() {
            for &(_, g) in &ls[1..] {
                geometry[g as usize].prefix_of = Some(base);
            }
        }
    }
    for (g, used) in geometry.iter_mut().zip(used) {
        if !used {
            (g.positions, g.normals, g.indices) = (Vec::new(), Vec::new(), Vec::new());
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The previous version's package directory, to write `revision.json`
    /// against.
    pub previous: Option<PathBuf>,
    /// Overrides the model's own name.
    pub name: Option<String>,
}

/// Why a conversion stopped, in the shape the CLI prints.
#[derive(Debug, Clone, Serialize)]
pub struct Failure {
    /// `read`, `library`, `parse`, `geometry` or `write`.
    pub step: &'static str,
    pub message: String,
}

impl Failure {
    fn new(step: &'static str, message: impl Into<String>) -> Self {
        Self {
            step,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.step, self.message)
    }
}

/// What came out of reading the source, before any of it is written.
struct Source {
    workspace: Workspace,
    /// The catalog with the parts the file carries itself added, when it
    /// carries any the library lacks. The workspace's ids are this one's.
    catalog: Option<Catalog>,
    name: String,
    id_source: IdSource,
    poses: rig::PoseLibrary,
    edits: rig::RigEdits,
    shots: Vec<serde_json::Value>,
    /// Parts the source names that nothing knows, left out of the model:
    /// designation → copies.
    skipped: BTreeMap<String, u32>,
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn read_source(path: &Path, bytes: &[u8], catalog: &Catalog) -> Result<Source, Failure> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("model")
        .to_owned();
    if ext == "litor" {
        let text = std::str::from_utf8(bytes)
            .map_err(|e| Failure::new("parse", format!("not UTF-8: {e}")))?;
        let file: project::ProjectFile =
            serde_json::from_str(text).map_err(|e| Failure::new("parse", e.to_string()))?;
        // A file from before version 8 named parts by position. Those
        // positions became ids on load, but nothing outside the file ever saw
        // them, so they are file order, not identity.
        let id_source = if file.parts.iter().any(|p| p.id.is_some()) {
            IdSource::Litor
        } else {
            IdSource::FileOrder
        };
        // The parts the project carries itself, for the parts no library
        // has, as an import's would be.
        let extended = project::catalog_for(&file, catalog);
        let catalog = extended.as_ref().unwrap_or(catalog);
        let loaded = project::from_json_full(
            text,
            |d| catalog.find_redirecting(d),
            |p| catalog.size(p).extent(),
        )
        .map_err(|e| Failure::new("parse", format!("{e:?}")))?;
        let mut workspace = Workspace::new();
        workspace.load_model(catalog, loaded.model);
        let name = if loaded.name.is_empty() {
            stem
        } else {
            loaded.name
        };
        let mut skipped = BTreeMap::new();
        for note in &loaded.notes {
            if let project::Note::UnknownPart { designation, .. } = note {
                *skipped.entry(designation.clone()).or_insert(0) += 1;
            }
        }
        return Ok(Source {
            workspace,
            catalog: extended,
            name,
            id_source,
            poses: loaded.poses,
            edits: loaded.edits,
            shots: loaded.shots,
            skipped,
        });
    }
    let imported = match ext.as_str() {
        "io" => litor_io::from_io(bytes).map_err(|e| Failure::new("parse", e.to_string()))?,
        "ldr" | "mpd" | "dat" => litor_io::parse_ldr(&String::from_utf8_lossy(bytes))
            .map_err(|e| Failure::new("parse", e.to_string()))?,
        other => {
            return Err(Failure::new(
                "read",
                format!("unsupported file type .{other} (expected .io, .ldr, .mpd or .litor)"),
            ));
        }
    };
    // The parts the file carries itself, for the parts no library has.
    let extended = import::catalog_for(catalog, &imported);
    let catalog = extended.as_ref().map_or(catalog, |(c, _)| c);
    let mut workspace = Workspace::new();
    let report = import::into_workspace(&mut workspace, catalog, &imported);
    if report.placed == 0 {
        let missing: Vec<_> = report.unknown_parts.keys().take(8).cloned().collect();
        return Err(Failure::new(
            "parse",
            format!("no part could be placed; unknown: {}", missing.join(", ")),
        ));
    }
    // Studio names the model after its file, extension and all.
    let name = match Path::new(&imported.name)
        .file_stem()
        .and_then(|s| s.to_str())
    {
        Some(own) if !own.is_empty() => own.to_owned(),
        _ => stem,
    };
    Ok(Source {
        workspace,
        catalog: extended.map(|(c, _)| c),
        name,
        id_source: IdSource::FileOrder,
        poses: rig::PoseLibrary::default(),
        edits: rig::RigEdits::default(),
        shots: Vec::new(),
        skipped: report
            .unknown_parts
            .iter()
            .map(|(d, n)| (d.clone(), *n as u32))
            .collect(),
    })
}

/// Model-space matrix in millimetres: the rotation as placed, the translation
/// scaled. The geometry is scaled once, in the mesh, so the two agree.
fn mm_matrix(t: &litor_model::Transform) -> Mat4 {
    let mut m = Mat4::from_cols_array(&t.to_mat4());
    m.w_axis = (m.w_axis.truncate() * MM_PER_LDU).extend(1.0);
    m
}

fn joint_kind(port: Port) -> JointKind {
    match port {
        Port::Ball | Port::Socket => JointKind::Ball,
        Port::Click => JointKind::ClickHinge,
        Port::Clip | Port::Bar => JointKind::Clip,
        Port::Turntable => JointKind::Turntable,
        Port::Pin => JointKind::Axle,
        Port::Hinge => JointKind::Hinge,
    }
}

fn connection_kind(port: Port) -> ConnectionKind {
    match port {
        Port::Ball | Port::Socket => ConnectionKind::Ball,
        Port::Clip | Port::Bar => ConnectionKind::Clip,
        Port::Click | Port::Hinge | Port::Turntable => ConnectionKind::Hinge,
        Port::Pin => ConnectionKind::Pin,
    }
}

fn grade(b: litor_build::Balance) -> Option<BalanceGrade> {
    match b {
        litor_build::Balance::Stable => Some(BalanceGrade::Stable),
        litor_build::Balance::Marginal => Some(BalanceGrade::Marginal),
        litor_build::Balance::Unstable => Some(BalanceGrade::Unstable),
        litor_build::Balance::Unknown | litor_build::Balance::Indeterminate => None,
    }
}

/// Lowercase words joined by dashes, unique within `taken`.
fn slug(name: &str, taken: &mut HashSet<String>) -> String {
    let base: String = name
        .to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let base = if base.is_empty() {
        "untitled".to_owned()
    } else {
        base
    };
    let mut candidate = base.clone();
    let mut n = 2;
    while !taken.insert(candidate.clone()) {
        candidate = format!("{base}-{n}");
        n += 1;
    }
    candidate
}

fn id(i: PartInstanceId) -> StableId {
    StableId::from(i.0)
}

/// Convert `input` into a package in `out`. The directory is created; files
/// already in it with the same names are replaced.
pub fn convert(
    input: &Path,
    out: &Path,
    catalog: &Catalog,
    options: &Options,
) -> Result<Manifest, Failure> {
    if !catalog.has_ldraw() {
        return Err(Failure::new(
            "library",
            "no LDraw parts library: pass --ldraw <dir> or set LDRAW_DIR",
        ));
    }
    let bytes = std::fs::read(input)
        .map_err(|e| Failure::new("read", format!("{}: {e}", input.display())))?;
    let source_hash = sha256_hex(&bytes);
    let source_name = input
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("model")
        .to_owned();
    let src = read_source(input, &bytes, catalog)?;
    let catalog = src.catalog.as_ref().unwrap_or(catalog);
    let ws = &src.workspace;
    let model = ws.model();

    // ── parts.json and the glb's inputs
    let mut instances: Vec<&litor_model::PartInstance> = model.iter().collect();
    instances.sort_by_key(|i| i.id);

    let mut part_index: HashMap<PartId, u32> = HashMap::new();
    let mut kinds: Vec<PartId> = Vec::new();
    let mut parts: Vec<PartDef> = Vec::new();
    let mut geometry: Vec<glb::Part> = Vec::new();
    let mut lod_bounds: Vec<Option<(Vec3, Vec3)>> = Vec::new();
    let mut color_seen: BTreeMap<u16, ColorDef> = BTreeMap::new();
    let mut file_instances = Vec::with_capacity(instances.len());
    let mut glb_instances = Vec::with_capacity(instances.len());
    let (mut lo, mut hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));

    for (index, inst) in instances.iter().enumerate() {
        let p = *part_index.entry(inst.part).or_insert_with(|| {
            // What the part weighs in this model: the builder's figure when
            // they set one, so analysis.json and parts.json agree.
            let weight = litor_build::analyze::effective_weight_g(model, catalog, inst.part);
            parts.push(PartDef {
                designation: catalog.designation(inst.part).to_owned(),
                name: catalog.description(inst.part).to_owned(),
                category: catalog.category_of(inst.part).to_owned(),
                weight_g: (weight > 0.0).then_some(weight),
            });
            // The whole shape first; simplify() swaps hidden parts for their body once visibility is measured
            let full = part_mesh(catalog, inst.part, parts.len() as u32 - 1, 0);
            let b = catalog.mesh(inst.part).bounds();
            lod_bounds.push(
                (!full.indices.is_empty())
                    .then(|| (Vec3::from(b.0) * MM_PER_LDU, Vec3::from(b.1) * MM_PER_LDU)),
            );
            geometry.push(full);
            kinds.push(inst.part);
            (parts.len() - 1) as u32
        });

        let color = catalog.color(inst.color);
        color_seen.entry(inst.color).or_insert_with(|| ColorDef {
            code: inst.color,
            name: catalog.color_name(inst.color).to_owned(),
            rgb: format!(
                "#{:02x}{:02x}{:02x}",
                color.rgb[0], color.rgb[1], color.rgb[2]
            ),
            alpha: (color.alpha < 255).then_some(color.alpha as f32 / 255.0),
        });

        let matrix = mm_matrix(&inst.transform());
        file_instances.push(Instance {
            id: id(inst.id),
            part: p,
            color: inst.color,
            transform: matrix.to_cols_array(),
            step: Some(inst.step.0),
            submodel: Some(inst.submodel.0),
        });
        if let Some((bmin, bmax)) = lod_bounds[p as usize] {
            for c in 0..8 {
                let corner = Vec3::new(
                    if c & 1 == 0 { bmin.x } else { bmax.x },
                    if c & 2 == 0 { bmin.y } else { bmax.y },
                    if c & 4 == 0 { bmin.z } else { bmax.z },
                );
                let w = matrix.transform_point3(corner);
                lo = lo.min(w);
                hi = hi.max(w);
            }
            let linear = color.linear();
            glb_instances.push(glb::Instance {
                index: index as u32,
                part: p,
                matrix,
                color: linear,
                alpha: color.alpha,
            });
        }
    }
    let every_part_drawn = glb_instances.len() == file_instances.len();
    let undrawn: Vec<StableId> = file_instances
        .iter()
        .filter(|i| lod_bounds[i.part as usize].is_none())
        .map(|i| i.id.clone())
        .collect();

    let parts_file = PartsFile {
        parts,
        colors: color_seen.into_values().collect(),
        instances: file_instances,
        submodels: model
            .submodels()
            .iter()
            .map(|s| Submodel {
                id: s.id.0,
                name: s.name.clone(),
            })
            .collect(),
        steps: model
            .steps()
            .iter()
            .enumerate()
            .map(|(i, s)| Step {
                id: s.id.0,
                index: i as u32 + 1,
            })
            .collect(),
    };

    // ── the rig: computed once, read for joints, connections and poses
    let rig = ws.rig_edited(catalog, src.edits.root, &src.edits);
    let movable = rig.joints.iter().any(|j| {
        (0..3).any(|k| {
            let l = j.limits_of(k);
            l.max > l.min
        })
    });

    // ── connections.json
    let mut edges: BTreeMap<(u64, u64), ConnectionKind> = BTreeMap::new();
    for rel in ws.relations() {
        if rel.state != connect::RelationState::Confirmed {
            continue;
        }
        let kind = rel
            .confirmed
            .iter()
            .max_by_key(|(_, n)| *n)
            .map(|(k, _)| match k {
                litor_ldraw::ConnectorKind::Stud | litor_ldraw::ConnectorKind::StudTube => {
                    ConnectionKind::Stud
                }
                litor_ldraw::ConnectorKind::Pin | litor_ldraw::ConnectorKind::PinHole => {
                    ConnectionKind::Pin
                }
                litor_ldraw::ConnectorKind::Axle | litor_ldraw::ConnectorKind::AxleHole => {
                    ConnectionKind::Axle
                }
                litor_ldraw::ConnectorKind::Bar
                | litor_ldraw::ConnectorKind::BarHole
                | litor_ldraw::ConnectorKind::Clip => ConnectionKind::Clip,
                litor_ldraw::ConnectorKind::Ball | litor_ldraw::ConnectorKind::Socket => {
                    ConnectionKind::Ball
                }
                litor_ldraw::ConnectorKind::HingeFinger
                | litor_ldraw::ConnectorKind::HingeFork => ConnectionKind::Hinge,
            })
            .unwrap_or(ConnectionKind::Other);
        let (a, b) = (
            rel.parts.0.0.min(rel.parts.1.0),
            rel.parts.0.0.max(rel.parts.1.0),
        );
        edges.insert((a, b), kind);
    }
    // Balls, clips and hinges are not connectors (analyze::Joined); the rig
    // finds them, so the rig is where they come from.
    for joint in &rig.joints {
        let (a, b) = (
            joint.parts.0.0.min(joint.parts.1.0),
            joint.parts.0.0.max(joint.parts.1.0),
        );
        edges.entry((a, b)).or_insert(connection_kind(joint.port));
    }
    let connections = ConnectionsFile {
        edges: edges
            .into_iter()
            .map(|((a, b), kind)| Edge {
                a: a.into(),
                b: b.into(),
                kind,
            })
            .collect(),
    };

    // ── rig.json and poses.json
    let (rig_file, poses_file) = if movable {
        let mut covered: HashSet<PartInstanceId> = HashSet::new();
        let mut segments: Vec<Segment> = rig
            .segments
            .iter()
            .map(|s| {
                let mut ids: Vec<PartInstanceId> = s.parts.clone();
                ids.sort();
                covered.extend(ids.iter().copied());
                Segment {
                    id: s.id.0,
                    instances: ids.into_iter().map(id).collect(),
                }
            })
            .collect();
        // Every instance is in exactly one segment. Anything the rig left out
        // does not move, which is what a segment no joint turns means.
        let loose: Vec<StableId> = instances
            .iter()
            .filter(|i| !covered.contains(&i.id))
            .map(|i| id(i.id))
            .collect();
        if !loose.is_empty() {
            let next = segments.iter().map(|s| s.id).max().map_or(0, |m| m + 1);
            segments.push(Segment {
                id: next,
                instances: loose,
            });
        }
        let joints = rig
            .joints
            .iter()
            .map(|j| {
                let axis = j.axis.normalize_or(Vec3::Y);
                let (across, up) = j.swing_axes();
                let ball = j.is_ball();
                let axes = if ball {
                    [across, up, axis]
                } else {
                    [axis, across, up]
                };
                let limits: [[f32; 2]; 3] = std::array::from_fn(|k| {
                    if ball || k == 0 {
                        let l = j.limits_of(k);
                        [l.min, l.max]
                    } else {
                        [0.0, 0.0]
                    }
                });
                Joint {
                    key: joint_key(j.parts.0.0, j.parts.1.0),
                    a: id(j.parts.0),
                    b: id(j.parts.1),
                    kind: joint_kind(j.port),
                    parent: j.parent.0,
                    child: j.child.0,
                    pivot: (j.pivot * MM_PER_LDU).to_array(),
                    axes: axes.map(|v| v.to_array()),
                    limits,
                }
            })
            .collect();
        let root = rig
            .held
            .and_then(|h| rig.segment_of(h))
            .or_else(|| rig.roots.first().copied())
            .map_or(0, |s| s.0);
        let rig_file = RigFile {
            segments,
            joints,
            root,
        };

        // Poses: keyed by the parts each joint joins, which survives the
        // re-rig this export just did.
        let by_parts: HashMap<(PartInstanceId, PartInstanceId), &rig::Joint> =
            rig.joints.iter().map(|j| (j.parts, j)).collect();
        let reports = stability::compare(model, &rig, &src.poses, &|t| {
            let view = posed::View::of(catalog, model, t, None);
            ws.analyze_posed(catalog, &view)
        });
        let mut taken = HashSet::new();
        let poses = src
            .poses
            .poses
            .iter()
            .enumerate()
            .map(|(k, named)| {
                let joints = named
                    .angles
                    .iter()
                    .filter_map(|(parts, angles)| {
                        let joint = by_parts
                            .get(parts)
                            .or_else(|| by_parts.get(&(parts.1, parts.0)))?;
                        Some((joint_key(joint.parts.0.0, joint.parts.1.0), *angles))
                    })
                    .collect();
                let analysis = reports.get(k + 1).and_then(|r| {
                    grade(r.balance).map(|g| Balance {
                        grade: g,
                        margin_mm: r.margin_mm,
                    })
                });
                Pose {
                    id: slug(&named.name, &mut taken),
                    name: named.name.clone(),
                    note: named.note.clone(),
                    joints,
                    analysis,
                }
            })
            .collect();
        (
            Some(rig_file),
            Some(PosesFile {
                poses,
                default: None,
            }),
        )
    } else {
        (None, None)
    };

    // ── what nobody sees is drawn simply (measured on the whole shapes)
    let measured = visibility::measure(&geometry, &glb_instances);
    simplify(catalog, &kinds, &mut geometry, &mut glb_instances, &measured.share);
    let triangles: u64 = glb_instances.iter().map(|d| geometry[d.part as usize].indices.len() as u64 / 3).sum();

    // ── analysis.json
    let a = ws.analyze(catalog);
    let analysis = AnalysisFile {
        estimate: true,
        weight_g: a.total_weight_g,
        center_of_mass: (Vec3::from(a.centre_of_mass) * MM_PER_LDU).to_array(),
        balance: grade(a.balance).map(|g| Balance {
            grade: g,
            margin_mm: a.balance_margin_mm,
        }),
        joint_loads: Vec::new(),
        unweighed: parts_file
            .parts
            .iter()
            .filter(|p| p.weight_g.is_none())
            .map(|p| p.designation.clone())
            .collect(),
        visibility: visibility_of(&measured, &glb_instances, &parts_file.instances),
    };

    // ── shots.json, from a .litor's saved photographs
    let shots = shots_of(&src.shots, poses_file.as_ref());

    // ── revision.json
    let revision = match &options.previous {
        Some(dir) => {
            let read = |name: &str| -> Result<String, Failure> {
                std::fs::read_to_string(dir.join(name))
                    .map_err(|e| Failure::new("read", format!("previous {name}: {e}")))
            };
            let previous: PartsFile = serde_json::from_str(&read("parts.json")?)
                .map_err(|e| Failure::new("parse", format!("previous parts.json: {e}")))?;
            let manifest: Manifest = serde_json::from_str(&read("manifest.json")?)
                .map_err(|e| Failure::new("parse", format!("previous manifest.json: {e}")))?;
            diff::diff(&previous, &parts_file, Some(manifest.model.source_hash))
        }
        None => RevisionFile::default(),
    };

    // ── write
    std::fs::create_dir_all(out)
        .map_err(|e| Failure::new("write", format!("{}: {e}", out.display())))?;
    let mut files = Vec::new();
    let mut put = |name: &str, bytes: &[u8]| -> Result<(), Failure> {
        std::fs::write(out.join(name), bytes)
            .map_err(|e| Failure::new("write", format!("{name}: {e}")))?;
        files.push(FileEntry {
            path: name.to_owned(),
            sha256: sha256_hex(bytes),
            bytes: bytes.len() as u64,
        });
        Ok(())
    };
    let json = |v: &dyn erased::Json| v.to_vec();
    let name = options.name.clone().unwrap_or(src.name.clone());
    let generator = format!("litor_pack {}", env!("CARGO_PKG_VERSION"));
    let glb_parts = geometry;
    let model_glb = glb::write(&name, &generator, &glb_parts, &glb_instances);
    if glb_instances.is_empty() {
        return Err(Failure::new(
            "geometry",
            "none of the model's parts has geometry",
        ));
    }
    put("model.glb", &model_glb)?;
    put("parts.json", &json(&parts_file))?;
    put("connections.json", &json(&connections))?;
    if let (Some(r), Some(p)) = (&rig_file, &poses_file) {
        put("rig.json", &json(r))?;
        put("poses.json", &json(p))?;
    }
    if let Some(s) = &shots {
        put("shots.json", &json(s))?;
    }
    put("revision.json", &json(&revision))?;
    put("analysis.json", &json(&analysis))?;

    let manifest = Manifest {
        schema_version: SCHEMA_VERSION.to_owned(),
        generator: Generator {
            name: "litor_pack".into(),
            version: env!("CARGO_PKG_VERSION").into(),
        },
        model: ModelInfo {
            name,
            source_hash,
            source_name,
            units: Units::Mm,
            up: Up::PosY,
            bounds: if lo.x.is_finite() {
                Bounds {
                    min: lo.to_array(),
                    max: hi.to_array(),
                }
            } else {
                Bounds {
                    min: [0.0; 3],
                    max: [0.0; 3],
                }
            },
        },
        id_source: src.id_source,
        counts: Counts {
            instances: parts_file.instances.len() as u32,
            unique_parts: parts_file.parts.len() as u32,
            triangles,
        },
        capabilities: Capabilities {
            view_3d: true,
            part_selection: every_part_drawn,
            connections: !connections.edges.is_empty(),
            poses: rig_file.is_some(),
            shots: shots.is_some(),
            analysis: true,
            steps: parts_file.steps.len() > 1,
        },
        files,
        unmatched: Some(Unmatched {
            undrawn,
            skipped: src
                .skipped
                .iter()
                .map(|(designation, &count)| SkippedPart {
                    designation: designation.clone(),
                    count,
                })
                .collect(),
        }),
    };
    std::fs::write(out.join("manifest.json"), json(&manifest))
        .map_err(|e| Failure::new("write", format!("manifest.json: {e}")))?;
    Ok(manifest)
}

/// `analysis.json`'s visibility: measured on the whole shapes, before [`simplify`] gave hidden parts their body only,
/// keyed by the ids `parts.json` gives the same instances.
fn visibility_of(
    measured: &visibility::Measured,
    drawn: &[glb::Instance],
    listed: &[Instance],
) -> Option<Visibility> {
    let instances: BTreeMap<StableId, f32> = drawn
        .iter()
        .zip(&measured.share)
        .filter_map(|(inst, share)| Some((listed[inst.index as usize].id.clone(), (*share)?)))
        .collect();
    (!instances.is_empty()).then(|| Visibility {
        method: visibility::METHOD.to_owned(),
        directions: measured.directions,
        ray_spacing_mm: measured.spacing_mm,
        instances,
    })
}

/// Saved photographs as shots. The camera orbits a target by yaw, pitch and
/// distance (the same orbit the desktop viewport uses); a shot's pose is named
/// only when it is exactly one of the saved poses, since a shot holds angles,
/// not a pose's name.
fn shots_of(saved: &[serde_json::Value], poses: Option<&PosesFile>) -> Option<ShotsFile> {
    let mut taken = HashSet::new();
    let shots: Vec<Shot> = saved
        .iter()
        .filter_map(|v| serde_json::from_value::<litor_photo::Shot>(v.clone()).ok())
        .map(|shot| {
            let cam = &shot.scene.camera;
            let (sy, cy) = cam.yaw.sin_cos();
            let (sp, cp) = cam.pitch.sin_cos();
            let target = Vec3::from(cam.target);
            let eye = target + Vec3::new(cp * sy, sp, cp * cy) * cam.distance;
            let angles: BTreeMap<String, [f32; 3]> = shot
                .pose
                .iter()
                .filter(|(_, a)| a.iter().any(|v| *v != 0.0))
                .map(|((a, b), angles)| (joint_key(a.0, b.0), *angles))
                .collect();
            let pose = poses.and_then(|p| {
                p.poses.iter().find(|pose| {
                    pose.joints.len() == angles.len()
                        && pose.joints.iter().all(|(k, v)| {
                            angles
                                .get(k)
                                .is_some_and(|w| v.iter().zip(w).all(|(x, y)| (x - y).abs() < 1e-4))
                        })
                })
            });
            Shot {
                id: slug(&shot.name, &mut taken),
                name: shot.name.clone(),
                camera: Camera {
                    position: (eye * MM_PER_LDU).to_array(),
                    target: (target * MM_PER_LDU).to_array(),
                    fov: shot.scene.lens.vertical_fov().to_degrees(),
                },
                pose: pose.map(|p| p.id.clone()),
                note: String::new(),
                focus: Vec::new(),
            }
        })
        .collect();
    (!shots.is_empty()).then_some(ShotsFile {
        shots,
        tour: Vec::new(),
    })
}

/// Serialising every file type through one closure without naming each.
mod erased {
    pub trait Json {
        fn to_vec(&self) -> Vec<u8>;
    }
    impl<T: serde::Serialize> Json for T {
        fn to_vec(&self) -> Vec<u8> {
            let mut v = serde_json::to_vec_pretty(self).expect("package files serialise");
            v.push(b'\n');
            v
        }
    }
}
