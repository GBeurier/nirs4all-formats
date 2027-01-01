use std::collections::BTreeMap;
use std::path::Path;

use nirs4all_formats_core::{
    AxisKind, Confidence, Error, FormatProbe, Result, SignalType, SpectralRecord,
};
use serde_json::{json, Value};

use crate::readers::spectral_table::{bare_axis_label, starts_with_explicit_axis};
use crate::readers::util::{
    data_fields, detect_delimiter, normalize_key, parse_number, read_bytes, single_signal_record,
    split_fields, text_lossy_from_bytes, SingleSignalSpec,
};
use crate::Reader;

pub struct CsvLikeReader;

impl Reader for CsvLikeReader {
    fn name(&self) -> &'static str {
        "nirs4all_formats::readers::csv_like"
    }

    fn sniff(&self, head: &[u8], path: &Path) -> Option<FormatProbe> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        if !matches!(ext.as_str(), "csv" | "tsv" | "txt") {
            return None;
        }
        let text = String::from_utf8_lossy(head);
        // Numeric sample names after an explicit axis are signal labels.
        if starts_with_explicit_axis(&text) {
            return None;
        }
        let first = text.lines().find(|line| !line.trim().is_empty())?;
        let delimiter = detect_delimiter(first).ok().flatten();
        let headers = split_fields(first, delimiter).unwrap_or_default();
        let direct_header = delimiter.is_some()
            && headers.len() >= 3
            && headers.iter().any(|field| parse_number(field).is_some());
        let fallback_delimited = text.lines().any(|line| match ext.as_str() {
            "csv" => line.contains([',', ';', '\t']),
            "tsv" => line.contains('\t'),
            _ => [',', ';', '\t']
                .iter()
                .any(|&d| line.matches(d).nth(1).is_some()),
        });
        if direct_header || fallback_delimited {
            let confidence = if direct_header {
                Confidence::Likely
            } else {
                Confidence::Possible
            };
            Some(FormatProbe::new(
                "delimited-text",
                self.name(),
                confidence,
                "text file with delimited header",
            ))
        } else {
            None
        }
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
        let mut lines = text.lines().skip_while(|line| line.trim().is_empty());
        let header_line = lines.next().ok_or_else(|| {
            nirs4all_formats_core::Error::InvalidRecord("empty delimited file".to_string())
        })?;
        let delimiter = detect_delimiter(header_line)?
            .ok_or_else(|| Error::InvalidRecord("no numeric spectral headers found".to_string()))?;
        let headers = split_fields(header_line, Some(delimiter))?;
        let (axis_unit, axis_kind) = match headers
            .first()
            .map(|name| name.trim().to_ascii_lowercase())
            .as_deref()
        {
            Some("wavenumber" | "wavenumbers") => ("cm-1", AxisKind::Wavenumber),
            Some("frequency" | "frequencies" | "x-axis") => {
                return Err(Error::InvalidRecord(
                    "matrix corner does not declare a spectral unit".into(),
                ))
            }
            _ => ("nm", AxisKind::Wavelength),
        };
        let mut spectral_indices = Vec::new();
        let mut axis = Vec::new();
        let mut other_columns = Vec::new();
        for (index, header) in headers.iter().enumerate() {
            if let Some(value) = parse_number(header) {
                spectral_indices.push(index);
                axis.push(value);
            } else {
                other_columns.push((
                    index,
                    header,
                    is_sample_id_header(header) || (index == 0 && bare_axis_label(header)),
                ));
            }
        }
        if spectral_indices.is_empty() {
            return Err(nirs4all_formats_core::Error::InvalidRecord(
                "no numeric spectral headers found".to_string(),
            ));
        }

        let mut records = Vec::new();
        let mut skipped_rows = SkippedRows::default();
        for (row_index, line) in lines
            .filter(|line| !line.trim().is_empty() || line.contains(delimiter))
            .enumerate()
        {
            let cells = data_fields(line, Some(delimiter), headers.len(), row_index)?;
            // Missing or non-numeric spectral cells are gaps (NaN), so every
            // spectrum keeps its row and stays aligned with sibling tables.
            let values = spectral_values(&cells, spectral_indices.iter().copied());
            if values.iter().all(|value| value.is_nan()) {
                skipped_rows.add(row_index);
                continue;
            }

            let mut targets = BTreeMap::<String, Value>::new();
            let mut metadata = BTreeMap::<String, Value>::new();
            for &(index, header, sample_id) in &other_columns {
                let cell = cells.get(index).cloned().unwrap_or_default();
                if sample_id {
                    metadata.insert("sample_id".to_string(), json!(cell));
                } else if let Some(number) = parse_number(&cell) {
                    targets.insert(header.to_string(), json!(number));
                } else if !cell.is_empty() {
                    metadata.insert(header.to_string(), json!(cell));
                }
            }
            metadata.insert("row_index".to_string(), json!(row_index));

            let mut record = single_signal_record(
                "delimited-text",
                self.name(),
                source.clone(),
                SingleSignalSpec {
                    axis_values: axis.clone(),
                    axis_unit: axis_unit.to_string(),
                    axis_kind: axis_kind.clone(),
                    values,
                    signal_name: "signal".to_string(),
                    signal_type: SignalType::Absorbance,
                    signal_unit: None,
                    role: "signal".to_string(),
                },
                targets,
                metadata,
                Vec::new(),
            )?;
            flag_gaps(&mut record);
            records.push(record);
        }
        if records.is_empty() {
            return Err(Error::InvalidRecord(
                "delimited table contains no numeric spectral values".to_string(),
            ));
        }
        skipped_rows.warn(&mut records);
        Ok(records)
    }
}

