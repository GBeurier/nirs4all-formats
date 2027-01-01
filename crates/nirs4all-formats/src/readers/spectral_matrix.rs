use std::collections::BTreeMap;
use std::path::Path;

use nirs4all_formats_core::{Confidence, Error, FormatProbe, Result, SignalType, SourceFile};
use serde_json::{json, Value};

use crate::readers::csv_like::{flag_gaps, spectral_values, SkippedRows};
use crate::readers::foss_winisi::ZERO_CONSTITUENTS_WARNING;
use crate::readers::spectral_table::matrix_axis;
use crate::readers::util::{
    data_fields, detect_delimiter, normalize_key, parse_number, read_bytes, single_signal_record,
    split_fields, text_lossy_from_bytes, SingleSignalSpec,
};
use crate::Reader;

pub struct SpectralMatrixReader;

impl Reader for SpectralMatrixReader {
    fn name(&self) -> &'static str {
        "nirs4all_formats::readers::spectral_matrix"
    }

    fn sniff(&self, head: &[u8], path: &Path) -> Option<FormatProbe> {
        if !is_supported_extension(path) {
            return None;
        }
        let text = String::from_utf8_lossy(head);
        find_matrix_layout(&text, true).ok().map(|_| {
            FormatProbe::new(
                "spectral-matrix",
                self.name(),
                Confidence::Likely,
                "one-spectrum-per-row matrix export detected",
            )
        })
    }

    fn read_path(&self, path: &Path) -> Result<Vec<nirs4all_formats_core::SpectralRecord>> {
        let bytes = read_bytes(path)?;
        self.read_bytes(path, &bytes)
    }

    fn read_bytes(
        &self,
        path: &Path,
        bytes: &[u8],
    ) -> Result<Vec<nirs4all_formats_core::SpectralRecord>> {
        let (text, source) = text_lossy_from_bytes(path, bytes);
        let layout = find_matrix_layout(&text, false)?;
        read_matrix_records(&text, source, self.name(), layout)
    }
}

struct MatrixLayout {
    axis: Vec<f64>,
    headers: Vec<String>,
    spectral_indices: Vec<usize>,
    data_start: usize,
    delimiter: Option<char>,
    metadata_pairs: BTreeMap<String, String>,
}

fn find_matrix_layout(text: &str, probing: bool) -> Result<MatrixLayout> {
    let lines: Vec<&str> = text.lines().collect();
    let mut metadata_pairs = BTreeMap::<String, String>::new();
    let mut axis_block: Option<Vec<f64>> = None;
    let mut saw_preamble = false;

    for (index, raw) in lines.iter().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if line.eq_ignore_ascii_case("wavelengths:") {
            axis_block = next_numeric_line(&lines, index + 1);
            saw_preamble = true;
            continue;
        }

        let parsed = detect_delimiter(raw).and_then(|delimiter| {
            let headers = split_fields(raw, delimiter).or_else(|error| {
                // The probe may end inside a quoted wavelength. Only use complete
                // columns for detection. Decoding validates the full header.
                if probing && index + 1 == lines.len() && !text.ends_with('\n') {
                    if let Some((prefix, _)) = delimiter.and_then(|d| raw.rsplit_once(d)) {
                        return split_fields(prefix, delimiter);
                    }
                }
                Err(error)
            })?;
            Ok((delimiter, headers))
        });
        let (delimiter, headers) = match parsed {
            Ok(parsed) => parsed,
            // Free preamble text need not follow the table syntax, but a
            // malformed wavelength header must not be passed over.
            Err(error) => {
                let numbers = raw
                    .split([',', ';', '\t'])
                    .filter(|field| parse_number(field).is_some())
                    .count();
                if numbers >= 10 {
                    return Err(error);
                }
                saw_preamble = true;
                collect_metadata_line(line, &mut metadata_pairs);
                continue;
            }
        };
        // Boundary tabs around the axis line add empty fields.
        if axis_block.is_some()
            && headers
                .iter()
                .all(|header| header.is_empty() || parse_number(header).is_some())
        {
            continue;
        }
        if let Some(axis) = axis_block.clone() {
            let spectral_indices = headers
                .iter()
                .enumerate()
                .filter_map(|(column, header)| {
                    let normalized = header.to_ascii_lowercase();
                    normalized
                        .strip_prefix('p')
                        .and_then(|suffix| suffix.parse::<usize>().ok())
                        .map(|_| column)
                })
                .collect::<Vec<_>>();
            if spectral_indices.len() == axis.len() && axis.len() >= 2 {
                return Ok(MatrixLayout {
                    axis,
                    headers,
                    spectral_indices,
                    data_start: index + 1,
                    delimiter,
                    metadata_pairs,
                });
            }
        }

        let numeric_indices = headers
            .iter()
            .enumerate()
            .filter_map(|(column, header)| parse_number(header).map(|_| column))
            .collect::<Vec<_>>();
        if saw_preamble && numeric_indices.len() >= 10 {
            let axis = numeric_indices
                .iter()
                .filter_map(|column| parse_number(&headers[*column]))
                .collect::<Vec<_>>();
            if looks_like_spectral_axis(&axis) {
                return Ok(MatrixLayout {
                    axis,
                    headers,
                    spectral_indices: numeric_indices,
                    data_start: index + 1,
                    delimiter,
                    metadata_pairs,
                });
            }
        }

        saw_preamble = true;
        collect_metadata_line(line, &mut metadata_pairs);
    }

    Err(Error::InvalidRecord(
        "no spectral matrix header found".to_string(),
    ))
}

