//! The sample model the app opens with.
//!
//! Kept here rather than in the UI so the renderer's tests and the offscreen
//! example can build the same scene.
//!
//! There are two of them, and the difference matters. [`sample`] loads a real
//! build from `assets/samples` — thousands of parts, free rotations, steps
//! somebody actually authored — which is what the editor has to survive on
//! every launch. [`tower`] is eighteen procedural bricks that need no files at
//! all, so it is what the tests measure against and what [`sample`] falls back
//! to when the library or the file is missing.

use std::path::PathBuf;

use litor_model::{Orientation, Pos, Rotation};
use litor_parts::Catalog;

use crate::Workspace;

/// Where the shipped sample lives, relative to the workspace root.
pub const SAMPLE_DIR: &str = "assets/samples";
/// The build the app opens with: set 21311-1 from the LDraw Official Model
/// Repository, exactly as published. `assets/samples/README.md` says who made
/// it and the licence it is shipped under.
pub const SAMPLE_FILE: &str = "voltron-21311.mpd";
/// What the app calls the shipped sample. The file's own main model is
/// "21311 - main.ldr", which reads "21311 Main": a set number and a section
/// heading, not a name anybody looks for on a tab.
pub const SAMPLE_NAME: &str = "Voltron";

/// A loaded sample, and what to say about it.
///
/// The status text is part of the result rather than the caller's guess,
/// because the fallback has to be able to explain itself: an editor that opens
/// a tower when you expected a model, and says nothing, looks broken.
pub struct Sample {
    pub workspace: Workspace,
    pub status: String,
    /// Parts the file names that no library on this machine has, and where
    /// they belong. See [`crate::import::MissingPart`].
    pub missing: Vec<crate::import::MissingPart>,
    /// The catalog with the parts the file carries itself added, when it
    /// carries any the catalog lacks. The workspace's ids are this catalog's,
    /// so a caller swaps it in; every id the old one had means the same in it.
    pub catalog: Option<Catalog>,
    /// What the file brought beyond its parts — its own part files, and any
    /// textures — for the project to keep; see [`crate::import::carried`].
    pub carried: crate::project::Carried,
}

/// The sample file, if it can be found.
///
/// `LITOR_SAMPLE` names a file outright; otherwise `assets/samples` is looked
/// for from the working directory upward, the same walk the parts library uses.
pub fn sample_path() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("LITOR_SAMPLE") {
        let path = PathBuf::from(explicit);
        return path.is_file().then_some(path);
    }
    litor_parts::find_upward(SAMPLE_DIR, SAMPLE_FILE).map(|dir| dir.join(SAMPLE_FILE))
}

/// Load the shipped sample, falling back to [`tower`].
///
/// The fallback is not only for a missing file. Without an LDraw library the
/// catalog is procedural and knows a couple of dozen shapes, so a 227-part
/// build comes in almost empty — and half a model is more confusing than a
/// tower that admits what it is. Below half the references placed, this says
/// so and builds the tower instead.
pub fn sample(catalog: &Catalog) -> Sample {
    let Some(path) = sample_path() else {
        return fallback(catalog, format!("no {SAMPLE_FILE} in {SAMPLE_DIR}"));
    };
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| SAMPLE_FILE.to_owned());

    let mut imported = match litor_io::read(&path) {
        Ok(imported) => imported,
        Err(e) => return fallback(catalog, format!("{name}: {e}")),
    };
    // The shipped file goes by the sample's name; a file `LITOR_SAMPLE`
    // names keeps its own.
    if name == SAMPLE_FILE
        && let Some(main) = imported.submodels.first_mut()
    {
        main.name = SAMPLE_NAME.to_owned();
    }

    let extended = crate::import::catalog_for(catalog, &imported).map(|(c, _)| c);
    let catalog = extended.as_ref().unwrap_or(catalog);
    let mut workspace = Workspace::new();
    let report = crate::import::into_workspace(&mut workspace, catalog, &imported);
    let wanted = report.placed + report.missing();
    if wanted == 0 || report.placed * 2 < wanted {
        return fallback(
            catalog,
            format!("{name}: only {} of {wanted} parts are in the catalog", report.placed),
        );
    }
    Sample {
        workspace,
        status: format!("{name} — {}", report.summary()),
        carried: crate::import::carried(&imported, &report),
        missing: report.missing_at,
        catalog: extended,
    }
}

