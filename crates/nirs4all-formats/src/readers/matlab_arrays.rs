//! The numeric arrays of a `.mat` file, whatever their meaning: MATLAB 4, 5 to 7 and 7.3.

use std::sync::Arc;

use flate2::read::ZlibDecoder;
use hdf5_reader::{Dataset, Datatype};
use nirs4all_formats_core::{ArrayNumbers, Error, FileArray, NumberKind, Result};

use super::arrays::{reason, row_by_row, Allowance};
use super::hdf5_helpers::open_hdf5;
use super::matlab::{
    each_mat5_matrix, mat5_ascii, mat5_content, mat5_i32, mat5_numeric_values,
    read_hdf5_numeric_vec, read_mat5_dims, read_mat5_flags, read_mat5_name, read_mat5_subelement,
    Mat5DataType, Mat5Endian, HDF5_MAGIC, MAT5_COMPLEX,
};
use crate::sidecars::NoSidecars;

const COMPLEX: &str = "it holds complex numbers";
const TEXT: &str = "it holds text, not numbers";
const SPARSE: &str = "it is a sparse matrix: save it with full()";

pub(super) fn mat_arrays(bytes: &[u8], allowance: &mut Allowance) -> Result<Vec<FileArray>> {
    if let Some(start) = hdf5_start(bytes) {
        return mat73_arrays(&bytes[start..], allowance);
    }
    // MATLAB 4 has no header: the type of its first array, below 5000, leaves a zero byte.
    if bytes.iter().take(4).any(|byte| *byte == 0) {
        return mat4_arrays(bytes, allowance);
    }
    mat5_arrays(bytes, allowance)
}

/// Where the HDF5 content of a MATLAB 7.3 file starts: MATLAB writes its own header before it.
fn hdf5_start(bytes: &[u8]) -> Option<usize> {
    let doubled = std::iter::successors(Some(512_usize), |start| start.checked_mul(2));
    std::iter::once(0)
        .chain(doubled)
        .take_while(|start| *start < bytes.len())
        .find(|start| bytes[*start..].starts_with(HDF5_MAGIC))
}

/// The numbers of an array that the file stores column by column.
fn numbers(kind: NumberKind, values: Vec<f64>, shape: &[usize]) -> Result<ArrayNumbers> {
    if Some(values.len())
        != shape
            .iter()
            .try_fold(1_usize, |all, one| all.checked_mul(*one))
    {
        return Err(Error::InvalidRecord(format!(
            "MATLAB array of shape {shape:?} has {} numbers",
            values.len()
        )));
    }
    let values = row_by_row(values, shape);
    Ok(ArrayNumbers { kind, values })
}

fn kind_of(stored: Mat5DataType) -> NumberKind {
    match stored {
        Mat5DataType::Single | Mat5DataType::Double => NumberKind::Float,
        _ => NumberKind::Integer,
    }
}

fn mat5_arrays(bytes: &[u8], allowance: &mut Allowance) -> Result<Vec<FileArray>> {
    let (endian, content) = mat5_content(bytes)?;
    // Each decompressed array is bounded by the whole allowance: its numbers then take their part.
    let whole = allowance.clone();
    let inflate = |data: &[u8]| whole.read(ZlibDecoder::new(data));
    let mut arrays = Vec::new();
    each_mat5_matrix(content, endian, &inflate, &mut |data| {
        let array = mat5_array(data, endian, allowance)?;
        // MATLAB keeps what its objects need in an array without a name.
        if !array.name.is_empty() {
            arrays.push(array);
        }
        Ok(())
    })?;
    Ok(arrays)
}