fn read_matrix_records(
    text: &str,
    source: SourceFile,
    reader: &str,
    layout: MatrixLayout,
) -> Result<Vec<nirs4all_formats_core::SpectralRecord>> {
    let lines: Vec<&str> = text.lines().collect();
    let constituents_start = winisi_constituents_start(&lines, &layout);
    let (axis_unit, axis_kind, sample_corner) = matrix_axis(&layout.headers)?;
    let mut records = Vec::new();
    let mut skipped_rows = SkippedRows::default();
    for (row_index, raw) in lines.iter().skip(layout.data_start).enumerate() {
        if raw.trim().is_empty() && !raw.contains('\t') {
            continue;
        }
        let cells = data_fields(raw, layout.delimiter, layout.headers.len(), row_index)?;
        let values = spectral_values(&cells, layout.spectral_indices.iter().copied());
        if values.iter().all(|v| v.is_nan()) {
            skipped_rows.add(row_index);
            continue;
        }

        let mut targets = BTreeMap::<String, Value>::new();
        let mut zeros = false;
        let mut metadata = metadata_from_layout(&layout.metadata_pairs);
        metadata.insert("row_index".to_string(), json!(row_index));

        for (column, header) in layout.headers.iter().enumerate() {
            if layout.spectral_indices.contains(&column) {
                continue;
            }
            let value = cells.get(column).cloned().unwrap_or_default();
            if value.is_empty() {
                continue;
            }
            let key = normalize_key(header);
            if is_sample_id_header(header) || (column == 0 && (sample_corner || header.is_empty()))
            {
                metadata.insert("sample_id".to_string(), json!(value));
            } else if let Some(number) = parse_number(&value) {
                if number == 0.0 && constituents_start.is_some_and(|start| column >= start) {
                    zeros = true;
                    targets.insert(key, Value::Null);
                    continue;
                }
                targets.insert(key, json!(number));
            } else {
                metadata.insert(key, json!(value));
            }
        }

        let mut record = single_signal_record(
            "spectral-matrix",
            reader,
            source.clone(),
            SingleSignalSpec {
                axis_values: layout.axis.clone(),
                axis_unit: axis_unit.clone(),
                axis_kind: axis_kind.clone(),
                values,
                signal_name: "absorbance".to_string(),
                signal_type: SignalType::Absorbance,
                signal_unit: None,
                role: "absorbance".to_string(),
            },
            targets,
            metadata,
            zeros
                .then(|| ZERO_CONSTITUENTS_WARNING.to_string())
                .into_iter()
                .collect(),
        )?;
        flag_gaps(&mut record);
        records.push(record);
    }

    if records.is_empty() {
        return Err(Error::InvalidRecord(
            "spectral matrix contains no numeric spectral values".to_string(),
        ));
    }
    skipped_rows.warn(&mut records);
    Ok(records)
}

/// First constituent column of a WinISI or ISIscan text export, where 0 means
/// missing as in the exported file.
fn winisi_constituents_start(lines: &[&str], layout: &MatrixLayout) -> Option<usize> {
    const LEADING: [&str; 6] = [
        "Position",
        "Sample Number",
        "Product Code",
        "DF",
        "Date",
        "Time",
    ];
    let preamble = &lines[..layout.data_start];
    let export = preamble
        .iter()
        .any(|line| line.contains("Spectra and Constituent Data File"));
    let headers = layout.headers.iter().map(|header| header.trim_matches('"'));
    (export && headers.take(LEADING.len()).eq(LEADING)).then_some(LEADING.len())
}

fn next_numeric_line(lines: &[&str], start: usize) -> Option<Vec<f64>> {
    let raw = lines
        .iter()
        .skip(start)
        .map(|line| line.trim())
        .find(|line| !line.is_empty())?;
    let fields = split_fields(raw, detect_delimiter(raw).ok()?).ok()?;
    let numbers = fields
        .iter()
        .map(|field| parse_number(field))
        .collect::<Option<Vec<_>>>()?;
    (numbers.len() >= 2).then_some(numbers)
}

fn looks_like_spectral_axis(axis: &[f64]) -> bool {
    axis.len() >= 10
        && axis.first().is_some_and(|value| *value >= 100.0)
        && axis.windows(2).all(|pair| pair[0] < pair[1])
}

fn collect_metadata_line(line: &str, metadata_pairs: &mut BTreeMap<String, String>) {
    if let Some((key, value)) = line.split_once(':').or_else(|| line.split_once(',')) {
        let key = normalize_key(key);
        let value = value.trim().trim_matches('"').to_string();
        if !key.is_empty() && !value.is_empty() {
            metadata_pairs.insert(key, value);
            return;
        }
    }
    metadata_pairs
        .entry("title".to_string())
        .or_insert_with(|| line.trim_matches('"').to_string());
}

fn metadata_from_layout(pairs: &BTreeMap<String, String>) -> BTreeMap<String, Value> {
    let mut metadata = BTreeMap::new();
    if !pairs.is_empty() {
        metadata.insert("vendor".to_string(), json!(pairs));
    }
    metadata
}

fn is_sample_id_header(header: &str) -> bool {
    let normalized = normalize_key(header);
    matches!(
        normalized.as_str(),
        "sample" | "sample_id" | "sampleid" | "id"
    )
}

fn is_supported_extension(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(ext.as_str(), "csv" | "txt")
}
