//! Printing a manual: pages drawn to pixels on the CPU, and those pixels
//! written as PNG files or as a PDF.
//!
//! **One way to draw a page.** The canvas, the thumbnails and the export all
//! paint a page through `ui::instructions::paint_sheet`. Here that painting is
//! run in an egui context of its own whose screen is the sheet at print
//! resolution, tessellated as egui would for the window, and the triangles
//! are filled in by [`Raster`] rather than a GPU — so an exported page is
//! the page on screen, only sharper, and needs no window to make.
//!
//! The PDF is written by hand: a page per sheet, at its size in points, its
//! picture a JPEG image XObject (`DCTDecode`). No crate is added for it.

use std::collections::HashMap;
use std::io::{self, Write};

use egui::epaint::{ClippedPrimitive, Primitive};
use egui::{Color32, ColorImage, Rect, TextureId};

// ---------------------------------------------------------------------------
// sizes
// ---------------------------------------------------------------------------

/// Points per inch, as PDF counts them.
pub const PT_PER_INCH: f32 = 72.0;
const MM_PER_INCH: f32 = 25.4;

/// A sheet's size in pixels at a resolution.
pub fn page_px(size_mm: (f32, f32), dpi: f32) -> (u32, u32) {
    let px = |mm: f32| ((mm / MM_PER_INCH * dpi).round() as u32).max(1);
    (px(size_mm.0), px(size_mm.1))
}

/// A sheet's size in PDF points.
pub fn page_pt(size_mm: (f32, f32)) -> (f32, f32) {
    (size_mm.0 / MM_PER_INCH * PT_PER_INCH, size_mm.1 / MM_PER_INCH * PT_PER_INCH)
}

// ---------------------------------------------------------------------------
// the rasteriser
// ---------------------------------------------------------------------------

/// A texture as the rasteriser samples it: premultiplied, as egui keeps
/// them.
#[derive(Clone)]
struct Texture {
    w: usize,
    h: usize,
    pixels: Vec<Color32>,
}

impl Texture {
    fn of(image: &ColorImage) -> Self {
        Self { w: image.size[0], h: image.size[1], pixels: image.pixels.clone() }
    }

    /// Bilinear, edges clamped. Premultiplied RGBA, 0..1.
    fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        if self.w == 0 || self.h == 0 {
            return [1.0; 4];
        }
        let x = (u * self.w as f32 - 0.5).clamp(0.0, (self.w - 1) as f32);
        let y = (v * self.h as f32 - 0.5).clamp(0.0, (self.h - 1) as f32);
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let at = |x: usize, y: usize| self.pixels[y * self.w + x].to_array();
        let (a, b, c, d) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
        let mut out = [0.0; 4];
        for i in 0..4 {
            let top = f32::from(a[i]) * (1.0 - fx) + f32::from(b[i]) * fx;
            let bottom = f32::from(c[i]) * (1.0 - fx) + f32::from(d[i]) * fx;
            out[i] = (top * (1.0 - fy) + bottom * fy) / 255.0;
        }
        out
    }

    fn patch(&mut self, at: [usize; 2], image: &ColorImage) {
        for y in 0..image.size[1] {
            for x in 0..image.size[0] {
                let (tx, ty) = (at[0] + x, at[1] + y);
                if tx < self.w && ty < self.h {
                    self.pixels[ty * self.w + tx] = image.pixels[y * image.size[0] + x];
                }
            }
        }
    }
}

/// An RGBA canvas that egui's triangles are filled into.
pub struct Raster {
    pub w: u32,
    pub h: u32,
    /// Premultiplied RGBA, 0..1, row by row from the top.
    pixels: Vec<[f32; 4]>,
}

impl Raster {
    /// A canvas filled with one colour.
    pub fn new(w: u32, h: u32, fill: Color32) -> Self {
        let c = fill.to_array().map(|v| f32::from(v) / 255.0);
        Self { w, h, pixels: vec![c; (w * h) as usize] }
    }

