//! Typed BIFF worksheet values for explicitly selected legacy workbooks.
use crate::{Error, Result};
use calamine::{Data, Range, Reader, Xls};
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

fn anchored_rows(range: &Range<Data>) -> Result<Vec<Vec<XlsCell>>> {
    let Some((bottom, right)) = range.end() else {
        return Ok(Vec::new());
    };
    // BIFF sheets have at most 65,536 rows and 256 columns. Calamine's
    // range-width limit alone cannot detect an isolated out-of-range cell.
    if bottom >= 65_536 || right >= 256 {
        return Err(invalid("cell position exceeds the BIFF sheet dimensions"));
    }
    let width = right as usize + 1;
    let height = bottom as usize + 1;
    let (top, left) = range.start().unwrap();
    let mut rows = vec![vec![XlsCell::Empty; width]; height];
    for (i, j, v) in range.used_cells() {
        rows[top as usize + i][left as usize + j] = cell(v);
    }
    Ok(rows)
}

/// Decode the stored values of a BIFF workbook. Formulas are not executed.
pub fn read_xls_sheets(data: &[u8]) -> Result<Vec<XlsSheet>> {
    let mut book = Xls::new(Cursor::new(data)).map_err(invalid)?;
    let epoch_1904 = book.has_1904_epoch();
    let mut sheets = Vec::new();
    for name in book.sheet_names() {
        let range = book.worksheet_range(&name).map_err(invalid)?;
        sheets.push(XlsSheet {
            name,
            rows: anchored_rows(&range)?,
            epoch_1904,
        });
    }
    Ok(sheets)
}

#[cfg(test)]
mod tests {
    use super::*;
    use calamine::{Cell, ExcelDateTime, ExcelDateTimeType};
    #[test]
    fn refuses_non_biff_and_retains_textual_identifiers() {
        assert!(read_xls_sheets(b"csv,bytes\n1,2").is_err());
        assert_eq!(cell(&Data::String("0007".into())).to_string(), "0007");
        assert_eq!(cell(&Data::Empty), XlsCell::Empty);
        assert_eq!(cell(&Data::Float(1.25)), XlsCell::Number(1.25));
    }

    #[test]
    fn preserves_leading_cells_and_1904_date_serial() {
        let range = Range::from_sparse(vec![
            Cell::new((2, 1), Data::String("0007".into())),
            Cell::new(
                (2, 3),
                Data::DateTime(ExcelDateTime::new(1.5, ExcelDateTimeType::DateTime, true)),
            ),
        ])
        .unwrap();
        assert_eq!(
            anchored_rows(&range).unwrap(),
            [
                vec![XlsCell::Empty; 4],
                vec![XlsCell::Empty; 4],
                vec![
                    XlsCell::Empty,
                    XlsCell::Text("0007".into()),
                    XlsCell::Empty,
                    XlsCell::DateTime(1.5)
                ],
            ]
        );
    }

    #[test]
    fn refuses_out_of_bounds_sparse_cells_before_anchoring() {
        let range =
            Range::from_sparse(vec![Cell::new((40_000, 30_000), Data::Float(1.0))]).unwrap();
        assert!(anchored_rows(&range)
            .unwrap_err()
            .to_string()
            .contains("BIFF sheet dimensions"));
    }
}
