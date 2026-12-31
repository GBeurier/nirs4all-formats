//! The arrays of `.npy`, `.npz` and `.mat` files, with the decoders of the spectral readers.

use std::io::{Cursor, Read};
use std::path::Path;

use nirs4all_formats_core::{ArrayFile, ArrayFormat, Error, FileArray, Result};
use zip::ZipArchive;

use super::numpy::read_npy_array;

/// The memory of a text, without its characters.
pub(super) const TEXT_SIZE: usize = size_of::<String>();

/// Read every array of a `.npy`, `.npz` or `.mat` file (MATLAB 4, 5 to 7 and 7.3).
///
/// An array of neither numbers nor texts, as complex numbers, has the reason in place of its values,
/// and does not stop the others. `max_decoded_bytes` is the most memory that the values can take:
/// the caller decides it, since a compressed file can hold much more than its size.
///
/// # Errors
/// When the file is damaged, is no such file, or needs more than `max_decoded_bytes`. MATLAB
/// files need the feature `mat-arrays`.
pub fn read_arrays(name: &Path, bytes: &[u8], max_decoded_bytes: u64) -> Result<ArrayFile> {
    let format = ArrayFormat::of(name).ok_or_else(|| Error::UnsupportedFormat {
        path: name.to_path_buf(),
    })?;
    let mut allowance = Allowance {
        maximum: max_decoded_bytes,
        left: max_decoded_bytes,
    };
    let arrays = match format {
        ArrayFormat::Npy => vec![read_npy_array(String::new(), bytes, &mut allowance)?],
        ArrayFormat::Npz => npz_arrays(bytes, &mut allowance)?,
        #[cfg(feature = "mat-arrays")]
        ArrayFormat::Mat => super::matlab_arrays::mat_arrays(bytes, &mut allowance)?,
        #[cfg(not(feature = "mat-arrays"))]
        ArrayFormat::Mat => {
            return Err(Error::InvalidRecord(
                "this build does not read MATLAB files (the feature 'mat-arrays' is off)".into(),
            ))
        }
    };
    Ok(ArrayFile { format, arrays })
}

/// Decode a MAT v5 file with an independently verified digest for a complete
/// matrix whose zlib stream ends before its trailer. The digest covers the
/// entire expanded miMATRIX element, including its tag. All other elements
/// still require normal zlib integrity. Use [`read_arrays`] for ordinary files.
///
/// # Errors
/// Refuses missing or duplicate matches, damaged content, an incomplete
/// matrix or an exceeded host allowance. No bytes are synthesized.
#[cfg(feature = "mat-arrays")]
pub fn read_pinned_mat5(
    bytes: &[u8],
    max_decoded_bytes: u64,
    matrix_sha256: [u8; 32],
) -> Result<ArrayFile> {
    let mut allowance = Allowance {
        maximum: max_decoded_bytes,
        left: max_decoded_bytes,
    };
    let arrays = super::matlab_arrays::mat5_arrays(bytes, &mut allowance, Some(matrix_sha256))?;
    Ok(ArrayFile {
        format: ArrayFormat::Mat,
        arrays,
    })
}

fn npz_arrays(bytes: &[u8], allowance: &mut Allowance) -> Result<Vec<FileArray>> {
    let failed = |error: &dyn std::fmt::Display| {
        Error::InvalidRecord(format!("NumPy NPZ ZIP container error: {error}"))
    };
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|error| failed(&error))?;
    let mut arrays = Vec::with_capacity(archive.len());
    for index in 0..archive.len() {
        let member = archive.by_index(index).map_err(|error| failed(&error))?;
        let name = member.name().map_err(|error| failed(&error))?.into_owned();
        if name.ends_with('/') {
            continue;
        }
        // NumPy names an array after its member, without the extension.
        let Some(name) = name.strip_suffix(".npy") else {
            arrays.push(FileArray {
                name,
                shape: Vec::new(),
                values: Err("it is no NumPy array".to_string()),
            });
            continue;
        };
        let content = allowance.read(member)?;
        arrays.push(read_npy_array(name.to_string(), &content, allowance)?);
    }
    Ok(arrays)
}

/// What is left of the memory that the caller gives to the values of a file.
#[derive(Clone)]
pub(super) struct Allowance {
    maximum: u64,
    left: u64,
}

impl Allowance {
    fn exceeded(&self) -> Error {
        Error::InvalidRecord(format!(
            "load limit exceeded: decoded array bytes (maximum {}); raise host limits explicitly for trusted larger inputs",
            self.maximum
        ))
    }

    /// Take the memory of the values of an array, of `size` bytes each, before they are read.
    pub(super) fn take(&mut self, shape: &[usize], size: usize) -> Result<()> {
        let values = shape
            .iter()
            .try_fold(size as u64, |size, length| size.checked_mul(*length as u64));
        self.left = values
            .and_then(|size| self.left.checked_sub(size))
            .ok_or_else(|| self.exceeded())?;
        Ok(())
    }

    /// Decompress an array, up to the memory that is left. Its values then take their own.
    pub(super) fn read(&self, content: impl Read) -> Result<Vec<u8>> {
        self.read_checked(content, |_| false)
    }

    pub(super) fn read_checked(
        &self,
        content: impl Read,
        accept_eof: impl FnOnce(&[u8]) -> bool,
    ) -> Result<Vec<u8>> {
        // The header of an array of no values also needs some bytes.
        let most = self.left.saturating_add(64 * 1024);
        let mut bytes = Vec::new();
        let result = content.take(most.saturating_add(1)).read_to_end(&mut bytes);
        if let Err(error) = result {
            if error.kind() != std::io::ErrorKind::UnexpectedEof || !accept_eof(&bytes) {
                return Err(Error::InvalidRecord(format!(
                    "array decompression error: {error}"
                )));
            }
        }
        if bytes.len() as u64 > most {
            return Err(self.exceeded());
        }
        Ok(bytes)
    }
}

/// Put values that are stored column by column, as in Fortran and MATLAB, row by row.
pub(super) fn row_by_row<T: Clone>(values: Vec<T>, shape: &[usize]) -> Vec<T> {
    if values.is_empty() || shape.iter().filter(|length| **length > 1).count() < 2 {
        return values;
    }
    let mut steps = vec![1; shape.len()];
    for axis in 1..shape.len() {
        steps[axis] = steps[axis - 1] * shape[axis - 1];
    }
    let (mut index, mut place) = (vec![0; shape.len()], 0);
    let mut rows = Vec::with_capacity(values.len());
    while rows.len() < values.len() {
        rows.push(values[place].clone());
        for axis in (0..shape.len()).rev() {
            index[axis] += 1;
            place += steps[axis];
            if index[axis] < shape[axis] {
                break;
            }
            place -= steps[axis] * shape[axis];
            index[axis] = 0;
        }
    }
    rows
}

/// The text of an error, for one array of a file.
pub(super) fn reason(error: Error) -> String {
    match error {
        Error::InvalidRecord(reason) => reason,
        other => other.to_string(),
    }
}
