//! Decoder for the univariate, equal-length classification profile of .ts files.

use std::collections::{BTreeMap, HashSet};

use nirs4all_formats_core::{Error, Result};

/// An original univariate .ts classification table.
#[derive(Debug, PartialEq, Eq)]
pub struct TimeSeries {
    pub problem_name: String,
    pub series_length: usize,
    /// Classes in the order of the file's @classLabel declaration.
    pub classes: Vec<String>,
    pub observations: Vec<TimeSeriesObservation>,
}

/// A series and its original class. Numeric values retain their decimal tokens.
/// An explicit missing-value marker is represented by `None`.
#[derive(Debug, PartialEq, Eq)]
pub struct TimeSeriesObservation {
    pub values: Vec<Option<String>>,
    pub class: String,
}

/// Decode an untimestamped univariate .ts classification file with a fixed series length.
///
/// Lines starting with `#` are comments. Timestamp tuples, multiple dimensions,
/// regression labels, and variable-length series require a different profile.
pub fn read_timeseries(bytes: &[u8]) -> Result<TimeSeries> {
    let text = std::str::from_utf8(bytes)
        .map_err(|error| invalid(format!("Invalid UTF-8: {error}")))?
        .trim_start_matches('\u{feff}');
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'));
    let mut fields = BTreeMap::new();
    loop {
        let line = lines
            .next()
            .ok_or_else(|| invalid("Missing @data declaration"))?;
        if line.eq_ignore_ascii_case("@data") {
            break;
        }
        let (key, value) = line
            .split_once(char::is_whitespace)
            .filter(|(key, value)| key.starts_with('@') && !value.trim().is_empty())
            .ok_or_else(|| invalid("Invalid header declaration"))?;
        if fields
            .insert(key.to_ascii_lowercase(), value.trim())
            .is_some()
        {
            return Err(invalid(format!("Duplicate header declaration {key}")));
        }
    }

    for (key, expected) in [
        ("@timestamps", "false"),
        ("@univariate", "true"),
        ("@equallength", "true"),
    ] {
        if !fields
            .get(key)
            .is_some_and(|value| value.eq_ignore_ascii_case(expected))
        {
            return Err(invalid(format!("Expected {key} {expected}")));
        }
    }
    let missing = match fields.get("@missing") {
        None => false,
        Some(value) if value.eq_ignore_ascii_case("false") => false,
        Some(value) if value.eq_ignore_ascii_case("true") => true,
        Some(_) => return Err(invalid("Invalid @missing flag")),
    };
    let problem_name = fields
        .get("@problemname")
        .ok_or_else(|| invalid("Missing @problemName declaration"))?
        .to_string();
    let series_length = fields
        .get("@serieslength")
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|&value| value > 0)
        .ok_or_else(|| invalid("Missing or invalid @seriesLength declaration"))?;

    let mut class_tokens = fields
        .get("@classlabel")
        .ok_or_else(|| invalid("Missing @classLabel declaration"))?
        .split_whitespace();
    if !class_tokens
        .next()
        .is_some_and(|flag| flag.eq_ignore_ascii_case("true"))
    {
        return Err(invalid("Expected @classLabel true"));
    }
    let classes: Vec<_> = class_tokens.map(str::to_owned).collect();
    let declared: HashSet<_> = classes.iter().map(String::as_str).collect();
    if classes.is_empty() || classes.len() != declared.len() {
        return Err(invalid("Missing or repeated class declaration"));
    }

    let mut observations = Vec::new();
    for (index, line) in lines.enumerate() {
        let row = index + 1;
        let (samples, class) = line
            .rsplit_once(':')
            .ok_or_else(|| invalid(format!("Missing class in observation {row}")))?;
        let class = class.trim();
        if !declared.contains(class) {
            return Err(invalid(format!("Undeclared class in observation {row}")));
        }
        let values = samples
            .split(',')
            .map(|token| {
                let token = token.trim();
                if token == "?" && missing {
                    Ok(None)
                } else if token.parse::<f64>().is_ok_and(f64::is_finite) {
                    Ok(Some(token.to_owned()))
                } else {
                    Err(invalid(format!(
                        "Invalid numeric token in observation {row}"
                    )))
                }
            })
            .collect::<Result<Vec<_>>>()?;
        if values.len() != series_length {
            return Err(invalid(format!(
                "Incorrect series length in observation {row}"
            )));
        }
        observations.push(TimeSeriesObservation {
            values,
            class: class.to_owned(),
        });
    }
    if observations.is_empty() {
        return Err(invalid("No observations after @data"));
    }
    Ok(TimeSeries {
        problem_name,
        series_length,
        classes,
        observations,
    })
}

fn invalid(message: impl std::fmt::Display) -> Error {
    Error::InvalidRecord(format!(".ts: {message}"))
}

#[cfg(test)]
mod tests {
    use super::read_timeseries;

    const HEADER: &str = "\u{feff}# notes\r\n@problemName Example\n@timestamps false\n@univariate true\n@equalLength true\n@seriesLength 2\n@classLabel true z a\n";

    #[test]
    fn keeps_decimal_spelling_and_declared_class_order() {
        let file = format!("{HEADER}@DATA\n 1.2300000000000000001, -3E-7 : a\n0,2:z\n");
        let series = read_timeseries(file.as_bytes()).unwrap();
        assert_eq!(series.problem_name, "Example");
        assert_eq!(series.classes, ["z", "a"]);
        assert_eq!(series.observations[0].class, "a");
        assert_eq!(
            series.observations[0].values[0].as_deref(),
            Some("1.2300000000000000001")
        );
        assert_eq!(series.observations[0].values[1].as_deref(), Some("-3E-7"));
    }

    #[test]
    fn requires_a_supported_shape_and_explicit_missing_marker() {
        for data in [
            "@data\n1:z",
            "@data\n1,2:other",
            "@data\nNaN,2:z",
            "@data\n1,2:3,4:z",
            "@data\n1,?:z",
            "1,2:z",
        ] {
            assert!(read_timeseries(format!("{HEADER}{data}").as_bytes()).is_err());
        }
        let series =
            read_timeseries(format!("{HEADER}@missing true\n@data\n1,?:z").as_bytes()).unwrap();
        assert_eq!(series.observations[0].values[1], None);
    }
}
