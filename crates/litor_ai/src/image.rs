//! A photograph, made ready to leave the computer: turned upright by its
//! own orientation, shrunk to 1024 pixels on its long side, and written
//! again as a plain JPEG — which is how its metadata goes: the camera, the
//! lens, the time, the GPS position, a thumbnail, a comment, every PNG text
//! chunk. Nothing but pixels is carried over, so there is no list of
//! "things to strip" that could miss one.

use std::io::Cursor;

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};

use crate::error::ImageProblem;
use crate::AiError;

/// The longest side that is sent.
pub const MAX_SIDE: u32 = 1024;

/// The biggest file Litor opens to prepare: a phone photograph is a few MB.
pub const MAX_FILE_BYTES: usize = 40 * 1024 * 1024;

/// Pixels along one side that Litor will decode.
const MAX_DIMENSION: u32 = 16_384;

/// JPEG quality: details of studs and holes survive; the file stays small.
const QUALITY: u8 = 85;

/// A picture, as it will be sent.
#[derive(Clone)]
pub struct Prepared {
    /// What goes over the wire.
    pub jpeg: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// What the file was, for saying how much it was shrunk.
    pub original: (u32, u32),
    /// The same pixels, three bytes each, for the preview.
    pub rgb: Vec<u8>,
}

impl std::fmt::Debug for Prepared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Prepared({}×{}, {} bytes)", self.width, self.height, self.jpeg.len())
    }
}

/// Read `bytes` as a PNG, JPEG or WebP and prepare it.
pub fn prepare(bytes: &[u8]) -> Result<Prepared, AiError> {
    prepare_to(bytes, MAX_SIDE)
}

/// [`prepare`] with another longest side (never above [`MAX_SIDE`]): for
/// measuring whether a smaller picture answers as well.
pub fn prepare_to(bytes: &[u8], max_side: u32) -> Result<Prepared, AiError> {
    let max_side = max_side.clamp(64, MAX_SIDE);
    if bytes.len() > MAX_FILE_BYTES {
        return Err(AiError::Image(ImageProblem::TooLarge));
    }
    let unreadable = || AiError::Image(ImageProblem::Unreadable);
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|_| unreadable())?;
    if !matches!(reader.format(), Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)) {
        return Err(unreadable());
    }
    let mut decoder = reader.into_decoder().map_err(|_| unreadable())?;
    let (w, h) = decoder.dimensions();
    if w > MAX_DIMENSION || h > MAX_DIMENSION {
        return Err(AiError::Image(ImageProblem::TooLarge));
    }
    let mut limits = Limits::default();
    limits.max_alloc = Some(768 * 1024 * 1024);
    decoder.set_limits(limits).map_err(|_| AiError::Image(ImageProblem::TooLarge))?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder).map_err(|_| unreadable())?;
    img.apply_orientation(orientation);
    let original = (img.width(), img.height());
    if img.width().max(img.height()) > max_side {
        img = img.resize(max_side, max_side, image::imageops::FilterType::Lanczos3);
    }
    let rgb = flatten(&img);
    let (width, height) = (rgb.width(), rgb.height());
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, QUALITY)
        .encode_image(&rgb)
        .map_err(|_| unreadable())?;
    Ok(Prepared { jpeg, width, height, original, rgb: rgb.into_raw() })
}

/// Colour only: a transparent corner becomes white, as a part on a table.
fn flatten(img: &DynamicImage) -> image::RgbImage {
    if !img.color().has_alpha() {
        return img.to_rgb8();
    }
    let rgba = img.to_rgba8();
    let mut out = image::RgbImage::new(rgba.width(), rgba.height());
    for (x, y, p) in rgba.enumerate_pixels() {
        let a = u32::from(p[3]);
        let mix = |c: u8| ((u32::from(c) * a + 255 * (255 - a) + 127) / 255) as u8;
        out.put_pixel(x, y, image::Rgb([mix(p[0]), mix(p[1]), mix(p[2])]));
    }
    out
}