pub(super) fn spectral_values(cells: &[String], indices: impl Iterator<Item = usize>) -> Vec<f64> {
    indices
        .map(|index| {
            cells
                .get(index)
                .and_then(|cell| parse_number(cell))
                .unwrap_or(f64::NAN)
        })
        .collect()
}

pub(super) fn flag_gaps(record: &mut SpectralRecord) {
    if record
        .signals
        .values()
        .any(|signal| signal.values.iter().any(|v| v.is_nan()))
    {
        record
            .quality_flags
            .push("missing_spectral_values".to_string());
    }
}

#[derive(Default)]
pub(super) struct SkippedRows {
    count: usize,
    first: Option<usize>,
}

impl SkippedRows {
    pub(super) fn add(&mut self, index: usize) {
        self.first.get_or_insert(index);
        self.count += 1;
    }

    pub(super) fn warn(&self, records: &mut [SpectralRecord]) {
        if let Some(first) = self.first {
            let warning = format!(
                "skipped {} delimited row(s) without numeric spectral values (first at data row {first})",
                self.count
            );
            for record in records {
                record.provenance.warnings.push(warning.clone());
            }
        }
    }
}

fn is_sample_id_header(header: &str) -> bool {
    let normalized = normalize_key(header);
    matches!(
        normalized.as_str(),
        "sample" | "sample_id" | "sampleid" | "id" | "id_layer_uuid_txt"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_rows_with_missing_spectral_values_as_gaps() {
        let text = "1000;1010;1020\n0.1;0.2;0.3\n0.1;;0.3\n0.4;0.5\n;;\n0.7;0.8;0.9\n";
        let records = CsvLikeReader
            .read_bytes(Path::new("x.csv"), text.as_bytes())
            .unwrap();
        let rows: Vec<u64> = records
            .iter()
            .map(|record| record.metadata["row_index"].as_u64().unwrap())
            .collect();
        assert_eq!(rows, vec![0, 1, 2, 4]);
        assert!(records[1].signals["signal"].values[1].is_nan());
        assert!(records[2].signals["signal"].values[2].is_nan());
        assert_eq!(records[1].quality_flags, vec!["missing_spectral_values"]);
        assert!(records[0].quality_flags.is_empty());
        assert_eq!(
            records[0].provenance.warnings,
            vec![
                "skipped 1 delimited row(s) without numeric spectral values (first at data row 3)"
            ]
        );
    }
}
