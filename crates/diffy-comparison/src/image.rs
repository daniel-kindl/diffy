//! What the first bytes of an image file say. The pixels are never decoded here:
//! the web view does that. The size is known first, so a small file that claims a
//! huge picture never reaches the web view.

/// The format of an image and its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Image {
    pub mime: &'static str,
    /// The stored width and height. A JPEG can ask for a turn, which changes only
    /// the view. `None` for a header that is damaged, cut off or that has no size.
    pub size: Option<(u32, u32)>,
}

/// Read the header of a PNG, JPEG, GIF, WebP or BMP file. The name of a file does
/// not count. `None` for another file.
pub fn read(raw: &[u8]) -> Option<Image> {
    let (mime, size) = if raw.starts_with(b"\x89PNG\r\n\x1a\n") {
        ("image/png", png_size(raw))
    } else if raw.starts_with(b"GIF87a") || raw.starts_with(b"GIF89a") {
        ("image/gif", gif_size(raw))
    } else if raw.starts_with(b"\xff\xd8\xff") {
        ("image/jpeg", jpeg_size(raw))
    } else if raw.starts_with(b"RIFF") && raw.get(8..12) == Some(b"WEBP") {
        ("image/webp", webp_size(raw))
    } else if raw.starts_with(b"BM") && bmp_header(raw).is_some() {
        ("image/bmp", bmp_size(raw))
    } else {
        return None;
    };
    let size = size.filter(|&(width, height)| width > 0 && height > 0);
    Some(Image { mime, size })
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

/// The size that a web view gives a GIF: the first frame makes the screen larger
/// when it does not fit, so the size of the screen alone can be far too small.
fn gif_size(raw: &[u8]) -> Option<(u32, u32)> {
    let screen = raw.get(6..13)?;
    // A color table has 3 bytes for each of 2, 4, 8 and up to 256 colors.
    let colors = if screen[4] & 0x80 == 0 {
        0
    } else {
        3 << ((screen[4] & 7) + 1)
    };
    let mut at = 13 + colors;
    // The extensions before the frame: a label, then blocks with their length. A
    // block of no bytes ends them.
    while raw.get(at) == Some(&0x21) {
        at += 2;
        loop {
            let length = usize::from(*raw.get(at)?);
            at += 1 + length;
            if length == 0 {
                break;
            }
        }
    }
    let frame = raw.get(at..at + 9).filter(|frame| frame[0] == 0x2c)?;
    Some((
        le16(screen).max(le16(&frame[1..]) + le16(&frame[5..])),
        le16(&screen[2..]).max(le16(&frame[3..]) + le16(&frame[7..])),
    ))
}

/// A JPEG has its size in the first start-of-frame segment.
fn jpeg_size(raw: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    loop {
        // A marker is 0xFF, any number of fill bytes 0xFF, and its kind.
        if raw.get(at) != Some(&0xff) {
            return None;
        }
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
            0xd8..=0xda | 0x00 => return None,
            // These have no length.
            0x01 | 0xd0..=0xd7 => at += 1,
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

/// The length of the second header. "BM" alone can start a text, so a file with
/// another length is no image.
fn bmp_header(raw: &[u8]) -> Option<u32> {
    let length = raw.get(14..18)?;
    Some(le16(length) | le16(&length[2..]) << 16).filter(|n| *n == 12 || (40..=124).contains(n))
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
                    b"\x2c\x01\x14\0\x81\0\0abcdefghijkl\x21\xf9\x02ab\0\x21\xfe\x01,\x01,\0",
                    [1, 1],
                ),
                "image/gif",
                wide,
            ),
            // The frame starts at 1, 2 and does not fit the screen of 5 x 5.
            (gif(b"\x05\0\x05\0\0\0\0", [299, 18]), "image/gif", wide),
            // A segment and a table come before the frame, and a fill byte.
            (JPEG.to_vec(), "image/jpeg", (30, 20)),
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
