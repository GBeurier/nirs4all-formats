use std::collections::BTreeMap;
use std::path::Path;

use nirs4all_formats_core::{
    AxisKind, Confidence, Error, FormatProbe, Result, SignalType, SourceFile, SpectralArray,
    SpectralAxis, SpectralRecord,
};
use serde_json::{json, Value};

use crate::readers::csv_like::flag_gaps;
use crate::readers::util::{
    check_data_fields, detect_delimiter, drop_extra_empty_fields, is_micrometer_unit,
    label_has_micrometer_unit, normalize_key, parse_number, read_bytes, record_from_signals,
    safe_signal_name, signal_type_from_label, split_fields, text_lossy_from_bytes, INVERSE_CM,
};
use crate::Reader;

pub struct SpectralTableReader;

impl Reader for SpectralTableReader {
    fn name(&self) -> &'static str {
        "nirs4all_formats::readers::spectral_table"
    }

    fn sniff(&self, head: &[u8], path: &Path) -> Option<FormatProbe> {
        if !is_supported_extension(path) {
            return None;
        }
        let text = String::from_utf8_lossy(head);
        (starts_with_explicit_axis(&text) || spectral_table_can_parse_text(&text, path)).then(
            || {
                FormatProbe::new(
                    "row-spectral-table",
                    self.name(),
                    Confidence::Likely,
                    "row-oriented spectral table with first-column axis detected",
                )
            },
        )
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
        // The probe can end inside a wide header. Resolve the corner label
        // against the complete first data row before choosing an orientation.
        let (text, source) = text_lossy_from_bytes(path, bytes);
        if text_id_matrix(&text) {
            return crate::readers::csv_like::CsvLikeReader.read_bytes(path, bytes);
        }
        read_spectral_table_text(&text, source, "row-spectral-table", self.name(), Vec::new())
    }
}

pub(crate) fn spectral_table_can_parse_text(text: &str, _path: &Path) -> bool {
    // A probe can end inside a quoted cell. Decoding still checks every line.
    parse_spectral_table_text(text, true).is_ok()
        || (!text.ends_with('\n')
            && text
                .rsplit_once('\n')
                .is_some_and(|(complete, _)| parse_spectral_table_text(complete, true).is_ok()))
}

pub(crate) fn read_spectral_table_bytes(
    path: &Path,
    bytes: &[u8],
    format: &'static str,
    reader: &str,
    warnings: Vec<String>,
) -> Result<Vec<SpectralRecord>> {
    let (text, source) = text_lossy_from_bytes(path, bytes);
    read_spectral_table_text(&text, source, format, reader, warnings)
}

fn read_spectral_table_text(
    text: &str,
    source: SourceFile,
    format: &'static str,
    reader: &str,
    mut warnings: Vec<String>,
) -> Result<Vec<SpectralRecord>> {
    let parsed = parse_spectral_table_text(text, false)?;
    warnings.extend(parsed.warnings);
    let mut signals = BTreeMap::new();
    let mut dominant = SignalType::Unknown;

    for column in parsed.columns {
        let signal_type = column.signal_type;
        dominant = choose_dominant(&dominant, &signal_type);
        let axis = SpectralAxis::new(
            parsed.axis.clone(),
            parsed.axis_unit.clone(),
            parsed.axis_kind.clone(),
        )?;
        let signal = SpectralArray::new(
            axis,
            column.values,
            vec!["x".to_string()],
            signal_type,
            column.unit,
            column.role.clone(),
            "file",
        )?;
        let name = unique_signal_name(&signals, &column.name);
        signals.insert(name, signal);
    }

    let mut record = record_from_signals(
        format,
        reader,
        source,
        signals,
        dominant,
        parsed.metadata,
        warnings,
    )?;
    flag_gaps(&mut record);
    Ok(vec![record])
}

