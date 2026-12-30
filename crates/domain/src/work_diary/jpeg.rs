//! Inspeção delimitada de JPEG. Não decodifica pixels nem segue deslocamentos fora do EXIF.
use super::{LocationOrigin, PhotoCoordinates};
use crate::{decimal::ExactDecimal, documents::DocumentError};

const SOI: &[u8] = b"\xff\xd8";
#[cfg(test)]
const EOI: &[u8] = b"\xff\xd9";
const EXIF: &[u8] = b"Exif\0\0";

pub fn validate(bytes: &[u8]) -> Result<(), DocumentError> {
    inspect(bytes, |_, _, _| {})
}

/// Remove APP0..APP15 e comentários, inclusive EXIF, XMP e miniaturas.
/// Não regrava o original. A orientação visual pode mudar se estiver só no EXIF.
pub fn without_metadata(bytes: &[u8]) -> Result<Vec<u8>, DocumentError> {
    let mut stripped = Vec::with_capacity(bytes.len());
    stripped.extend(SOI);
    inspect(bytes, |marker, segment, _| {
        if !matches!(marker, 0xe0..=0xef | 0xfe) {
            stripped.extend(segment);
        }
    })?;
    Ok(stripped)
}

pub fn has_metadata(bytes: &[u8]) -> Result<bool, DocumentError> {
    let mut found = false;
    inspect(bytes, |marker, _, _| {
        found |= matches!(marker, 0xe0..=0xef | 0xfe);
    })?;
    Ok(found)
}

pub fn photo_coordinates(bytes: &[u8]) -> Result<Option<PhotoCoordinates>, DocumentError> {
    let mut candidate = None;
    let mut found_exif = false;
    let mut duplicate_exif = false;
    inspect(bytes, |marker, _, content| {
        if marker == 0xe1
            && let Some(tiff) = content.strip_prefix(EXIF)
        {
            duplicate_exif |= found_exif;
            found_exif = true;
            candidate = Tiff::new(tiff).and_then(|v| v.position());
        }
    })?;
    Ok((!duplicate_exif).then_some(candidate).flatten())
}

fn fail() -> DocumentError {
    DocumentError::Structure
}

fn inspect(bytes: &[u8], mut visit: impl FnMut(u8, &[u8], &[u8])) -> Result<(), DocumentError> {
    if !bytes.starts_with(SOI) {
        return Err(DocumentError::Format);
    }
    let mut index = SOI.len();
    let mut frame = false;
    let mut scan = false;
    let mut scans = 0_u8;
    while index < bytes.len() {
        let start = index;
        if bytes[index] != 0xff {
            return Err(fail());
        }
        while bytes.get(index) == Some(&0xff) {
            index += 1;
        }
        let marker = *bytes.get(index).ok_or_else(fail)?;
        index += 1;
        if marker == 0xd9 {
            if frame && scan && index == bytes.len() {
                visit(marker, &bytes[start..index], &[]);
                return Ok(());
            }
            return Err(fail());
        }
        if !matches!(
            marker,
            0xc0 | 0xc1 | 0xc2 | 0xc4 | 0xda | 0xdb | 0xdd | 0xe0..=0xef | 0xfe
        ) {
            return Err(DocumentError::Prohibited);
        }
        let length = read_be16(bytes, index).ok_or_else(fail)? as usize;
        let next = index.checked_add(length).ok_or_else(fail)?;
        if length < 2 || next > bytes.len() {
            return Err(fail());
        }
        let content = &bytes[index + 2..next];
        index = next;
        match marker {
            0xc0..=0xc2 => {
                let height = read_be16(content, 1).ok_or_else(fail)?;
                let width = read_be16(content, 3).ok_or_else(fail)?;
                let components = usize::from(*content.get(5).ok_or_else(fail)?);
                if frame
                    || content[0] != 8
                    || width == 0
                    || height == 0
                    || width > 16_000
                    || height > 16_000
                    || u32::from(width) * u32::from(height) > 64_000_000
                    || !matches!(components, 1 | 3 | 4)
                    || content.len() != 6 + 3 * components
                {
                    return Err(fail());
                }
                frame = true;
            }
            0xda => {
                let components = usize::from(*content.first().ok_or_else(fail)?);
                if !frame
                    || scans >= 64
                    || !matches!(components, 1..=4)
                    || content.len() != 4 + 2 * components
                {
                    return Err(fail());
                }
                scans += 1;
                scan = true;
                index = scan_end(bytes, index)?;
            }
            _ => {}
        }
        visit(marker, &bytes[start..index], content);
    }
    Err(fail())
}

