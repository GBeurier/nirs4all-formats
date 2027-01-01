//! Read-only access to data matrices in Unscrambler binary projects.

use std::io::{Cursor, Read};

use nirs4all_formats_core::{Error, Result};
use quick_xml::{
    events::{BytesStart, Event},
    Reader, XmlVersion,
};
use zip::ZipArchive;

/// One float32 data matrix and its source labels.
#[derive(Debug, Clone, PartialEq)]
pub struct UnsbMatrix {
    /// Identifier used in the paired `_data/<id>.xml` and `_data/<id>.bin` members.
    pub dataset_id: String,
    pub rows: usize,
    pub columns: usize,
    pub sample_codes: Vec<String>,
    pub headers: Vec<String>,
    /// Raw binary32 values in row-major order. Missing codes from other
    /// Unscrambler layouts are not inferred for this project format.
    pub values: Vec<f32>,
}

/// Read a data matrix by its project dataset ID.
///
/// `max_decoded_bytes` bounds the cumulative uncompressed size of the two source
/// members read. Only the float32 values at the declared data offset are exposed.
pub fn read_unsb_matrix(
    bytes: &[u8],
    dataset_id: &str,
    max_decoded_bytes: u64,
) -> Result<UnsbMatrix> {
    if dataset_id.is_empty()
        || dataset_id == "."
        || dataset_id == ".."
        || dataset_id.contains(['/', '\\'])
    {
        return Err(invalid("invalid matrix dataset ID"));
    }
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(invalid)?;
    let xml_name = format!("_data/{dataset_id}.xml");
    let bin_name = format!("_data/{dataset_id}.bin");
    let mut metadata = None;
    let mut data = None;
    for index in 0..archive.len() {
        let member = archive.by_index_raw(index).map_err(invalid)?;
        let slot = if member.name().map_err(invalid)? == xml_name {
            &mut metadata
        } else if member.name().map_err(invalid)? == bin_name {
            &mut data
        } else {
            continue;
        };
        if slot.replace(index).is_some() {
            return Err(invalid(format!(
                "duplicate matrix member {}",
                member.name().map_err(invalid)?
            )));
        }
    }

    let (Some(metadata), Some(data)) = (metadata, data) else {
        return Err(invalid(format!(
            "missing data members for matrix {dataset_id}"
        )));
    };
    let mut remaining = max_decoded_bytes;
    let metadata = read_member(&mut archive, metadata, &mut remaining)?;
    let metadata = read_labels(&metadata, dataset_id, &bin_name)?;
    let (rows, columns, offset, [sample_codes, headers]) = metadata;
    let end = rows
        .checked_mul(columns)
        .and_then(|values| values.checked_mul(std::mem::size_of::<f32>()))
        .and_then(|bytes| offset.checked_add(bytes))
        .ok_or_else(|| invalid("matrix dimensions or offset overflow"))?;
    let raw = read_member(&mut archive, data, &mut remaining)?;
    let raw = raw
        .get(offset..end)
        .ok_or_else(|| invalid("truncated matrix payload"))?;
    let values = raw
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&value| f32::from_le_bytes(value))
        .collect();
    Ok(UnsbMatrix {
        dataset_id: dataset_id.to_owned(),
        rows,
        columns,
        sample_codes,
        headers,
        values,
    })
}