fn fallback(catalog: &Catalog, why: String) -> Sample {
    Sample {
        workspace: tower(catalog),
        status: format!("Demo tower loaded — {why}."),
        missing: Vec::new(),
        catalog: None,
        carried: Default::default(),
    }
}

/// An eight-course tower laid in alternating directions, topped with tiles and
/// carrying one cantilevered brick.
///
/// The cantilever is the point: it engages over two studs and hangs over five,
/// which pushes the centre of mass toward the edge of the support polygon and
/// gives the ANALYZE panel something non-trivial to report.
pub fn tower(catalog: &Catalog) -> Workspace {
    let mut w = Workspace::new();

    let brick = catalog.find("3001").expect("Brick 2 x 4");
    let tile = catalog.find("87079").expect("Tile 2 x 4");
    let courses = [71u16, 72u16];
    let first = w.model().first_step();
    w.rename_step(first, "Course 1");

    for level in 0..8i32 {
        let y = level * 3;
        // One course, one step — which is how the tower is actually built, and
        // gives the STEPS panel something real to show.
        let step = if level == 0 {
            w.model().first_step()
        } else {
            w.add_step(format!("Course {}", level + 1))
        };
        let color = courses[(level % 2) as usize];
        // Alternating each course is what ties the tower together — the same
        // reason a real builder staggers the joints.
        // Positions are the part's own origin — the centre of its footprint —
        // so a 2 x 4 laid over cells 0..4 sits at cell 2, not cell 0.
        let (a, b, orient) = if level % 2 == 0 {
            (
                Pos::from_cells(2, y, 1),
                Pos::from_cells(2, y, 3),
                Orientation::from_yaw(Rotation::Deg0),
            )
        } else {
            (
                Pos::from_cells(1, y, 2),
                Pos::from_cells(3, y, 2),
                Orientation::from_yaw(Rotation::Deg90),
            )
        };
        let _ = w.add_part(catalog, brick, color, a, orient, step);
        let _ = w.add_part(catalog, brick, color, b, orient, step);
    }

    // The tower's top face is at y = 24 (eight courses of three plates).
    let upright = Orientation::from_yaw(Rotation::Deg0);
    let arm = w.add_step("Cantilever");
    let _ = w.add_part(catalog, brick, 4, Pos::from_cells(4, 24, 2), upright, arm);
    let cap = w.add_step("Cap");
    let _ = w.add_part(catalog, tile, 14, Pos::from_cells(4, 27, 2), upright, cap);

    w
}

