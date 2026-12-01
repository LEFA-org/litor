//! The images `!TEXMAP` lays on a part, decoded.
//!
//! A texture's image is a PNG — the library's own under `textures/`, or one
//! a model brought with it, which a hand-edited file could make anything. So
//! it is read the way any image a file brings is: the header first, refused
//! before a pixel is decoded when it says it is more than any print needs,
//! and the decoder held to that size in case the data disagrees.

/// The most pixels a texture's image is decoded at: as many as Litor opens
/// any picture with.
pub const MAX_TEXTURE_PIXELS: u64 = 64 * 1024 * 1024;

/// The longest side a texture is kept at once decoded. A print on a brick
/// is never more than a few hundred pixels across on the screen, and a GPU
/// that can draw at all can hold this.
pub const MAX_TEXTURE_SIDE: u32 = 2048;

/// A texture's image as it is drawn: sRGB, with straight alpha — where the
/// image is clear, the face's own colour shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureImage {
    /// The name the `!TEXMAP` gave it.
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// Four bytes a pixel, row by row from the top.
    pub rgba: Vec<u8>,
}

/// Why a texture's image is not drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextureError {
    /// Not found where LDraw looks, nor among the model's own images.
    Missing,
    /// Found, and not a PNG that could be read.
    Unreadable(String),
    /// Larger than [`MAX_TEXTURE_PIXELS`].
    TooLarge { width: u32, height: u32 },
}

impl std::fmt::Display for TextureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => write!(f, "not found"),
            Self::Unreadable(why) => write!(f, "not a PNG that can be read ({why})"),
            Self::TooLarge { width, height } => write!(f, "{width} x {height} pixels, more than a texture is read at"),
        }
    }
}

/// Decode a texture's PNG within [`MAX_TEXTURE_PIXELS`], to at most
/// [`MAX_TEXTURE_SIDE`] on its longer side.
pub fn decode(name: &str, bytes: &[u8]) -> Result<TextureImage, TextureError> {
    let unreadable = |e: png::DecodingError| TextureError::Unreadable(e.to_string());
    // The header first: its size is known before a pixel is decoded.
    let header = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().map_err(unreadable)?;
    let (width, height) = (header.info().width, header.info().height);
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > MAX_TEXTURE_PIXELS {
        return Err(TextureError::TooLarge { width, height });
    }
    // And the decoder held to it, in case the header and the data disagree.
    let limit = (u64::from(width) * u64::from(height) * 8 + (1 << 20)) as usize;
    let mut decoder = png::Decoder::new_with_limits(std::io::Cursor::new(bytes), png::Limits { bytes: limit });
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(unreadable)?;
    let size = reader.output_buffer_size().ok_or_else(|| TextureError::TooLarge { width, height })?;
    if size > limit {
        return Err(TextureError::TooLarge { width, height });
    }
    let mut buffer = vec![0; size];
    let frame = reader.next_frame(&mut buffer).map_err(unreadable)?;
    let pixels = &buffer[..frame.buffer_size()];
    let channels = match frame.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return Err(TextureError::Unreadable("a palette left unexpanded".into())),
    };
    let stride = frame.line_size;
    let (w, h) = (frame.width as usize, frame.height as usize);
    let mut rgba = Vec::with_capacity(w * h * 4);
    for row in 0..h {
        let line = &pixels[row * stride..row * stride + w * channels];
        for px in line.chunks_exact(channels) {
            rgba.extend_from_slice(&match channels {
                1 => [px[0], px[0], px[0], 255],
                2 => [px[0], px[0], px[0], px[1]],
                3 => [px[0], px[1], px[2], 255],
                _ => [px[0], px[1], px[2], px[3]],
            });
        }
    }
    let mut image = TextureImage { name: name.to_owned(), width: frame.width, height: frame.height, rgba };
    while image.width.max(image.height) > MAX_TEXTURE_SIDE {
        image = image.halved();
    }
    Ok(image)
}

impl TextureImage {
    /// The image at half the size, each pixel the average of the four it
    /// covers — weighted by their alpha, so a clear pixel's colour, which
    /// is never seen, does not bleed into the edge of what is.
    pub fn halved(&self) -> Self {
        let (w, h) = ((self.width / 2).max(1), (self.height / 2).max(1));
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let mut sum = [0u32; 4];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let sx = (x * 2 + dx).min(self.width - 1);
                    let sy = (y * 2 + dy).min(self.height - 1);
                    let at = ((sy * self.width + sx) * 4) as usize;
                    let a = u32::from(self.rgba[at + 3]);
                    for c in 0..3 {
                        sum[c] += u32::from(self.rgba[at + c]) * a;
                    }
                    sum[3] += a;
                }
                let colour = |c: u32| if sum[3] == 0 { 0 } else { ((c + sum[3] / 2) / sum[3]) as u8 };
                rgba.extend_from_slice(&[colour(sum[0]), colour(sum[1]), colour(sum[2]), ((sum[3] + 2) / 4) as u8]);
            }
        }
        Self { name: self.name.clone(), width: w, height: h, rgba }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32, color: png::ColorType, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(color);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(data).unwrap();
        out
    }

    #[test]
    fn rgb_grey_and_alpha_all_come_out_as_rgba() {
        let rgb = decode("a.png", &png(1, 1, png::ColorType::Rgb, &[10, 20, 30])).unwrap();
        assert_eq!(rgb.rgba, vec![10, 20, 30, 255]);
        let grey = decode("b.png", &png(2, 1, png::ColorType::GrayscaleAlpha, &[100, 0, 200, 255])).unwrap();
        assert_eq!(grey.rgba, vec![100, 100, 100, 0, 200, 200, 200, 255]);
        assert_eq!((grey.width, grey.height, grey.name.as_str()), (2, 1, "b.png"));
    }

    #[test]
    fn what_is_not_a_png_is_said_to_be_unreadable_and_does_not_panic() {
        assert!(matches!(decode("x.png", b"not an image"), Err(TextureError::Unreadable(_))));
        assert!(matches!(decode("x.png", &[]), Err(TextureError::Unreadable(_))));
        let mut cut = png(4, 4, png::ColorType::Rgba, &[7; 64]);
        cut.truncate(cut.len() - 20);
        assert!(decode("x.png", &cut).is_err());
    }

    #[test]
    fn a_header_claiming_too_many_pixels_is_refused_before_decoding() {
        // A real PNG header for 100000 x 100000 and no data behind it.
        let mut bytes = png(1, 1, png::ColorType::Rgb, &[0, 0, 0]);
        // IHDR's width and height start at byte 16.
        bytes[16..20].copy_from_slice(&100_000u32.to_be_bytes());
        bytes[20..24].copy_from_slice(&100_000u32.to_be_bytes());
        let crc = png_crc(&bytes[12..29]);
        bytes[29..33].copy_from_slice(&crc.to_be_bytes());
        assert_eq!(decode("big.png", &bytes), Err(TextureError::TooLarge { width: 100_000, height: 100_000 }));
    }

    fn png_crc(data: &[u8]) -> u32 {
        let mut crc = !0u32;
        for byte in data {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 != 0 { 0xEDB8_8320 ^ (crc >> 1) } else { crc >> 1 };
            }
        }
        !crc
    }

    #[test]
    fn halving_keeps_a_clear_pixels_colour_out_of_the_edge() {
        let image = TextureImage {
            name: "t".into(),
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 255, 0, 0],
        };
        let half = image.halved();
        assert_eq!((half.width, half.height), (1, 1));
        assert_eq!(half.rgba, vec![255, 0, 0, 128], "red, half covered — not brown");
    }
}