    /// Fill one triangle mesh, clipped.
    fn mesh(&mut self, mesh: &egui::Mesh, texture: Option<&Texture>, clip: Rect) {
        let clip = clip.intersect(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(self.w as f32, self.h as f32)));
        if clip.width() <= 0.0 || clip.height() <= 0.0 {
            return;
        }
        for tri in mesh.indices.chunks_exact(3) {
            let v = [&mesh.vertices[tri[0] as usize], &mesh.vertices[tri[1] as usize], &mesh.vertices[tri[2] as usize]];
            self.triangle(v, texture, clip);
        }
    }

    fn triangle(&mut self, v: [&egui::epaint::Vertex; 3], texture: Option<&Texture>, clip: Rect) {
        let (p0, p1, p2) = (v[0].pos, v[1].pos, v[2].pos);
        let edge = |a: egui::Pos2, b: egui::Pos2, x: f32, y: f32| (b.x - a.x) * (y - a.y) - (b.y - a.y) * (x - a.x);
        let area = edge(p0, p1, p2.x, p2.y);
        if area.abs() < 1e-9 {
            return;
        }
        let min_x = p0.x.min(p1.x).min(p2.x).max(clip.min.x).floor().max(0.0) as u32;
        let max_x = p0.x.max(p1.x).max(p2.x).min(clip.max.x).ceil().min(self.w as f32) as u32;
        let min_y = p0.y.min(p1.y).min(p2.y).max(clip.min.y).floor().max(0.0) as u32;
        let max_y = p0.y.max(p1.y).max(p2.y).min(clip.max.y).ceil().min(self.h as f32) as u32;
        let colours = v.map(|v| v.color.to_array().map(|c| f32::from(c) / 255.0));
        let uniform = colours[0] == colours[1] && colours[1] == colours[2];
        for y in min_y..max_y {
            let py = y as f32 + 0.5;
            for x in min_x..max_x {
                let px = x as f32 + 0.5;
                let w0 = edge(p1, p2, px, py) / area;
                let w1 = edge(p2, p0, px, py) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let mut src = if uniform {
                    colours[0]
                } else {
                    let mut c = [0.0; 4];
                    for (i, c) in c.iter_mut().enumerate() {
                        *c = colours[0][i] * w0 + colours[1][i] * w1 + colours[2][i] * w2;
                    }
                    c
                };
                if let Some(t) = texture {
                    let u = v[0].uv.x * w0 + v[1].uv.x * w1 + v[2].uv.x * w2;
                    let vv = v[0].uv.y * w0 + v[1].uv.y * w1 + v[2].uv.y * w2;
                    let s = t.sample(u, vv);
                    for i in 0..4 {
                        src[i] *= s[i];
                    }
                }
                if src[3] <= 0.0 && src[0] <= 0.0 && src[1] <= 0.0 && src[2] <= 0.0 {
                    continue;
                }
                let dst = &mut self.pixels[(y * self.w + x) as usize];
                let keep = 1.0 - src[3];
                for i in 0..4 {
                    dst[i] = src[i] + dst[i] * keep;
                }
            }
        }
    }

    /// The canvas as straight RGBA8.
    pub fn rgba(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.pixels.len() * 4);
        for p in &self.pixels {
            let a = p[3].clamp(0.0, 1.0);
            let un = |c: f32| if a > 0.0 { (c / a).clamp(0.0, 1.0) } else { 0.0 };
            out.extend([un(p[0]), un(p[1]), un(p[2]), a].map(|c| (c * 255.0).round() as u8));
        }
        out
    }

    /// The canvas as RGB8 over white, for a JPEG.
    pub fn rgb(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.pixels.len() * 3);
        for p in &self.pixels {
            let keep = 1.0 - p[3].clamp(0.0, 1.0);
            out.extend([p[0], p[1], p[2]].map(|c| ((c + keep).clamp(0.0, 1.0) * 255.0).round() as u8));
        }
        out
    }
}

/// An egui context that draws pages instead of windows, and the textures
/// it has handed out: its own font atlas and the pictures put on pages.
pub struct PagePainter {
    ctx: egui::Context,
    textures: HashMap<TextureId, Texture>,
    next_user: u64,
}

impl Default for PagePainter {
    fn default() -> Self {
        Self::new()
    }
}

