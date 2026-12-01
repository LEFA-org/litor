//! Bringing in a model somebody else built.
//!
//! [`litor_io`] reads the file; this puts what it read into a [`Workspace`].
//! The two jobs are separate because they fail differently: a file can be
//! unreadable, and a readable file can name parts this catalog does not have.
//! Both are reported rather than swallowed — an import that silently drops a
//! hundred parts is worse than one that says it did.

use std::collections::BTreeMap;

use litor_io::Imported;
use litor_model::{Model, PartInstance, Placement, Step, StepId, Submodel, SubmodelId};
use litor_parts::Catalog;

use crate::Workspace;

/// What an import did, and what it could not do.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    pub placed: usize,
    pub steps: usize,
    /// Parts the catalog does not have, and how many of each were wanted.
    pub unknown_parts: BTreeMap<String, usize>,
    /// Where each of those would have gone. A part that is in no library is
    /// still a part the builder put there: dropping it silently leaves a hole
    /// nobody can see, and a hole is indistinguishable from a part that
    /// rendered badly — which is exactly what it was taken for.
    pub missing_at: Vec<MissingPart>,
    /// Lines the reader could not understand.
    pub skipped: Vec<String>,
    /// Colour codes outside anything LDraw defines.
    pub unknown_colors: Vec<u32>,
    /// How far the model had to be lifted to sit on the plate, in LDU.
    pub lifted_ldu: f32,
    /// Assemblies brought in, not counting the model itself.
    pub submodels: usize,
    /// The `!TEXMAP`s on the parts placed, bound to their ids: kept to be
    /// saved and written back (see [`crate::carry`]), and drawn (see
    /// [`crate::model_textures`]).
    pub textures: Vec<crate::carry::SavedTexture>,
    /// Hoses, cables and bands read as one (see [`crate::flex`]).
    pub flexibles: usize,
    /// What about them could not be read as one, or not wholly: for the
    /// file notes.
    pub flex_notes: Vec<litor_io::FlexNote>,
}

/// A part reference the catalog could not resolve, and where it belongs.
#[derive(Debug, Clone, PartialEq)]
pub struct MissingPart {
    /// The name the file used, without `.dat`.
    pub designation: String,
    /// Where it sits, in the same world the placed parts are in.
    pub at: glam::Vec3,
    /// Which way it was turned: the x, y and z axes of its placement, in
    /// Litor space. A marker that kept only its place lost the one thing that
    /// says how the part it stands for went on, and an export that writes the
    /// part back unturned puts it on wrong.
    pub rotation: [[f32; 3]; 3],
    pub color: u16,
    pub submodel: SubmodelId,
}

/// No turn at all.
pub const UNTURNED: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

impl Report {
    /// How many part references were not placed.
    pub fn missing(&self) -> usize {
        self.unknown_parts.values().sum()
    }

    /// A one-line summary for the status bar.
    pub fn summary(&self) -> String {
        let mut text = format!("Imported {} parts in {} steps", self.placed, self.steps);
        if self.submodels > 0 {
            text.push_str(&format!(", {} submodels", self.submodels));
        }
        let missing = self.missing();
        if missing > 0 {
            text.push_str(&format!(
                " — {missing} not in the catalog ({} kinds)",
                self.unknown_parts.len()
            ));
        }
        if !self.skipped.is_empty() {
            text.push_str(&format!(", {} lines unreadable", self.skipped.len()));
        }
        // Counted in whole studs, so a lift under half of one is not worth a
        // word: "raised 0 studs" reads as a contradiction.
        let studs = (self.lifted_ldu / 20.0).round();
        if studs == 1.0 {
            text.push_str(", raised 1 stud onto the plate");
        } else if studs > 1.0 {
            text.push_str(&format!(", raised {studs:.0} studs onto the plate"));
        }
        text
    }
}