struct ParsedTable {
    axis: Vec<f64>,
    axis_unit: String,
    axis_kind: AxisKind,
    columns: Vec<ParsedColumn>,
    metadata: BTreeMap<String, Value>,
    warnings: Vec<String>,
}

struct ParsedColumn {
    name: String,
    role: String,
    values: Vec<f64>,
    signal_type: SignalType,
    unit: Option<String>,
}

struct TableLayout {
    headers: Vec<String>,
    units: Option<Vec<String>>,
    data_start: usize,
    delimiter: Option<char>,
    metadata_pairs: BTreeMap<String, String>,
    notes: Vec<String>,
}

fn parse_spectral_table_text(text: &str, probe: bool) -> Result<ParsedTable> {
    let lines: Vec<&str> = text.lines().collect();
    let layout = find_layout(&lines)?;
    if layout.headers.len() < 2 {
        return Err(Error::InvalidRecord(
            "spectral table needs at least axis and one signal column".to_string(),
        ));
    }

    // A bare corner label between two ordered numeric axes does not say
    // which direction contains the measurements. Keep the probe match so
    // the matrix reader cannot silently take over after a preamble.
    if !probe && layout.units.is_none() && bare_axis_label(&layout.headers[0]) {
        if let Some(labels) = corner_labels(&layout.headers) {
            if labels.windows(2).all(|pair| pair[0] < pair[1])
                || labels.windows(2).all(|pair| pair[0] > pair[1])
            {
                return Err(Error::InvalidRecord("ambiguous spectral orientation: specify the axis unit in the first header (e.g. Wavelength_nm) or use sample_id for a matrix".into()));
            }
        }
    }

    let expected_columns = layout.headers.len();
    let mut axis = Vec::new();
    let mut columns = vec![Vec::<f64>::new(); expected_columns - 1];
    let mut skipped_rows = 0usize;
    let mut footer = None;
    let mut warnings = Vec::new();

    for (index, raw) in lines.iter().enumerate().skip(layout.data_start) {
        let line = trim_bom(raw);
        if line.trim().is_empty() || is_section_marker(line) {
            continue;
        }
        if is_comment(line)
            && !(layout.delimiter == Some(';') && line.trim_start().starts_with(';'))
        {
            continue;
        }
        let mut fields = split_fields(line, layout.delimiter)?;
        let Some(x) = fields
            .first()
            .and_then(|field| parse_number(field))
            .filter(|x| x.is_finite())
        else {
            if axis.is_empty() {
                skipped_rows += 1;
            } else {
                footer.get_or_insert(index + 1);
            }
            continue;
        };
        if let Some(first) = footer {
            warnings.push(format!(
                "row_spectral_table_numeric_rows_after_invalid_axis:line_{first}"
            ));
            break;
        }
        check_data_fields(
            &mut fields,
            layout.delimiter,
            expected_columns,
            index - layout.data_start,
        )?;
        axis.push(x);
        for (index, values) in columns.iter_mut().enumerate() {
            values.push(
                fields
                    .get(index + 1)
                    .and_then(|field| parse_number(field))
                    .unwrap_or(f64::NAN),
            );
        }
    }

    if axis.len() < 2 || columns.iter().flatten().all(|v| v.is_nan()) {
        return Err(Error::InvalidRecord(
            "spectral table needs two axis points and numeric signal data".to_string(),
        ));
    }

    let axis_header = layout.headers[0].as_str();
    let axis_unit_hint = layout
        .units
        .as_ref()
        .and_then(|units| units.first())
        .map(String::as_str)
        .or_else(|| metadata_value(&layout.metadata_pairs, "x_units"))
        .or_else(|| metadata_value(&layout.metadata_pairs, "xaxisunit"));
    let axis_unit = infer_axis_unit(axis_header, axis_unit_hint, &axis);
    if !probe
        && axis_unit == "index"
        && (axis_header.to_ascii_lowercase().starts_with("wavelength")
            || axis_header.to_ascii_lowercase().starts_with("wavenumber"))
    {
        return Err(Error::InvalidRecord(format!(
            "unsupported spectral axis unit in {axis_header:?} with unit hint {axis_unit_hint:?}"
        )));
    }
    let axis_kind = infer_axis_kind(axis_header, &axis_unit);

    let parsed_columns = columns
        .into_iter()
        .enumerate()
        // Trailing delimiters in the heading do not declare a signal.
        .filter(|(index, values)| {
            !layout.headers[index + 1].is_empty() || values.iter().any(|v| !v.is_nan())
        })
        .map(|(index, values)| {
            let header = layout.headers[index + 1].as_str();
            let unit_hint = layout
                .units
                .as_ref()
                .and_then(|units| units.get(index + 1))
                .map(String::as_str)
                .or_else(|| metadata_value(&layout.metadata_pairs, "y_units"))
                .or_else(|| metadata_value(&layout.metadata_pairs, "dataunit"));
            let signal_type = infer_signal_type(header, unit_hint);
            let name = safe_signal_name(header, &format!("signal_{}", index + 1));
            ParsedColumn {
                role: name.clone(),
                name,
                values,
                signal_type,
                unit: infer_signal_unit(header, unit_hint),
            }
        })
        .collect::<Vec<_>>();

    if skipped_rows > 0 {
        warnings.push(format!("row_spectral_table_skipped_rows:{skipped_rows}"));
    }

    Ok(ParsedTable {
        axis,
        axis_unit,
        axis_kind,
        columns: parsed_columns,
        metadata: build_metadata(layout.metadata_pairs, layout.notes),
        warnings,
    })
}