fn mat5_array(bytes: &[u8], endian: Mat5Endian, allowance: &mut Allowance) -> Result<FileArray> {
    const OPAQUE: u32 = 17;
    let mut cursor = 0;
    let flags = read_mat5_flags(bytes, &mut cursor, endian)?;
    let class = flags & 0xff;
    let shape = match class {
        OPAQUE => Vec::new(),
        _ => read_mat5_dims(bytes, &mut cursor, endian)?,
    };
    let name = read_mat5_name(bytes, &mut cursor, endian)?;
    let refused = match class {
        1 => Some("it is a cell array"),
        2 => Some("it is a structure"),
        4 => Some(TEXT),
        5 => Some(SPARSE),
        6..=15 if flags & MAT5_COMPLEX != 0 => Some(COMPLEX),
        6..=15 => None,
        _ => Some("it is an object or a function"),
    };
    let numbers = match refused {
        Some(reason) => Err(reason.to_string()),
        None => {
            allowance.take(&shape)?;
            read_mat5_subelement(bytes, &mut cursor, endian)
                .and_then(|(tag, data)| {
                    let values = mat5_numeric_values(tag.data_type, data, endian)?;
                    numbers(kind_of(tag.data_type), values, &shape)
                })
                .map_err(reason)
        }
    };
    Ok(FileArray {
        name,
        shape,
        numbers,
    })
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
        let shape = vec![rows, columns];
        let refused = match kind % 10 {
            0 if complex => Some(COMPLEX),
            0 => None,
            1 => Some(TEXT),
            2 => Some(SPARSE),
            _ => return Err(damaged()),
        };
        let numbers = match refused {
            Some(reason) => Err(reason.to_string()),
            None => {
                allowance.take(&shape)?;
                mat5_numeric_values(stored, content, endian)
                    .and_then(|values| numbers(kind_of(stored), values, &shape))
                    .map_err(reason)
            }
        };
        arrays.push(FileArray {
            name: mat5_ascii(&rest[20..start])?,
            shape,
            numbers,
        });
        rest = &rest[end..];
    }
    Ok(arrays)
}

fn mat73_arrays(bytes: &[u8], allowance: &mut Allowance) -> Result<Vec<FileArray>> {
    let failed =
        |error: hdf5_reader::error::Error| Error::InvalidRecord(format!("MATLAB 7.3: {error}"));
    let file = open_hdf5(bytes.to_vec(), Arc::new(NoSidecars), "MATLAB 7.3")?;
    let root = file.root_group().map_err(failed)?;
    let (groups, datasets) = root.members().map_err(failed)?;
    // MATLAB keeps the content of its cells and objects in `#refs#` and `#subsystem#`.
    let own = |name: &str| name.starts_with('#');
    let mut arrays = Vec::new();
    for dataset in datasets.iter().filter(|dataset| !own(dataset.name())) {
        arrays.push(mat73_array(dataset, allowance)?);
    }
    for group in groups.iter().filter(|group| !own(group.name())) {
        let sparse = group.attribute("MATLAB_sparse").is_ok();
        let reason = if sparse { SPARSE } else { "it is a structure" };
        arrays.push(FileArray {
            name: group.name().to_string(),
            shape: Vec::new(),
            numbers: Err(reason.to_string()),
        });
    }
    Ok(arrays)
}

fn mat73_array(dataset: &Dataset, allowance: &mut Allowance) -> Result<FileArray> {
    let name = dataset.name().to_string();
    let class = dataset.attribute("MATLAB_class").ok();
    let class = class.and_then(|class| class.read_string().ok());
    let refused = match (class.as_deref(), dataset.dtype()) {
        (Some("char"), _) => Some(TEXT.to_string()),
        (Some("cell"), _) => Some("it is a cell array".to_string()),
        (Some("struct"), _) => Some("it is a structure".to_string()),
        (_, Datatype::Compound { .. }) => Some(COMPLEX.to_string()),
        (_, Datatype::FloatingPoint { .. } | Datatype::FixedPoint { .. }) => None,
        _ => Some("it holds no numbers".to_string()),
    };
    let mut shape = Vec::new();
    // HDF5 changes the last index first and MATLAB the first one: the lengths are in reverse.
    for length in dataset.shape().iter().rev() {
        shape.push(
            usize::try_from(*length).map_err(|_| {
                Error::InvalidRecord(format!("MATLAB 7.3 array {name} is too large"))
            })?,
        );
    }
    // An empty array stores its lengths, as whole numbers, whatever its class.
    let kind = match (class.as_deref(), dataset.dtype()) {
        (Some("double" | "single"), _) | (_, Datatype::FloatingPoint { .. }) => NumberKind::Float,
        _ => NumberKind::Integer,
    };
    let numbers = match refused {
        Some(reason) => Err(reason),
        None => {
            allowance.take(&shape)?;
            let read = read_hdf5_numeric_vec(dataset, &name);
            if dataset.attribute("MATLAB_empty").is_ok() {
                shape = read?.into_iter().map(|length| length as usize).collect();
                Ok(ArrayNumbers {
                    kind,
                    values: Vec::new(),
                })
            } else {
                read.and_then(|values| numbers(kind, values, &shape))
                    .map_err(reason)
            }
        }
    };
    Ok(FileArray {
        name,
        shape,
        numbers,
    })
}
