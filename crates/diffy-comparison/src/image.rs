//! What the first bytes of an image file say. The pixels are never decoded here:
//! the web view does that. The size is known first, so a small file that claims a
//! huge picture never reaches the web view.

/// The format of an image, its size and its frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Image {
    pub mime: &'static str,
    /// The stored width and height. A JPEG can ask for a turn, which changes only
    /// the view. `None` for a header that is damaged, cut off or that has no size.
    pub size: Option<(u32, u32)>,
    /// The number of frames of an animation, or 1. A web view decodes each one.
    pub frames: u32,
}

impl Image {
    /// Whether the first bytes alone prove that the file is no text. Those of the
    /// other formats are letters, so a text can start with them.
    pub fn is_never_text(&self) -> bool {
        matches!(self.mime, "image/png" | "image/jpeg")
    }
}

/// Read the header of a PNG, JPEG, GIF, WebP or BMP file. The name of a file does
/// not count. `None` for another file.
pub fn read(raw: &[u8]) -> Option<Image> {
    let (mime, size, frames) = if raw.starts_with(b"\x89PNG\r\n\x1a\n") {
        ("image/png", png_size(raw), png_frames(raw))
    } else if raw.starts_with(b"GIF87a") || raw.starts_with(b"GIF89a") {
        let frames = gif_frames(raw);
        let size = gif_size(raw).filter(|_| frames.is_some());
        ("image/gif", size, frames.unwrap_or(1))
    } else if raw.starts_with(b"\xff\xd8\xff") {
        ("image/jpeg", jpeg_size(raw), 1)
    } else if raw.starts_with(b"RIFF") && raw.get(8..12) == Some(b"WEBP") {
        ("image/webp", webp_size(raw), webp_frames(raw))
    } else if is_bmp(raw) {
        ("image/bmp", bmp_size(raw), 1)
    } else {
        return None;
    };
    let size = size.filter(|&(width, height)| width > 0 && height > 0);
    Some(Image {
        mime,
        size,
        frames: frames.max(1),
    })
}

// Each caller passes at least the bytes that are read.
fn le16(b: &[u8]) -> u32 {
    u32::from(b[0]) | u32::from(b[1]) << 8
}

fn be16(b: &[u8]) -> u32 {
    u32::from(b[0]) << 8 | u32::from(b[1])
}

fn le24(b: &[u8]) -> u32 {
    le16(b) | u32::from(b[2]) << 16
}

fn be32(b: &[u8]) -> u32 {
    be16(b) << 16 | be16(&b[2..])
}

fn png_size(raw: &[u8]) -> Option<(u32, u32)> {
    let size = raw
        .get(16..24)
        .filter(|_| raw.get(12..16) == Some(b"IHDR"))?;
    Some((be32(size), be32(&size[4..])))
}

/// The chunks of a PNG that start a frame of an animation. A chunk has its length,
/// its kind, its data and a checksum.
fn png_frames(raw: &[u8]) -> u32 {
    let (mut at, mut frames) = (8, 0);
    while let Some(head) = raw.get(at..at + 8) {
        frames += u32::from(&head[4..] == b"fcTL");
        at = at.saturating_add(12).saturating_add(be32(head) as usize);
        if at >= raw.len() {
            break;
        }
    }
    frames
}

/// The bytes of a color table: 3 for each of 2, 4, 8 and up to 256 colors.
fn gif_table(flags: u8) -> usize {
    if flags & 0x80 == 0 {
        0
    } else {
        3 << ((flags & 7) + 1)
    }
}

/// The place after blocks that each have their length. A block of no bytes ends them.
fn gif_blocks(raw: &[u8], mut at: usize) -> Option<usize> {
    loop {
        let length = usize::from(*raw.get(at)?);
        at += 1 + length;
        if length == 0 {
            return Some(at);
        }
    }
}

/// What follows a place between two frames of a GIF.
enum GifNext {
    Frame(usize),
    End,
    /// An extension that is shorter than its kind allows. A web view can read more
    /// bytes than the length says, and then it finds other frames than this code.
    Odd,
}

fn gif_next(raw: &[u8], mut at: usize) -> GifNext {
    while raw.get(at) == Some(&0x21) {
        let body = raw.get(at + 1..).unwrap_or_default();
        let odd = match body {
            [0xf9, length, ..] => *length < 4,
            [0xff, 11, rest @ ..]
                if rest.starts_with(b"NETSCAPE2.0") || rest.starts_with(b"ANIMEXTS1.0") =>
            {
                gif_has_short_block(&rest[11..])
            }
            _ => false,
        };
        if odd {
            return GifNext::Odd;
        }
        match gif_blocks(raw, at + 2) {
            Some(after) => at = after,
            None => return GifNext::End,
        }
    }
    if raw.get(at) == Some(&0x2c) {
        GifNext::Frame(at)
    } else {
        GifNext::End
    }
}