fn find_layout(lines: &[&str]) -> Result<TableLayout> {
    let mut metadata_pairs = BTreeMap::<String, String>::new();
    let mut notes = Vec::<String>::new();
    let mut descriptive_header: Option<Vec<String>> = None;

    for (index, raw) in lines.iter().enumerate() {
        let line = trim_bom(raw).trim();
        if line.is_empty() {
            continue;
        }
        if is_section_marker(line) {
            continue;
        }
        if is_metadata_assignment(line) {
            collect_metadata_line(line, &mut metadata_pairs, &mut notes);
            continue;
        }
        let header = strip_comment_marker(line);
        let Ok(delimiter) = detect_delimiter(header) else {
            // Splitting an ambiguous heading on spaces would mislabel columns.
            collect_metadata_line(line, &mut metadata_pairs, &mut notes);
            continue;
        };
        if let Some(headers) = descriptive_header_from_line(header, delimiter) {
            if delimiter.is_none() {
                // Descriptive whitespace headings (e.g. SPECPR) can precede
                // additional metadata before the actual numeric block.
                descriptive_header = Some(headers);
                continue;
            }
            if axis_heading_follows(lines, index + 1) {
                // For example "Wavelength range,350-2500 nm" above the table.
                collect_metadata_line(line, &mut metadata_pairs, &mut notes);
                continue;
            }
            let units = find_units_row(lines, index + 1, headers.len(), delimiter);
            let data_start = units
                .as_ref()
                .map(|(_, row_index)| row_index + 1)
                .unwrap_or(index + 1);
            return Ok(TableLayout {
                headers,
                units: units.map(|(fields, _)| fields),
                data_start,
                delimiter,
                metadata_pairs,
                notes,
            });
        }

        // Keep boundary tabs, which can delimit an initial missing value.
        let data_delimiter = detect_delimiter(raw).unwrap_or(delimiter);
        if !is_comment(line) && starts_with_axis(raw, data_delimiter) {
            let headers = descriptive_header
                .clone()
                .or_else(|| synthetic_headers_from_metadata(&metadata_pairs))
                .filter(|headers| starts_numeric_block(raw, data_delimiter, headers.len()));
            if let Some(headers) = headers {
                return Ok(TableLayout {
                    headers,
                    units: None,
                    data_start: index,
                    delimiter: data_delimiter,
                    metadata_pairs,
                    notes,
                });
            }
        }

        collect_metadata_line(line, &mut metadata_pairs, &mut notes);
    }

    Err(Error::InvalidRecord(
        "no spectral table header or metadata-described numeric block found".to_string(),
    ))
}

