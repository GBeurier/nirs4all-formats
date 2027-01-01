//! Typed source pixels for explicitly selected raster layouts.

use crate::{Error, Result};

/// Stored grayscale intensity in row-major order.
#[derive(Debug)]
pub struct Gray8Raster {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Decode an 8-bit grayscale BMP or JPEG without resizing or color conversion.
///
/// BMP palette entries used in the image must have equal RGB components.
/// JPEG must decode to one grayscale component.
pub fn read_gray8_raster(bytes: &[u8]) -> Result<Gray8Raster> {
    let format = image::guess_format(bytes).map_err(invalid)?;
    if !matches!(format, image::ImageFormat::Bmp | image::ImageFormat::Jpeg) {
        return Err(invalid("expected a grayscale BMP or JPEG"));
    }
    let raw = image::load_from_memory_with_format(bytes, format).map_err(invalid)?;
    let (width, height, pixels) = match raw {
        image::DynamicImage::ImageLuma8(raw) => (raw.width(), raw.height(), raw.into_raw()),
        image::DynamicImage::ImageRgb8(raw) if format == image::ImageFormat::Bmp => {
            let (width, height) = raw.dimensions();
            let raw = raw.into_raw();
            if raw.chunks_exact(3).any(|p| p[0] != p[1] || p[1] != p[2]) {
                return Err(invalid("BMP palette uses non-grayscale colors"));
            }
            (width, height, raw.chunks_exact(3).map(|p| p[0]).collect())
        }
        _ => return Err(invalid("expected one grayscale component")),
    };
    Ok(Gray8Raster {
        width,
        height,
        pixels,
    })
}

fn invalid(error: impl std::fmt::Display) -> Error {
    Error::InvalidRecord(format!("Raster: {error}"))
}

/// Cubert Ultris raster with interleaved unsigned 16-bit samples and native wavelengths.
#[derive(Debug)]
pub struct CubertTiff {
    pub width: usize,
    pub height: usize,
    pub wavelength_nm: Vec<f64>,
    pub pixels: Vec<u16>,
}

fn tiff_slice(bytes: &[u8], offset: usize, size: usize) -> Result<&[u8]> {
    offset
        .checked_add(size)
        .and_then(|end| bytes.get(offset..end))
        .ok_or_else(|| invalid("truncated Cubert TIFF field"))
}

fn tiff_u16(bytes: &[u8]) -> u16 {
    u16::from_le_bytes(bytes[..2].try_into().unwrap())
}

fn tiff_u32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes[..4].try_into().unwrap())
}

struct TiffEntry<'a> {
    kind: u16,
    count: usize,
    encoded: &'a [u8],
}

impl<'a> TiffEntry<'a> {
    fn data(&self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let width = match self.kind {
            2 => 1,
            3 => 2,
            4 => 4,
            _ => return Err(invalid("unexpected Cubert TIFF field type")),
        };
        let size = self
            .count
            .checked_mul(width)
            .ok_or_else(|| invalid("Cubert TIFF tag size overflow"))?;
        if size <= 4 {
            Ok(&self.encoded[..size])
        } else {
            tiff_slice(bytes, tiff_u32(self.encoded) as usize, size)
        }
    }

    fn scalar(&self, bytes: &'a [u8]) -> Result<usize> {
        match (self.kind, self.count) {
            (3, 1) => Ok(tiff_u16(self.data(bytes)?) as usize),
            (4, 1) => Ok(tiff_u32(self.data(bytes)?) as usize),
            _ => Err(invalid("expected a scalar Cubert TIFF tag")),
        }
    }

    fn shorts_are(&self, bytes: &'a [u8], count: usize, value: u16) -> Result<bool> {
        Ok(self.kind == 3
            && self.count == count
            && self
                .data(bytes)?
                .chunks_exact(2)
                .all(|item| tiff_u16(item) == value))
    }
}