/// Standard base64, padded.
pub fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_is_the_standard_one() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        assert_eq!(base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0xff, 0xfe, 0xfd]), "//79");
    }

    fn gradient(w: u32, h: u32) -> image::RgbImage {
        image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x * 255 / w) as u8, (y * 255 / h) as u8, 90]))
    }

    fn jpeg_of(img: &image::RgbImage) -> Vec<u8> {
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90).encode_image(img).unwrap();
        out
    }

    /// A JPEG with an Exif APP1 holding an orientation and a GPS-looking
    /// string, right after SOI.
    fn with_exif(jpeg: &[u8], orientation: u8) -> Vec<u8> {
        let mut tiff = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01".to_vec();
        tiff.extend([0, orientation, 0, 0, 0, 0, 0, 0]);
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend(tiff);
        app1.extend(b"GPSLatitude=37.5665;Make=SECRETCAM");
        let len = (app1.len() + 2) as u16;
        let mut out = vec![0xff, 0xd8, 0xff, 0xe1];
        out.extend(len.to_be_bytes());
        out.extend(app1);
        out.extend(&jpeg[2..]);
        out
    }

    #[test]
    fn a_big_photograph_is_shrunk_to_1024_on_its_long_side() {
        let p = prepare(&jpeg_of(&gradient(3000, 2000))).unwrap();
        assert_eq!((p.width, p.height), (1024, 683));
        assert_eq!(p.original, (3000, 2000));
        assert_eq!(p.rgb.len(), 1024 * 683 * 3);
        assert!(p.jpeg.starts_with(&[0xff, 0xd8]));
        let small = prepare(&jpeg_of(&gradient(300, 200))).unwrap();
        assert_eq!((small.width, small.height), (300, 200), "a small picture is not enlarged");
        let tall = prepare(&jpeg_of(&gradient(500, 2500))).unwrap();
        assert_eq!((tall.width, tall.height), (205, 1024));
    }

    #[test]
    fn metadata_does_not_survive() {
        let src = with_exif(&jpeg_of(&gradient(400, 300)), 1);
        assert!(src.windows(10).any(|w| w == b"SECRETCAM\0" || w.starts_with(b"SECRETCAM")), "the test photo has it");
        let p = prepare(&src).unwrap();
        assert!(!p.jpeg.windows(4).any(|w| w == b"Exif"), "no Exif");
        assert!(!p.jpeg.windows(9).any(|w| w == b"SECRETCAM"));
        assert!(!p.jpeg.windows(3).any(|w| w == b"GPS"));
        // No APP1..APP15 or comment segment: walk the markers up to the scan.
        let mut at = 2;
        while at + 4 <= p.jpeg.len() && p.jpeg[at] == 0xff {
            let marker = p.jpeg[at + 1];
            assert!(!matches!(marker, 0xe1..=0xef | 0xfe), "segment {marker:#x} survived");
            if marker == 0xda {
                break;
            }
            at += 2 + usize::from(u16::from_be_bytes([p.jpeg[at + 2], p.jpeg[at + 3]]));
        }
    }

    #[test]
    fn png_text_chunks_do_not_survive_and_alpha_is_flattened() {
        let mut rgba = image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 0, 0, 0]));
        rgba.put_pixel(1, 1, image::Rgba([255, 0, 0, 255]));
        let mut png = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png, 64, 64);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.add_text_chunk("Comment".into(), "SECRETCOMMENT".into()).unwrap();
            let mut w = enc.write_header().unwrap();
            w.write_image_data(rgba.as_raw()).unwrap();
        }
        assert!(png.windows(13).any(|w| w == b"SECRETCOMMENT"));
        let p = prepare(&png).unwrap();
        assert!(!p.jpeg.windows(13).any(|w| w == b"SECRETCOMMENT"));
        assert_eq!(&p.rgb[(10 * 64 + 10) * 3..][..3], &[255, 255, 255], "transparent becomes white");
    }

    #[test]
    fn it_turns_a_photograph_upright_by_its_orientation_before_dropping_it() {
        let src = with_exif(&jpeg_of(&gradient(200, 100)), 6);
        let p = prepare(&src).unwrap();
        assert_eq!((p.width, p.height), (100, 200), "rotated a quarter turn");
    }

    #[test]
    fn what_is_not_a_picture_is_refused() {
        assert_eq!(prepare(b"not a picture").unwrap_err(), AiError::Image(ImageProblem::Unreadable));
        assert_eq!(prepare(b"").unwrap_err(), AiError::Image(ImageProblem::Unreadable));
        assert_eq!(prepare(b"GIF89a....").unwrap_err(), AiError::Image(ImageProblem::Unreadable));
        let huge = vec![0u8; MAX_FILE_BYTES + 1];
        assert_eq!(prepare(&huge).unwrap_err(), AiError::Image(ImageProblem::TooLarge));
    }
}
