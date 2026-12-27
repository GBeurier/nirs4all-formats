//! The elements of a MATLAB 5 to 7 file, for its spectra and for its arrays.

use nirs4all_formats_core::{Error, Result};

use super::arrays::row_by_row;
use super::util::IntoF64;

/// The byte order of a MATLAB 5 file and what comes after its 128-byte header.
pub(super) fn mat5_content(bytes: &[u8]) -> Result<(Mat5Endian, &[u8])> {
    if bytes.len() < 128 {
        return Err(Error::InvalidRecord(
            "MATLAB v5 MAT file is too short".to_string(),
        ));
    }
    let endian = match &bytes[126..128] {
        b"IM" => Mat5Endian::Little,
        b"MI" => Mat5Endian::Big,
        _ => {
            return Err(Error::InvalidRecord(
                "MATLAB v5 MAT file has invalid endian marker".to_string(),
            ));
        }
    };
    Ok((endian, &bytes[128..]))
}

#[derive(Clone, Copy)]
pub(super) enum Mat5Endian {
    Little,
    Big,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Mat5DataType {
    Int8,
    UInt8,
    Int16,
    UInt16,
    Int32,
    UInt32,
    Single,
    Double,
    Int64,
    UInt64,
    Matrix,
    Compressed,
    Utf8,
    Utf16,
    Utf32,
}

impl Mat5DataType {
    fn from_u32(value: u32) -> Result<Self> {
        match value {
            1 => Ok(Self::Int8),
            2 => Ok(Self::UInt8),
            3 => Ok(Self::Int16),
            4 => Ok(Self::UInt16),
            5 => Ok(Self::Int32),
            6 => Ok(Self::UInt32),
            7 => Ok(Self::Single),
            9 => Ok(Self::Double),
            12 => Ok(Self::Int64),
            13 => Ok(Self::UInt64),
            14 => Ok(Self::Matrix),
            15 => Ok(Self::Compressed),
            16 => Ok(Self::Utf8),
            17 => Ok(Self::Utf16),
            18 => Ok(Self::Utf32),
            other => Err(Error::InvalidRecord(format!(
                "unsupported MATLAB v5 data type {other}"
            ))),
        }
    }
}

pub(super) struct Mat5Tag {
    pub(super) data_type: Mat5DataType,
    data_offset: usize,
    pub(super) data_size: usize,
}

/// Give the content of each variable to `visit`, those that `inflate` decompresses too.
pub(super) fn each_mat5_matrix(
    bytes: &[u8],
    endian: Mat5Endian,
    inflate: &dyn Fn(&[u8]) -> Result<Vec<u8>>,
    visit: &mut dyn FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    let mut pos = 0_usize;
    while pos < bytes.len() {
        if bytes[pos..].iter().all(|value| *value == 0) {
            break;
        }
        let (tag, next_pos) = parse_mat5_tag(bytes, pos, endian)?;
        let data = mat5_tag_data(bytes, &tag)?;
        match tag.data_type {
            Mat5DataType::Matrix => visit(data)?,
            Mat5DataType::Compressed => {
                each_mat5_matrix(&inflate(data)?, endian, inflate, visit)?;
            }
            _ => {}
        }
        pos = next_pos;
    }
    Ok(())
}

/// The flag of an array of complex numbers.
pub(super) const MAT5_COMPLEX: u32 = 0x800;

/// The word with the class of an array, in its low byte, and its flags.
pub(super) fn read_mat5_flags(bytes: &[u8], cursor: &mut usize, endian: Mat5Endian) -> Result<u32> {
    let (tag, data) = read_mat5_subelement(bytes, cursor, endian)?;
    if tag.data_type != Mat5DataType::UInt32 || data.len() < 8 {
        return Err(Error::InvalidRecord(
            "MATLAB v5 array flags are invalid".to_string(),
        ));
    }
    Ok(mat5_u32(&data[0..4], endian))
}

pub(super) fn read_mat5_dims(
    bytes: &[u8],
    cursor: &mut usize,
    endian: Mat5Endian,
) -> Result<Vec<usize>> {
    let (tag, data) = read_mat5_subelement(bytes, cursor, endian)?;
    let stored = matches!(tag.data_type, Mat5DataType::Int32 | Mat5DataType::UInt32);
    if !stored || !data.len().is_multiple_of(4) {
        return Err(Error::InvalidRecord(
            "MATLAB v5 dimensions are invalid".to_string(),
        ));
    }
    let lengths = data.as_chunks::<4>().0.iter();
    lengths
        .map(|chunk| {
            usize::try_from(mat5_i32(chunk, endian)).map_err(|_| {
                Error::InvalidRecord("MATLAB v5 dimensions contain negative values".to_string())
            })
        })
        .collect()
}

pub(super) fn read_mat5_name(
    bytes: &[u8],
    cursor: &mut usize,
    endian: Mat5Endian,
) -> Result<String> {
    let (tag, data) = read_mat5_subelement(bytes, cursor, endian)?;
    if !matches!(
        tag.data_type,
        Mat5DataType::Int8 | Mat5DataType::UInt8 | Mat5DataType::Utf8
    ) {
        return Err(Error::InvalidRecord(
            "MATLAB v5 array name is invalid".to_string(),
        ));
    }
    mat5_ascii(data)
}

pub(super) fn read_mat5_subelement<'a>(
    bytes: &'a [u8],
    cursor: &mut usize,
    endian: Mat5Endian,
) -> Result<(Mat5Tag, &'a [u8])> {
    let (tag, next_pos) = parse_mat5_tag(bytes, *cursor, endian)?;
    let data = mat5_tag_data(bytes, &tag)?;
    *cursor = next_pos;
    Ok((tag, data))
}

