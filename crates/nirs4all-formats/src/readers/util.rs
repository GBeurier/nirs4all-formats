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
    line.split(delimiter)
        .map(|part| part.trim().trim_matches('"').to_string())
        .collect()
}

pub fn detect_delimiter(line: &str) -> char {
    let candidates = [',', ';', '\t'];
    candidates
        .into_iter()
        .max_by_key(|candidate| line.matches(*candidate).count())
        .unwrap_or(',')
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
    if lower.contains("abs") {
        SignalType::Absorbance
    } else if lower.contains("reflect") || lower.contains("%r") {
        SignalType::Reflectance
    } else if lower.contains("trans") {
        SignalType::Transmittance
    } else if lower.contains("radiance") {
        SignalType::Radiance
    } else if lower.contains("irradiance") || lower.contains("irr") {
        SignalType::Irradiance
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