/// Whether a block before the end has fewer than the 3 bytes of a loop count.
fn gif_has_short_block(raw: &[u8]) -> bool {
    let mut at = 0;
    while let Some(length @ 1..) = raw.get(at) {
        if *length < 3 {
            return true;
        }
        at += 1 + usize::from(*length);
    }
    false
}

/// The number of frames, or `None` for a file with an odd extension.
fn gif_frames(raw: &[u8]) -> Option<u32> {
    let mut frames = 0;
    let mut next = raw.get(10).map(|flags| 13 + gif_table(*flags));
    while let Some(place) = next {
        let at = match gif_next(raw, place) {
            GifNext::Frame(at) => at,
            GifNext::End => break,
            GifNext::Odd => return None,
        };
        frames += 1;
        // The frame, its color table, the size of a code and the picture.
        next = (raw.get(at + 9)).and_then(|flags| gif_blocks(raw, at + 11 + gif_table(*flags)));
    }
    Some(frames)
}

/// The size of the screen, or more when the first frame does not fit. A web view
/// makes the picture larger then, so the screen alone can be far too small.
fn gif_size(raw: &[u8]) -> Option<(u32, u32)> {
    let screen = raw.get(6..13)?;
    let GifNext::Frame(at) = gif_next(raw, 13 + gif_table(screen[4])) else {
        return None;
    };
    let frame = raw.get(at..at + 9)?;
    Some((
        le16(screen).max(le16(&frame[1..]) + le16(&frame[5..])),
        le16(&screen[2..]).max(le16(&frame[3..]) + le16(&frame[7..])),
    ))
}

/// A JPEG has its size in the first start-of-frame segment.
fn jpeg_size(raw: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    loop {
        // A marker is 0xFF, any number of fill bytes 0xFF, and its kind. A decoder
        // skips other bytes between two segments.
        at += raw.get(at..)?.iter().position(|byte| *byte == 0xff)?;
        while raw.get(at) == Some(&0xff) {
            at += 1;
        }
        let kind = *raw.get(at)?;
        let segment = raw.get(at + 1..)?;
        match kind {
            // DHT, JPG and DAC are in the range, but they are not frames.
            0xc0..=0xcf if !matches!(kind, 0xc4 | 0xc8 | 0xcc) => {
                let size = segment.get(3..7)?;
                return Some((be16(&size[2..]), be16(size)));
            }
            // The picture starts or ends, and there was no frame.
            0xd8..=0xda => return None,
            // These have no length.
            0x00 | 0x01 | 0xd0..=0xd7 => at += 1,
            _ => {
                let length = be16(segment.get(..2)?) as usize;
                if length < 2 {
                    return None;
                }
                at += 1 + length;
            }
        }
    }
}

/// The chunks of a WebP that hold a frame of an animation. A chunk has its kind,
/// its length and its data, filled up to an even length.
fn webp_frames(raw: &[u8]) -> u32 {
    let (mut at, mut frames) = (12, 0);
    while let Some(head) = raw.get(at..at + 8) {
        let mut length = (le16(&head[4..]) | le16(&head[6..]) << 16) as usize;
        if &head[..4] == b"ANMF" {
            frames += 1;
            // Only the 16 bytes about the frame: a web view goes on with the chunks
            // inside it, and there can be another frame.
            length = length.min(16);
        }
        at = at
            .saturating_add(8)
            .saturating_add(length)
            .saturating_add(length % 2);
        if at >= raw.len() {
            break;
        }
    }
    frames
}

fn webp_size(raw: &[u8]) -> Option<(u32, u32)> {
    let body = raw.get(20..30)?;
    match raw.get(12..16)? {
        b"VP8X" => Some((le24(&body[4..]) + 1, le24(&body[7..]) + 1)),
        b"VP8L" if body[0] == 0x2f => {
            let bits = le16(&body[1..]) | le16(&body[3..]) << 16;
            Some(((bits & 0x3fff) + 1, (bits >> 14 & 0x3fff) + 1))
        }
        b"VP8 " if body[3..6] == [0x9d, 0x01, 0x2a] => {
            Some((le16(&body[6..]) & 0x3fff, le16(&body[8..]) & 0x3fff))
        }
        _ => None,
    }
}

/// The length of the second header, when it is a known one.
fn bmp_header(raw: &[u8]) -> Option<u32> {
    let length = raw.get(14..18)?;
    Some(le16(length) | le16(&length[2..]) << 16).filter(|n| *n == 12 || (40..=124).contains(n))
}

/// "BM" alone can start a text. The file has four empty bytes after its length, or
/// a second header of a known length.
fn is_bmp(raw: &[u8]) -> bool {
    raw.starts_with(b"BM") && (raw.get(6..10) == Some(&[0; 4]) || bmp_header(raw).is_some())
}