fn read_member(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    index: usize,
    remaining: &mut u64,
) -> Result<Vec<u8>> {
    let member = archive.by_index(index).map_err(invalid)?;
    let name = member.name().map_err(invalid)?.into_owned();
    let size = member.size();
    if size > *remaining {
        return Err(invalid(format!(
            "{name} exceeds the decoded-byte allowance"
        )));
    }
    let mut bytes = Vec::new();
    member
        .take(size.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(invalid)?;
    if bytes.len() as u64 != size {
        return Err(invalid(format!(
            "{name} decoded length differs from ZIP metadata"
        )));
    }
    *remaining -= size;
    Ok(bytes)
}

type MatrixLabels = (usize, usize, usize, [Vec<String>; 2]);

fn attr(tag: &BytesStart<'_>, name: &str) -> Result<String> {
    tag.try_get_attribute(name)
        .map_err(invalid)?
        .ok_or_else(|| invalid(format!("missing {name} attribute")))?
        .normalized_value(XmlVersion::Implicit1_0)
        .map(|value| value.into_owned())
        .map_err(invalid)
}

fn read_labels(bytes: &[u8], dataset_id: &str, bin_name: &str) -> Result<MatrixLabels> {
    let mut reader = Reader::from_reader(bytes);
    let mut depth = 0usize;
    let mut root_seen = false;
    let mut dimensions = None;
    let mut offset = None;
    let mut header_group = false;
    let mut header_group_seen = false;
    let mut labels: Vec<String> = Vec::new();
    let mut in_label = false;
    loop {
        let event = reader.read_event().map_err(invalid)?;
        match event {
            Event::Start(ref tag) | Event::Empty(ref tag) => {
                let name = tag.local_name();
                let empty = matches!(event, Event::Empty(_));
                match depth {
                    0 => {
                        if root_seen {
                            return Err(invalid("multiple XML roots"));
                        }
                        root_seen = true;
                        if name.as_ref() != "matrix" || attr(tag, "id")? != dataset_id {
                            return Err(invalid("matrix XML does not match the dataset ID"));
                        }
                        if attr(tag, "dtype")? != "0" {
                            return Err(invalid("unsupported matrix data type"));
                        }
                        dimensions = Some(attr(tag, "size")?);
                    }
                    1 if name.as_ref() == "data" => {
                        if offset.is_some() || attr(tag, "path")?.replace('\\', "/") != bin_name {
                            return Err(invalid("matrix XML has an unexpected data member"));
                        }
                        offset = Some(attr(tag, "offset")?.parse::<usize>().map_err(invalid)?);
                    }
                    1 if name.as_ref() == "headers" => {
                        if header_group_seen {
                            return Err(invalid("duplicate headers element"));
                        }
                        header_group_seen = true;
                        header_group = !empty;
                    }
                    2 if header_group && name.as_ref() == "v" => {
                        if attr(tag, "htype")? != labels.len().to_string() {
                            return Err(invalid("unsupported matrix header order or type"));
                        }
                        labels.push(String::new());
                        in_label = !empty;
                    }
                    _ if in_label => return Err(invalid("nested label markup")),
                    _ => {}
                }
                depth += usize::from(!empty);
            }
            Event::End(_) => {
                depth = depth
                    .checked_sub(1)
                    .ok_or_else(|| invalid("unmatched XML end tag"))?;
                if depth == 2 {
                    in_label = false;
                } else if depth == 1 {
                    header_group = false;
                }
            }
            Event::Text(content) if in_label => {
                labels
                    .last_mut()
                    .unwrap()
                    .push_str(&content.xml10_content());
            }
            Event::CData(content) if in_label => {
                labels
                    .last_mut()
                    .unwrap()
                    .push_str(&content.xml10_content());
            }
            Event::GeneralRef(reference) if in_label => {
                let value = match reference.resolve_char_ref().map_err(invalid)? {
                    Some(value) => value,
                    None => match reference.as_ref() {
                        "amp" => '&',
                        "lt" => '<',
                        "gt" => '>',
                        "apos" => '\'',
                        "quot" => '"',
                        _ => return Err(invalid("unknown XML label entity")),
                    },
                };
                labels.last_mut().unwrap().push(value);
            }
            Event::DocType(_) => return Err(invalid("XML document types are unsupported")),
            Event::Eof => break,
            _ => {}
        }
    }
    if !root_seen || depth != 0 || !header_group_seen {
        return Err(invalid("incomplete matrix XML"));
    }
    let (rows, columns) = dimensions
        .as_deref()
        .and_then(|size| size.split_once(','))
        .ok_or_else(|| invalid("missing row and column dimensions"))?;
    let rows = rows.trim().parse::<usize>().map_err(invalid)?;
    let columns = columns.trim().parse::<usize>().map_err(invalid)?;
    let [sample_codes, headers]: [String; 2] = labels
        .try_into()
        .map_err(|_| invalid("expected one sample-code vector and one header vector"))?;
    Ok((
        rows,
        columns,
        offset.ok_or_else(|| invalid("missing matrix data offset"))?,
        [
            split_labels(&sample_codes, rows)?,
            split_labels(&headers, columns)?,
        ],
    ))
}

fn split_labels(text: &str, dimension: usize) -> Result<Vec<String>> {
    if dimension == 0 && text.is_empty() {
        return Ok(Vec::new());
    }
    let labels: Vec<_> = text.split('\t').map(str::to_owned).collect();
    if labels.len() != dimension {
        return Err(invalid(format!(
            "expected {dimension} labels, found {}",
            labels.len()
        )));
    }
    Ok(labels)
}

fn invalid(error: impl std::fmt::Display) -> Error {
    Error::InvalidRecord(format!("Unscrambler project: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::{SimpleFileOptions, ZipWriter};

    fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, contents) in entries {
            archive
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();
            archive.write_all(contents).unwrap();
        }
        archive.finish().unwrap().into_inner()
    }

    const MATRIX_XML: &[u8] = b"<matrix id=\"1\" size=\"1,2\" dtype=\"0\">\
        <data path=\"_data\\1.bin\" offset=\"2\" />\
        <headers><v htype=\"0\">row&amp;1</v><v htype=\"1\">name&#x9;42.5</v></headers>\
        </matrix>";

    #[test]
    fn reads_source_labels_and_exact_float32_values() {
        let mut values = vec![1, 2];
        values.extend(
            [0x80000000u32, 0x7fc00042]
                .into_iter()
                .flat_map(u32::to_le_bytes),
        );
        values.extend([3, 4]);
        let bytes = zip(&[
            ("_data/1.bin", &values),
            ("_data/1.xml", MATRIX_XML),
            ("_data/12.xml", b"unread matrix"),
            ("_data/12.bin", &[0; 8]),
            ("project.xml", b"unread project member"),
        ]);
        let matrix = read_unsb_matrix(&bytes, "1", 1024).unwrap();
        assert_eq!(matrix.dataset_id, "1");
        assert_eq!((matrix.rows, matrix.columns), (1, 2));
        assert_eq!(matrix.sample_codes, ["row&1"]);
        assert_eq!(matrix.headers, ["name", "42.5"]);
        assert_eq!(matrix.values[0].to_bits(), 0x80000000);
        assert_eq!(matrix.values[1].to_bits(), 0x7fc00042);
    }

    #[test]
    fn does_not_infer_missing_codes_from_other_unscrambler_layouts() {
        let mut data = vec![0, 0];
        data.extend(
            [-9.973e23_f32, 0.125]
                .into_iter()
                .flat_map(f32::to_le_bytes),
        );
        let bytes = zip(&[("_data/1.bin", &data), ("_data/1.xml", MATRIX_XML)]);
        assert_eq!(
            read_unsb_matrix(&bytes, "1", 1024).unwrap().values,
            [-9.973e23_f32, 0.125]
        );
    }

    #[test]
    fn rejects_truncated_matrices_and_exhausted_allowance() {
        let truncated = zip(&[("_data/1.xml", MATRIX_XML), ("_data/1.bin", &[0; 9])]);
        assert!(read_unsb_matrix(&truncated, "1", 1024).is_err());
        let complete = zip(&[("_data/1.xml", MATRIX_XML), ("_data/1.bin", &[0; 10])]);
        assert!(read_unsb_matrix(&complete, "1", MATRIX_XML.len() as u64 + 9).is_err());
    }

    #[test]
    fn rejects_label_cardinality_mismatch() {
        let invalid = String::from_utf8_lossy(MATRIX_XML).replace("name&#x9;42.5", "one");
        let bytes = zip(&[
            ("_data/1.xml", invalid.as_bytes()),
            ("_data/1.bin", &[0; 10]),
        ]);
        assert!(read_unsb_matrix(&bytes, "1", 1024).is_err());
    }
}