/// The catalog an import needs: this one, with the part files the model
/// brought added, when any of them is a part this catalog lacks.
///
/// The images the file brought for its textures come with it, so a part
/// with a texture draws the image the file has for it.
///
/// `None` when there is nothing to add — no files, or every part the model
/// uses is already here, and no images — and the caller goes on with the
/// catalog it has. Otherwise the larger catalog and the parts it gained,
/// which may be none when only images were added. Every part already in the
/// catalog keeps its id, so the caller can swap it in under an open model
/// (see `litor_parts::Catalog::with_parts`).
pub fn catalog_for(catalog: &Catalog, imported: &Imported) -> Option<(Catalog, Vec<String>)> {
    let lacking = !imported.part_files.is_empty()
        && imported.parts.iter().any(|p| catalog.find_redirecting(&p.designation).is_none());
    let larger = if lacking {
        catalog.with_parts(&imported.part_files).filter(|(_, added)| !added.is_empty())
    } else {
        None
    };
    if imported.images.is_empty() {
        return larger;
    }
    match larger {
        Some((larger, added)) => larger.with_images(&imported.images).map(|c| (c, added)),
        None => catalog.with_images(&imported.images).map(|c| (c, Vec::new())),
    }
}

/// What a project keeps of an import beyond its parts: the part files the
/// file brought, the textures on the parts it placed and the images they
/// use — for [`crate::project::Carried`], so they are saved with it and
/// written back on export.
pub fn carried(imported: &Imported, report: &Report) -> crate::project::Carried {
    crate::project::Carried {
        part_files: imported.part_files.iter().cloned().collect(),
        textures: report.textures.clone(),
        images: imported.images.iter().cloned().collect(),
        ..Default::default()
    }
}

/// Replace the workspace's model with an imported one.
pub fn into_workspace(
    workspace: &mut Workspace,
    catalog: &Catalog,
    imported: &Imported,
) -> Report {
    let mut model = Model::new();

    // One step per step the file declared, so the build order survives.
    let steps: Vec<StepId> = (0..imported.steps.max(1))
        .map(|index| {
            if index == 0 {
                model.first_step()
            } else {
                model.add_step(format!("Step {}", index + 1))
            }
        })
        .collect();
    model.set_steps(
        steps
            .iter()
            .enumerate()
            .map(|(index, id)| Step {
                id: *id,
                name: format!("Step {}", index + 1),
                note: String::new(),
                camera: None,
            })
            .collect(),
    );

    // The assemblies, in the order the file nests them. The reader's index 0
    // is the model itself, which is Litor's `ROOT`, so the two line up.
    model.set_submodels(
        imported
            .submodels
            .iter()
            .enumerate()
            .map(|(index, sub)| Submodel {
                id: SubmodelId(index as u32),
                name: if index == 0 && sub.name.is_empty() {
                    "Model".to_owned()
                } else {
                    sub.name.clone()
                },
                parent: sub.parent.map(|p| SubmodelId(p as u32)),
                link: None,
            })
            .collect(),
    );

    let mut report = Report {
        steps: steps.len(),
        skipped: imported.skipped.clone(),
        unknown_colors: imported.unknown_colors.clone(),
        submodels: imported.submodels.len().saturating_sub(1),
        ..Default::default()
    };

    // The id each part was given, for the textures to name them by.
    let mut placed: Vec<Option<litor_model::PartInstanceId>> = Vec::with_capacity(imported.parts.len());
    for part in &imported.parts {
        let Some(id) = catalog.find_redirecting(&part.designation) else {
            placed.push(None);
            // A piece of a hose is one of the hose's own lines, written back
            // with it and counted there; a marker per missing segment would
            // be forty markers for one hose.
            if part.flexible.is_some() {
                continue;
            }
            *report.unknown_parts.entry(part.designation.clone()).or_default() += 1;
            // No geometry, so no origin offset to apply: the part's own
            // origin is the best this can say about where it is.
            let at = litor_io::ldr::to_litor(part.transform, [0.0; 3]);
            report.missing_at.push(MissingPart {
                designation: part.designation.clone(),
                at: glam::Vec3::from(at.cols[3]),
                rotation: [at.cols[0], at.cols[1], at.cols[2]],
                color: part.color,
                submodel: SubmodelId(part.submodel as u32),
            });
            continue;
        };
        let transform = litor_io::ldr::to_litor(part.transform, catalog.origin_offset(id));
        let instance_id = model.allocate_id();
        model.insert(PartInstance {
            id: instance_id,
            part: id,
            color: part.color,
            placement: Placement::Free(transform),
            step: steps[part.step.min(steps.len() - 1)],
            submodel: SubmodelId(part.submodel as u32),
            hidden: false,
            slot: None,
        });
        placed.push(Some(instance_id));
        report.placed += 1;
    }
    // Before the lift below: a texture is where the file put it, and the
    // export moves it by however far its parts have gone since.
    report.textures = crate::carry::textures_of(imported, &placed);
    report.flex_notes = imported.flex_notes.clone();
    report.flex_notes.extend(crate::flex::from_import(&mut model, imported, &placed));
    report.flexibles = model.flexibles().iter().filter(|f| !f.members.is_empty()).count();

    report.lifted_ldu = rest_on_plate(&mut model, catalog);
    // The lift moved every placed part; the markers have to come with it.
    for missing in &mut report.missing_at {
        missing.at.y += report.lifted_ldu;
    }
    workspace.load_model(catalog, model);
    report
}

