//! The arrays of a `.mat` file, whatever their meaning: MATLAB 4, 5 to 7 and 7.3.

use std::cell::LazyCell;
use std::collections::HashMap;
use std::ops::Deref;
use std::sync::Arc;

use flate2::read::ZlibDecoder;
use hdf5_reader::reference::read_object_references;
use hdf5_reader::{Dataset, Datatype, H5Type};
use nirs4all_formats_core::{ArrayNumbers, ArrayValues, Error, FileArray, NumberKind, Result};

use super::arrays::{reason, row_by_row, Allowance, TEXT_SIZE};
use super::hdf5_helpers::{hdf5_start, open_hdf5};
use super::mat5::{
    char_rows, dims_product, each_mat5_matrix, mat5_ascii, mat5_char_rows, mat5_content, mat5_i32,
    mat5_numeric_values, read_mat5_dims, read_mat5_flags, read_mat5_name, read_mat5_subelement,
    utf16_rows, Mat5DataType, Mat5Endian, MAT5_COMPLEX,
};
use super::util::IntoF64;
use crate::sidecars::NoSidecars;

const COMPLEX: &str = "it holds complex numbers";
const CELLS: &str = "it is a cell array, and one of its cells is no text of one row";
const OBJECT: &str = "it is an object or a function: save a string array with cellstr()";
const SPARSE: &str = "it is a sparse matrix: save it with full()";

pub(super) fn mat_arrays(bytes: &[u8], allowance: &mut Allowance) -> Result<Vec<FileArray>> {
    if hdf5_start(bytes).is_some() {
        return mat73_arrays(bytes, allowance);
    }
    // MATLAB 4 has no header: the type of its first array, below 5000, leaves a zero byte.
    if bytes.iter().take(4).any(|byte| *byte == 0) {
        return mat4_arrays(bytes, allowance);
    }
    mat5_arrays(bytes, allowance, None)
}

/// The numbers of an array that the file stores column by column.
fn numbers(kind: NumberKind, values: Vec<f64>, shape: &[usize]) -> Result<ArrayValues> {
    if values.len() != dims_product(shape)? {
        return Err(Error::InvalidRecord(format!(
            "MATLAB array of shape {shape:?} has {} numbers",
            values.len()
        )));
    }
    let values = row_by_row(values, shape);
    Ok(ArrayValues::Numbers(ArrayNumbers {
        kind,
        values,
        item_size: None,
    }))
}

/// The texts of an array of characters: MATLAB fills its rows with spaces.
fn texts(rows: Vec<String>) -> ArrayValues {
    let filling = ['\0', ' '];
    let texts = rows.iter().map(|row| row.trim_end_matches(filling).into());
    ArrayValues::Texts(texts.collect())
}

/// The text of a cell, or an error when its array of characters has several rows.
fn one_text(mut rows: Vec<String>) -> Result<String> {
    match rows.len() {
        0 | 1 => Ok(rows.pop().unwrap_or_default()),
        _ => Err(Error::InvalidRecord(CELLS.to_string())),
    }
}

fn kind_of(stored: Mat5DataType) -> NumberKind {
    match stored {
        Mat5DataType::Single | Mat5DataType::Double => NumberKind::Float,
        _ => NumberKind::Integer,
    }
}

pub(super) fn mat5_arrays(
    bytes: &[u8],
    allowance: &mut Allowance,
    pin: Option<[u8; 32]>,
) -> Result<Vec<FileArray>> {
    let (endian, content) = mat5_content(bytes)?;
    // Each decompressed array is bounded by the whole allowance: its numbers then take their part.
    let whole = allowance.clone();
    let matched = std::cell::Cell::new(false);
    let inflate = |data: &[u8]| {
        whole.read_checked(ZlibDecoder::new(data), |expanded| {
            use sha2::{Digest, Sha256};
            let Some(expected) = pin else {
                return false;
            };
            let mut end = 0;
            let Ok((tag, _)) = read_mat5_subelement(expanded, &mut end, endian) else {
                return false;
            };
            tag.data_type == Mat5DataType::Matrix
                && end == expanded.len()
                && <[u8; 32]>::from(Sha256::digest(expanded)) == expected
                && !matched.replace(true)
        })
    };
    let mut arrays = Vec::new();
    each_mat5_matrix(content, endian, &inflate, &mut |data| {
        let array = mat5_array(data, endian, allowance)?;
        // MATLAB keeps what its objects need in an array without a name.
        if !array.name.is_empty() {
            arrays.push(array);
        }
        Ok(())
    })?;
    if pin.is_some() && !matched.get() {
        return Err(Error::InvalidRecord(
            "MATLAB file has no matching incomplete zlib stream".into(),
        ));
    }
    Ok(arrays)
}