/// A model of `parts` parts made by laying copies of `model` side by side.
///
/// What the benchmarks measure a large model with. A synthetic wall of 2 x 4
/// bricks is the renderer's best case and the connection engine's easiest —
/// one part, one orientation, every stud on the lattice — and a real model of
/// fifty thousand parts is not something anybody ships. Repeating a real one
/// keeps what makes it hard: hundreds of distinct parts, free rotations, pins
/// and ball joints, and the dense corners where connectors crowd each other.
///
/// The copies stand on a square of the plate a stud apart, a whole number of
/// studs from one another so a part on the lattice stays on it, and far enough
/// apart that no copy touches the next. The last copy is cut short to make the
/// count exact; steps and assemblies are the original's, shared by every copy.
pub fn tiled(model: &litor_model::Model, catalog: &Catalog, parts: usize) -> litor_model::Model {
    let mut out = model.clone();
    let source: Vec<litor_model::PartInstance> = model.iter().cloned().collect();
    if source.is_empty() || parts <= source.len() {
        let keep: std::collections::HashSet<_> = source.iter().take(parts).map(|i| i.id).collect();
        for inst in &source {
            if !keep.contains(&inst.id) {
                out.remove(inst.id);
            }
        }
        return out;
    }
    let (mut lo, mut hi) = (glam::Vec3::splat(f32::INFINITY), glam::Vec3::splat(f32::NEG_INFINITY));
    for inst in &source {
        let b = inst.aabb(catalog.size(inst.part).extent());
        lo = lo.min(glam::Vec3::from(b.min));
        hi = hi.max(glam::Vec3::from(b.max));
    }
    let stud = litor_model::LDU_PER_STUD as i32;
    let pitch = |span: f32| ((span / stud as f32).ceil() as i32 + 1) * stud;
    let (dx, dz) = (pitch(hi.x - lo.x), pitch(hi.z - lo.z));
    let copies = parts.div_ceil(source.len());
    let side = (copies as f32).sqrt().ceil() as i32;
    let mut placed = source.len();
    'copies: for copy in 1..copies as i32 {
        let delta = Pos::new((copy % side) * dx, 0, (copy / side) * dz);
        for inst in &source {
            if placed == parts {
                break 'copies;
            }
            let placement = match inst.placement {
                litor_model::Placement::Grid { pos, orient } => {
                    litor_model::Placement::Grid { pos: pos + delta, orient }
                }
                litor_model::Placement::Free(t) => litor_model::Placement::Free(t.translated(
                    glam::Vec3::new(delta.x as f32, delta.y as f32, delta.z as f32),
                )),
            };
            let id = out.allocate_id();
            out.insert(litor_model::PartInstance { id, placement, ..inst.clone() });
            placed += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Balance;

    #[test]
    fn the_tower_assembles_completely() {
        let catalog = Catalog::new();
        let w = tower(&catalog);
        // 8 courses x 2 bricks + 1 cantilever + 1 tile cap.
        assert_eq!(w.model().len(), 18, "every placement must be collision-free");
    }

    #[test]
    fn every_part_is_connected() {
        let catalog = Catalog::new();
        let a = tower(&catalog).analyze(&catalog);
        assert!(a.floating.is_empty(), "nothing should float: {:?}", a.floating);
        assert!(a.connections.len() >= 17, "got {}", a.connections.len());
    }

    #[test]
    fn the_cantilever_shifts_the_centre_of_mass_but_it_still_stands() {
        let catalog = Catalog::new();
        let a = tower(&catalog).analyze(&catalog);
        assert_eq!(a.balance, Balance::Stable, "margin {}", a.balance_margin_mm);
        // The arm pulls the centre of mass past the tower's own centre (x = 40 LDU).
        assert!(a.centre_of_mass[0] > 40.0, "com x = {}", a.centre_of_mass[0]);
    }

    #[test]
    fn the_whole_tower_is_two_distinct_parts_in_three_colours() {
        let catalog = Catalog::new();
        let a = tower(&catalog).analyze(&catalog);
        // Grey brick, dark grey brick, red brick, yellow tile — four batches
        // for eighteen parts (v0.2 §11.1).
        assert_eq!(a.distinct_batches, 4);
    }
}

#[cfg(test)]
mod sample_tests {
    use super::*;

    /// The shipped sample plus a library to draw it with — both optional, so
    /// the tests that need them say so rather than failing on a bare checkout.
    fn ldraw() -> Option<&'static Catalog> {
        let c = Catalog::shared();
        if !c.has_ldraw() {
            litor_parts::skip::no_library();
            return None;
        }
        sample_path().is_some().then_some(c)
    }

    #[test]
    fn the_sample_ships_with_the_workspace() {
        let path = sample_path().expect("assets/samples/voltron-21311.mpd is part of the repo");
        assert!(path.is_file());
        assert!(std::fs::metadata(&path).unwrap().len() > 100_000, "that is not the model");
    }

    #[test]
    fn the_sample_is_the_whole_build_not_a_fragment() {
        let Some(catalog) = ldraw() else { return };
        let s = sample(&catalog);
        // Every reference arrives. Seven of the parts it uses no official
        // library had when the file was published, so the file carries them
        // itself, with the subparts and the primitive they draw on: sixteen
        // part files, fifty-one references. They are listed here with how
        // many times the file uses each, so a part that stops coming in from
        // the file shows up as itself.
        //
        // Not a range. A range would hide an importer that started losing
        // parts, which is the whole thing this is here to catch.
        const CARRIED: [(&str, usize); 7] = [
            ("21311 - 14181", 1),
            ("21311 - 14769px2", 16),
            ("21311 - 2341px0", 1),
            ("21311 - 27262", 5),
            ("21311 - 28192", 4),
            ("21311 - 92013", 14),
            ("21311 - 92582", 10),
        ];
        let imported = litor_io::read(&sample_path().expect("checked by ldraw()")).expect("reads");
        assert_eq!(imported.part_files.len(), 16);
        for (part, n) in CARRIED {
            let used = imported.parts.iter().filter(|p| p.designation.eq_ignore_ascii_case(part)).count();
            assert_eq!(used, n, "the file uses {part} {n} times");
        }
        assert_eq!(s.workspace.model().len(), 2_317, "{}", s.status);
        assert!(s.missing.is_empty(), "{:?}", s.missing);
        // The main model's steps, and the ones its submodels build in before
        // the step that places each.
        assert_eq!(s.workspace.model().steps().len(), 761);
        // Whether a lift is worth a word follows the library's geometry, so
        // the line is checked up to there.
        assert!(s.status.starts_with("voltron-21311.mpd — Imported 2317 parts in 761 steps, 115 submodels"), "{}", s.status);
    }

    #[test]
    fn the_shipped_sample_goes_by_its_name() {
        let Some(catalog) = ldraw() else { return };
        let w = sample(&catalog).workspace;
        // The file calls its main model "21311 - main.ldr"; the app calls it
        // Voltron. The assemblies keep the names the file gives them.
        let model = w.model();
        assert_eq!(model.submodels()[0].name, SAMPLE_NAME);
        assert!(model.submodels().iter().skip(1).any(|s| s.name == "21311 - Black Lion"));
    }

    #[test]
    fn the_samples_submodels_keep_the_steps_they_are_built_in() {
        // 761 steps, every one of which places something: the main model's
        // and the ones inside its submodels. When only the main model's
        // counted, every submodel arrived whole in the step placing it. With
        // them the biggest step is the 40 the file itself puts in one, and
        // only four hold more than ten.
        let Some(path) = sample_path() else { return };
        let imported = litor_io::read(&path).expect("reads");
        assert_eq!(imported.steps, 761);
        let mut per_step = vec![0usize; imported.steps];
        for part in &imported.parts {
            per_step[part.step] += 1;
        }
        assert_eq!(per_step.iter().sum::<usize>(), 2_317, "every part in a step");
        assert_eq!(per_step.iter().max(), Some(&40));
        assert_eq!(per_step.iter().filter(|n| **n > 10).count(), 4, "{per_step:?}");
        assert!(per_step.iter().all(|n| *n > 0), "{per_step:?}");
    }

    #[test]
    fn the_sample_is_a_real_build_the_tower_could_never_exercise() {
        let Some(catalog) = ldraw() else { return };
        let w = sample(&catalog).workspace;
        let model = w.model();
        // The point of shipping this one: every part carries a free transform,
        // which is the path the procedural tower never touches.
        assert!(model.iter().all(|i| i.placement.is_free()), "the sample is not on the lattice");
        // 227 different part numbers in the file. As parts in one library
        // are as many as those numbers come to there: a library that renumbers
        // two of them onto one part has one fewer.
        let imported = litor_io::read(&sample_path().expect("checked by ldraw()")).expect("reads");
        let named: std::collections::HashSet<String> =
            imported.parts.iter().map(|p| p.designation.to_ascii_lowercase()).collect();
        assert_eq!(named.len(), 227, "distinct part numbers in the file");
        let s = sample(&catalog);
        let catalog = s.catalog.as_ref().unwrap_or(catalog);
        let resolved: std::collections::HashSet<_> = named.iter().filter_map(|d| catalog.find_redirecting(d)).collect();
        let parts: std::collections::HashSet<_> = model.iter().map(|i| i.part).collect();
        assert_eq!(parts, resolved, "distinct parts");
    }

    #[test]
    fn the_sample_keeps_the_assemblies_its_author_built_in() {
        let Some(catalog) = ldraw() else { return };
        let w = sample(&catalog).workspace;
        let model = w.model();

        // 115 placements of fewer files: a leg or a foot is one file placed
        // once per lion, and each placement is its own assembly here because
        // selecting one leg should not select the others.
        assert_eq!(model.submodels().len(), 116, "the model itself plus 115");
        let deepest = model.submodel_tree().iter().map(|(_, depth)| *depth).max();
        assert_eq!(deepest, Some(4), "the file nests them, and so should this");
        // Every part is in an assembly that exists.
        for inst in model.iter() {
            assert!(model.submodel(inst.submodel).is_some(), "part {:?} is orphaned", inst.id);
        }
    }

    #[test]
    fn the_sample_sits_on_the_build_plate() {
        let Some(catalog) = ldraw() else { return };
        let s = sample(&catalog);
        // The parts the file carries are only in the catalog the sample
        // brings back.
        let catalog = s.catalog.as_ref().unwrap_or(catalog);
        let mut lowest = f32::INFINITY;
        for inst in s.workspace.model().iter() {
            lowest = lowest.min(inst.aabb(catalog.size(inst.part).extent()).min[1]);
        }
        // Opening on a model half buried in the ground is the kind of thing
        // nobody reports as a bug and everybody assumes is one.
        assert!(lowest.abs() < 0.01, "lowest point at {lowest} LDU");
    }

    #[test]
    fn the_samples_manual_has_nothing_blocking_its_export() {
        use crate::instructions::{self as ins, PageLayout, Severity, Template};
        let Some(catalog) = ldraw() else { return };
        let w = sample(&catalog).workspace;
        let model = w.model();
        // Every step adds parts, so every step is on a page.
        assert!(ins::empty_steps(model).is_empty());
        let doc = ins::create_from_steps(model, Template::TwoPerPage);
        let found = doc.checks(model, true);
        let blocking: Vec<_> = found.iter().filter(|f| f.severity == Severity::Blocking).collect();
        assert!(blocking.is_empty(), "{blocking:?}");
        assert!(!doc.blocks_export(model));
        // A cover, five pages of parts (473 lines, 105 to a page), and two
        // cells a page, a new page at each section: 382 pages. Of the 761
        // steps, 48 are built in sub-build frames; 17 of those are also the
        // steps placing them, so 730 steps are printed on their own,
        // numbered 1 to 730.
        assert_eq!(doc.pages.len(), 382);
        assert_eq!(doc.pages.iter().filter(|p| p.layout == PageLayout::PartsList).count(), 5);
        let shown: Vec<_> = doc.pages.iter().flat_map(|p| p.main_steps().collect::<Vec<_>>()).collect();
        assert_eq!(shown.len(), 730);
        let numbers = doc.numbers(model);
        let printed: Vec<usize> = shown.iter().map(|s| numbers.main[s]).collect();
        assert_eq!(printed, (1..=730).collect::<Vec<_>>());
        let framed: std::collections::HashSet<_> = doc.pages.iter().flat_map(|p| p.steps().collect::<Vec<_>>()).collect();
        assert_eq!(framed.len(), 761, "every step is on a page, in a frame or on its own");
        // Two sections end on an odd step, and each says so; nothing else
        // wants a look.
        let notes: Vec<(&str, &str)> = found.iter().map(|f| (f.title.as_str(), f.detail.as_str())).collect();
        assert_eq!(
            notes,
            [
                ("Page 219 holds one small step", "Two steps would fit"),
                ("Page 296 holds one small step", "Two steps would fit"),
            ]
        );
    }

    #[test]
    fn the_samples_sub_builds_are_framed_once_with_how_many() {
        use crate::instructions::{self as ins, BlockKind, Template};
        let Some(catalog) = ldraw() else { return };
        let w = sample(&catalog).workspace;
        let model = w.model();
        // Seventeen assemblies built once and placed more than once in one
        // step: the lions' feet, the Red Lion's legs, and the like. One of
        // them goes on four times, the rest twice.
        let subs = ins::subbuild::sub_builds(model);
        assert_eq!(subs.len(), 17);
        assert_eq!(subs.iter().filter(|s| s.times() == 4).map(|s| s.name.as_str()).collect::<Vec<_>>(), ["21311 - Yellow Lion - Step 49"]);
        assert!(subs.iter().all(|s| s.times() == 2 || s.times() == 4));
        assert_eq!(subs.iter().map(|s| s.steps.len()).sum::<usize>(), 48);
        let foot = subs.iter().find(|s| s.name == "21311 - Multi Lion - Foot").expect("the foot");
        let steps: Vec<usize> = foot.steps.iter().map(|s| model.step_index(*s).unwrap() + 1).collect();
        assert_eq!(steps, [422, 423, 424, 425]);

        // Two cells to an A4 landscape sheet hold four of a sub-build's
        // steps to a frame, so the two seven-step legs take two frames each.
        let frames = |doc: &ins::InstructionDocument| {
            doc.pages.iter().flat_map(|p| &p.blocks).filter(|b| matches!(b.kind, BlockKind::SubBuild { .. })).count()
        };
        let doc = ins::create_from_steps(model, Template::TwoPerPage);
        assert_eq!(frames(&doc), 19);
        // Each placing step holds the finished copy, ×N, and nothing the
        // frame built.
        for sub in &subs {
            let tiles = doc.step_tiles(model, sub.placed);
            assert_eq!(tiles.assembly.map(|a| (a.copy, a.times)), Some((sub.copies[0], sub.times())), "{}", sub.name);
            assert!(doc.page_of_step(sub.placed).is_some());
        }
        // Without frames the same manual is six pages longer: every copy's
        // steps on pages of their own.
        let mut plain = doc.clone();
        plain.sub_builds = false;
        plain.relayout(model, Template::TwoPerPage);
        assert_eq!((frames(&plain), plain.pages.len()), (0, 388));
        // Laid out again, the same pages: nothing depends on order of
        // discovery or a hash.
        assert_eq!(ins::create_from_steps(model, Template::TwoPerPage).pages, doc.pages);
        for (template, pages, framed) in [(Template::OnePerPage, 753, 17), (Template::ThreePerPage, 260, 30)] {
            let d = ins::create_from_steps(model, template);
            assert_eq!((d.pages.len(), frames(&d)), (pages, framed), "{template:?}");
        }
    }

    #[test]
    fn the_samples_manual_passes_the_layout_lint_on_every_sheet() {
        use crate::instructions::{self as ins, Template};
        let Some(catalog) = ldraw() else { return };
        let w = sample(&catalog).workspace;
        let model = w.model();
        // Every paper, every template: nothing overlaps, no text runs out
        // of its box or is set below 7 pt, every parts box holds all its
        // parts and the parts pages every line.
        for preset in ins::PagePreset::choices() {
            for template in Template::ALL {
                let doc = ins::create_from_steps_on(model, template, preset);
                let found = doc.layout_lint(model, &ins::lint::Approx);
                assert!(found.is_empty(), "{} {template:?}: {found:?}", preset.label());
            }
        }
    }

    #[test]
    fn without_a_library_it_says_so_and_builds_the_tower() {
        // A procedural catalog knows a couple of dozen shapes, so almost
        // nothing in a 227-part build resolves. Handing back a tenth of a
        // model would be worse than admitting the fallback.
        let s = sample(&Catalog::new());
        assert_eq!(s.workspace.model().len(), 18, "{}", s.status);
        assert!(s.status.contains("in the catalog"), "{}", s.status);
    }

    #[test]
    fn an_explicit_sample_that_is_not_there_falls_back_rather_than_panicking() {
        // Belt and braces around the env override: a stale LITOR_SAMPLE must
        // not take the editor down on launch.
        let s = fallback(&Catalog::new(), "no such file".into());
        assert_eq!(s.workspace.model().len(), 18);
        assert!(s.status.starts_with("Demo tower loaded"), "{}", s.status);
    }
}