fn scan_end(bytes: &[u8], mut i: usize) -> Result<usize, DocumentError> {
    let start = i;
    while i < bytes.len() {
        if bytes[i] != 0xff {
            i += 1;
            continue;
        }
        let marker_start = i;
        i += 1;
        while bytes.get(i) == Some(&0xff) {
            i += 1;
        }
        match bytes.get(i) {
            Some(0x00 | 0xd0..=0xd7) => i += 1,
            Some(_) if marker_start > start => return Ok(marker_start),
            _ => return Err(fail()),
        }
    }
    Err(fail())
}

fn read_be16(bytes: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        bytes.get(i..i.checked_add(2)?)?.try_into().ok()?,
    ))
}

struct Tiff<'a> {
    bytes: &'a [u8],
    big: bool,
}

impl<'a> Tiff<'a> {
    fn new(bytes: &'a [u8]) -> Option<Self> {
        let big = match bytes.get(..4)? {
            b"MM\0*" => true,
            b"II*\0" => false,
            _ => return None,
        };
        Some(Self { bytes, big })
    }

    fn short(&self, p: usize) -> Option<u16> {
        let word = self.bytes.get(p..p.checked_add(2)?)?.try_into().ok()?;
        Some(if self.big {
            u16::from_be_bytes(word)
        } else {
            u16::from_le_bytes(word)
        })
    }

    fn long(&self, p: usize) -> Option<u32> {
        let word = self.bytes.get(p..p.checked_add(4)?)?.try_into().ok()?;
        Some(if self.big {
            u32::from_be_bytes(word)
        } else {
            u32::from_le_bytes(word)
        })
    }

    fn tag(&self, ifd: usize, id: u16, kind: u16, number: u32) -> Option<usize> {
        if ifd < 8 {
            return None;
        }
        let count = usize::from(self.short(ifd)?);
        if count > 512 {
            return None;
        }
        let start = ifd.checked_add(2)?;
        self.bytes
            .get(start..start.checked_add(count.checked_mul(12)?)?)?;
        let mut found = None;
        for entry in (start..start + count * 12).step_by(12) {
            if self.short(entry)? == id {
                if found.is_some()
                    || self.short(entry + 2)? != kind
                    || self.long(entry + 4)? != number
                {
                    return None;
                }
                found = Some(entry + 8);
            }
        }
        found
    }

    fn offset(&self, pointer: usize) -> Option<usize> {
        let offset = usize::try_from(self.long(pointer)?).ok()?;
        (offset >= 8 && offset < self.bytes.len()).then_some(offset)
    }

    fn position(&self) -> Option<PhotoCoordinates> {
        let ifd = self.offset(4)?;
        let gps = self.offset(self.tag(ifd, 0x8825, 4, 1)?)?;
        Some(PhotoCoordinates {
            latitude: self.axis(gps, 1, b'N', b'S', 90)?,
            longitude: self.axis(gps, 3, b'E', b'W', 180)?,
            origin: LocationOrigin::Exif,
        })
    }