fn find_units_row(
    lines: &[&str],
    start: usize,
    width: usize,
    delimiter: Option<char>,
) -> Option<(Vec<String>, usize)> {
    for (offset, raw) in lines.iter().enumerate().skip(start) {
        let line = trim_bom(raw).trim();
        if line.is_empty() || is_comment(line) || is_section_marker(line) {
            continue;
        }
        let mut fields = split_fields(raw, delimiter).ok()?;
        drop_extra_empty_fields(&mut fields, width);
        if fields.len() == width && is_unit_row(&fields) {
            return Some((fields, offset));
        }
        return None;
    }
    None
}

fn collect_metadata_line(
    line: &str,
    metadata_pairs: &mut BTreeMap<String, String>,
    notes: &mut Vec<String>,
) {
    let cleaned = line
        .trim_start_matches('#')
        .trim_start_matches('/')
        .trim_start_matches(';')
        .trim()
        .trim_matches('"')
        .trim();
    if cleaned.is_empty() {
        return;
    }

    if let Some((key, value)) = cleaned.split_once(':').or_else(|| cleaned.split_once('=')) {
        let key = normalize_key(key);
        let value = value.trim().trim_matches('"').to_string();
        if !key.is_empty() && !value.is_empty() {
            metadata_pairs.insert(key, value);
            return;
        }
    }

    let fields = split_fields(cleaned, Some('\t')).unwrap_or_default();
    if cleaned.contains('\t')
        && fields.len() >= 2
        && fields[0]
            .chars()
            .any(|character| character.is_ascii_alphabetic())
        && fields[1]
            .chars()
            .any(|character| !character.is_whitespace())
        && parse_number(&fields[0]).is_none()
    {
        metadata_pairs.insert(normalize_key(&fields[0]), fields[1].to_string());
        return;
    }

    if notes.len() < 12 {
        notes.push(cleaned.to_string());
    }
}

fn is_metadata_assignment(line: &str) -> bool {
    let cleaned = line
        .trim_start_matches('#')
        .trim_start_matches('/')
        .trim_start_matches(';')
        .trim()
        .trim_matches('"')
        .trim();
    let Some(separator_index) = cleaned.find([':', '=']) else {
        return false;
    };
    let delimiter_index = [',', ';', '\t']
        .into_iter()
        .filter_map(|delimiter| cleaned.find(delimiter))
        .min();
    if delimiter_index.is_some_and(|index| index < separator_index) {
        return false;
    }
    let key = cleaned[..separator_index].trim();
    !key.is_empty()
        && key.chars().all(|character| {
            character.is_ascii_alphanumeric()
                || matches!(character, ' ' | '_' | '-' | '.' | '(' | ')')
        })
}

fn synthetic_headers_from_metadata(
    metadata_pairs: &BTreeMap<String, String>,
) -> Option<Vec<String>> {
    if let Some(first) = metadata_value(metadata_pairs, "first_column") {
        if !first.eq_ignore_ascii_case("x") && !first.to_ascii_lowercase().contains("wavelength") {
            return None;
        }
        let y_label = metadata_value(metadata_pairs, "y_units")
            .map(signal_label_from_unit)
            .or_else(|| metadata_value(metadata_pairs, "second_column").map(ToString::to_string))
            .unwrap_or_else(|| "signal".to_string());
        return Some(vec!["x".to_string(), y_label]);
    }

    let x_units = metadata_value(metadata_pairs, "xunits")?;
    let axis = axis_label_from_units(x_units)?;
    let y_label = metadata_value(metadata_pairs, "yunits")
        .map(signal_label_from_unit)
        .or_else(|| metadata_value(metadata_pairs, "data_type").map(ToString::to_string))
        .unwrap_or_else(|| "signal".to_string());
    Some(vec![axis, y_label])
}