fn tiff_directory(bytes: &[u8], ifd: usize) -> Result<(&[u8], usize)> {
    let count = tiff_u16(tiff_slice(bytes, ifd, 2)?) as usize;
    let start = ifd
        .checked_add(2)
        .ok_or_else(|| invalid("Cubert TIFF directory offset overflow"))?;
    let directory = tiff_slice(bytes, start, count * 12 + 4)?;
    let (entries, next) = directory.split_at(count * 12);
    Ok((entries, tiff_u32(next) as usize))
}

/// Read the Cubert Ultris classic TIFF layout with RGB photometry and a single
/// uncompressed interleaved strip. Each sample has an explicit wavelength from
/// the NUL-separated InkNames tag and is returned without RGB interpretation.
pub fn read_cubert_tiff(bytes: &[u8]) -> Result<CubertTiff> {
    use std::collections::BTreeMap;

    if !bytes.starts_with(b"II*\0") {
        return Err(invalid("expected a little-endian classic Cubert TIFF"));
    }
    let ifd = tiff_u32(tiff_slice(bytes, 4, 4)?) as usize;
    let (directory, next) = tiff_directory(bytes, ifd)?;
    if next != 0 {
        // Ultris exports may include an auxiliary metadata-only directory.
        let (auxiliary, next) = tiff_directory(bytes, next)?;
        let image_tag = auxiliary.chunks_exact(12).any(|entry| {
            let code = tiff_u16(entry);
            let count = tiff_u32(&entry[4..]);
            matches!(code, 256 | 257 | 322 | 323 | 324 | 325)
                || (matches!(code, 273 | 279)
                    && (count > 1 || (count == 1 && tiff_u32(&entry[8..]) != 0)))
        });
        if next != 0 || image_tag {
            return Err(invalid("unexpected auxiliary Cubert TIFF raster"));
        }
    }
    let mut entries = BTreeMap::new();
    for entry in directory.chunks_exact(12) {
        let id = tiff_u16(entry);
        let tag = TiffEntry {
            kind: tiff_u16(&entry[2..]),
            count: tiff_u32(&entry[4..]) as usize,
            encoded: &entry[8..],
        };
        if entries.insert(id, tag).is_some() {
            return Err(invalid("duplicate Cubert TIFF tag"));
        }
    }
    let tag = |id| {
        entries
            .get(&id)
            .ok_or_else(|| invalid(format!("missing Cubert TIFF tag {id}")))
    };
    let scalar = |id| tag(id)?.scalar(bytes);
    let width = scalar(256)?;
    let height = scalar(257)?;
    let bands = scalar(277)?;
    let rows_per_strip = entries.get(&278).map(|tag| tag.scalar(bytes)).transpose()?;
    if width == 0
        || height == 0
        || bands < 4
        || scalar(259)? != 1
        || scalar(262)? != 2
        || scalar(274)? != 1
        || rows_per_strip.is_some_and(|rows| rows < height)
        || scalar(284)? != 1
        || !tag(258)?.shorts_are(bytes, bands, 16)?
        || !tag(339)?.shorts_are(bytes, bands, 1)?
    {
        return Err(invalid("unexpected Cubert TIFF sample layout"));
    }
    let length = width
        .checked_mul(height)
        .and_then(|area| area.checked_mul(bands))
        .and_then(|values| values.checked_mul(2))
        .ok_or_else(|| invalid("Cubert TIFF strip size overflow"))?;
    if scalar(279)? != length {
        return Err(invalid(
            "Cubert TIFF strip length differs from its dimensions",
        ));
    }

    let names = tag(333)?;
    if names.kind != 2 {
        return Err(invalid("Cubert TIFF InkNames must be ASCII"));
    }
    let names = names.data(bytes)?;
    let names = names
        .strip_suffix(&[0])
        .ok_or_else(|| invalid("unterminated Cubert TIFF InkNames"))?;
    let wavelength_nm = names
        .split(|&byte| byte == 0)
        .map(|name| {
            let name = std::str::from_utf8(name).map_err(invalid)?;
            let value = name
                .strip_suffix("nm")
                .ok_or_else(|| invalid("missing Cubert wavelength unit"))?;
            let value = value.parse::<f64>().map_err(invalid)?;
            if !value.is_finite() || value <= 0.0 {
                return Err(invalid("invalid Cubert wavelength"));
            }
            Ok(value)
        })
        .collect::<Result<Vec<_>>>()?;
    if wavelength_nm.len() != bands || !wavelength_nm.windows(2).all(|pair| pair[0] < pair[1]) {
        return Err(invalid(
            "Cubert TIFF wavelengths differ from the sample layout",
        ));
    }
    let strip = tiff_slice(bytes, scalar(273)?, length)?;
    let pixels = strip.chunks_exact(2).map(tiff_u16).collect();
    Ok(CubertTiff {
        width,
        height,
        wavelength_nm,
        pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn grayscale_raster_preserves_mask_extremes_and_rejects_colored_pixels() {
        let gray = image::GrayImage::from_raw(2, 2, vec![0, 254, 255, 7]).unwrap();
        let mut bytes = Cursor::new(Vec::new());
        gray.write_to(&mut bytes, image::ImageFormat::Bmp).unwrap();
        let decoded = read_gray8_raster(bytes.get_ref()).unwrap();
        assert_eq!((decoded.width, decoded.height), (2, 2));
        assert_eq!(decoded.pixels, gray.into_raw());
        let color = image::RgbImage::from_pixel(1, 1, image::Rgb([7, 8, 7]));
        let mut bytes = Cursor::new(Vec::new());
        color.write_to(&mut bytes, image::ImageFormat::Bmp).unwrap();
        assert!(read_gray8_raster(bytes.get_ref()).is_err());
    }

    #[test]
    fn cubert_rejects_truncated_ifd_and_generic_tiff() {
        for input in [
            b"II*\0\x08\0\0\0\x01\0".as_slice(),
            b"II*\0\x08\0\0\0\0\0\0\0\0\0",
        ] {
            assert!(read_cubert_tiff(input).is_err());
        }
    }

    #[test]
    fn cubert_preserves_wavelengths_and_interleaved_pixel_order() {
        let names = b"450nm\x00504.5nm\x00605nm\x00700nm\x00";
        let pixels: [u16; 24] = [
            0, 1, 2, 3, 10, 11, 12, 13, 20, 21, 22, 23, 30, 31, 32, 33, 40, 41, 42, 43, 50, 51, 52,
            65535,
        ];
        let mut bytes = b"II*\0\x08\0\0\0".to_vec();
        let tags = 13_u16;
        let bits = 8 + 2 + u32::from(tags) * 12 + 4;
        let sample_format = bits + 8;
        let ink_names = sample_format + 8;
        let strip = ink_names + names.len() as u32;
        bytes.extend(tags.to_le_bytes());
        for (tag, kind, count, value) in [
            (256_u16, 3_u16, 1_u32, 3),
            (257, 3, 1, 2),
            (258, 3, 4, bits),
            (259, 3, 1, 1),
            (262, 3, 1, 2),
            (273, 4, 1, strip),
            (274, 3, 1, 1),
            (277, 3, 1, 4),
            (278, 3, 1, 2),
            (279, 4, 1, pixels.len() as u32 * 2),
            (284, 3, 1, 1),
            (333, 2, names.len() as u32, ink_names),
            (339, 3, 4, sample_format),
        ] {
            bytes.extend(tag.to_le_bytes());
            bytes.extend(kind.to_le_bytes());
            bytes.extend(count.to_le_bytes());
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend(0_u32.to_le_bytes());
        for value in [16_u16; 4].into_iter().chain([1_u16; 4]) {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend(names);
        for pixel in pixels {
            bytes.extend(pixel.to_le_bytes());
        }

        let raster = read_cubert_tiff(&bytes).unwrap();
        assert_eq!((raster.width, raster.height), (3, 2));
        assert_eq!(raster.wavelength_nm, [450., 504.5, 605., 700.]);
        assert_eq!(raster.pixels, pixels);
    }
}