    fn axis(&self, gps: usize, tag: u16, pos: u8, neg: u8, limit: u128) -> Option<ExactDecimal> {
        let sign_at = self.tag(gps, tag, 2, 2)?;
        let sign = match self.bytes.get(sign_at..sign_at + 2)? {
            [s, 0] if *s == pos => "",
            [s, 0] if *s == neg => "-",
            _ => return None,
        };
        let p = self.offset(self.tag(gps, tag + 1, 5, 3)?)?;
        let rational = |i| Some((u128::from(self.long(i)?), u128::from(self.long(i + 4)?)));
        let (d, a) = rational(p)?;
        let (m, b) = rational(p + 8)?;
        let (s, c) = rational(p + 16)?;
        if a == 0 || b == 0 || c == 0 || d > limit * a || m >= 60 * b || s >= 60 * c {
            return None;
        }
        // Os produtos de três u32 e os fatores de conversão cabem em u128.
        let num = 3_600 * d * b * c + 60 * m * a * c + s * a * b;
        let den = 3_600 * a * b * c;
        if num > limit * den {
            return None;
        }
        const SCALE: u128 = 100_000_000;
        let mut rounded = num / den;
        let mut remainder = num % den;
        // Convert each digit independently to avoid overflow when the EXIF
        // stores three very large rational denominators.
        for _ in 0..8 {
            remainder *= 10;
            rounded = 10 * rounded + remainder / den;
            remainder %= den;
        }
        if remainder * 2 >= den {
            rounded += 1;
        }
        format!("{sign}{}.{:08}", rounded / SCALE, rounded % SCALE)
            .parse()
            .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGINAL: &[u8] = include_bytes!("no_gps.jpg");

    fn with_exif(lat_ref: u8, lon_ref: u8, second_denominator: u32) -> Vec<u8> {
        let mut tiff = b"II*\0\x08\0\0\0\x01\0".to_vec();
        let tag = |output: &mut Vec<u8>, id: u16, kind: u16, count: u32, value: u32| {
            output.extend(id.to_le_bytes());
            output.extend(kind.to_le_bytes());
            output.extend(count.to_le_bytes());
            output.extend(value.to_le_bytes());
        };
        tag(&mut tiff, 0x8825, 4, 1, 26);
        tiff.extend(0_u32.to_le_bytes());
        tiff.extend(4_u16.to_le_bytes());
        tag(&mut tiff, 1, 2, 2, u32::from(lat_ref));
        tag(&mut tiff, 2, 5, 3, 80);
        tag(&mut tiff, 3, 2, 2, u32::from(lon_ref));
        tag(&mut tiff, 4, 5, 3, 104);
        tiff.extend(0_u32.to_le_bytes());
        for number in [27, 1, 30, 1, 0, second_denominator, 48, 1, 15, 1, 0, 1] {
            tiff.extend(number.to_le_bytes());
        }
        let length = u16::try_from(EXIF.len() + tiff.len() + 2).unwrap();
        let mut jpeg = SOI.to_vec();
        jpeg.extend([0xff, 0xe1]);
        jpeg.extend(length.to_be_bytes());
        jpeg.extend(EXIF);
        jpeg.extend(tiff);
        jpeg.extend(&ORIGINAL[SOI.len()..]);
        jpeg
    }

    #[test]
    fn preserves_absence_and_recovers_authentic_hemisphere() {
        assert_eq!(photo_coordinates(ORIGINAL), Ok(None));
        let photo = with_exif(b'S', b'W', 1);
        let gps = photo_coordinates(&photo).unwrap().unwrap();
        assert_eq!(gps.latitude, "-27.5".parse().unwrap());
        assert_eq!(gps.longitude, "-48.25".parse().unwrap());
        assert_eq!(gps.origin, LocationOrigin::Exif);
        assert_eq!(photo_coordinates(&with_exif(b'?', b'W', 1)), Ok(None));
        assert_eq!(photo_coordinates(&with_exif(b'S', b'W', 0)), Ok(None));
    }

    #[test]
    fn disclosure_removes_application_segments_and_original_survives() {
        let original = with_exif(b'N', b'E', 1);
        let sanitized = without_metadata(&original).unwrap();
        assert_eq!(sanitized, without_metadata(ORIGINAL).unwrap());
        assert!(!sanitized.windows(EXIF.len()).any(|window| window == EXIF));
        assert_eq!(photo_coordinates(&sanitized), Ok(None));
        assert!(photo_coordinates(&original).unwrap().is_some());
        assert_eq!(has_metadata(&original), Ok(true));
        assert_eq!(has_metadata(&sanitized), Ok(false));
    }

    #[test]
    fn malformed_images_do_not_pass_as_photos() {
        assert_eq!(validate(b"<html>"), Err(DocumentError::Format));
        assert_eq!(validate(&ORIGINAL[..30]), Err(DocumentError::Structure));
        let appended = [ORIGINAL, EOI].concat();
        assert_eq!(validate(&appended), Err(DocumentError::Structure));
    }
}
