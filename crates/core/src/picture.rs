//! Pictures whose content is not what their name says (card ux-139, D117).
//!
//! Some websites and photo tools save JPEG XL under a `.jpg` name. macOS
//! opens such a file, so its sender sees nothing wrong, while many other
//! systems and mail programs show it as damaged. It is attached as the JPEG
//! its name promises.

use std::io::Cursor;

use image::codecs::jpeg::JpegEncoder;
use jxl_oxide::{AllocTracker, EnumColourEncoding, JxlImage, RenderingIntent};

/// The names a JPEG XL picture is converted under. One named `.jxl` was
/// meant to be JPEG XL and stays.
const NAMES: &[&str] = &["jpg", "jpeg", "png", "gif", "webp"];

/// The most pixels converted; a larger picture is attached as it is.
const MAX_PIXELS: u64 = 100_000_000;

/// The most memory the decoder may use for a picture.
const MAX_DECODER_BYTES: usize = 2 * 1024 * 1024 * 1024 - 1;

const QUALITY: u8 = 92;

/// Whether the bytes start as JPEG XL does: a bare codestream, or the
/// container.
fn is_jpeg_xl(data: &[u8]) -> bool {
    data.starts_with(&[0xff, 0x0a])
        || data.starts_with(&[
            0, 0, 0, 0x0c, b'J', b'X', b'L', b' ', 0x0d, 0x0a, 0x87, 0x0a,
        ])
}

/// The name and content to attach instead of a JPEG XL picture named as
/// another picture type. `None` for every other file, and for a picture that
/// cannot be converted, which is attached unchanged.
pub fn as_named(name: &str, data: &[u8]) -> Option<(String, Vec<u8>)> {
    if !is_jpeg_xl(data) {
        return None;
    }
    let (stem, extension) = name.rsplit_once('.')?;
    let extension = extension.to_ascii_lowercase();
    if !NAMES.contains(&extension.as_str()) {
        return None;
    }
    let jpeg = to_jpeg(data)?;
    let name = if extension == "jpg" || extension == "jpeg" {
        name.to_owned()
    } else {
        format!("{stem}.jpg")
    };
    Some((name, jpeg))
}

/// The picture as a JPEG in sRGB, upright, on white where it is clear.
fn to_jpeg(data: &[u8]) -> Option<Vec<u8>> {
    let mut picture = JxlImage::builder()
        .alloc_tracker(AllocTracker::with_limit(MAX_DECODER_BYTES))
        .read(Cursor::new(data))
        .ok()?;
    // A file cut short would lose its lower part, and a JPEG cannot move.
    if !picture.is_loading_done() || picture.num_loaded_keyframes() != 1 {
        return None;
    }
    let format = picture.pixel_format();
    if u64::from(picture.width()) * u64::from(picture.height()) > MAX_PIXELS || format.has_black() {
        return None;
    }
    if !format.is_grayscale() {
        picture.request_color_encoding(EnumColourEncoding::srgb(RenderingIntent::Relative));
    }
    let frame = picture.render_frame(0).ok()?;
    let mut stream = frame.stream();
    let (width, height) = (stream.width(), stream.height());
    let channels = usize::try_from(stream.channels()).ok()?;
    let pixels = usize::try_from(u64::from(width) * u64::from(height)).ok()?;
    let mut samples = vec![0u8; pixels.checked_mul(channels)?];
    if stream.write_to_buffer(&mut samples) != samples.len() {
        return None;
    }
    let on_white = |value: u8, alpha: u8| {
        let (value, alpha) = (u32::from(value), u32::from(alpha));
        u8::try_from((value * alpha + 255 * (255 - alpha) + 127) / 255).unwrap_or(255)
    };
    let mut rgb = Vec::with_capacity(pixels.checked_mul(3)?);
    for pixel in samples.chunks_exact(channels) {
        rgb.extend(match *pixel {
            [g] => [g, g, g],
            [g, a] => [on_white(g, a); 3],
            [r, g, b] => [r, g, b],
            [r, g, b, a] => [on_white(r, a), on_white(g, a), on_white(b, a)],
            _ => return None,
        });
    }
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, QUALITY)
        .encode(&rgb, width, height, image::ExtendedColorType::Rgb8)
        .ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Synthetic, 32 by 16: the left half red, the right half blue.
    const COLOURS: &[u8] = include_bytes!("../tests/pictures/colours.jxl");
    /// The same with a clear right half.
    const CLEAR: &[u8] = include_bytes!("../tests/pictures/clear.jxl");

    fn colours_of(jpeg: &[u8]) -> ([u8; 3], [u8; 3]) {
        assert!(jpeg.starts_with(&[0xff, 0xd8, 0xff]), "a JPEG");
        let picture = image::load_from_memory(jpeg).unwrap().to_rgb8();
        assert_eq!(picture.dimensions(), (32, 16));
        (picture.get_pixel(4, 8).0, picture.get_pixel(27, 8).0)
    }

    fn near(a: [u8; 3], b: [u8; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 6)
    }

    #[test]
    fn a_jpeg_xl_picture_named_jpg_becomes_a_jpeg_of_the_same_name() {
        let (name, jpeg) = as_named("Photo.JPG", COLOURS).unwrap();
        assert_eq!(name, "Photo.JPG");
        let (left, right) = colours_of(&jpeg);
        assert!(near(left, [220, 30, 30]), "{left:?}");
        assert!(near(right, [30, 30, 220]), "{right:?}");
    }

    #[test]
    fn clear_parts_are_white_and_the_name_says_jpeg() {
        let (name, jpeg) = as_named("logo.v2.png", CLEAR).unwrap();
        assert_eq!(name, "logo.v2.jpg");
        let (left, right) = colours_of(&jpeg);
        assert!(near(left, [220, 30, 30]), "{left:?}");
        assert!(near(right, [255, 255, 255]), "{right:?}");
    }

    #[test]
    fn everything_else_is_attached_as_it_is() {
        assert_eq!(as_named("photo.jxl", COLOURS), None, "an honest name");
        assert_eq!(as_named("photo", COLOURS), None);
        assert_eq!(as_named("photo.jpg", &[0xff, 0xd8, 0xff, 0xe0]), None);
        assert_eq!(as_named("photo.jpg", b""), None);
        // Cut short or damaged: never an error, never a panic.
        for end in 0..COLOURS.len() {
            assert_eq!(as_named("photo.jpg", &COLOURS[..end]), None, "{end}");
        }
        assert_eq!(as_named("photo.jpg", b"\xff\x0anot a picture"), None);
    }
}