#[cfg(test)]
mod step_tests {
    use super::*;

    #[test]
    fn the_tower_is_built_in_steps() {
        let catalog = Catalog::new();
        let w = tower(&catalog);
        // Eight courses, the cantilever, and the cap.
        assert_eq!(w.model().steps().len(), 10);
        assert_eq!(w.model().steps()[0].name, "Course 1");
        assert_eq!(w.model().steps()[9].name, "Cap");
        // Every part belongs to a step that exists.
        for inst in w.model().iter() {
            assert!(w.model().step(inst.step).is_some(), "part {:?} is orphaned", inst.id);
        }
    }

    #[test]
    fn the_model_gets_heavier_as_the_steps_go_on() {
        let catalog = Catalog::new();
        let w = tower(&catalog);
        let steps: Vec<_> = w.model().steps().iter().map(|s| s.id).collect();

        let first = w.analyze_through(&catalog, steps[0]);
        let middle = w.analyze_through(&catalog, steps[4]);
        let whole = w.analyze(&catalog);

        assert_eq!(first.part_count, 2, "one course is two bricks");
        assert!(middle.part_count > first.part_count);
        assert!(whole.total_weight_g > middle.total_weight_g);
        assert!(middle.total_weight_g > first.total_weight_g);
    }

    #[test]
    fn an_early_step_does_not_know_about_the_cantilever() {
        let catalog = Catalog::new();
        let w = tower(&catalog);
        let steps: Vec<_> = w.model().steps().iter().map(|s| s.id).collect();

        // The cantilever is what pulls the centre of mass sideways; before it
        // is placed the tower is centred, and reporting otherwise would be
        // reporting a model that does not exist yet.
        let before = w.analyze_through(&catalog, steps[7]);
        let after = w.analyze(&catalog);
        assert!(after.centre_of_mass[0] > before.centre_of_mass[0] + 1.0);
    }

    #[test]
    fn removing_a_step_keeps_every_part() {
        let catalog = Catalog::new();
        let mut w = tower(&catalog);
        let before = w.model().len();
        let revision = w.revision();
        let second = w.model().steps()[1].id;

        assert!(w.remove_step(second));
        assert_eq!(w.model().len(), before, "a step is a grouping, not a container");
        assert_eq!(w.model().steps().len(), 9);
        assert!(w.revision() > revision, "the viewport has to redraw");
    }
}