impl PagePainter {
    pub fn new() -> Self {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        Self { ctx, textures: HashMap::new(), next_user: 1 << 40 }
    }

    /// Hand a picture over, and get the id a page paints it with.
    pub fn picture(&mut self, image: &ColorImage) -> TextureId {
        let id = TextureId::User(self.next_user);
        self.next_user += 1;
        self.textures.insert(id, Texture::of(image));
        id
    }

    /// Let go of every picture handed over; the font stays.
    pub fn forget_pictures(&mut self) {
        self.textures.retain(|id, _| matches!(id, TextureId::Managed(_)));
    }

    /// Draw `paint` on a sheet `size` pixels big, paper underneath. `paint`
    /// gets the painter and the sheet's rectangle, at one point a pixel.
    pub fn draw(&mut self, size: (u32, u32), paint: impl Fn(&egui::Painter, Rect)) -> Raster {
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size.0 as f32, size.1 as f32));
        let mut raw = egui::RawInput {
            screen_rect: Some(rect),
            max_texture_side: Some(8192),
            ..Default::default()
        };
        raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(1.0);
        let mut output = self.ctx.run_pass(raw, |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            paint(&painter, rect);
        });
        for (id, deltas) in &output.textures_delta.set {
            for delta in deltas {
                let egui::ImageData::Color(image) = &delta.image;
                match (delta.pos, self.textures.get_mut(id)) {
                    (Some(at), Some(texture)) => texture.patch(at, image),
                    _ => {
                        self.textures.insert(*id, Texture::of(image));
                    }
                }
            }
        }
        let shapes = std::mem::take(&mut output.shapes);
        let primitives = self.ctx.tessellate(shapes, output.pixels_per_point);
        let mut raster = Raster::new(size.0, size.1, crate::theme::paper::SHEET);
        for ClippedPrimitive { clip_rect, primitive } in &primitives {
            if let Primitive::Mesh(mesh) = primitive {
                raster.mesh(mesh, self.textures.get(&mesh.texture_id), *clip_rect);
            }
        }
        for id in &output.textures_delta.free {
            self.textures.remove(id);
        }
        output.textures_delta.clear();
        raster
    }
}

// ---------------------------------------------------------------------------
// encoding
// ---------------------------------------------------------------------------

/// A page as a JPEG: what the PDF carries.
pub fn jpeg(raster: &Raster, quality: u8) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
        .encode(&raster.rgb(), raster.w, raster.h, image::ExtendedColorType::Rgb8)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// A page as a PNG, saying it was drawn at `dpi` (its `pHYs`), so a program
/// that honours it prints the page at its paper's size.
pub fn png(raster: &Raster, dpi: f32) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut encoder = ::png::Encoder::new(&mut out, raster.w, raster.h);
    encoder.set_color(::png::ColorType::Rgba);
    encoder.set_depth(::png::BitDepth::Eight);
    let per_metre = (dpi / MM_PER_INCH * 1000.0).round() as u32;
    encoder.set_pixel_dims(Some(::png::PixelDimensions { xppu: per_metre, yppu: per_metre, unit: ::png::Unit::Meter }));
    encoder.write_header().and_then(|mut w| w.write_image_data(&raster.rgba())).map_err(|e| e.to_string())?;
    Ok(out)
}

/// A PDF page's side as the file writes it, in points: two decimals.
fn written_pt(pt: f32) -> String {
    format!("{pt:.2}")
}

/// The size a PDF page of this paper prints at against the paper's own, as
/// [`PdfWriter::page`] writes its box: 1 to well within a thousandth, its
/// sides rounded to a hundredth of a point. What a ruler on it measures by.
pub fn pdf_scale(size_mm: (f32, f32)) -> f32 {
    let exact = page_pt(size_mm).0;
    written_pt(exact).parse::<f32>().unwrap_or(exact) / (size_mm.0 / MM_PER_INCH * PT_PER_INCH)
}

// ---------------------------------------------------------------------------
// the PDF
// ---------------------------------------------------------------------------

