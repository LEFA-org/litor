//! A numbered contact sheet of library parts: the one picture, besides the
//! person's photograph, that "Find by photo" may send.
//!
//! The pictures of the parts are drawn by the caller (the desktop renders
//! them with the same camera as its part thumbnails; this crate knows
//! nothing of rendering). Here they are laid out in a grid, each with its
//! number in big digits in a corner, and written as one JPEG. The model is
//! asked for *numbers on this sheet*, never for part numbers, so everything
//! it can pick is a part of the library.
//!
//! Nothing of the person's is on it: only pictures of parts of the library.

use image::{Rgb, RgbImage};

use crate::AiError;
use crate::error::ImageProblem;

/// JPEG quality of the sheet: edges and holes stay sharp.
const QUALITY: u8 = 88;

/// Columns of a sheet of `n` cells: near square, never more than 5 wide, so
/// a cell stays big enough to count studs in.
pub fn columns_for(n: usize) -> u32 {
    match n {
        0..=4 => n.max(1) as u32,
        5..=9 => 3,
        10..=16 => 4,
        _ => 5,
    }
}

/// A finished sheet.
#[derive(Clone)]
pub struct Sheet {
    pub jpeg: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub columns: u32,
    pub rows: u32,
    /// How many cells it holds, numbered from 1.
    pub cells: usize,
    /// The same pixels, three bytes each, for the preview.
    pub rgb: Vec<u8>,
}

impl std::fmt::Debug for Sheet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Sheet({} cells, {}×{}, {} bytes)", self.cells, self.width, self.height, self.jpeg.len())
    }
}

/// Lay `cells` out, each an RGB picture of `side` × `side` pixels, in
/// reading order, numbered from 1.
pub fn compose(cells: &[Vec<u8>], side: u32) -> Result<Sheet, AiError> {
    let bad = || AiError::Image(ImageProblem::Unreadable);
    if cells.is_empty() || side < 32 || cells.iter().any(|c| c.len() != (side * side * 3) as usize) {
        return Err(bad());
    }
    let columns = columns_for(cells.len());
    let rows = (cells.len() as u32).div_ceil(columns);
    let gap = 3u32;
    let (width, height) = (columns * side + (columns + 1) * gap, rows * side + (rows + 1) * gap);
    let mut sheet = RgbImage::from_pixel(width, height, Rgb([70, 72, 78]));
    for (i, cell) in cells.iter().enumerate() {
        let (cx, cy) = ((i as u32 % columns) * (side + gap) + gap, (i as u32 / columns) * (side + gap) + gap);
        for y in 0..side {
            let from = (y * side * 3) as usize;
            for x in 0..side {
                let p = from + (x * 3) as usize;
                sheet.put_pixel(cx + x, cy + y, Rgb([cell[p], cell[p + 1], cell[p + 2]]));
            }
        }
        badge(&mut sheet, cx, cy, side, i + 1);
    }
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, QUALITY).encode_image(&sheet).map_err(|_| bad())?;
    Ok(Sheet { jpeg, width, height, columns, rows, cells: cells.len(), rgb: sheet.into_raw() })
}

/// The number, white on a dark plate in the cell's top-left corner.
fn badge(img: &mut RgbImage, x0: u32, y0: u32, side: u32, number: usize) {
    let text = number.to_string();
    // About a fifth of the cell high: readable after any shrinking.
    let scale = (side / 40).max(2);
    let (dw, dh, space) = (5 * scale, 7 * scale, scale);
    let pad = scale * 2;
    let plate_w = text.len() as u32 * dw + (text.len() as u32 - 1) * space + pad * 2;
    let plate_h = dh + pad * 2;
    for y in 0..plate_h {
        for x in 0..plate_w {
            img.put_pixel(x0 + x, y0 + y, Rgb([20, 22, 28]));
        }
    }
    for (k, ch) in text.chars().enumerate() {
        let rows = glyph(ch);
        let ox = x0 + pad + k as u32 * (dw + space);
        for (ry, bits) in rows.iter().enumerate() {
            for rx in 0..5u32 {
                if bits >> (4 - rx) & 1 == 1 {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            img.put_pixel(ox + rx * scale + dx, y0 + pad + ry as u32 * scale + dy, Rgb([255, 255, 255]));
                        }
                    }
                }
            }
        }
    }
}

/// A 5 × 7 digit, one byte a row, high bit left.
fn glyph(c: char) -> [u8; 7] {
    match c {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        _ => [0; 7],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grey(side: u32, v: u8) -> Vec<u8> {
        vec![v; (side * side * 3) as usize]
    }

    #[test]
    fn cells_are_laid_out_in_reading_order_and_numbered() {
        let cells: Vec<Vec<u8>> = (0..7).map(|i| grey(64, 200 + i as u8)).collect();
        let sheet = compose(&cells, 64).unwrap();
        assert_eq!((sheet.columns, sheet.rows, sheet.cells), (3, 3, 7));
        assert_eq!((sheet.width, sheet.height), (3 * 64 + 4 * 3, 3 * 64 + 4 * 3));
        assert_eq!(sheet.rgb.len(), (sheet.width * sheet.height * 3) as usize);
        // Cell 4 (index 3) starts the second row; its middle keeps its own grey.
        let at = |x: u32, y: u32| sheet.rgb[((y * sheet.width + x) * 3) as usize];
        assert_eq!(at(3 + 40, 3 + 64 + 3 + 40), 203);
        // Its corner holds the plate with the digit, not the picture.
        assert_eq!(at(3 + 1, 3 + 64 + 3 + 1), 20);
        // And it is a JPEG.
        assert_eq!(&sheet.jpeg[..2], &[0xFF, 0xD8]);
    }

    #[test]
    fn two_digit_numbers_fit_their_cell() {
        let cells: Vec<Vec<u8>> = (0..24).map(|_| grey(128, 230)).collect();
        let sheet = compose(&cells, 128).unwrap();
        assert_eq!((sheet.columns, sheet.rows), (5, 5));
    }

    #[test]
    fn nothing_or_cells_of_the_wrong_size_is_refused() {
        assert!(compose(&[], 64).is_err());
        assert!(compose(&[grey(32, 1)], 64).is_err());
        assert!(compose(&[grey(8, 1)], 8).is_err());
    }

    #[test]
    fn every_digit_has_a_glyph() {
        for c in '0'..='9' {
            assert!(glyph(c).iter().any(|r| *r != 0), "{c}");
        }
    }
}
