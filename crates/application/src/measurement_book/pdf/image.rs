use super::super::{BookImage, RenderError};
use canteiro_domain::{documents::inspect_content, work_diary::jpeg};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use lopdf::{Object, Stream, dictionary};
use std::io::{Read as _, Write as _};

pub(super) struct Image {
    pub stream: Stream,
    pub width: u32,
    pub height: u32,
}

fn jpg(item: &BookImage) -> Result<Image, RenderError> {
    let bytes = jpeg::without_metadata(&item.bytes).map_err(|_| RenderError::Photo)?;
    let mut cursor = 2usize;
    while cursor + 4 < bytes.len() && bytes[cursor] == 0xff {
        while bytes.get(cursor) == Some(&0xff) {
            cursor += 1;
        }
        let marker = *bytes.get(cursor).ok_or(RenderError::Photo)?;
        cursor += 1;
        let len = u16::from_be_bytes(
            bytes
                .get(cursor..cursor + 2)
                .ok_or(RenderError::Photo)?
                .try_into()
                .map_err(|_| RenderError::Photo)?,
        ) as usize;
        if matches!(marker, 0xc0..=0xc2) {
            let frame = bytes
                .get(cursor + 2..cursor + 8)
                .ok_or(RenderError::Photo)?;
            let height = u32::from(u16::from_be_bytes([frame[1], frame[2]]));
            let width = u32::from(u16::from_be_bytes([frame[3], frame[4]]));
            let colors = match frame[5] {
                1 => "DeviceGray",
                3 => "DeviceRGB",
                4 => "DeviceCMYK",
                _ => return Err(RenderError::Photo),
            };
            let mut params = dictionary! {"Type"=>"XObject","Subtype"=>"Image","Width"=>i64::from(width),"Height"=>i64::from(height),"BitsPerComponent"=>8,"ColorSpace"=>colors,"Filter"=>"DCTDecode"};
            if frame[5] == 4 {
                params.set(
                    "Decode",
                    [1, 0, 1, 0, 1, 0, 1, 0]
                        .into_iter()
                        .map(Object::Integer)
                        .collect::<Vec<_>>(),
                );
            }
            return Ok(Image {
                stream: Stream::new(params, bytes),
                width,
                height,
            });
        }
        cursor = cursor.checked_add(len).ok_or(RenderError::Photo)?;
    }
    Err(RenderError::Photo)
}