fn descriptive_header_from_line(line: &str, delimiter: Option<char>) -> Option<Vec<String>> {
    let lower = line.to_ascii_lowercase();
    if delimiter.is_none()
        && lower.contains("wavelength")
        && lower.contains("reflectance")
        && lower.contains("standard deviation")
    {
        return Some(vec![
            "wavelength".to_string(),
            "reflectance".to_string(),
            "standard deviation".to_string(),
        ]);
    }

    let fields = split_fields(line, delimiter).ok()?;
    if is_header_fields(&fields) {
        Some(fields)
    } else {
        None
    }
}

fn is_header_fields(fields: &[String]) -> bool {
    if fields.len() < 2 {
        return false;
    }
    let lower = fields[0].to_ascii_lowercase();
    if explicit_axis_label(&lower) {
        return true;
    }
    (lower == "x"
        || lower.starts_with("x_")
        || lower.starts_with("x ")
        || lower.contains("wavelength")
        || lower.contains("wavenumber")
        || lower.contains("frequency")
        || lower.contains("hz")
        || lower.contains("x-axis"))
        && fields
            .iter()
            .skip(1)
            .any(|field| parse_number(field).is_none())
}

fn is_unit_row(fields: &[String]) -> bool {
    fields.len() >= 2
        && unit_score(&fields[0]) > 0
        && fields
            .iter()
            .all(|field| parse_number(field).is_none() && field.len() <= 32)
}

fn starts_with_axis(line: &str, delimiter: Option<char>) -> bool {
    split_fields(line, delimiter)
        .ok()
        .and_then(|fields| fields.first().and_then(|field| parse_number(field)))
        .is_some_and(f64::is_finite)
}

/// Skip prose such as "3 replicates". A short whitespace row still starts the
/// block so the width check refuses it instead of silently losing the point.
fn starts_numeric_block(line: &str, delimiter: Option<char>, width: usize) -> bool {
    split_fields(line, delimiter).is_ok_and(|mut fields| {
        drop_extra_empty_fields(&mut fields, width);
        (delimiter.is_none() || fields.len() == width)
            && fields.iter().skip(1).all(|field| {
                parse_number(field).is_some()
                    || !field.chars().any(char::is_alphanumeric)
                    || ["na", "n/a", "null", "none"]
                        .iter()
                        .any(|gap| field.eq_ignore_ascii_case(gap))
            })
    })
}

/// Whether another delimited axis heading occurs before the numeric rows.
fn axis_heading_follows(lines: &[&str], start: usize) -> bool {
    for raw in lines.iter().skip(start) {
        let line = trim_bom(raw).trim();
        if line.is_empty() || is_section_marker(line) || is_metadata_assignment(line) {
            continue;
        }
        let header = strip_comment_marker(line);
        let Ok(delimiter) = detect_delimiter(header) else {
            continue;
        };
        if starts_with_axis(line, delimiter) {
            return false;
        }
        let names_axis = |fields: Vec<String>| {
            let label = fields[0].to_ascii_lowercase();
            ["wavelength", "wavenumber", "frequency"]
                .iter()
                .any(|name| label.contains(name))
        };
        if delimiter.is_some()
            && descriptive_header_from_line(header, delimiter).is_some_and(names_axis)
        {
            return true;
        }
    }
    false
}

fn trim_bom(line: &str) -> &str {
    line.trim_start_matches('\u{feff}')
}

fn is_comment(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with('#') || trimmed.starts_with("//") || trimmed.starts_with(';')
}

fn is_section_marker(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.starts_with('[') && trimmed.ends_with(']')
}

fn is_supported_extension(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "csv" | "tsv" | "txt" | "dat" | "asc" | "spt" | "spu"
    )
}