const CELL: u32 = 1;
const CHAR: u32 = 4;
const LOGICAL: u32 = 0x0200;

fn mat5_array(bytes: &[u8], endian: Mat5Endian, allowance: &mut Allowance) -> Result<FileArray> {
    const OPAQUE: u32 = 17;
    let mut cursor = 0;
    let flags = read_mat5_flags(bytes, &mut cursor, endian)?;
    let class = flags & 0xff;
    let mut shape = match class {
        OPAQUE => Vec::new(),
        _ => read_mat5_dims(bytes, &mut cursor, endian)?,
    };
    let name = read_mat5_name(bytes, &mut cursor, endian)?;
    let values = match class {
        CELL => {
            allowance.take(&shape, TEXT_SIZE)?;
            allowance.take(&[bytes.len()], 1)?;
            mat5_cells(bytes, &mut cursor, endian, &shape).map_err(reason)
        }
        2 => Err("it is a structure".to_string()),
        CHAR => {
            let dims = shape.clone();
            shape.pop();
            allowance.take(&shape, TEXT_SIZE)?;
            allowance.take(&[bytes.len()], 1)?;
            mat5_texts(bytes, &mut cursor, endian, &dims)
                .map(texts)
                .map_err(reason)
        }
        5 => Err(SPARSE.to_string()),
        6..=15 if flags & MAT5_COMPLEX != 0 => Err(COMPLEX.to_string()),
        6..=15 => {
            allowance.take(&shape, 8)?;
            // MAT5 may pack integral doubles into a one-byte storage type.
            let kind = match class {
                _ if flags & LOGICAL != 0 => NumberKind::Boolean,
                6 | 7 => NumberKind::Float,
                _ => NumberKind::Integer,
            };
            read_mat5_subelement(bytes, &mut cursor, endian)
                .and_then(|(tag, data)| {
                    let values = mat5_numeric_values(tag.data_type, data, endian)?;
                    numbers(kind, values, &shape)
                })
                .map_err(reason)
        }
        _ => Err(OBJECT.to_string()),
    };
    Ok(FileArray {
        name,
        shape,
        values,
    })
}

fn mat5_texts(
    bytes: &[u8],
    cursor: &mut usize,
    endian: Mat5Endian,
    dims: &[usize],
) -> Result<Vec<String>> {
    let (tag, data) = read_mat5_subelement(bytes, cursor, endian)?;
    mat5_char_rows(tag.data_type, data, endian, dims)
}

/// The texts of a cell array: each cell is an array of its own.
fn mat5_cells(
    bytes: &[u8],
    cursor: &mut usize,
    endian: Mat5Endian,
    shape: &[usize],
) -> Result<ArrayValues> {
    let cell = |_| {
        let (_, data) = read_mat5_subelement(bytes, cursor, endian)?;
        let mut inside = 0;
        // MATLAB stores nothing for a cell without a value.
        if data.is_empty() || read_mat5_flags(data, &mut inside, endian)? & 0xff != CHAR {
            return Err(Error::InvalidRecord(CELLS.to_string()));
        }
        let dims = read_mat5_dims(data, &mut inside, endian)?;
        read_mat5_name(data, &mut inside, endian)?;
        one_text(mat5_texts(data, &mut inside, endian, &dims)?)
    };
    let cells = (0..dims_product(shape)?).map(cell).collect::<Result<_>>()?;
    Ok(ArrayValues::Texts(row_by_row(cells, shape)))
}

