use std::collections::BTreeMap;
use std::path::Path;

use nirs4all_formats_core::{
    AxisKind, Error, Provenance, Result, SignalType, SourceFile, SpectralArray, SpectralAxis,
    SpectralRecord,
};
use serde_json::{json, Value};

pub fn read_bytes(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).map_err(|source| nirs4all_formats_core::Error::Io {
        path: path.to_path_buf(),
        source,
    })
}

/// Decode a byte slice into a lossy UTF-8 string for ASCII / mostly-ASCII
/// spectroscopy formats (JCAMP, SED, SVC, MSA, AnIML, NeoSpectra CSV).
///
/// Two transforms are applied:
///
/// - invalid UTF-8 bytes are replaced with U+FFFD via
///   [`String::from_utf8_lossy`];
/// - NUL bytes (`\0`) are replaced with ASCII spaces, because every
///   format we currently consume treats embedded NULs as filler or
///   end-of-record padding rather than meaningful content.
pub fn text_lossy_from_bytes(name: &Path, bytes: &[u8]) -> (String, SourceFile) {
    let source = SourceFile::from_bytes(name, bytes, "primary");
    (String::from_utf8_lossy(bytes).replace('\0', " "), source)
}

pub fn metadata_from_pairs(pairs: Vec<(String, String)>) -> BTreeMap<String, Value> {
    let mut metadata = BTreeMap::new();
    let mut vendor = BTreeMap::new();
    for (key, value) in pairs {
        vendor.insert(normalize_key(&key), json!(value.trim()));
    }
    metadata.insert("vendor".to_string(), json!(vendor));
    metadata
}

pub fn provenance(
    format: &str,
    reader: &str,
    source: SourceFile,
    warnings: Vec<String>,
) -> Provenance {
    Provenance {
        format: format.to_string(),
        reader: reader.to_string(),
        reader_version: env!("CARGO_PKG_VERSION").to_string(),
        sources: vec![source],
        parsed_at_utc: None,
        record_schema_version: nirs4all_formats_core::RECORD_SCHEMA_VERSION.to_string(),
        warnings,
    }
}

pub struct SingleSignalSpec {
    pub axis_values: Vec<f64>,
    pub axis_unit: String,
    pub axis_kind: AxisKind,
    pub values: Vec<f64>,
    pub signal_name: String,
    pub signal_type: SignalType,
    pub signal_unit: Option<String>,
    pub role: String,
}

pub fn single_signal_record(
    format: &str,
    reader: &str,
    source: SourceFile,
    signal_spec: SingleSignalSpec,
    targets: BTreeMap<String, Value>,
    metadata: BTreeMap<String, Value>,
    warnings: Vec<String>,
) -> Result<SpectralRecord> {
    let axis = SpectralAxis::new(
        signal_spec.axis_values,
        signal_spec.axis_unit,
        signal_spec.axis_kind,
    )?;
    let signal = SpectralArray::new(
        axis,
        signal_spec.values,
        vec!["x".to_string()],
        signal_spec.signal_type.clone(),
        signal_spec.signal_unit,
        signal_spec.role,
        "file",
    )?;
    let mut signals = BTreeMap::new();
    signals.insert(signal_spec.signal_name, signal);
    let record = SpectralRecord {
        signals,
        signal_type: signal_spec.signal_type,
        targets,
        metadata,
        provenance: provenance(format, reader, source, warnings),
        quality_flags: Vec::new(),
    };
    record.validate_envelope()?;
    Ok(record)
}

pub fn record_from_signals(
    format: &str,
    reader: &str,
    source: SourceFile,
    signals: BTreeMap<String, SpectralArray>,
    dominant: SignalType,
    metadata: BTreeMap<String, Value>,
    warnings: Vec<String>,
) -> Result<SpectralRecord> {
    let record = SpectralRecord {
        signals,
        signal_type: dominant,
        targets: BTreeMap::new(),
        metadata,
        provenance: provenance(format, reader, source, warnings),
        quality_flags: Vec::new(),
    };
    record.validate_envelope()?;
    Ok(record)
}

pub fn parse_number(value: &str) -> Option<f64> {
    let normalized = value.trim().trim_matches('"').replace(',', ".");
    if normalized.is_empty() {
        return None;
    }
    normalized.parse::<f64>().ok()
}

