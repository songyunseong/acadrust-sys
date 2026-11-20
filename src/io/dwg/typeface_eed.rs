// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

pub(crate) const DEFAULT_FONT_FLAGS: i32 = 34;

pub(crate) fn encode(wide: bool, typeface: &str, flags: i32) -> Vec<u8> {
    let mut b = vec![0];
    if wide {
        let units: Vec<u16> = typeface.encode_utf16().collect();
        b.extend_from_slice(&(units.len() as u16).to_le_bytes());
        for u in units {
            b.extend_from_slice(&u.to_le_bytes());
        }
    } else {
        let bytes = typeface.as_bytes();
        b.push(bytes.len().min(255) as u8);
        b.extend_from_slice(&0u16.to_le_bytes()); // codepage
        b.extend_from_slice(&bytes[..bytes.len().min(255)]);
    }
    b.push(71);
    b.extend_from_slice(&flags.to_le_bytes());
    b
}

/// Decode the `ACAD` typeface EED of a STYLE.
///
/// Pre-2007 files store the name as bytes in a legacy code page: the EED
/// string's own code-page index when it carries one, otherwise the drawing's
/// `$DWGCODEPAGE` (`drawing`). Index 0 with valid UTF-8 (written by older
/// releases of this library) stays UTF-8.
pub(crate) fn decode(
    bytes: &[u8],
    wide: bool,
    drawing: crate::io::dxf::code_page::LegacyEncoding,
) -> Option<(String, i32)> {
    let mut i = 0usize;
    let mut typeface: Option<String> = None;
    let mut flags = DEFAULT_FONT_FLAGS;
    while i < bytes.len() {
        let code = bytes[i];
        i += 1;
        match code {
            0 => {
                let text = if wide {
                    let n = u16::from_le_bytes([*bytes.get(i)?, *bytes.get(i + 1)?]) as usize;
                    let units: Vec<u16> = bytes
                        .get(i + 2..i + 2 + n * 2)?
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .collect();
                    i += 2 + n * 2;
                    String::from_utf16_lossy(&units)
                } else {
                    let n = *bytes.get(i)? as usize;
                    let raw = [*bytes.get(i + 1)?, *bytes.get(i + 2)?];
                    let slice = bytes.get(i + 3..i + 3 + n)?;
                    i += 3 + n;
                    decode_legacy_name(slice, raw, drawing)
                };
                typeface.get_or_insert(text);
            }
            2 => i += 1,
            4 => {
                let n = *bytes.get(i)? as usize;
                i += 1 + n;
            }
            3 | 5 => i += 8,
            10..=13 => i += 24,
            40..=42 => i += 8,
            70 => i += 2,
            71 => {
                flags = i32::from_le_bytes(bytes.get(i..i + 4)?.try_into().ok()?);
                i += 4;
            }
            _ => return None,
        }
    }
    typeface.map(|t| (t, flags))
}

fn decode_legacy_name(
    slice: &[u8],
    raw_code_page: [u8; 2],
    drawing: crate::io::dxf::code_page::LegacyEncoding,
) -> String {
    if slice.is_ascii() {
        return String::from_utf8_lossy(slice).into_owned();
    }
    // Same index handling as EED strings: big-endian, byte-swapped accepted.
    let mut page = u16::from_be_bytes(raw_code_page);
    if page > 44 && u16::from_le_bytes(raw_code_page) <= 44 {
        page = u16::from_le_bytes(raw_code_page);
    }
    // AutoCAD stores the drawing's code-page index (e.g. 40 = KOREAN). Index 0 is what older
    // releases of this library wrote, with the name as UTF-8.
    let encoding = if (1..=44).contains(&page) {
        crate::io::dxf::code_page::encoding_from_dwg_code_page(page)
    } else if let Ok(utf8) = std::str::from_utf8(slice) {
        return utf8.to_string();
    } else {
        drawing
    };
    let (text, _, _) = encoding.decode(slice);
    crate::io::dxf::code_page::decode_legacy_escapes(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        for wide in [true, false] {
            let bytes = encode(wide, "Arial", DEFAULT_FONT_FLAGS);
            assert_eq!(
                decode(&bytes, wide, encoding_rs::WINDOWS_1252.into()),
                Some(("Arial".to_string(), 34))
            );
        }
    }

    fn legacy(name: &[u8], code_page: u16) -> Vec<u8> {
        let mut b = vec![0, name.len() as u8];
        b.extend_from_slice(&code_page.to_be_bytes());
        b.extend_from_slice(name);
        b.push(71);
        b.extend_from_slice(&34i32.to_le_bytes());
        b
    }

    #[test]
    fn sys_cp949_typeface_name_decodes_with_the_drawing_code_page() {
        // 'HY울릉도M' as stored by AutoCAD in a KOREAN (CP949) R2000 drawing.
        let name = [b'H', b'Y', 0xBF, 0xEF, 0xB8, 0xAA, 0xB5, 0xB5, b'M'];
        let korean = crate::io::dxf::code_page::encoding_from_dwg_code_page(25);
        assert_eq!(
            decode(&legacy(&name, 0), false, korean),
            Some(("HY울릉도M".to_string(), 34))
        );
        // The EED's own code-page index wins over the drawing's (AutoCAD writes 40 = KOREAN).
        assert_eq!(
            decode(&legacy(&name, 40), false, encoding_rs::WINDOWS_1252.into()),
            Some(("HY울릉도M".to_string(), 34))
        );
        // Byte-swapped index form.
        assert_eq!(
            decode(&legacy(&name, 25u16.swap_bytes()), false, encoding_rs::WINDOWS_1252.into()),
            Some(("HY울릉도M".to_string(), 34))
        );
    }

    #[test]
    fn sys_utf8_typeface_name_from_older_writer_stays_readable() {
        let bytes = encode(false, "맑은 고딕", DEFAULT_FONT_FLAGS);
        assert_eq!(
            decode(&bytes, false, encoding_rs::WINDOWS_1252.into()),
            Some(("맑은 고딕".to_string(), 34))
        );
    }
}