/// A PDF written a page at a time, so a long manual never sits in memory
/// whole.
///
/// The layout: `1` the catalog, `2` the page tree, `3` the document's
/// information, then three objects a page — the page, its content stream and
/// its image. The page tree names its kids before they are written, which is
/// fine: PDF finds objects through the cross-reference table at the end.
pub struct PdfWriter<W: Write> {
    out: W,
    at: u64,
    /// Where each object starts, by number from 1.
    offsets: Vec<u64>,
    pages: usize,
    title: String,
}

/// The first object a page uses.
fn page_object(index: usize) -> usize {
    4 + index * 3
}

impl<W: Write> PdfWriter<W> {
    /// Start a PDF of `pages` pages.
    pub fn new(out: W, pages: usize, title: &str) -> io::Result<Self> {
        let mut w = Self { out, at: 0, offsets: Vec::new(), pages, title: title.to_owned() };
        // The binary comment tells a transfer program the file is binary.
        w.raw(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")?;
        w.object(1, b"<< /Type /Catalog /Pages 2 0 R >>")?;
        let kids: Vec<String> = (0..pages).map(|i| format!("{} 0 R", page_object(i))).collect();
        w.object(2, format!("<< /Type /Pages /Kids [{}] /Count {pages} >>", kids.join(" ")).as_bytes())?;
        let info = format!("<< /Title {} /Producer (Litor) /Creator (Litor) >>", text_string(&w.title));
        w.object(3, info.as_bytes())?;
        Ok(w)
    }

    fn raw(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.out.write_all(bytes)?;
        self.at += bytes.len() as u64;
        Ok(())
    }

    fn begin(&mut self, number: usize) -> io::Result<()> {
        if self.offsets.len() < number {
            self.offsets.resize(number, 0);
        }
        self.offsets[number - 1] = self.at;
        self.raw(format!("{number} 0 obj\n").as_bytes())
    }

    fn object(&mut self, number: usize, body: &[u8]) -> io::Result<()> {
        self.begin(number)?;
        self.raw(body)?;
        self.raw(b"\nendobj\n")
    }

    fn stream(&mut self, number: usize, dict: &str, data: &[u8]) -> io::Result<()> {
        self.begin(number)?;
        self.raw(format!("<< {dict} /Length {} >>\nstream\n", data.len()).as_bytes())?;
        self.raw(data)?;
        self.raw(b"\nendstream\nendobj\n")
    }

    /// Add the `index`th page: `size_pt` big, showing a JPEG of `px` pixels
    /// over the whole of it.
    pub fn page(&mut self, index: usize, size_pt: (f32, f32), jpeg: &[u8], px: (u32, u32)) -> io::Result<()> {
        let first = page_object(index);
        let (w, h) = (written_pt(size_pt.0), written_pt(size_pt.1));
        self.object(
            first,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Resources << /XObject << /Im0 {} 0 R >> >> /Contents {} 0 R >>",
                first + 2,
                first + 1
            )
            .as_bytes(),
        )?;
        let content = format!("q\n{w} 0 0 {h} 0 0 cm\n/Im0 Do\nQ\n");
        self.stream(first + 1, "", content.as_bytes())?;
        self.stream(
            first + 2,
            &format!(
                "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode",
                px.0, px.1
            ),
            jpeg,
        )
    }

    /// The cross-reference table and the trailer. Every page must have been
    /// added.
    pub fn finish(mut self) -> io::Result<W> {
        let count = page_object(self.pages);
        if self.offsets.len() < count - 1 || self.offsets.iter().any(|o| *o == 0) {
            return Err(io::Error::other("a page is missing"));
        }
        let xref = self.at;
        let mut table = format!("xref\n0 {count}\n0000000000 65535 f \n");
        for offset in &self.offsets {
            table.push_str(&format!("{offset:010} 00000 n \n"));
        }
        table.push_str(&format!("trailer\n<< /Size {count} /Root 1 0 R /Info 3 0 R >>\nstartxref\n{xref}\n%%EOF\n"));
        self.raw(table.as_bytes())?;
        self.out.flush()?;
        Ok(self.out)
    }
}