fn metadata_value<'a>(metadata: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {
    metadata.get(&normalize_key(key)).map(String::as_str)
}

fn build_metadata(
    metadata_pairs: BTreeMap<String, String>,
    notes: Vec<String>,
) -> BTreeMap<String, Value> {
    let mut metadata = BTreeMap::new();
    if !metadata_pairs.is_empty() {
        metadata.insert("vendor".to_string(), json!(metadata_pairs));
    }
    if !notes.is_empty() {
        metadata.insert("notes".to_string(), json!(notes));
    }
    metadata
}

/// Parse the entire unit of a named axis. Matching individual words would
/// turn e.g. inverse micrometres into a length and corrupt conversions.
fn declared_length_unit(lower: &str) -> Option<&'static str> {
    let (name, suffix) = lower.split_once([' ', '_', '-', '[', '(', '/'])?;
    let unit = suffix.trim_matches([' ', '[', ']', '(', ')', '/']);
    match name {
        "wavenumber" | "wavenumbers" => Some(
            if INVERSE_CM.contains(&unit) || matches!(unit, "cm1" | "cm_1") {
                "cm-1"
            } else {
                "index"
            },
        ),
        "wavelength" | "wavelengths" => Some(match unit {
            "nm" | "nanometer" | "nanometers" | "nanometre" | "nanometres" => "nm",
            token if is_micrometer_unit(token) => "um",
            _ => "index",
        }),
        _ => None,
    }
}

fn infer_axis_unit(header: &str, unit_hint: Option<&str>, axis: &[f64]) -> String {
    let combined = format!("{} {}", header, unit_hint.unwrap_or_default()).to_ascii_lowercase();
    if let Some(unit) = declared_length_unit(&header.trim().to_ascii_lowercase()) {
        return unit.to_string();
    }
    if unit_hint.is_some_and(|unit| !unit.trim().is_empty()) {
        if let Some(unit) = declared_length_unit(&combined) {
            return unit.to_string();
        }
    }
    if INVERSE_CM.iter().any(|unit| combined.contains(unit)) || combined.contains("wavenumber") {
        "cm-1".to_string()
    } else if combined.contains("nanometer")
        || combined.contains("nanometre")
        || word_contains(&combined, "nm")
    {
        "nm".to_string()
    } else if label_has_micrometer_unit(&combined) {
        "um".to_string()
    } else if combined.contains("thz") {
        "THz".to_string()
    } else if combined.contains("ghz") {
        "GHz".to_string()
    } else if combined.contains("mhz") {
        "MHz".to_string()
    } else if combined.contains("khz") {
        "kHz".to_string()
    } else if combined.contains("hz") {
        "hz".to_string()
    } else if combined.contains(" ev") || combined.ends_with("ev") {
        "eV".to_string()
    } else if !axis.is_empty() && header.to_ascii_lowercase().contains("wavelength") {
        infer_wavelength_unit_from_values(axis)
    } else {
        "index".to_string()
    }
}

fn infer_wavelength_unit_from_values(axis: &[f64]) -> String {
    let max_axis = axis.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if !axis.is_empty() && max_axis <= 50.0 {
        "um".to_string()
    } else {
        "nm".to_string()
    }
}

fn infer_axis_kind(header: &str, unit: &str) -> AxisKind {
    let lower = format!("{header} {unit}").to_ascii_lowercase();
    if lower.contains("cm-1") || lower.contains("wavenumber") {
        AxisKind::Wavenumber
    } else if lower.contains("hz") {
        AxisKind::Frequency
    } else if lower.contains("ev") {
        AxisKind::Energy
    } else if lower.contains("wavelength") || matches!(unit, "nm" | "um") {
        AxisKind::Wavelength
    } else {
        AxisKind::Index
    }
}