/// Raise a model until nothing is under the build plate, and say how far.
///
/// LDraw has no ground: the origin is wherever the author's first part went,
/// and this sample was built downward from it — 42 studs of the model sit below
/// y = 0. Litor does have a plate, and everything about the editor is measured
/// from it, so a model left underneath it is not faithful, it is misplaced.
///
/// A model already clear of the plate is not touched. That is the whole rule,
/// and it is worth stating in one line rather than "normalising" every import:
/// a model that was authored on the plate keeps the exact coordinates it was
/// saved with, which is what makes a re-import comparable to the original.
pub fn rest_on_plate(model: &mut Model, catalog: &Catalog) -> f32 {
    let mut lowest = f32::INFINITY;
    for inst in model.iter() {
        lowest = lowest.min(inst.aabb(catalog.size(inst.part).extent()).min[1]);
    }
    if !lowest.is_finite() || lowest >= 0.0 {
        return 0.0;
    }
    let lift = -lowest;
    let ids: Vec<_> = model.iter().map(|i| i.id).collect();
    for id in ids {
        if let Some(inst) = model.get_mut(id) {
            match &mut inst.placement {
                Placement::Free(t) => t.cols[3][1] += lift,
                Placement::Grid { pos, .. } => pos.y += lift.round() as i32,
            }
        }
    }
    lift
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Option<&'static Catalog> {
        let c = Catalog::shared();
        if !c.has_ldraw() {
            litor_parts::skip::no_library();
            return None;
        }
        Some(c)
    }

    const TWO_BRICKS: &str = "\
0 FILE test.ldr
1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat
0 STEP
1 15 0 -24 0 1 0 0 0 1 0 0 0 1 3001.dat";

    #[test]
    fn an_imported_model_keeps_its_parts_and_steps() {
        let Some(catalog) = catalog() else { return };
        let mut w = Workspace::new();
        let report = into_workspace(&mut w, &catalog, &litor_io::from_ldr(TWO_BRICKS));

        assert_eq!(report.placed, 2);
        assert_eq!(report.steps, 2);
        assert_eq!(w.model().len(), 2);
        assert_eq!(w.model().steps().len(), 2);
        assert!(report.unknown_parts.is_empty());
    }

    #[test]
    fn one_brick_on_another_comes_out_one_brick_apart() {
        // LDraw stacks downward: the second brick is 24 LDU *below* the first
        // in the file and has to end up 24 above it here. Getting the flip
        // wrong buries the model in the table.
        let Some(catalog) = catalog() else { return };
        let mut w = Workspace::new();
        into_workspace(&mut w, &catalog, &litor_io::from_ldr(TWO_BRICKS));

        let mut heights: Vec<f32> = w.model().iter().map(|i| i.origin().y).collect();
        heights.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert!((heights[1] - heights[0] - 24.0).abs() < 0.01, "got {heights:?}");
    }

    /// The same brick, placed 24 LDU up in LDraw's downward Y so that it
    /// lands exactly on the plate once flipped — which is what lets this test
    /// pin the conversion without the plate lift moving the answer.
    const ON_THE_PLATE: &str = "1 4 0 -24 0 1 0 0 0 1 0 0 0 1 3001.dat";

    #[test]
    fn an_imported_brick_lands_where_ldraw_says_it_should() {
        // LDraw's origin for a 2 x 4 is on its studded face and its Y points
        // down, so the brick hangs *below* the point it is placed at. Litor's
        // own geometry is re-origined to put the underside at zero, and
        // putting that difference back is what makes the two agree.
        //
        // Getting this wrong sinks or floats every imported part by its own
        // height, which is exactly what the first version of this did.
        let Some(catalog) = catalog() else { return };
        let mut w = Workspace::new();
        let report = into_workspace(&mut w, &catalog, &litor_io::from_ldr(ON_THE_PLATE));

        assert_eq!(report.lifted_ldu, 0.0, "a model already on the plate must not move");
        let brick = catalog.find("3001").unwrap();
        let box_ = w.model().iter().next().unwrap().aabb(catalog.size(brick).extent());

        // The box is the part's body — the catalog's extent leaves the studs
        // out, because they live in the cell above — so it runs 0 to 24, and
        // is centred on the origin in plan: 80 x 40.
        assert!(box_.min[1].abs() < 0.01, "underside on the plate: {box_:?}");
        assert!((box_.max[1] - 24.0).abs() < 0.01, "one brick tall: {box_:?}");
        assert!((box_.min[0] + 40.0).abs() < 0.01, "{box_:?}");
        assert!((box_.max[2] - 20.0).abs() < 0.01, "{box_:?}");
    }

    #[test]
    fn a_model_built_below_the_origin_is_raised_onto_the_plate() {
        // LDraw has no ground plane, and this file's author built downward
        // from the origin — both bricks end up under the plate. Litor is
        // measured from the plate, so the model comes up to meet it, by
        // exactly the amount it was under and not a fraction more.
        let Some(catalog) = catalog() else { return };
        let mut w = Workspace::new();
        let report = into_workspace(&mut w, &catalog, &litor_io::from_ldr(TWO_BRICKS));

        assert!((report.lifted_ldu - 24.0).abs() < 0.01, "lift {}", report.lifted_ldu);
        assert!(report.summary().contains("onto the plate"), "{}", report.summary());

        let extent = catalog.size(catalog.find("3001").unwrap()).extent();
        let mut lows: Vec<f32> = w.model().iter().map(|i| i.aabb(extent).min[1]).collect();
        lows.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert!(lows[0].abs() < 0.01, "nothing under the plate: {lows:?}");
        // Lifting is a translation, so the bricks are still a brick apart.
        assert!((lows[1] - lows[0] - 24.0).abs() < 0.01, "{lows:?}");
    }

    #[test]
    fn an_imported_part_occupies_exactly_what_the_file_says() {
        // The whole specification of an import, in one line: a point of the
        // model in Litor's world is that point in LDraw's world with Y
        // flipped. Everything else — the matrix conversion, the part origin,
        // the plate lift — is machinery in service of that.
        //
        // This is checked against the part's real geometry rather than a
        // corner of a box, and over rotations about X and Z as well as Y.
        // **That is the point.** A rotation about Y is unchanged by the flip,
        // so a test using only upright parts passes whether the conversion
        // flips anything at all — which is exactly how the flip came to be
        // applied twice, cancelling itself, and shipped.
        let Some(catalog) = catalog() else { return };
        let flip = |v: glam::Vec3| glam::Vec3::new(v.x, -v.y, v.z);

        // LDraw writes its matrix in row order: a b c / d e f / g h i.
        for (what, m) in [
            ("identity", [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0f32]),
            ("yaw 90 about Y", [0.0, 0.0, 1.0, 0.0, 1.0, 0.0, -1.0, 0.0, 0.0]),
            ("roll 90 about X", [1.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 1.0, 0.0]),
            ("pitch 90 about Z", [0.0, -1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]),
            ("tilt 22.5 about X", [
                1.0, 0.0, 0.0, //
                0.0, 0.923_88, -0.382_68, //
                0.0, 0.382_68, 0.923_88,
            ]),
        ] {
            let t_ldraw = glam::Vec3::new(30.0, -50.0, 70.0);
            let text = format!(
                "1 4 {} {} {} {} 3001.dat",
                t_ldraw.x,
                t_ldraw.y,
                t_ldraw.z,
                m.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(" ")
            );
            let mut w = Workspace::new();
            let report = into_workspace(&mut w, &catalog, &litor_io::from_ldr(&text));
            assert_eq!(report.placed, 1, "{what}");

            let inst = w.model().iter().next().unwrap();
            let offset = glam::Vec3::from(catalog.origin_offset(inst.part));
            let rows = |r: usize, v: glam::Vec3| {
                m[r * 3] * v.x + m[r * 3 + 1] * v.y + m[r * 3 + 2] * v.z
            };

            let mesh = catalog.mesh(inst.part);
            let mut worst = 0.0f32;
            for vertex in mesh.vertices.iter().step_by(37) {
                let v_litor = glam::Vec3::from(vertex.position);
                // Undo the pipeline's re-origin and its flip to recover the
                // vertex as the library file writes it.
                let v_ldraw = flip(v_litor + offset);
                let p_ldraw = glam::Vec3::new(
                    rows(0, v_ldraw),
                    rows(1, v_ldraw),
                    rows(2, v_ldraw),
                ) + t_ldraw;

                let mut actual = inst.transform().transform_point(v_litor);
                actual.y -= report.lifted_ldu;
                worst = worst.max((actual - flip(p_ldraw)).length());
            }
            assert!(worst < 0.01, "{what}: off by {worst} LDU");
        }
    }

    #[test]
    fn an_imported_model_is_not_accused_of_floating() {
        // Support is found by looking for studs on the lattice, and an
        // imported part is not on it. Reporting every one of them as
        // "unsupported" would put a warning on a model that is holding itself
        // up perfectly well — and a warning that is always wrong teaches
        // people to ignore the ones that are right.
        let Some(catalog) = catalog() else { return };
        let mut w = Workspace::new();
        into_workspace(&mut w, &catalog, &litor_io::from_ldr(TWO_BRICKS));

        let a = w.analyze(&catalog);
        assert!(a.floating.is_empty(), "{:?}", a.floating);
        assert_eq!(a.free_parts, 2, "but it must say how many it skipped");
        assert_eq!(a.balance, crate::Balance::Indeterminate);
        assert_eq!(a.balance_margin_mm, 0.0, "no verdict means no number either");
    }

    const NESTED: &str = "\
0 FILE main.ldr
1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat
1 16 0 -24 0 1 0 0 0 1 0 0 0 1 wing.ldr
0 FILE wing.ldr
1 4 0 0 0 1 0 0 0 1 0 0 0 1 3023.dat
1 16 0 -8 0 1 0 0 0 1 0 0 0 1 tip.ldr
0 FILE tip.ldr
1 4 0 0 0 1 0 0 0 1 0 0 0 1 3024.dat";

    #[test]
    fn the_assemblies_a_file_is_made_of_come_through_with_it() {
        // Flattening kept the parts and threw away the structure its author
        // built in. The parts are still placed in world space — nothing about
        // drawing or collision changes — but the model now knows which
        // assembly each one belongs to.
        let Some(catalog) = catalog() else { return };
        let mut w = Workspace::new();
        let report = into_workspace(&mut w, &catalog, &litor_io::from_ldr(NESTED));

        assert_eq!(report.placed, 3);
        assert_eq!(report.submodels, 2, "the wing and its tip");
        assert!(report.summary().contains("2 submodels"), "{}", report.summary());

        let model = w.model();
        assert_eq!(model.submodels().len(), 3, "the model itself counts");
        // Depth-first, so the tip sits under the wing sits under the model.
        let tree = model.submodel_tree();
        assert_eq!(tree.iter().map(|(_, d)| *d).collect::<Vec<_>>(), vec![0, 1, 2]);

        let (root, wing, tip) = (tree[0].0, tree[1].0, tree[2].0);
        assert_eq!(model.parts_in(root), 1);
        assert_eq!(model.parts_in(wing), 1);
        assert_eq!(model.parts_in(tip), 1);
        // Containment is what the viewport asks when it fades the rest back.
        assert!(model.submodel_contains(root, tip), "everything is inside the model");
        assert!(model.submodel_contains(wing, tip));
        assert!(!model.submodel_contains(tip, wing), "and not the other way");
    }

    #[test]
    fn a_flat_file_is_one_assembly_and_says_so() {
        let Some(catalog) = catalog() else { return };
        let mut w = Workspace::new();
        let report = into_workspace(&mut w, &catalog, &litor_io::from_ldr(TWO_BRICKS));
        assert_eq!(report.submodels, 0);
        assert!(!report.summary().contains("submodels"), "{}", report.summary());
        assert_eq!(w.model().submodels().len(), 1);
        assert!(w.model().iter().all(|i| i.submodel == SubmodelId::ROOT));
    }

    #[test]
    fn a_part_the_file_carries_arrives_as_a_part() {
        // The part is in the MPD under its own `0 FILE`, made of a library
        // brick. With the catalog the file asks for it is placed, not a marker.
        let Some(catalog) = catalog() else { return };
        let text = "\
0 FILE main.ldr
1 4 0 -24 0 1 0 0 0 1 0 0 0 1 mine.dat
1 4 40 -24 0 1 0 0 0 1 0 0 0 1 3001.dat
0 FILE mine.dat
0 Brick 2 x 4 Mine
0 !LDRAW_ORG Unofficial_Part
1 16 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat";
        let imported = litor_io::from_ldr(text);
        let mut w = Workspace::new();
        assert_eq!(into_workspace(&mut w, catalog, &imported).missing(), 1, "without it, a marker");

        let (more, added) = catalog_for(catalog, &imported).expect("the file has a part to add");
        assert_eq!(added, vec!["mine".to_owned()]);
        let mut w = Workspace::new();
        let report = into_workspace(&mut w, &more, &imported);
        assert_eq!((report.placed, report.missing()), (2, 0), "{}", report.summary());
        // Shaped like the brick it is made of.
        let extent = |d: &str| more.size(more.find(d).unwrap());
        assert_eq!(extent("mine"), extent("3001"));
        // A file whose parts are all here needs nothing added.
        assert!(catalog_for(&more, &imported).is_none());
    }

    #[test]
    fn a_part_the_catalog_lacks_is_counted_not_dropped_silently() {
        let Some(catalog) = catalog() else { return };
        let mut w = Workspace::new();
        let text = "1 4 0 0 0 1 0 0 0 1 0 0 0 1 nosuchpart9999.dat";
        let report = into_workspace(&mut w, &catalog, &litor_io::from_ldr(text));

        assert_eq!(report.placed, 0);
        assert_eq!(report.missing(), 1);
        assert!(report.summary().contains("not in the catalog"));
    }
}