/// Parse tab-delimited or whitespace-delimited vendor measurements.
pub fn measurement_line(
    format: &str,
    line_number: usize,
    line: &str,
    labels: &[&str],
) -> Result<Vec<f64>> {
    if line.contains('\t') {
        measurement_row(format, line_number, line.split('\t'), labels)
    } else {
        measurement_row(format, line_number, line.split_whitespace(), labels)
    }
}

/// Parse an exact-width vendor measurement row without compressing its fields.
fn measurement_row<'a>(
    format: &str,
    line_number: usize,
    mut fields: impl Iterator<Item = &'a str>,
    labels: &[&str],
) -> Result<Vec<f64>> {
    let bad_field = |index: usize, label: &str, reason: &str| {
        nirs4all_formats_core::Error::InvalidRecord(format!(
            "{format} data line {line_number}, field {} ({label}): {reason}",
            index + 1
        ))
    };
    let mut values = Vec::with_capacity(labels.len());
    for (index, label) in labels.iter().enumerate() {
        let field = fields
            .next()
            .filter(|field| !field.trim().is_empty())
            .ok_or_else(|| bad_field(index, label, "missing field"))?;
        let value =
            parse_number(field).ok_or_else(|| bad_field(index, label, "expected a number"))?;
        // IEEE NaN is a missing measurement only in a signal column.
        if !(value.is_finite() || index > 0 && value.is_nan()) {
            return Err(bad_field(index, label, "expected a finite number"));
        }
        values.push(value);
    }
    if fields.next().is_some() {
        return Err(bad_field(labels.len(), "extra field", "unexpected column"));
    }
    Ok(values)
}

pub fn split_delimited(line: &str, delimiter: char) -> Vec<String> {
    // Probes and readers which skip malformed lines treat them as empty.
    split_fields(line, Some(delimiter)).unwrap_or_default()
}

/// Parse one physical line. A missing delimiter means whitespace-separated
/// fields. Explicit delimiters preserve empty cells, including boundary tabs.
pub fn split_fields(line: &str, delimiter: Option<char>) -> Result<Vec<String>> {
    let line = line.trim_start_matches('\u{feff}');
    if !line.contains('"') {
        return Ok(match delimiter {
            Some(d) => line.split(d).map(|s| s.trim().to_string()).collect(),
            None => line.split_whitespace().map(str::to_string).collect(),
        });
    }

    let mut fields = Vec::new();
    let mut chars = line.chars().peekable();
    let mut field = String::new();
    let mut quoted = false;
    let mut closed = false;
    while let Some(c) = chars.next() {
        if quoted {
            if c != '"' {
                field.push(c);
            } else if chars.next_if_eq(&'"').is_some() {
                field.push('"');
            } else {
                quoted = false;
                closed = true;
            }
        } else if delimiter.map_or_else(|| c.is_whitespace(), |d| c == d) {
            if delimiter.is_some() || closed || !field.is_empty() {
                fields.push(if closed {
                    std::mem::take(&mut field)
                } else {
                    field.trim().to_string()
                });
                field.clear();
                closed = false;
            }
        } else if c == '"' && !closed && field.trim().is_empty() {
            field.clear();
            quoted = true;
        } else if c == '"' || (closed && !c.is_whitespace()) {
            return Err(Error::InvalidRecord("malformed quoted field".to_string()));
        } else if !closed {
            field.push(c);
        }
    }
    if quoted {
        return Err(Error::InvalidRecord(
            "unterminated quoted field".to_string(),
        ));
    }
    if delimiter.is_some() || closed || !field.is_empty() {
        fields.push(if closed {
            field
        } else {
            field.trim().to_string()
        });
    }
    Ok(fields)
}