fn infer_signal_type(header: &str, unit_hint: Option<&str>) -> SignalType {
    let combined = format!("{} {}", header, unit_hint.unwrap_or_default());
    let lower = combined.to_ascii_lowercase();
    if lower.trim() == "a" {
        SignalType::Absorbance
    } else if lower.contains("albedo") {
        SignalType::Reflectance
    } else if lower.contains("standard deviation") || lower == "stddev" || lower.contains("std") {
        SignalType::Uncertainty
    } else if lower.contains("ccd") || lower.contains("cts") {
        SignalType::RawCounts
    } else if lower.starts_with("sample") {
        SignalType::Unknown
    } else {
        signal_type_from_label(&combined)
    }
}

fn infer_signal_unit(header: &str, unit_hint: Option<&str>) -> Option<String> {
    if let Some(unit) = unit_hint.map(str::trim).filter(|unit| !unit.is_empty()) {
        return Some(unit.to_string());
    }
    let lower = header.to_ascii_lowercase();
    if lower.trim() == "a" {
        Some("A".to_string())
    } else if lower.contains('%') || lower.contains("percentage") {
        Some("%".to_string())
    } else {
        None
    }
}

fn signal_label_from_unit(unit: &str) -> String {
    let lower = unit.to_ascii_lowercase();
    if lower.contains("reflect") {
        "reflectance".to_string()
    } else if lower.contains("abs") {
        "absorbance".to_string()
    } else if lower.contains("trans") {
        "transmittance".to_string()
    } else {
        "signal".to_string()
    }
}

fn axis_label_from_units(unit: &str) -> Option<String> {
    let lower = unit.to_ascii_lowercase();
    if lower.contains("wavenumber") || lower.contains("cm-1") || lower.contains("1/cm") {
        Some("wavenumber".to_string())
    } else if lower.contains("nanometer")
        || lower.contains("micrometer")
        || lower.contains("micrometre")
        || lower.contains("wavelength")
        || word_contains(&lower, "nm")
    {
        Some("wavelength".to_string())
    } else {
        None
    }
}

fn strip_comment_marker(line: &str) -> &str {
    let trimmed = line.trim_start();
    trimmed
        .strip_prefix("//")
        .or_else(|| trimmed.strip_prefix('#'))
        .or_else(|| trimmed.strip_prefix(';'))
        .unwrap_or(line)
        .trim_start()
}

fn word_contains(text: &str, needle: &str) -> bool {
    text.split(|character: char| !character.is_ascii_alphanumeric())
        .any(|word| word == needle)
}

/// A wide heading can fill the probe. Only claim this shortcut when a
/// numeric column could also attract the matrix reader. Textual preambles
/// must pass the usual layout check before claiming a row table.
pub(super) fn starts_with_explicit_axis(text: &str) -> bool {
    let Some(first) = text.lines().find(|line| !line.trim().is_empty()) else {
        return false;
    };
    let heading = strip_comment_marker(trim_bom(first));
    let Ok(Some(delimiter)) = detect_delimiter(heading) else {
        return false;
    };
    let Some((label, rest)) = heading.split_once(delimiter) else {
        return false;
    };
    explicit_axis_label(&label.trim().trim_matches('"').to_ascii_lowercase())
        && rest
            .split(delimiter)
            .any(|name| parse_number(name.trim().trim_matches('"')).is_some())
}

/// Ignore annotations, targets and trailing separators. Only the numeric
/// headings can describe a second spectral axis.
fn corner_labels(headers: &[String]) -> Option<Vec<f64>> {
    if !explicit_axis_label(&headers.first()?.trim().to_ascii_lowercase()) {
        return None;
    }
    let labels: Vec<_> = headers[1..]
        .iter()
        .filter_map(|name| parse_number(name))
        .collect();
    (labels.len() >= 2).then_some(labels)
}

