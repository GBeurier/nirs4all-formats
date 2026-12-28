//! The arrays of a NumPy or MATLAB file: names, shapes and values. They are not spectra: nothing
//! says which one holds samples, an axis or a target.

use std::path::Path;

/// The kind of file, by its extension.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArrayFormat {
    Npy,
    Npz,
    Mat,
}

impl ArrayFormat {
    /// The kind of array file that `name` ends with, or `None` for another file.
    pub fn of(name: &Path) -> Option<Self> {
        let extension = name.extension()?.to_str()?.to_ascii_lowercase();
        match extension.as_str() {
            "npy" => Some(Self::Npy),
            "npz" => Some(Self::Npz),
            "mat" => Some(Self::Mat),
            _ => None,
        }
    }
}

/// What the file stores: numbers without decimals keep their nature.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NumberKind {
    Boolean,
    Integer,
    Float,
}

/// Each value of the file, exact, row by row: the last index changes first.
#[derive(Clone, Debug, PartialEq)]
pub struct ArrayNumbers {
    pub kind: NumberKind,
    /// Bytes per number in the NumPy file, before widening.
    pub item_size: Option<usize>,
    pub values: Vec<f64>,
}

/// What an array holds.
#[derive(Clone, Debug, PartialEq)]
pub enum ArrayValues {
    Numbers(ArrayNumbers),
    /// Each text of the file, row by row.
    Texts(Vec<String>),
}

/// One array. A `.npy` file gives it no name.
#[derive(Clone, Debug, PartialEq)]
pub struct FileArray {
    pub name: String,
    pub shape: Vec<usize>,
    /// The numbers or the texts, or why this array is not read.
    pub values: Result<ArrayValues, String>,
}

/// The arrays of a file, in its order.
#[derive(Clone, Debug, PartialEq)]
pub struct ArrayFile {
    pub format: ArrayFormat,
    pub arrays: Vec<FileArray>,
}
