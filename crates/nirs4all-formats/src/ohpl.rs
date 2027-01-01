//! Native reading of the three named matrix workspaces published by OHPL.

use std::io::{Cursor, Write};

use nirs4all_formats_core::{Error, Result};
use rds2rust::{ParseConfig, RObject, VectorData};

const XZ: &[u8] = b"\xfd7zXZ\x00";
const RDX2: &[u8] = b"RDX2\nX\n";

/// An aligned spectrum and reference matrix from an original OHPL workspace.
///
/// The spectrum and reference buffers are both in row-major order. `partition`
/// is the suffix of the published matrix names for Beer, and empty for Soil and Wheat.
#[derive(Debug)]
pub struct OhplBlock {
    pub partition: &'static str,
    pub rows: usize,
    pub bands: usize,
    pub references: usize,
    pub spectra: Vec<f64>,
    pub targets: Vec<f64>,
}

/// Read a named OHPL workspace in RDX2/XDR form, with optional XZ compression.
/// The caller sets a limit on the expanded workspace byte count.
pub fn read_ohpl_workspace(
    name: &str,
    bytes: &[u8],
    max_decoded_bytes: usize,
) -> Result<Vec<OhplBlock>> {
    let fields: &[(&str, &str, &str)] = match name {
        "beer" => &[("train", "xtrain", "ytrain"), ("test", "xtest", "ytest")],
        "soil" => &[("", "x", "som")],
        "wheat" => &[("", "x", "protein")],
        _ => return Err(invalid(format!("Unknown OHPL workspace {name:?}"))),
    };
    let mut expanded = BoundedBuffer {
        bytes: Vec::new(),
        max: max_decoded_bytes,
    };
    let decoded = if bytes.starts_with(XZ) {
        lzma_rs::xz_decompress(&mut Cursor::new(bytes), &mut expanded).map_err(invalid)?;
        &expanded.bytes[..]
    } else {
        if bytes.len() > max_decoded_bytes {
            return Err(invalid("OHPL workspace exceeds the decoded-byte allowance"));
        }
        bytes
    };

    let stream = decoded
        .strip_prefix(RDX2)
        .filter(|header| header.starts_with(&[0, 0, 0, 2]))
        .ok_or_else(|| invalid("Expected an RDX2/XDR workspace"))?;
    // rds2rust expects the XDR marker alongside the serialization version.
    let payload = &decoded[decoded.len() - stream.len() - 2..];
    let parser =
        rds2rust::read_rds_with_config(payload, ParseConfig::large_data()).map_err(invalid)?;
    let document = parser.object.into_concrete_deep();
    let RObject::Pairlist(bindings) = &document else {
        return Err(invalid("Expected an OHPL workspace pairlist"));
    };
    let mut matches = bindings
        .iter()
        .filter(|binding| binding.tag.as_deref() == Some(name));
    let binding = matches
        .next()
        .ok_or_else(|| invalid(format!("Missing OHPL binding {name:?}")))?;
    if matches.next().is_some() {
        return Err(invalid(format!("Duplicate OHPL binding {name:?}")));
    }
    let RObject::WithAttributes { object, attributes } = &binding.value else {
        return Err(invalid("Expected an attributed OHPL list"));
    };
    let (RObject::List(items), Some(RObject::Character(VectorData::Owned(names)))) =
        (object.as_ref(), attributes.get("names"))
    else {
        return Err(invalid("Expected a named OHPL list"));
    };
    if names.len() != items.len() {
        return Err(invalid("OHPL list names do not cover the list"));
    }
    let get = |field: &str| {
        let mut values = names
            .iter()
            .zip(items)
            .filter(|(name, _)| name.as_deref() == Some(field));
        let (_, value) = values
            .next()
            .ok_or_else(|| invalid(format!("Missing OHPL field {field:?}")))?;
        if values.next().is_some() {
            return Err(invalid(format!("Duplicate OHPL field {field:?}")));
        }
        matrix(value, field)
    };
    fields
        .iter()
        .map(|&(partition, x, y)| {
            let (rows, bands, spectra) = get(x)?;
            let (target_rows, references, targets) = get(y)?;
            if rows != target_rows {
                return Err(invalid(format!("Unaligned OHPL matrices {x:?} and {y:?}")));
            }
            Ok(OhplBlock {
                partition,
                rows,
                bands,
                references,
                spectra,
                targets,
            })
        })
        .collect()
}

fn invalid(error: impl std::fmt::Display) -> Error {
    Error::InvalidRecord(error.to_string())
}

fn matrix(value: &RObject, field: &str) -> Result<(usize, usize, Vec<f64>)> {
    let RObject::WithAttributes { object, attributes } = value else {
        return Err(invalid(format!(
            "Expected an attributed OHPL matrix {field:?}"
        )));
    };
    let (RObject::Real(VectorData::Owned(values)), Some(RObject::Integer(VectorData::Owned(dim)))) =
        (object.as_ref(), attributes.get("dim"))
    else {
        return Err(invalid(format!("Expected a numeric OHPL matrix {field:?}")));
    };
    let &[rows, cols] = dim.as_slice() else {
        return Err(invalid(format!(
            "Expected two OHPL dimensions in {field:?}"
        )));
    };
    if rows <= 0 || cols <= 0 {
        return Err(invalid(format!(
            "Invalid OHPL matrix dimensions in {field:?}"
        )));
    }
    let (rows, cols) = (rows as usize, cols as usize);
    if rows.checked_mul(cols) != Some(values.len()) {
        return Err(invalid(format!("Invalid OHPL matrix size in {field:?}")));
    }
    let row_major = (0..rows)
        .flat_map(|row| (0..cols).map(move |col| values[col * rows + row]))
        .collect();
    Ok((rows, cols, row_major))
}

struct BoundedBuffer {
    bytes: Vec<u8>,
    max: usize,
}

impl Write for BoundedBuffer {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if data.len() > self.max - self.bytes.len() {
            return Err(std::io::Error::other(
                "OHPL workspace exceeds the decoded-byte allowance",
            ));
        }
        self.bytes.write(data)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_limit_applies_before_rdx_parsing_even_with_compression() {
        let mut compressed = vec![];
        lzma_rs::xz_compress(&mut Cursor::new([0u8; 500]), &mut compressed).unwrap();
        for input in [compressed.as_slice(), &[0u8; 500]] {
            let error = read_ohpl_workspace("wheat", input, 100).unwrap_err();
            assert!(error.to_string().contains("allowance"), "{error}");
        }
    }
}