fn text_id_matrix(text: &str) -> bool {
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let Some(header) = lines.next() else {
        return false;
    };
    let Ok(Some(delimiter)) = detect_delimiter(header) else {
        return false;
    };
    let Ok(names) = split_fields(trim_bom(header), Some(delimiter)) else {
        return false;
    };
    if corner_labels(&names).is_none() {
        return false;
    }
    // A reference or units row above numeric coordinates is not a sample.
    lines.all(|line| {
        let first = line
            .split(delimiter)
            .next()
            .unwrap_or_default()
            .trim()
            .trim_matches('"');
        !matches!(
            first.to_ascii_lowercase().as_str(),
            "" | "na" | "n/a" | "nan" | "null" | "none"
        ) && parse_number(first).is_none()
    })
}

/// Shared by ordinary and preamble-prefixed matrices. A named corner
/// describes the bands, and the cells below it identify samples.
pub(super) fn matrix_axis(headers: &[String]) -> Result<(String, AxisKind, bool)> {
    let label = headers.first().map_or("", String::as_str);
    let lower = label.trim().to_ascii_lowercase();
    if !explicit_axis_label(&lower) {
        return Ok(("nm".into(), AxisKind::Wavelength, false));
    }
    let unit = match lower.as_str() {
        "wavelength" | "wavelengths" => "nm".to_string(),
        _ => infer_axis_unit(&lower, None, &[]),
    };
    if unit == "index" {
        return Err(Error::InvalidRecord(
            "matrix corner does not declare a spectral unit".into(),
        ));
    }
    let kind = infer_axis_kind(&lower, &unit);
    Ok((unit, kind, true))
}

fn bare_axis_label(label: &str) -> bool {
    matches!(
        label.trim().to_ascii_lowercase().as_str(),
        "wavelength"
            | "wavelengths"
            | "wavenumber"
            | "wavenumbers"
            | "frequency"
            | "frequencies"
            | "x-axis"
    )
}

fn explicit_axis_label(lower: &str) -> bool {
    if declared_length_unit(lower).is_some() {
        return true;
    }
    if let Some((_, suffix)) = lower.split_once(' ') {
        if !suffix.starts_with(['[', '(']) && unit_score(suffix) == 0 {
            return false;
        }
    }
    let name = lower
        .split([' ', '_', '[', '(', '/'])
        .next()
        .unwrap_or_default();
    bare_axis_label(name)
        || matches!(name, "hz" | "khz" | "mhz" | "ghz" | "thz")
        || INVERSE_CM.iter().any(|unit| lower.contains(unit))
}

fn unit_score(value: &str) -> u8 {
    let lower = value.to_ascii_lowercase();
    if INVERSE_CM.iter().any(|unit| lower.contains(unit))
        || lower.contains("nm")
        || label_has_micrometer_unit(&lower)
        || lower.contains("ev")
        || lower.contains("hz")
    {
        1
    } else {
        0
    }
}

fn choose_dominant(current: &SignalType, candidate: &SignalType) -> SignalType {
    if signal_priority(candidate) > signal_priority(current) {
        candidate.clone()
    } else {
        current.clone()
    }
}

fn signal_priority(signal_type: &SignalType) -> u8 {
    match signal_type {
        SignalType::Absorbance
        | SignalType::Reflectance
        | SignalType::Transmittance
        | SignalType::Irradiance
        | SignalType::Radiance
        | SignalType::AerosolOpticalThickness => 4,
        SignalType::KubelkaMunk | SignalType::Derivative | SignalType::Preprocessed => 3,
        SignalType::RawCounts | SignalType::SingleBeam | SignalType::Interferogram => 2,
        SignalType::Uncertainty => 1,
        SignalType::Unknown => 0,
    }
}

fn unique_signal_name(signals: &BTreeMap<String, SpectralArray>, base: &str) -> String {
    if !signals.contains_key(base) {
        return base.to_string();
    }
    let mut index = 2usize;
    loop {
        let candidate = format!("{base}_{index}");
        if !signals.contains_key(&candidate) {
            return candidate;
        }
        index += 1;
    }
}