fn parse_mat5_tag(bytes: &[u8], pos: usize, endian: Mat5Endian) -> Result<(Mat5Tag, usize)> {
    if pos + 4 > bytes.len() {
        return Err(Error::InvalidRecord(
            "truncated MATLAB v5 data-element tag".to_string(),
        ));
    }
    let word = mat5_u32(&bytes[pos..pos + 4], endian);
    if word & 0xffff_0000 == 0 {
        if pos + 8 > bytes.len() {
            return Err(Error::InvalidRecord(
                "truncated MATLAB v5 data-element size".to_string(),
            ));
        }
        let data_type = Mat5DataType::from_u32(word)?;
        let data_size = mat5_u32(&bytes[pos + 4..pos + 8], endian) as usize;
        let data_offset = pos + 8;
        // MATLAB puts no filling after a compressed variable.
        let stored_size = match data_type {
            Mat5DataType::Compressed => data_size,
            _ => align_to(data_size, 8),
        };
        let next_pos = data_offset
            .checked_add(stored_size)
            .ok_or_else(|| Error::InvalidRecord("MATLAB v5 tag size overflow".to_string()))?;
        Ok((
            Mat5Tag {
                data_type,
                data_offset,
                data_size,
            },
            next_pos,
        ))
    } else {
        let data_type = Mat5DataType::from_u32(word & 0xffff)?;
        let data_size = ((word >> 16) & 0xffff) as usize;
        if data_size > 4 {
            return Err(Error::InvalidRecord(
                "invalid MATLAB v5 small data-element size".to_string(),
            ));
        }
        let data_offset = pos + 4;
        let next_pos = pos + 8;
        Ok((
            Mat5Tag {
                data_type,
                data_offset,
                data_size,
            },
            next_pos,
        ))
    }
}

fn mat5_tag_data<'a>(bytes: &'a [u8], tag: &Mat5Tag) -> Result<&'a [u8]> {
    let end = tag
        .data_offset
        .checked_add(tag.data_size)
        .ok_or_else(|| Error::InvalidRecord("MATLAB v5 data offset overflow".to_string()))?;
    bytes
        .get(tag.data_offset..end)
        .ok_or_else(|| Error::InvalidRecord("truncated MATLAB v5 data payload".to_string()))
}

pub(super) fn mat5_ascii(bytes: &[u8]) -> Result<String> {
    let raw = bytes
        .iter()
        .copied()
        .take_while(|value| *value != 0)
        .collect::<Vec<_>>();
    String::from_utf8(raw).map_err(|error| Error::InvalidRecord(error.to_string()))
}