/// A MATLAB 4 file is a list of matrices: five integers, the name, then the numbers.
fn mat4_arrays(bytes: &[u8], allowance: &mut Allowance) -> Result<Vec<FileArray>> {
    let damaged = || Error::InvalidRecord("this is no MATLAB file, or it is damaged".to_string());
    let mut arrays = Vec::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let header = rest.get(..20).ok_or_else(damaged)?;
        let kind = mat5_i32(header, Mat5Endian::Little);
        let endian = match kind {
            0..=4999 => Mat5Endian::Little,
            _ => Mat5Endian::Big,
        };
        let field = |at: usize| usize::try_from(mat5_i32(&header[4 * at..], endian));
        let [kind, rows, columns, imaginary, name] =
            [field(0), field(1), field(2), field(3), field(4)].map(|field| field.ok());
        let (Some(kind), Some(rows), Some(columns), Some(name)) = (kind, rows, columns, name)
        else {
            return Err(damaged());
        };
        // The digits: machine, zero, storage of the numbers, form of the matrix.
        let (stored, width) = match (kind / 100, kind / 10 % 10) {
            (0 | 10, 0) => (Mat5DataType::Double, 8),
            (0 | 10, 1) => (Mat5DataType::Single, 4),
            (0 | 10, 2) => (Mat5DataType::Int32, 4),
            (0 | 10, 3) => (Mat5DataType::Int16, 2),
            (0 | 10, 4) => (Mat5DataType::UInt16, 2),
            (0 | 10, 5) => (Mat5DataType::UInt8, 1),
            _ => return Err(damaged()),
        };
        let complex = imaginary != Some(0);
        let size = rows
            .checked_mul(columns)
            .and_then(|count| count.checked_mul(width))
            .and_then(|size| size.checked_mul(if complex { 2 } else { 1 }))
            .ok_or_else(damaged)?;
        let start = 20_usize.checked_add(name).ok_or_else(damaged)?;
        let end = start.checked_add(size).ok_or_else(damaged)?;
        let content = rest.get(start..end).ok_or_else(damaged)?;
        let mut shape = vec![rows, columns];
        let values = match kind % 10 {
            0 if complex => Err(COMPLEX.to_string()),
            0 => {
                allowance.take(&shape, 8)?;
                mat5_numeric_values(stored, content, endian)
                    .and_then(|values| numbers(kind_of(stored), values, &shape))
                    .map_err(reason)
            }
            1 if !complex => {
                shape.pop();
                allowance.take(&[rows], TEXT_SIZE)?;
                allowance.take(&[content.len()], 1)?;
                mat4_texts(stored, content, endian, &[rows, columns]).map_err(reason)
            }
            2 => Err(SPARSE.to_string()),
            _ => return Err(damaged()),
        };
        arrays.push(FileArray {
            name: mat5_ascii(&rest[20..start])?,
            shape,
            values,
        });
        rest = &rest[end..];
    }
    Ok(arrays)
}

/// MATLAB 4 stores the code of each character as a number.
fn mat4_texts(
    stored: Mat5DataType,
    content: &[u8],
    endian: Mat5Endian,
    dims: &[usize],
) -> Result<ArrayValues> {
    let codes = mat5_numeric_values(stored, content, endian)?;
    let chars = codes.iter().map(|code| *code as u8 as char).collect();
    let rows = char_rows(chars, dims)?;
    Ok(texts(rows.iter().map(|row| row.iter().collect()).collect()))
}

