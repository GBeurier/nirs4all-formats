use std::collections::BTreeMap;

use serde::de::IntoDeserializer;
use serde::{Deserialize, Deserializer, Serialize};

use crate::SpectralRecord;

/// Canonical signal type shared across all loaders and bindings.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalType {
    Absorbance,
    Reflectance,
    Transmittance,
    Radiance,
    Irradiance,
    RawCounts,
    SingleBeam,
    Interferogram,
    KubelkaMunk,
    Derivative,
    Preprocessed,
    AerosolOpticalThickness,
    Uncertainty,
    Unknown,
}

/// Lower-case words of a signal's name and role.
fn words(name: &str, role: &str) -> Vec<String> {
    format!("{name} {role}")
        .to_ascii_lowercase()
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

/// Whether the name or the role of a signal has one of these lower-case words.
pub fn has_word(name: &str, role: &str, wanted: &[&str]) -> bool {
    words(name, role)
        .iter()
        .any(|word| wanted.contains(&word.as_str()))
}

/// References are named or given roles such as `white_reference`,
/// `dark_reference`, `reference`, `Reference Spectrum` or `Norm. DN (Ref.)`.
pub fn is_reference(name: &str, role: &str) -> bool {
    has_word(name, role, &["reference", "ref", "white", "dark"])
}

/// Dark references, a part of [`is_reference`].
pub fn is_dark(name: &str, role: &str) -> bool {
    has_word(name, role, &["dark"])
}

/// Calibration curves of the instrument, such as `irradiance_calibration`.
pub fn is_calibration(name: &str, role: &str) -> bool {
    has_word(name, role, &["calibration"])
}

/// What the choice of a default signal reads of a record, without its values.
/// A serialized [`SpectralRecord`] deserializes as one.
#[derive(Clone, Debug, Deserialize)]
pub struct RecordOutline {
    pub signals: BTreeMap<String, SignalOutline>,
    #[serde(deserialize_with = "any_type")]
    pub signal_type: SignalType,
}

/// Type and role of one signal of a [`RecordOutline`].
#[derive(Clone, Debug, Deserialize)]
pub struct SignalOutline {
    #[serde(deserialize_with = "any_type")]
    pub signal_type: SignalType,
    pub role: String,
}

/// Records built by hand may name a type that is not in the list.
fn any_type<'de, D: Deserializer<'de>>(deserializer: D) -> Result<SignalType, D::Error> {
    let name = String::deserialize(deserializer)?;
    let known: Result<_, serde::de::value::Error> =
        SignalType::deserialize(name.into_deserializer());
    Ok(known.unwrap_or(SignalType::Unknown))
}

/// The signal to load from the records of one file when the user names none.
///
/// The first of: a signal named absorbance, reflectance or transmittance; a
/// signal of one of these types; a signal of the type of its record, unless
/// that is raw counts; any other signal of the sample; its raw counts or
/// single beam; its interferogram. Equal signals go by name, `signal` first.
/// A reference, dark, calibration or uncertainty is the answer only for
/// records that hold nothing else, such as a background file, in the same order.
pub fn default_signal(records: &[SpectralRecord]) -> Option<&str> {
    first_choice(records.iter().flat_map(|record| {
        let signals = record.signals.iter();
        signals.map(|(name, s)| (name.as_str(), &*s.role, &s.signal_type, &record.signal_type))
    }))
}

/// [`default_signal`] for a binding that holds the records in its own objects.
pub fn default_signal_of(records: &[RecordOutline]) -> Option<&str> {
    first_choice(records.iter().flat_map(|record| {
        let signals = record.signals.iter();
        signals.map(|(name, s)| (name.as_str(), &*s.role, &s.signal_type, &record.signal_type))
    }))
}

/// Best of the signals given as name, role, type and type of the record.
fn first_choice<'a>(
    signals: impl Iterator<Item = (&'a str, &'a str, &'a SignalType, &'a SignalType)>,
) -> Option<&'a str> {
    let rank = |(name, role, kind, main): (&'a str, &str, &SignalType, &SignalType)| {
        let named = ["absorbance", "reflectance", "transmittance", "signal"]
            .iter()
            .position(|known| *known == name)
            .unwrap_or(4);
        let beside = is_reference(name, role)
            || is_calibration(name, role)
            || *kind == SignalType::Uncertainty;
        let group = match kind {
            _ if named < 3 => 0,
            SignalType::Absorbance => 1,
            SignalType::Reflectance => 2,
            SignalType::Transmittance => 3,
            kind if kind == main && *kind != SignalType::RawCounts => 4,
            SignalType::RawCounts | SignalType::SingleBeam => 6,
            SignalType::Interferogram => 7,
            _ => 5,
        };
        (beside, group, named, name)
    };
    signals.map(rank).min().map(|(.., name)| name)
}