fn bmp_size(raw: &[u8]) -> Option<(u32, u32)> {
    if bmp_header(raw)? == 12 {
        let size = raw.get(18..22)?;
        return Some((le16(size), le16(&size[2..])));
    }
    let size = raw.get(18..26)?;
    let number = |b: &[u8]| (le16(b) | le16(&b[2..]) << 16).cast_signed();
    // A negative height means that the rows go from the top to the bottom.
    let width = u32::try_from(number(size)).ok()?;
    Some((width, number(&size[4..]).unsigned_abs()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut raw = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        raw.extend(width.to_be_bytes());
        raw.extend(height.to_be_bytes());
        raw
    }

    fn bmp(header: u32, size: &[u8]) -> Vec<u8> {
        let mut raw = b"BM\0\0\0\0\0\0\0\0\0\0\0\0".to_vec();
        raw.extend(header.to_le_bytes());
        raw.extend(size);
        raw.resize(26, 0);
        raw
    }

    fn webp(kind: &[u8; 4], body: [u8; 10]) -> Vec<u8> {
        [b"RIFF\0\0\0\0WEBP", &kind[..], b"\0\0\0\0", &body].concat()
    }

    /// The screen and what follows it, and a frame at 1, 2 of this size.
    fn gif(screen: &[u8], [width, height]: [u16; 2]) -> Vec<u8> {
        let mut raw = [b"GIF89a", screen, b"\x2c\x01\0\x02\0"].concat();
        raw.extend(width.to_le_bytes());
        raw.extend(height.to_le_bytes());
        raw
    }

    const JPEG: &[u8] =
        b"\xff\xd8\xff\xe0\0\x04ab\xff\xc4\0\x02\xff\xff\xc2\0\x0b\x08\0\x14\0\x1e\x03";

    #[test]
    fn each_format_gives_its_size() {
        let wide = (300, 20);
        for (raw, mime, size) in [
            (png(300, 20), "image/png", wide),
            (gif(b"\x2c\x01\x14\0\0\0\0", [1, 1]), "image/gif", wide),
            // A table of 4 colors and two extensions come before the frame.
            (
                gif(
                    b"\x2c\x01\x14\0\x81\0\0abcdefghijkl\x21\xf9\x04abcd\0\x21\xfe\x01,\x01,\0",
                    [1, 1],
                ),
                "image/gif",
                wide,
            ),
            // The frame starts at 1, 2 and does not fit the screen of 5 x 5.
            (gif(b"\x05\0\x05\0\0\0\0", [299, 18]), "image/gif", wide),
            // A segment and a table come before the frame, and a fill byte.
            (JPEG.to_vec(), "image/jpeg", (30, 20)),
            // Bytes between two segments do not count.
            (
                [&JPEG[..2], b"\xff\xe0\0\x04ab\0\0\xff\0", &JPEG[2..]].concat(),
                "image/jpeg",
                (30, 20),
            ),
            (
                webp(b"VP8X", [0, 0, 0, 0, 0x2b, 1, 0, 0x13, 0, 0]),
                "image/webp",
                wide,
            ),
            // 299 | 19 << 14 = 0x0004_c12b.
            (
                webp(b"VP8L", [0x2f, 0x2b, 0xc1, 4, 0, 0, 0, 0, 0, 0]),
                "image/webp",
                wide,
            ),
            // The two upper bits of each size are a scale.
            (
                webp(b"VP8 ", [0, 0, 0, 0x9d, 1, 0x2a, 0x2c, 0x41, 0x14, 0x80]),
                "image/webp",
                wide,
            ),
            (bmp(12, b"\x2c\x01\x14\0"), "image/bmp", wide),
            (bmp(40, b"\x2c\x01\0\0\x14\0\0\0"), "image/bmp", wide),
            // The rows go from the top to the bottom: the height is -20.
            (bmp(124, b"\x2c\x01\0\0\xec\xff\xff\xff"), "image/bmp", wide),
        ] {
            let image = Image {
                mime,
                size: Some(size),
                frames: 1,
            };
            assert_eq!(read(&raw), Some(image));
            // No cut of the header stops the program or gives another size.
            for end in 0..raw.len() {
                let cut = read(&raw[..end]).and_then(|i| i.size);
                assert!(cut.is_none_or(|s| s == size), "{mime} {end}");
            }
        }
    }

    #[test]
    fn each_frame_of_an_animation_counts() {
        let screen = b"\x01\0\x01\0\0\0\0";
        // A table of 2 colors, the size of a code, a block of 1 byte and the end.
        let frame = b"\x2c\0\0\0\0\x01\0\x01\0\x80abcdef\x02\x01x\0";
        let pause = b"\x21\xf9\x04abcd\0";
        let gif = [
            b"GIF89a",
            &screen[..],
            pause,
            frame,
            pause,
            frame,
            frame,
            b";",
        ]
        .concat();
        assert_eq!(read(&gif).unwrap().frames, 3);
        let chunk = |kind: &[u8; 4], data: &[u8]| {
            let length = u32::try_from(data.len()).unwrap();
            [&length.to_be_bytes()[..], kind, data, b"-sum"].concat()
        };
        let mut animated = png(2, 2);
        animated.extend(b"\x08\x02\0\0\0-sum");
        for kind in [b"acTL", b"fcTL", b"IDAT", b"fcTL", b"fdAT", b"IEND"] {
            animated.extend(chunk(kind, b"fcTLfcTL"));
        }
        assert_eq!(read(&animated).unwrap().frames, 2);
        // A chunk of 3 bytes is filled up to 4.
        let mut animated = webp(b"VP8X", [0; 10]);
        animated[16] = 10;
        for _ in 0..4 {
            animated.extend(b"ANMF\x03\0\0\0abc\0");
        }
        assert_eq!(read(&animated).unwrap().frames, 4);
        // A frame inside a frame, after the picture of the outer one.
        let picture = [&b"0123456789abcdefVP8L\x03\0\0\0"[..], b"xyz\0"].concat();
        let inner = [b"ANMF\x1c\0\0\0", &picture[..]].concat();
        let mut nested = webp(b"VP8X", [0; 10]);
        nested[16] = 10;
        nested.extend(b"ANMF\x40\0\0\0");
        nested.extend([picture, inner].concat());
        assert_eq!(read(&nested).unwrap().frames, 2);
        // A length past the end of the file ends the count.
        animated.extend(b"ANMF\xff\xff\xff\xffANMF");
        assert_eq!(read(&animated).unwrap().frames, 5);
        let long = [&png(2, 2)[..], b"\x08\x02\0\0\0-sum\xff\xff\xff\xfffcTL"].concat();
        assert_eq!(read(&long).unwrap().frames, 1);
    }

    /// WebKit reads at least 4 bytes of a pause and 3 of a loop count, so it finds the
    /// picture of 9000 x 9000 pixels that hides behind the short extension.
    #[test]
    fn a_gif_with_a_short_extension_has_no_size() {
        let hidden = b"GIF89a\x01\0\x01\0\x80\0\0\xff\0\0\0\0\xff\x21\xf9\0\x2c\0\0\0\0\x2c\0\x01\0\0\x28\x23\x28\x23\0\x02\x02\x44\x01\0\x3b";
        let screen = b"\x01\0\x01\0\0\0\0";
        let frame = b"\x2c\0\0\0\0\x01\0\x01\0\0\x02\x01x\0";
        let gif = |more: &[u8]| [b"GIF89a", &screen[..], frame, more, frame, b";"].concat();
        assert_eq!(read(hidden).unwrap().size, None);
        for (more, good) in [
            (&b"\x21\xf9\x04abcd\0"[..], true),
            (b"\x21\xf9\x03abc\0", false),
            (b"\x21\xff\x0bNETSCAPE2.0\x03\x01\0\0\0", true),
            (b"\x21\xff\x0bNETSCAPE2.0\x03\x01\0\0\x02ab\0", false),
            (b"\x21\xff\x0bANIMEXTS1.0\x01\x01\0", false),
            (b"\x21\xff\x0bXMP DataXMP\x01x\0", true),
        ] {
            let image = read(&gif(more)).unwrap();
            assert_eq!(image.size, good.then_some((1, 1)), "{more:?}");
            assert_eq!(image.frames, if good { 2 } else { 1 }, "{more:?}");
        }
    }

    #[test]
    fn another_file_is_no_image() {
        for raw in [
            &b""[..],
            b"text",
            b"BMW is a car, and this is a text",
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
            b"RIFF\0\0\0\0WAVEfmt \0\0\0\0\0\0\0\0\0\0\0\0",
        ] {
            assert_eq!(read(raw), None, "{raw:?}");
        }
    }

    #[test]
    fn a_damaged_image_has_no_size() {
        for raw in [
            &b"\x89PNG\r\n\x1a\n\0"[..],
            b"GIF89a is the start of this text",
            b"RIFF\0\0\0\0WEBP",
            // A BMP that ends after its first header.
            b"BM\x46\0\0\0\0\0\0\0\x36\0\0\0",
            // A JPEG whose picture starts with no frame, and a segment of no length.
            b"\xff\xd8\xff\xda\0\x02",
            b"\xff\xd8\xff\xe0\0\0\xff\xe0\0\0",
            // No width.
            &png(0, 5),
            &bmp(40, b"\xff\xff\xff\xff\x14\0\0\0"),
        ] {
            assert_eq!(read(raw).map(|i| i.size), Some(None), "{raw:?}");
        }
    }
}