/// A PDF text string: plain ASCII in brackets, anything else as UTF-16 in
/// hex.
fn text_string(s: &str) -> String {
    if s.chars().all(|c| c.is_ascii() && !c.is_ascii_control()) {
        let escaped = s.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)");
        format!("({escaped})")
    } else {
        let mut hex = String::from("<FEFF");
        for unit in s.encode_utf16() {
            hex.push_str(&format!("{unit:04X}"));
        }
        hex.push('>');
        hex
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny_jpeg() -> Vec<u8> {
        let raster = Raster::new(8, 6, Color32::from_rgb(200, 100, 50));
        jpeg(&raster, 80).expect("encodes")
    }

    /// Read back what a PDF reader reads first: the startxref, the table it
    /// points at, and through it every object.
    #[test]
    fn the_pdf_is_well_formed_and_its_table_points_at_its_objects() {
        let pages = 3;
        let image = tiny_jpeg();
        let mut pdf = PdfWriter::new(Vec::new(), pages, "Voltron · Full build").unwrap();
        for i in 0..pages {
            pdf.page(i, page_pt((297.0, 210.0)), &image, (8, 6)).unwrap();
        }
        let bytes = pdf.finish().unwrap();
        assert!(bytes.starts_with(b"%PDF-1.4\n"));
        assert!(bytes.ends_with(b"%%EOF\n"));

        let text = String::from_utf8_lossy(&bytes);
        let start = text.rfind("startxref\n").unwrap() + "startxref\n".len();
        let xref: usize = text[start..].lines().next().unwrap().parse().unwrap();
        assert!(bytes[xref..].starts_with(b"xref\n"), "startxref points at the table");
        let table = String::from_utf8(bytes[xref..].to_vec()).expect("the table is ASCII");
        let mut lines = table.lines().skip(1);
        let header: Vec<usize> = lines.next().unwrap().split(' ').map(|n| n.parse().unwrap()).collect();
        assert_eq!(header, vec![0, 4 + pages * 3]);
        assert_eq!(lines.next().unwrap(), "0000000000 65535 f ");
        for number in 1..header[1] {
            let line = lines.next().unwrap();
            assert_eq!(line.len(), 19, "each entry is 20 bytes with its newline");
            let offset: usize = line[..10].parse().unwrap();
            let want = format!("{number} 0 obj\n");
            assert!(bytes[offset..].starts_with(want.as_bytes()), "object {number} is where the table says");
        }
        assert!(text.contains(&format!("/Count {pages}")));
        assert_eq!(text.matches("/Type /Page ").count(), pages, "one page object per page");
        // A4 landscape in points.
        assert!(text.contains("/MediaBox [0 0 841.89 595.28]"), "{}", &text[..400.min(text.len())]);
        // Each image's length is the JPEG's.
        assert_eq!(text.matches(&format!("/Filter /DCTDecode /Length {} >>", image.len())).count(), pages);
        // Not ASCII, so the title is UTF-16.
        assert!(text.contains("/Title <FEFF"));
    }

    #[test]
    fn a_pdf_missing_a_page_is_refused() {
        let image = tiny_jpeg();
        let mut pdf = PdfWriter::new(Vec::new(), 2, "Two").unwrap();
        pdf.page(0, (100.0, 100.0), &image, (8, 6)).unwrap();
        assert!(pdf.finish().is_err());
    }

    /// A ruler on an exported PDF page is N × 8 mm on paper, to a tenth of a
    /// millimetre: measured between its first and last marks in the pixels
    /// drawn at print resolution, those pixels taken at the size the PDF
    /// writes its page.
    #[test]
    fn a_ruler_on_a_pdf_page_is_eight_millimetres_a_stud() {
        use crate::ui::instructions::{BlockView, BlockWhat, SheetView, paint_sheet};
        use litor_build::instructions::{BlockId, RectMm, layout};
        let dpi = 300.0;
        let size_mm = (297.0, 210.0);
        for (studs, x) in [(1u8, 20.0), (8, 31.7), (32, 14.0)] {
            let (w, h) = layout::ruler_size(studs);
            let rect = RectMm::new(x, 60.0, w, h);
            let mut sheet = SheetView::blank(size_mm, 3);
            sheet.blocks.push(BlockView { id: BlockId(1), rect, what: BlockWhat::Ruler { studs } });
            let raster = PagePainter::new().draw(page_px(size_mm, dpi), |p, r| paint_sheet(p, r, &sheet, true));
            // What the PDF makes of a pixel: its page's width, as written,
            // over the picture's.
            let mut pdf = PdfWriter::new(Vec::new(), 1, "Ruler").unwrap();
            pdf.page(0, page_pt(size_mm), &tiny_jpeg(), (raster.w, raster.h)).unwrap();
            let text = String::from_utf8_lossy(&pdf.finish().unwrap()).into_owned();
            let at = text.find("/MediaBox [0 0 ").unwrap() + "/MediaBox [0 0 ".len();
            let page_w_pt: f32 = text[at..].split(' ').next().unwrap().parse().unwrap();
            let mm_per_px = page_w_pt / PT_PER_INCH * MM_PER_INCH / raster.w as f32;
            // A row through the whole-stud marks, under the numbers and over
            // the half-stud marks: one cluster of ink a mark.
            let ruler = layout::ruler(rect, studs);
            let row = ((ruler.start[1] - ruler.tick_mm * 0.75) / mm_per_px) as u32;
            let rgba = raster.rgba();
            let ink = |x: u32| 1.0 - f32::from(rgba[((row * raster.w + x) * 4) as usize]) / 255.0;
            let mut marks: Vec<f32> = Vec::new();
            let (mut sum, mut weight) = (0.0, 0.0);
            for x in 0..raster.w {
                let v = ink(x);
                if v > 0.02 {
                    sum += v * (x as f32 + 0.5);
                    weight += v;
                } else if weight > 0.0 {
                    marks.push(sum / weight);
                    (sum, weight) = (0.0, 0.0);
                }
            }
            assert_eq!(marks.len(), usize::from(studs) + 1, "{studs} studs: a mark at each end and between");
            let length = (marks[marks.len() - 1] - marks[0]) * mm_per_px;
            let want = f32::from(studs) * 8.0;
            assert!((length - want).abs() < 0.1, "{studs} studs: {length} mm, not {want}");
            // And where the page puts it.
            assert!((marks[0] * mm_per_px - ruler.start[0]).abs() < 0.1);
        }
        assert!((pdf_scale(size_mm) - 1.0).abs() < 1e-4, "{}", pdf_scale(size_mm));
        assert!((pdf_scale((215.9, 279.4)) - 1.0).abs() < 1e-4);
    }

    /// A tile with a length has it in a white circle in its top right
    /// corner, in ink; a tile without is its dark ground there.
    #[test]
    fn a_part_length_is_circled_in_its_tiles_corner() {
        use crate::ui::instructions::{BlockView, BlockWhat, SheetView, Tile, paint_sheet};
        use litor_build::instructions::{BlockId, RectMm, layout};
        let rect = RectMm::new(20.0, 20.0, 120.0, 60.0);
        let parts = vec![Tile::new(None, 2).with_length("7"), Tile::new(None, 3), Tile::new(None, 1).with_length("12")];
        let mut sheet = SheetView::blank((297.0, 210.0), 2);
        sheet.blocks.push(BlockView { id: BlockId(1), rect, what: BlockWhat::PartsList { parts } });
        let dpi = 300.0;
        let mm = dpi / 25.4;
        let raster = PagePainter::new().draw(page_px(sheet.size_mm, dpi), |p, r| paint_sheet(p, r, &sheet, true));
        let rgba = raster.rgba();
        // The tiles of a parts list block, as paint_parts_grid lays them.
        let pad = layout::PAD_MM * 2.0;
        let tile = |i: usize| RectMm::new(rect.x + pad + i as f32 * (layout::PART_MM + pad), rect.y + pad, layout::PART_MM, layout::PART_MM);
        let corner = |i: usize| -> (usize, usize) {
            let (c, d) = layout::length_circle(tile(i));
            let (mut white, mut ink) = (0, 0);
            let r = d / 2.0;
            for y in ((c[1] - r) * mm) as u32..((c[1] + r) * mm) as u32 {
                for x in ((c[0] - r) * mm) as u32..((c[0] + r) * mm) as u32 {
                    let v = rgba[((y * raster.w + x) * 4) as usize];
                    white += usize::from(v > 240);
                    ink += usize::from(v < 50);
                }
            }
            (white, ink)
        };
        let (white, ink) = corner(0);
        assert!(white > 200 && ink > 20, "a white circle with ink on it: {white} white, {ink} ink");
        assert_eq!(corner(1).0, 0, "no length, no circle");
        assert!(corner(2).0 > 200, "two digits fit too");
    }

    #[test]
    fn a_page_is_as_many_pixels_as_its_paper_at_the_resolution() {
        assert_eq!(page_px((297.0, 210.0), 300.0), (3508, 2480));
        assert_eq!(page_px((215.9, 279.4), 150.0), (1275, 1650));
    }

    /// A page drawn for a PNG export is its paper at the resolution asked
    /// for, and the PNG says so; the ink is on it where the page puts it.
    #[test]
    fn a_png_page_is_the_paper_at_the_resolution() {
        use crate::ui::instructions::{BlockView, BlockWhat, SheetView, paint_sheet};
        use litor_build::instructions::{BlockId, RectMm};
        let mut sheet = SheetView::blank((297.0, 210.0), 7);
        sheet.blocks.push(BlockView { id: BlockId(1), rect: RectMm::new(20.0, 20.0, 100.0, 40.0), what: BlockWhat::Shape });
        sheet.blocks.push(BlockView {
            id: BlockId(2),
            rect: RectMm::new(20.0, 80.0, 120.0, 20.0),
            what: BlockWhat::Text { text: "Turn the wing over".into(), pt: 18.0 },
        });
        let size = page_px(sheet.size_mm, 72.0);
        let mut painter = PagePainter::new();
        let raster = painter.draw(size, |p, rect| paint_sheet(p, rect, &sheet, true));
        assert_eq!((raster.w, raster.h), (842, 595), "A4 landscape at 72 dpi");
        let bytes = png(&raster, 72.0).unwrap();
        let decoded = image::load_from_memory(&bytes).unwrap();
        assert_eq!((decoded.width(), decoded.height()), size);
        // It says its resolution: 72 dpi is 2835 pixels a metre.
        let reader = ::png::Decoder::new(std::io::Cursor::new(&bytes)).read_info().unwrap();
        let dims = reader.info().pixel_dims.expect("a pHYs chunk");
        assert_eq!((dims.xppu, dims.yppu, dims.unit), (2835, 2835, ::png::Unit::Meter));
        let rgba = raster.rgba();
        let px = |x: u32, y: u32| rgba[((y * raster.w + x) * 4) as usize];
        // The box's left edge at 20 mm is ink; the middle of the box is paper.
        let mm = 72.0 / 25.4;
        assert!(px((20.0 * mm) as u32 + 1, (40.0 * mm) as u32) < 128, "the box's edge is drawn");
        assert_eq!(px((70.0 * mm) as u32, (40.0 * mm) as u32), 255, "inside the box is paper");
        // Somewhere along the words there is ink.
        let words = (0..(100.0 * mm) as u32).any(|x| px((20.0 * mm) as u32 + x, (84.0 * mm) as u32) < 128);
        assert!(words, "the text is drawn");
    }

    /// A sub-build prints as a tinted frame with its steps inside and "×2"
    /// in its bottom right corner.
    #[test]
    fn a_sub_build_is_a_tinted_frame_with_how_many_in_its_corner() {
        use crate::ui::instructions::{BlockView, BlockWhat, Picture, SheetView, SubStep, paint_sheet};
        use litor_build::instructions::{BlockId, RectMm, layout};
        let rect = RectMm::new(12.0, 12.0, 132.5, 178.0);
        let steps = (1..=3).map(|number| SubStep { number, parts: vec![crate::ui::instructions::Tile::new(None, 2)], picture: Picture::Pending }).collect();
        let mut sheet = SheetView::blank((297.0, 210.0), 4);
        sheet.blocks.push(BlockView { id: BlockId(1), rect, what: BlockWhat::SubBuild { times: 2, steps } });
        let dpi = 150.0;
        let mut painter = PagePainter::new();
        let raster = painter.draw(page_px(sheet.size_mm, dpi), |p, r| paint_sheet(p, r, &sheet, true));
        let rgba = raster.rgba();
        let mm = dpi / 25.4;
        let px = |x: f32, y: f32| {
            let at = (((y * mm) as u32 * raster.w + (x * mm) as u32) * 4) as usize;
            [rgba[at], rgba[at + 1], rgba[at + 2]]
        };
        let tint = crate::theme::paper::SUB_BUILD;
        let frame = layout::sub_build_layout(rect, 3);
        // Between two panels, the frame's own colour.
        let gap = (frame.panels[0].x + frame.panels[0].w + frame.panels[1].x) / 2.0;
        assert_eq!(px(gap, frame.panels[0].y + 30.0), [tint.r(), tint.g(), tint.b()]);
        // The corner holds ink: "×2".
        let t = frame.times;
        let ink = (0..(t.w * mm) as u32).any(|x| px(t.x + x as f32 / mm, t.y + t.h * 0.6)[0] < 100);
        assert!(ink, "the times are printed");
        // Outside the frame, paper.
        assert_eq!(px(rect.x + rect.w + 4.0, 100.0), [255, 255, 255]);
    }

    /// A lifted step's arrow prints over its picture, where the picture is
    /// drawn, in the page's ink.
    #[test]
    fn a_lifted_steps_arrow_prints_over_its_picture() {
        use crate::ui::instructions::{BlockView, BlockWhat, Picture, SheetView, paint_sheet, step_layout};
        use litor_build::instructions::{BlockId, BlockStyle, RectMm};
        let rect = RectMm::new(12.0, 12.0, 130.0, 170.0);
        let style = BlockStyle::default();
        let layout = step_layout(rect, &style, 3, 1);
        let dpi = 100.0;
        let mm = dpi / 25.4;
        let mut painter = PagePainter::new();
        let size = ((layout.picture.w * mm) as usize, (layout.picture.h * mm) as usize);
        let blank = egui::ColorImage::filled([size.0, size.1], Color32::WHITE);
        let texture = painter.picture(&blank);
        let picture = Picture::Ready(texture, egui::vec2(size.0 as f32, size.1 as f32));
        let mut sheet = SheetView::blank((297.0, 210.0), 2);
        let arrows = vec![[[0.5, 0.2], [0.5, 0.7]]];
        sheet.blocks.push(BlockView { id: BlockId(1), rect, what: BlockWhat::Step { number: 3, style, parts: vec![crate::ui::instructions::Tile::new(None, 1)], picture, arrows } });
        let raster = painter.draw(page_px(sheet.size_mm, dpi), |p, r| paint_sheet(p, r, &sheet, true));
        let rgba = raster.rgba();
        let px = |x: f32, y: f32| rgba[((((y * mm) as u32) * raster.w + (x * mm) as u32) * 4) as usize];
        let p = layout.picture;
        // Half way down the arrow, on its line: ink. Beside it: the picture.
        assert!(px(p.x + p.w * 0.5, p.y + p.h * 0.45) < 100, "the arrow is drawn");
        assert_eq!(px(p.x + p.w * 0.2, p.y + p.h * 0.45), 255);
    }

    #[test]
    fn triangles_fill_and_blend() {
        let mut painter = PagePainter::new();
        let raster = painter.draw((40, 20), |p, rect| {
            p.rect_filled(Rect::from_min_size(rect.min, egui::vec2(20.0, 20.0)), 0.0, Color32::BLACK);
        });
        let rgba = raster.rgba();
        let at = |x: usize, y: usize| &rgba[(y * 40 + x) * 4..(y * 40 + x) * 4 + 4];
        assert_eq!(at(5, 10), &[0, 0, 0, 255], "inside the rect is black");
        assert_eq!(at(35, 10), &[255, 255, 255, 255], "outside it is the paper");
    }
}