fn mat73_arrays(bytes: &[u8], allowance: &mut Allowance) -> Result<Vec<FileArray>> {
    let failed =
        |error: hdf5_reader::error::Error| Error::InvalidRecord(format!("MATLAB 7.3: {error}"));
    let file = open_hdf5(bytes, Arc::new(NoSidecars), "MATLAB 7.3")?;
    let root = file.root_group().map_err(failed)?;
    let (groups, datasets) = root.members().map_err(failed)?;
    // MATLAB keeps the content of its cells and objects in `#refs#` and `#subsystem#`.
    let (own, groups): (Vec<_>, Vec<_>) = groups
        .into_iter()
        .partition(|group| group.name().starts_with('#'));
    let cells = LazyCell::new(|| {
        let refs = own.iter().find(|group| group.name() == "#refs#");
        let stored = refs.and_then(|group| group.datasets().ok());
        let stored = stored.into_iter().flatten();
        stored.map(|cell| (cell.address(), cell)).collect()
    });
    let mut arrays = Vec::new();
    for dataset in &datasets {
        arrays.push(mat73_array(dataset, &cells, root.offset_size(), allowance)?);
    }
    for group in groups {
        let sparse = group.attribute("MATLAB_sparse").is_ok();
        let reason = if sparse { SPARSE } else { "it is a structure" };
        arrays.push(FileArray {
            name: group.name().to_string(),
            shape: Vec::new(),
            values: Err(reason.to_string()),
        });
    }
    Ok(arrays)
}

fn mat73_class(dataset: &Dataset) -> Option<String> {
    dataset.attribute("MATLAB_class").ok()?.read_string().ok()
}

/// The lengths of an array. An empty one stores them, as whole numbers, whatever its class.
fn mat73_shape(dataset: &Dataset) -> Result<Vec<usize>> {
    let few = dataset.num_elements().is_ok_and(|count| count <= 32);
    if few && dataset.attribute("MATLAB_empty").is_ok() {
        let lengths = read_hdf5_numeric_vec(dataset, dataset.name())?;
        return Ok(lengths.into_iter().map(|length| length as usize).collect());
    }
    // HDF5 changes the last index first and MATLAB the first one: the lengths are in reverse.
    let lengths = dataset.shape().iter().rev();
    lengths
        .map(|length| {
            usize::try_from(*length).map_err(|_| {
                Error::InvalidRecord(format!("MATLAB 7.3 array {} is too large", dataset.name()))
            })
        })
        .collect()
}

fn mat73_array(
    dataset: &Dataset,
    cells: &impl Deref<Target = HashMap<u64, Dataset>>,
    offset_size: u8,
    allowance: &mut Allowance,
) -> Result<FileArray> {
    let class = mat73_class(dataset);
    let mut shape = mat73_shape(dataset)?;
    let empty = shape.contains(&0);
    let values = match (class.as_deref(), dataset.dtype()) {
        _ if dataset.attribute("MATLAB_object_decode").is_ok() => Err(OBJECT.to_string()),
        (Some("char"), _) => {
            allowance.take(&shape, 8)?;
            let rows = mat73_texts(dataset, &shape).map_err(reason);
            shape.pop();
            allowance.take(&shape, TEXT_SIZE)?;
            rows.map(texts)
        }
        (Some("cell"), _) if empty => Ok(ArrayValues::Texts(Vec::new())),
        (Some("cell"), Datatype::Reference { .. }) => {
            allowance.take(&shape, TEXT_SIZE)?;
            match mat73_cells(dataset, cells, offset_size) {
                None => Err(CELLS.to_string()),
                Some(cells) => {
                    for cell in &cells {
                        allowance.take(&mat73_shape(cell)?, 8)?;
                    }
                    let read = |cell: &&Dataset| one_text(mat73_texts(cell, &mat73_shape(cell)?)?);
                    let texts = cells.iter().map(read).collect::<Result<_>>();
                    texts
                        .map(|texts| ArrayValues::Texts(row_by_row(texts, &shape)))
                        .map_err(reason)
                }
            }
        }
        (Some("struct"), _) => Err("it is a structure".to_string()),
        (_, Datatype::Compound { .. }) => Err(COMPLEX.to_string()),
        (_, Datatype::FloatingPoint { .. } | Datatype::FixedPoint { .. }) => {
            let kind = match (class.as_deref(), dataset.dtype()) {
                (Some("logical"), _) => NumberKind::Boolean,
                (
                    Some(
                        "int8" | "uint8" | "int16" | "uint16" | "int32" | "uint32" | "int64"
                        | "uint64",
                    ),
                    _,
                ) => NumberKind::Integer,
                (Some("double" | "single"), _) | (_, Datatype::FloatingPoint { .. }) => {
                    NumberKind::Float
                }
                _ => NumberKind::Integer,
            };
            allowance.take(&shape, 8)?;
            let read = if empty {
                Ok(Vec::new())
            } else {
                read_hdf5_numeric_vec(dataset, dataset.name())
            };
            read.and_then(|values| numbers(kind, values, &shape))
                .map_err(reason)
        }
        _ => Err("it holds no numbers".to_string()),
    };
    Ok(FileArray {
        name: dataset.name().to_string(),
        shape,
        values,
    })
}