pub(super) fn mat5_chars(
    data_type: Mat5DataType,
    bytes: &[u8],
    endian: Mat5Endian,
) -> Result<Vec<char>> {
    match data_type {
        Mat5DataType::Int8 | Mat5DataType::UInt8 => {
            Ok(bytes.iter().copied().map(char::from).collect::<Vec<char>>())
        }
        Mat5DataType::Utf8 => std::str::from_utf8(bytes)
            .map(|s| s.chars().collect())
            .map_err(|_| {
                Error::InvalidRecord("MATLAB character payload contains invalid UTF-8".into())
            }),
        Mat5DataType::UInt16 | Mat5DataType::Utf16 => {
            if !bytes.len().is_multiple_of(2) {
                return Err(Error::InvalidRecord(
                    "MATLAB v5 UTF-16 char payload is misaligned".to_string(),
                ));
            }
            Ok(bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|chunk| chunk.as_slice())
                .filter_map(|chunk| char::from_u32(mat5_u16(chunk, endian) as u32))
                .collect())
        }
        Mat5DataType::Utf32 => {
            if !bytes.len().is_multiple_of(4) {
                return Err(Error::InvalidRecord(
                    "MATLAB v5 UTF-32 char payload is misaligned".to_string(),
                ));
            }
            Ok(bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|chunk| chunk.as_slice())
                .filter_map(|chunk| char::from_u32(mat5_u32(chunk, endian)))
                .collect())
        }
        _ => Err(Error::InvalidRecord(
            "MATLAB v5 char payload has unsupported type".to_string(),
        )),
    }
}

/// The rows of an array of characters, with the spaces that fill them.
pub(super) fn mat5_char_rows(
    data_type: Mat5DataType,
    bytes: &[u8],
    endian: Mat5Endian,
    dims: &[usize],
) -> Result<Vec<String>> {
    if matches!(data_type, Mat5DataType::UInt16 | Mat5DataType::Utf16) {
        let (units, []) = bytes.as_chunks::<2>() else {
            return Err(Error::InvalidRecord(
                "MATLAB v5 UTF-16 char payload is misaligned".to_string(),
            ));
        };
        return utf16_rows(units.iter().map(|unit| mat5_u16(unit, endian)), dims);
    }
    let rows = char_rows(mat5_chars(data_type, bytes, endian)?, dims)?;
    Ok(rows.iter().map(|row| row.iter().collect()).collect())
}

/// The rows of characters of UTF-16, where one can take two places.
pub(super) fn utf16_rows(units: impl Iterator<Item = u16>, dims: &[usize]) -> Result<Vec<String>> {
    let rows = char_rows(units.collect(), dims)?;
    rows.iter()
        .map(|row| {
            String::from_utf16(row).map_err(|_| {
                Error::InvalidRecord("MATLAB character matrix contains invalid UTF-16".into())
            })
        })
        .collect()
}

/// Characters stored column by column, as rows along the last dimension.
pub(super) fn char_rows<T: Clone>(chars: Vec<T>, dims: &[usize]) -> Result<Vec<Vec<T>>> {
    let (length, lines) = dims.split_last().unwrap_or((&1, &[]));
    let count = dims_product(lines)?;
    if count.checked_mul(*length) != Some(chars.len()) {
        return Err(Error::InvalidRecord(
            "MATLAB character dimensions do not match payload".into(),
        ));
    }
    let chars = row_by_row(chars, dims);
    let row = |line: usize| chars[line * length..(line + 1) * length].to_vec();
    Ok((0..count).map(row).collect())
}

