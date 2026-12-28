//! What the first bytes of an image file say. The pixels are never decoded here:
//! the web view does that. The size is known first, so a small file that claims a
//! huge picture never reaches the web view.

/// The format and the size of an image, read from its header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Image {
    pub mime: &'static str,
    /// The stored size. A JPEG can ask for a turn, which changes only the view.
    pub width: u32,
    pub height: u32,
}

/// Read the header of a PNG, JPEG, GIF, WebP or BMP file. The name of a file does
/// not count. `None` for another file and for a header that is cut off or that has
/// no size.
pub fn read(raw: &[u8]) -> Option<Image> {
    let (mime, width, height) = if raw.starts_with(b"\x89PNG\r\n\x1a\n") {
        let size = raw
            .get(16..24)
            .filter(|_| raw.get(12..16) == Some(b"IHDR"))?;
        ("image/png", be32(size), be32(&size[4..]))
    } else if raw.starts_with(b"GIF87a") || raw.starts_with(b"GIF89a") {
        let size = raw.get(6..10)?;
        ("image/gif", le16(size), le16(&size[2..]))
    } else if raw.starts_with(b"\xff\xd8\xff") {
        let (width, height) = jpeg_size(raw)?;
        ("image/jpeg", width, height)
    } else if raw.starts_with(b"RIFF") && raw.get(8..12) == Some(b"WEBP") {
        let (width, height) = webp_size(raw)?;
        ("image/webp", width, height)
    } else if raw.starts_with(b"BM") {
        let (width, height) = bmp_size(raw)?;
        ("image/bmp", width, height)
    } else {
        return None;
    };
    (width > 0 && height > 0).then_some(Image {
        mime,
        width,
        height,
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

fn bmp_size(raw: &[u8]) -> Option<(u32, u32)> {
    let header = raw.get(14..26)?;
    match le16(header) | le16(&header[2..]) << 16 {
        12 => Some((le16(&header[4..]), le16(&header[6..]))),
        40..=124 => {
            let number = |b: &[u8]| (le16(b) | le16(&b[2..]) << 16).cast_signed();
            // A negative height means that the rows go from the top to the bottom.
            let width = u32::try_from(number(&header[4..])).ok()?;
            Some((width, number(&header[8..]).unsigned_abs()))
        }
        _ => None,
    }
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

    const JPEG: &[u8] =
        b"\xff\xd8\xff\xe0\0\x04ab\xff\xc4\0\x02\xff\xff\xc2\0\x0b\x08\0\x14\0\x1e\x03";

    #[test]
    fn each_format_gives_its_size() {
        let wide = (300, 20);
        for (raw, mime, size) in [
            (png(300, 20), "image/png", wide),
            (b"GIF89a\x2c\x01\x14\0".to_vec(), "image/gif", wide),
            (b"GIF87a\x2c\x01\x14\0".to_vec(), "image/gif", wide),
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
            let (width, height) = size;
            let image = Image {
                mime,
                width,
                height,
            };
            assert_eq!(read(&raw), Some(image));
            // No cut of the header stops the program or gives another size.
            for end in 0..raw.len() {
                assert!(read(&raw[..end]).is_none_or(|i| i == image), "{mime} {end}");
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
            // A JPEG whose picture starts with no frame, and a segment of no length.
            b"\xff\xd8\xff\xda\0\x02",
            b"\xff\xd8\xff\xe0\0\0\xff\xe0\0\0",
            // No width.
            &png(0, 5),
            &bmp(40, b"\xff\xff\xff\xff\x14\0\0\0"),
        ] {
            assert_eq!(read(raw), None, "{raw:?}");
        }
    }
}