/// Ignore separators in quotes (doubled quotes toggle twice). A comma in
/// every wavelength can outnumber the actual column separators.
pub fn detect_delimiter(line: &str) -> Result<Option<char>> {
    let mut quoted = false;
    let mut comma = false;
    let mut field_comma = false;
    let mut start = 0;
    let mut separator = None;
    let ambiguous = || Error::InvalidRecord("ambiguous mixed column delimiters".to_string());
    // A comma may be a decimal mark or text ("Reflectance, %"), but must not
    // separate a number from another value inside one field.
    let mixed = |field: &str| {
        parse_number(field).is_none() && field.split(',').any(|part| parse_number(part).is_some())
    };
    let line = line.trim_start_matches('\u{feff}');
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ',' if !quoted => {
                comma = true;
                field_comma = true;
            }
            ';' | '\t' if !quoted => {
                if separator.is_some_and(|d| d != c) || (field_comma && mixed(&line[start..i])) {
                    return Err(ambiguous());
                }
                field_comma = false;
                start = i + 1;
                separator = Some(c);
            }
            _ => {}
        }
    }
    if field_comma && separator.is_some() && mixed(&line[start..]) {
        return Err(ambiguous());
    }
    if comma
        && separator.is_none()
        && line.contains(' ')
        && line
            .split_whitespace()
            .all(|cell| !cell.ends_with(',') && parse_number(cell).is_some())
        && line.split_whitespace().nth(1).is_some()
    {
        return Ok(None);
    }
    Ok(separator.or(comma.then_some(',')))
}

/// Trailing delimiters add empty cells without displacing any measurement.
pub fn drop_extra_empty_fields(fields: &mut Vec<String>, width: usize) {
    while fields.len() > width && fields.last().is_some_and(String::is_empty) {
        fields.pop();
    }
}

pub fn data_fields(
    line: &str,
    delimiter: Option<char>,
    width: usize,
    row_index: usize,
) -> Result<Vec<String>> {
    let mut fields = split_fields(line, delimiter)?;
    check_data_fields(&mut fields, delimiter, width, row_index)?;
    Ok(fields)
}

pub fn check_data_fields(
    fields: &mut Vec<String>,
    delimiter: Option<char>,
    width: usize,
    row_index: usize,
) -> Result<()> {
    // Whitespace collapses runs of separators. A short row gives no way
    // to tell which measurement or identifier was omitted.
    if delimiter.is_none() && fields.len() != width {
        return Err(Error::InvalidRecord(format!(
            "whitespace data row {row_index} has {} fields, expected {width}. Use NA for missing values",
            fields.len()
        )));
    }
    drop_extra_empty_fields(fields, width);
    if fields.len() > width {
        return Err(Error::InvalidRecord(format!(
            "data row {row_index} has {} fields, expected at most {width}",
            fields.len()
        )));
    }
    Ok(())
}

pub fn normalize_key(key: &str) -> String {
    key.trim()
        .trim_matches('#')
        .trim()
        .to_ascii_lowercase()
        .replace([' ', '.', '/', '-'], "_")
        .replace(['[', ']', '(', ')'], "")
}

pub fn safe_signal_name(name: &str, fallback: &str) -> String {
    let normalized = normalize_key(name);
    if normalized.is_empty() {
        fallback.to_string()
    } else {
        normalized
    }
}

pub fn signal_type_from_label(label: &str) -> SignalType {
    let lower = label.to_ascii_lowercase();
    let tokens = || lower.split(|ch: char| !ch.is_alphabetic());
    if lower.contains("absorb")
        || lower.contains("absorption")
        || tokens().any(|token| token == "abs")
    {
        SignalType::Absorbance
    } else if lower.contains("reflect") || lower.contains("%r") {
        SignalType::Reflectance
    } else if lower.contains("trans") {
        SignalType::Transmittance
    } else if lower.contains("irradiance") || tokens().any(|token| matches!(token, "irrad" | "irr"))
    {
        SignalType::Irradiance
    } else if lower.contains("radiance") {
        SignalType::Radiance
    } else if lower.contains("aerosol optical thickness")
        || lower.contains("aot")
        || lower.contains("aod")
    {
        SignalType::AerosolOpticalThickness
    } else if lower.contains("uncertainty")
        || lower.contains("standard deviation")
        || lower.contains("stddev")
    {
        SignalType::Uncertainty
    } else if lower.contains("raw")
        || lower.contains("count")
        || lower.contains("sample")
        || lower.contains("dn")
    {
        SignalType::RawCounts
    } else {
        SignalType::Unknown
    }
}

