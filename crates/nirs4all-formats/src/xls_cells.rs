//! Typed BIFF worksheet values for explicitly selected legacy workbooks.
use crate::{Error, Result};
use calamine::{Data, Reader, Xls};
use std::fmt;
use std::io::Cursor;

/// Physical value stored in an Excel binary workbook.
#[derive(Clone, Debug, PartialEq)]
pub enum XlsCell {
    Empty,
    Text(String),
    Number(f64),
    /// Excel serial under the workbook's own epoch.
    DateTime(f64),
    Duration(f64),
    Bool(bool),
    Error(String),
}

impl fmt::Display for XlsCell {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(v) | Self::Error(v) => f.write_str(v),
            Self::Empty => Ok(()),
            Self::Number(v) | Self::DateTime(v) | Self::Duration(v) => v.fmt(f),
            Self::Bool(v) => v.fmt(f),
        }
    }
}

/// A rectangular A1-anchored sheet, retaining empty leading rows and cells.
#[derive(Debug)]
pub struct XlsSheet {
    pub name: String,
    pub rows: Vec<Vec<XlsCell>>,
    pub epoch_1904: bool,
}

fn invalid(e: impl fmt::Display) -> Error {
    Error::InvalidRecord(format!("Excel BIFF: {e}"))
}

fn cell(value: &Data) -> XlsCell {
    match value {
        Data::Int(v) => XlsCell::Number(*v as f64),
        Data::Float(v) => XlsCell::Number(*v),
        Data::String(v) | Data::DateTimeIso(v) | Data::DurationIso(v) => XlsCell::Text(v.clone()),
        Data::Bool(v) => XlsCell::Bool(*v),
        Data::DateTime(v) if v.is_duration() => XlsCell::Duration(v.as_f64()),
        Data::DateTime(v) => XlsCell::DateTime(v.as_f64()),
        Data::Error(e) => XlsCell::Error(e.to_string()),
        Data::Empty => XlsCell::Empty,
    }
}

/// Decode the stored values of a BIFF workbook. Formulas are not executed.
pub fn read_xls_sheets(data: &[u8]) -> Result<Vec<XlsSheet>> {
    let mut book = Xls::new(Cursor::new(data)).map_err(invalid)?;
    let epoch_1904 = book.has_1904_epoch();
    let mut sheets = Vec::new();
    for name in book.sheet_names() {
        let range = book.worksheet_range(&name).map_err(invalid)?;
        let mut rows = Vec::new();
        if let Some((r, c)) = range.end() {
            let width = c as usize + 1;
            let height = r as usize + 1;
            rows = vec![vec![XlsCell::Empty; width]; height];
            for (i, j, v) in range.used_cells() {
                let (top, left) = range.start().unwrap();
                rows[top as usize + i][left as usize + j] = cell(v);
            }
        }
        sheets.push(XlsSheet {
            name,
            rows,
            epoch_1904,
        });
    }
    Ok(sheets)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuses_non_biff_and_retains_textual_identifiers() {
        assert!(read_xls_sheets(b"csv,bytes\n1,2").is_err());
        assert_eq!(cell(&Data::String("0007".into())).to_string(), "0007");
        assert_eq!(cell(&Data::Empty), XlsCell::Empty);
        assert_eq!(cell(&Data::Float(1.25)), XlsCell::Number(1.25));
    }
}