/// The rows of an array of characters: MATLAB 7.3 stores them in UTF-16.
fn mat73_texts(dataset: &Dataset, dims: &[usize]) -> Result<Vec<String>> {
    let units = if dims.contains(&0) {
        Vec::new()
    } else {
        read_hdf5_numeric_vec(dataset, dataset.name())?
    };
    utf16_rows(units.into_iter().map(|unit| unit as u16), dims)
}

/// The arrays that the cells refer to, or `None` when one of them is no text.
fn mat73_cells<'a>(
    dataset: &Dataset,
    cells: &'a HashMap<u64, Dataset>,
    offset_size: u8,
) -> Option<Vec<&'a Dataset>> {
    let stored = dataset.read_raw_bytes().ok()?;
    let addresses = read_object_references(&stored, offset_size).ok()?;
    let text = |address| {
        let cell = cells.get(&address)?;
        (mat73_class(cell)? == "char").then_some(cell)
    };
    addresses.into_iter().map(text).collect()
}

pub(super) fn read_hdf5_numeric_vec(dataset: &Dataset, context: &str) -> Result<Vec<f64>> {
    match dataset.dtype() {
        Datatype::FloatingPoint { size: 4, .. } => read_hdf5_array_as_f64::<f32>(dataset, context),
        Datatype::FloatingPoint { size: 8, .. } => read_hdf5_array_as_f64::<f64>(dataset, context),
        Datatype::FixedPoint {
            size: 1,
            signed: true,
            ..
        } => read_hdf5_array_as_f64::<i8>(dataset, context),
        Datatype::FixedPoint {
            size: 1,
            signed: false,
            ..
        } => read_hdf5_array_as_f64::<u8>(dataset, context),
        Datatype::FixedPoint {
            size: 2,
            signed: true,
            ..
        } => read_hdf5_array_as_f64::<i16>(dataset, context),
        Datatype::FixedPoint {
            size: 2,
            signed: false,
            ..
        } => read_hdf5_array_as_f64::<u16>(dataset, context),
        Datatype::FixedPoint {
            size: 4,
            signed: true,
            ..
        } => read_hdf5_array_as_f64::<i32>(dataset, context),
        Datatype::FixedPoint {
            size: 4,
            signed: false,
            ..
        } => read_hdf5_array_as_f64::<u32>(dataset, context),
        Datatype::FixedPoint {
            size: 8,
            signed: true,
            ..
        } => read_hdf5_array_as_f64::<i64>(dataset, context),
        Datatype::FixedPoint {
            size: 8,
            signed: false,
            ..
        } => read_hdf5_array_as_f64::<u64>(dataset, context),
        other => Err(Error::InvalidRecord(format!(
            "MATLAB {context} dataset has unsupported numeric dtype {other:?}"
        ))),
    }
}

fn read_hdf5_array_as_f64<T>(dataset: &Dataset, context: &str) -> Result<Vec<f64>>
where
    T: H5Type + IntoF64,
{
    let array = dataset.read_array::<T>().map_err(|error| {
        Error::InvalidRecord(format!("MATLAB read error for {context}: {error}"))
    })?;
    let values = array
        .as_slice_memory_order()
        .ok_or_else(|| Error::InvalidRecord(format!("MATLAB {context} array is not contiguous")))?;
    values.iter().cloned().map(IntoF64::into_f64).collect()
}