fn paeth(left: u8, up: u8, diag: u8) -> u8 {
    let (a, b, c) = (i32::from(left), i32::from(up), i32::from(diag));
    let p = a + b - c;
    let (da, db, dc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
    if da <= db && da <= dc {
        left
    } else if db <= dc {
        up
    } else {
        diag
    }
}

fn reconstruct(
    row: &mut [u8],
    previous: &[u8],
    sample_stride: usize,
    filter: u8,
) -> Result<(), RenderError> {
    if filter > 4 {
        return Err(RenderError::Photo);
    }
    for i in 0..row.len() {
        let (left, diag) = if i >= sample_stride {
            (row[i - sample_stride], previous[i - sample_stride])
        } else {
            (0, 0)
        };
        let up = previous[i];
        let estimate = match filter {
            0 => 0,
            1 => left,
            2 => up,
            3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
            _ => paeth(left, up, diag),
        };
        row[i] = row[i].wrapping_add(estimate);
    }
    Ok(())
}

struct PngInfo {
    width: usize,
    height: usize,
    depth: usize,
    kind: u8,
    channels: usize,
    interlaced: bool,
    palette: Vec<u8>,
    transparency: Vec<u8>,
    compressed: Vec<u8>,
}

impl PngInfo {
    fn parse(item: &BookImage) -> Result<Self, RenderError> {
        inspect_content(&item.photo.name, &item.bytes).map_err(|_| RenderError::Photo)?;
        let data = &item.bytes;
        if !data.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(RenderError::Photo);
        }
        let mut info = Self {
            width: 0,
            height: 0,
            depth: 0,
            kind: 0,
            channels: 0,
            interlaced: false,
            palette: vec![],
            transparency: vec![],
            compressed: vec![],
        };
        let mut i = 8;
        while i + 12 <= data.len() {
            let len = u32::from_be_bytes(data[i..i + 4].try_into().expect("largura fixa")) as usize;
            let part = &data[i + 8..i + 8 + len];
            match &data[i + 4..i + 8] {
                b"IHDR" => {
                    info.width =
                        u32::from_be_bytes(part[..4].try_into().expect("IHDR validado")) as usize;
                    info.height =
                        u32::from_be_bytes(part[4..8].try_into().expect("IHDR validado")) as usize;
                    info.depth = usize::from(part[8]);
                    info.kind = part[9];
                    info.channels = match part[9] {
                        0 | 3 => 1,
                        2 => 3,
                        4 => 2,
                        6 => 4,
                        _ => return Err(RenderError::Photo),
                    };
                    info.interlaced = part[12] != 0;
                }
                b"IDAT" => info.compressed.extend_from_slice(part),
                b"PLTE" => info.palette.extend_from_slice(part),
                b"tRNS" => info.transparency.extend_from_slice(part),
                _ => {}
            }
            i += len + 12;
        }
        Ok(info)
    }

    fn pixel(&self, row: &[u8], index: usize) -> Result<[u8; 3], RenderError> {
        let channel = |n: usize| -> u16 {
            let k = index * self.channels + n;
            match self.depth {
                16 => u16::from_be_bytes([row[k * 2], row[k * 2 + 1]]),
                8 => u16::from(row[k]),
                d => {
                    let bit = k * d;
                    (u16::from(row[bit / 8]) >> (8 - d - bit % 8)) & ((1 << d) - 1)
                }
            }
        };
        let short = |v: u16| {
            if self.depth == 16 {
                (v >> 8) as u8
            } else {
                (u32::from(v) * 255 / ((1 << self.depth) - 1)) as u8
            }
        };
        let trans = |i: usize| {
            self.transparency
                .get(i..i + 2)
                .map(|v| u16::from_be_bytes([v[0], v[1]]))
        };
        let (values, alpha) = match self.kind {
            0 => {
                let raw = channel(0);
                ([short(raw); 3], if trans(0) == Some(raw) { 0 } else { 255 })
            }
            2 => {
                let raw = [channel(0), channel(1), channel(2)];
                (
                    raw.map(short),
                    if raw.map(Some) == [trans(0), trans(2), trans(4)] {
                        0
                    } else {
                        255
                    },
                )
            }
            3 => {
                let i = usize::from(channel(0));
                let p = self
                    .palette
                    .get(i * 3..i * 3 + 3)
                    .ok_or(RenderError::Photo)?;
                (
                    [p[0], p[1], p[2]],
                    *self.transparency.get(i).unwrap_or(&255),
                )
            }
            4 => ([short(channel(0)); 3], short(channel(1))),
            6 => (
                [short(channel(0)), short(channel(1)), short(channel(2))],
                short(channel(3)),
            ),
            _ => return Err(RenderError::Photo),
        };
        Ok(values.map(|value| {
            ((u32::from(alpha) * u32::from(value) + (255 - u32::from(alpha)) * 255 + 127) / 255)
                as u8
        }))
    }

    fn bytes(&self) -> Result<(Vec<u8>, u32, u32), RenderError> {
        let stride = self.width.max(self.height).div_ceil(1600).max(1);
        let (w, h) = (self.width.div_ceil(stride), self.height.div_ceil(stride));
        let mut pixels = vec![255; w * h * 3];
        // Every pass is bounded by the already verified PNG dimensions. Only
        // two scan lines and a fixed-size raster preview stay in memory.
        let passes: &[(usize, usize, usize, usize)] = if self.interlaced {
            &[
                (0, 0, 8, 8),
                (4, 0, 8, 8),
                (0, 4, 4, 8),
                (2, 0, 4, 4),
                (0, 2, 2, 4),
                (1, 0, 2, 2),
                (0, 1, 1, 2),
            ]
        } else {
            &[(0, 0, 1, 1)]
        };
        let mut dec = ZlibDecoder::new(self.compressed.as_slice());
        for &(x0, y0, dx, dy) in passes {
            let count = self.width.saturating_sub(x0).div_ceil(dx);
            if count == 0 || y0 >= self.height {
                continue;
            }
            let bits = self.channels * self.depth;
            let mut row = vec![0; (count * bits).div_ceil(8)];
            let mut prev = row.clone();
            for y in (y0..self.height).step_by(dy) {
                let mut flag = [0];
                dec.read_exact(&mut flag).map_err(|_| RenderError::Photo)?;
                dec.read_exact(&mut row).map_err(|_| RenderError::Photo)?;
                reconstruct(&mut row, &prev, bits.div_ceil(8), flag[0])?;
                if y % stride == 0 {
                    for (n, x) in (x0..self.width).step_by(dx).enumerate() {
                        if x % stride == 0 {
                            let out = ((y / stride) * w + x / stride) * 3;
                            pixels[out..out + 3].copy_from_slice(&self.pixel(&row, n)?);
                        }
                    }
                }
                std::mem::swap(&mut row, &mut prev);
            }
        }
        let mut rest = [0];
        if dec.read(&mut rest).map_err(|_| RenderError::Photo)? != 0 {
            return Err(RenderError::Photo);
        }
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
        enc.write_all(&pixels).map_err(|_| RenderError::Render)?;
        Ok((
            enc.finish().map_err(|_| RenderError::Render)?,
            w as u32,
            h as u32,
        ))
    }
}

pub(super) fn prepare(item: &BookImage, budget: &mut usize) -> Result<Image, RenderError> {
    match item.kind.as_str() {
        "image/jpeg" => jpg(item),
        "image/png" => {
            let image = PngInfo::parse(item)?;
            let upper_bound = image
                .width
                .checked_mul(image.height)
                .and_then(|v| v.checked_mul(image.channels * image.depth))
                .map(|v| v.div_ceil(8).saturating_add(image.height * 8))
                .ok_or(RenderError::Limit)?;
            *budget = budget.checked_sub(upper_bound).ok_or(RenderError::Limit)?;
            let (bytes, width, height) = image.bytes()?;
            Ok(Image {
                stream: Stream::new(
                    dictionary! {"Type"=>"XObject","Subtype"=>"Image","Width"=>i64::from(width),"Height"=>i64::from(height),"BitsPerComponent"=>8,"ColorSpace"=>"DeviceRGB","Filter"=>"FlateDecode"},
                    bytes,
                ),
                width,
                height,
            })
        }
        _ => Err(RenderError::Photo),
    }
}
