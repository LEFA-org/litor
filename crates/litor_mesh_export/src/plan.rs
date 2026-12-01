//! Which files an export writes, and about how big they come out before any
//! is written.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use litor_model::{PartId, PartInstance};
use litor_parts::Catalog;

use crate::glb::{Grouping, Units};
use crate::scene::{Paint, Scene, Swatch};

/// A file format and its choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Glb(Units, Grouping),
    /// Binary STL, millimetres, Z up: one file, or a folder with a file per
    /// colour.
    Stl { per_colour: bool },
    /// OBJ and the MTL beside it, millimetres.
    Obj(Grouping),
}

/// One file to write.
#[derive(Debug, Clone)]
pub struct File {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
}

/// Where a per-colour STL export goes: a folder named after the file, beside
/// it — `Models/Voltron.stl` becomes `Models/Voltron/`.
pub fn folder_for(path: &Path) -> PathBuf {
    path.with_extension("")
}

/// The files `format` writes for `scene` at `path` (the file the builder
/// chose). `progress` hears `(done, of)` and stops the work by returning
/// `false`, which makes this `None`.
pub fn files(
    scene: &Scene,
    format: Format,
    path: &Path,
    generator: &str,
    progress: &mut dyn FnMut(usize, usize) -> bool,
) -> Option<Vec<File>> {
    let stem = path.file_stem().map_or_else(|| "model".to_owned(), |s| s.to_string_lossy().into_owned());
    Some(match format {
        Format::Glb(units, grouping) => {
            vec![File { path: path.to_path_buf(), bytes: crate::glb::write(scene, units, grouping, generator, progress)? }]
        }
        Format::Stl { per_colour: false } => vec![File { path: path.to_path_buf(), bytes: crate::stl::write(scene, progress)? }],
        Format::Stl { per_colour: true } => {
            let folder = folder_for(path);
            crate::stl::per_colour(scene, progress)?
                .into_iter()
                .map(|(swatch, bytes)| File {
                    path: folder.join(format!("{stem}_{}.stl", scene.look(swatch).slug())),
                    bytes,
                })
                .collect()
        }
        Format::Obj(grouping) => {
            let mtl_path = path.with_extension("mtl");
            let mtl_name = mtl_path.file_name().map_or_else(|| format!("{stem}.mtl"), |n| n.to_string_lossy().into_owned());
            let (obj, mtl) = crate::obj::write(scene, grouping, &mtl_name, progress)?;
            vec![File { path: path.to_path_buf(), bytes: obj }, File { path: mtl_path, bytes: mtl }]
        }
    })
}

/// What a scope comes to, counted without building anything: for the
/// dialog's "You will get" line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    /// Instances with geometry.
    pub placed: usize,
    /// Instances without: parts no library here has.
    pub without_geometry: usize,
    /// Triangles over every placed copy.
    pub triangles: usize,
    /// Vertices over every placed copy.
    pub vertices: usize,
    /// Vertices and indices of each distinct part once.
    pub shape_vertices: usize,
    pub shape_indices: usize,
    /// Distinct colours the faces come to.
    pub colours: usize,
}

impl Tally {
    pub fn of(catalog: &Catalog, instances: &[&PartInstance]) -> Self {
        let mut tally = Self::default();
        // Each part's vertex and index counts and the paints its faces take.
        let mut parts: HashMap<PartId, Option<(usize, usize, Vec<Paint>)>> = HashMap::new();
        let mut swatches: BTreeSet<Swatch> = BTreeSet::new();
        for inst in instances {
            let part = parts.entry(inst.part).or_insert_with(|| {
                let mesh = catalog.mesh(inst.part);
                if mesh.indices.len() < 3 {
                    return None;
                }
                tally.shape_vertices += mesh.vertices.len();
                tally.shape_indices += mesh.indices.len();
                let paints: BTreeSet<Paint> = if mesh.vertex_colors.is_empty() {
                    [Paint::Own].into()
                } else {
                    mesh.vertex_colors.iter().map(|c| crate::scene::paint_of(*c)).collect()
                };
                Some((mesh.vertices.len(), mesh.indices.len(), paints.into_iter().collect()))
            });
            let Some((vertices, indices, paints)) = part else {
                tally.without_geometry += 1;
                continue;
            };
            tally.placed += 1;
            tally.vertices += *vertices;
            tally.triangles += *indices / 3;
            swatches.extend(paints.iter().map(|p| p.on(inst.color)));
        }
        tally.colours = swatches.len();
        tally
    }

    /// About how many bytes `format` writes.
    pub fn bytes(&self, format: Format) -> u64 {
        let (t, v) = (self.triangles as u64, self.vertices as u64);
        let index = |vertices: u64| if vertices <= 65_536 { 2 } else { 4 };
        match format {
            Format::Stl { per_colour } => {
                let headers = if per_colour { self.colours.max(1) as u64 } else { 1 };
                84 * headers + 50 * t
            }
            Format::Glb(_, Grouping::PerPart) => {
                // Each part once, 24 bytes a vertex, its indices; a node and
                // its name in the JSON per copy.
                let geometry = self.shape_vertices as u64 * 24 + self.shape_indices as u64 * 2;
                geometry + self.placed as u64 * 200 + self.colours as u64 * 250 + 1_024
            }
            Format::Glb(_, Grouping::Merged) => v * 24 + t * 3 * index(v) + self.colours as u64 * 450 + 1_024,
            // `v` and `vn` lines of about 23 bytes each, a face of about 32.
            Format::Obj(_) => v * 46 + t * 32 + self.placed as u64 * 20 + self.colours as u64 * 120,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::fixture;

    #[test]
    fn each_format_names_its_files() {
        let scene = fixture::scene();
        let go = &mut |_: usize, _: usize| true;
        let at = Path::new("/out/Voltron.stl");
        let one = files(&scene, Format::Stl { per_colour: false }, at, "t", go).unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].path, at);
        let split = files(&scene, Format::Stl { per_colour: true }, at, "t", go).unwrap();
        let names: Vec<String> = split.iter().map(|f| f.path.display().to_string()).collect();
        assert_eq!(
            names,
            [
                "/out/Voltron/Voltron_0_Black.stl",
                "/out/Voltron/Voltron_1_Blue.stl",
                "/out/Voltron/Voltron_4_Red.stl",
                "/out/Voltron/Voltron_47_Trans-Clear.stl"
            ]
        );
        let obj = files(&scene, Format::Obj(Grouping::PerPart), Path::new("/out/V.obj"), "t", go).unwrap();
        assert_eq!(obj[1].path, Path::new("/out/V.mtl"));
        assert!(String::from_utf8_lossy(&obj[0].bytes).contains("mtllib V.mtl\n"));
    }
}