pub(super) const INVERSE_CM: [&str; 6] = ["cm-1", "cm^-1", "cm**-1", "1/cm", "cm⁻¹", "cm−1"];

pub(super) fn is_micrometer_unit(token: &str) -> bool {
    matches!(
        token,
        "um" | "µm"
            | "μm"
            | "micrometer"
            | "micrometers"
            | "micrometre"
            | "micrometres"
            | "micron"
            | "microns"
    )
}

pub(super) fn label_has_micrometer_unit(label: &str) -> bool {
    label
        .split(|ch: char| !ch.is_alphabetic())
        .any(is_micrometer_unit)
}

#[cfg(feature = "fmt-hdf5")]
pub(super) fn axis_kind_from_label(name: &str, unit: Option<&str>) -> AxisKind {
    let name = name.to_ascii_lowercase();
    let compact_name = name.replace([' ', '_', '-'], "");
    let unit = unit.unwrap_or_default().trim().to_ascii_lowercase();
    let compact_unit = unit.replace([' ', '_'], "");
    if compact_name.contains("wavenumber")
        || compact_name == "wn"
        || compact_name.starts_with("wncm")
        || INVERSE_CM
            .iter()
            .any(|spelling| compact_unit.contains(spelling))
    {
        AxisKind::Wavenumber
    } else if compact_name.contains("wavelength")
        || compact_name == "wl"
        || compact_name.starts_with("wlnm")
        || compact_name.contains("lambda")
        || unit.split(|ch: char| !ch.is_alphabetic()).any(|token| {
            matches!(
                token,
                "nm" | "nanometer" | "nanometers" | "nanometre" | "nanometres"
            )
        })
        || label_has_micrometer_unit(&unit)
    {
        AxisKind::Wavelength
    } else {
        AxisKind::Index
    }
}

#[cfg(test)]
#[test]
fn classifies_absorbance_and_radiometric_labels() {
    for (label, expected) in [
        ("Abs.", SignalType::Absorbance),
        ("Relative absorbance", SignalType::Absorbance),
        ("Absorption", SignalType::Absorbance),
        ("Absolute reflectance", SignalType::Reflectance),
        ("Absolute irradiance", SignalType::Irradiance),
        ("Irrad.", SignalType::Irradiance),
        ("Irr.", SignalType::Irradiance),
        ("Spectral radiance", SignalType::Radiance),
        ("Absolute", SignalType::Unknown),
        ("Mirror", SignalType::Unknown),
    ] {
        assert_eq!(signal_type_from_label(label), expected, "{label}");
    }
}

#[cfg(all(test, feature = "fmt-hdf5"))]
#[test]
fn classifies_axis_units_on_generic_names() {
    for (unit, expected) in [
        ("cm-1", AxisKind::Wavenumber),
        ("Wavenumber (cm-1)", AxisKind::Wavenumber),
        ("cm**-1", AxisKind::Wavenumber),
        ("nm", AxisKind::Wavelength),
        ("Wavelength (nm)", AxisKind::Wavelength),
        ("µm", AxisKind::Wavelength),
        ("cm", AxisKind::Index),
        ("number", AxisKind::Index),
    ] {
        assert_eq!(axis_kind_from_label("x", Some(unit)), expected, "{unit}");
    }
}

/// Convert a stored number to `f64`, refusing an integer that would be rounded.
pub(super) trait IntoF64 {
    fn into_f64(self) -> Result<f64>;
}

macro_rules! impl_into_f64 {
    ($($ty:ty),*) => {
        $(impl IntoF64 for $ty {
            fn into_f64(self) -> Result<f64> {
                Ok(f64::from(self))
            }
        })*
    };
}

impl_into_f64!(f32, f64, i8, u8, i16, u16, i32, u32);

macro_rules! impl_exact_into_f64 {
    ($($ty:ty),*) => {
        $(impl IntoF64 for $ty {
            fn into_f64(self) -> Result<f64> {
                let value = self as f64;
                // A round trip through a 64-bit type can saturate at its bound.
                if value as i128 != self as i128 {
                    return Err(Error::InvalidRecord(format!(
                        "64-bit integer {self} cannot be represented exactly as f64"
                    )));
                }
                Ok(value)
            }
        })*
    };
}

impl_exact_into_f64!(i64, u64);