pub(super) fn mat5_numeric_values(
    data_type: Mat5DataType,
    bytes: &[u8],
    endian: Mat5Endian,
) -> Result<Vec<f64>> {
    macro_rules! chunks {
        ($size:literal, $read:expr) => {{
            if !bytes.len().is_multiple_of($size) {
                return Err(Error::InvalidRecord(
                    "MATLAB v5 numeric payload is misaligned".to_string(),
                ));
            }
            bytes
                .chunks_exact($size)
                .map($read)
                .map(IntoF64::into_f64)
                .collect::<Result<_>>()?
        }};
    }

    Ok(match data_type {
        Mat5DataType::Int8 => bytes.iter().map(|value| *value as i8 as f64).collect(),
        Mat5DataType::UInt8 => bytes.iter().map(|value| f64::from(*value)).collect(),
        Mat5DataType::Int16 => chunks!(2, |chunk: &[u8]| mat5_i16(chunk, endian)),
        Mat5DataType::UInt16 => chunks!(2, |chunk: &[u8]| mat5_u16(chunk, endian)),
        Mat5DataType::Int32 => chunks!(4, |chunk: &[u8]| mat5_i32(chunk, endian)),
        Mat5DataType::UInt32 => chunks!(4, |chunk: &[u8]| mat5_u32(chunk, endian)),
        Mat5DataType::Single => chunks!(4, |chunk: &[u8]| mat5_f32(chunk, endian)),
        Mat5DataType::Double => chunks!(8, |chunk: &[u8]| mat5_f64(chunk, endian)),
        Mat5DataType::Int64 => chunks!(8, |chunk: &[u8]| mat5_i64(chunk, endian)),
        Mat5DataType::UInt64 => chunks!(8, |chunk: &[u8]| mat5_u64(chunk, endian)),
        _ => {
            return Err(Error::InvalidRecord(
                "MATLAB v5 numeric payload has unsupported storage type".to_string(),
            ));
        }
    })
}

pub(super) fn dims_product(dims: &[usize]) -> Result<usize> {
    dims.iter().try_fold(1_usize, |acc, dim| {
        acc.checked_mul(*dim)
            .ok_or_else(|| Error::InvalidRecord("MATLAB v5 dimensions overflow".to_string()))
    })
}

fn align_to(value: usize, align: usize) -> usize {
    value.div_ceil(align) * align
}

fn mat5_u16(bytes: &[u8], endian: Mat5Endian) -> u16 {
    let raw = [bytes[0], bytes[1]];
    match endian {
        Mat5Endian::Little => u16::from_le_bytes(raw),
        Mat5Endian::Big => u16::from_be_bytes(raw),
    }
}

fn mat5_i16(bytes: &[u8], endian: Mat5Endian) -> i16 {
    let raw = [bytes[0], bytes[1]];
    match endian {
        Mat5Endian::Little => i16::from_le_bytes(raw),
        Mat5Endian::Big => i16::from_be_bytes(raw),
    }
}

fn mat5_u32(bytes: &[u8], endian: Mat5Endian) -> u32 {
    let raw = [bytes[0], bytes[1], bytes[2], bytes[3]];
    match endian {
        Mat5Endian::Little => u32::from_le_bytes(raw),
        Mat5Endian::Big => u32::from_be_bytes(raw),
    }
}

pub(super) fn mat5_i32(bytes: &[u8], endian: Mat5Endian) -> i32 {
    let raw = [bytes[0], bytes[1], bytes[2], bytes[3]];
    match endian {
        Mat5Endian::Little => i32::from_le_bytes(raw),
        Mat5Endian::Big => i32::from_be_bytes(raw),
    }
}

fn mat5_u64(bytes: &[u8], endian: Mat5Endian) -> u64 {
    let raw = [
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ];
    match endian {
        Mat5Endian::Little => u64::from_le_bytes(raw),
        Mat5Endian::Big => u64::from_be_bytes(raw),
    }
}

fn mat5_i64(bytes: &[u8], endian: Mat5Endian) -> i64 {
    let raw = [
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ];
    match endian {
        Mat5Endian::Little => i64::from_le_bytes(raw),
        Mat5Endian::Big => i64::from_be_bytes(raw),
    }
}

fn mat5_f32(bytes: &[u8], endian: Mat5Endian) -> f32 {
    let raw = [bytes[0], bytes[1], bytes[2], bytes[3]];
    match endian {
        Mat5Endian::Little => f32::from_le_bytes(raw),
        Mat5Endian::Big => f32::from_be_bytes(raw),
    }
}

fn mat5_f64(bytes: &[u8], endian: Mat5Endian) -> f64 {
    let raw = [
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ];
    match endian {
        Mat5Endian::Little => f64::from_le_bytes(raw),
        Mat5Endian::Big => f64::from_be_bytes(raw),
    }
}
