//! Synthetic CDF-5 and HDF5 files exercise the public reader without native libraries.
#![cfg(feature = "fmt-hdf5")]

use std::sync::Arc;

use nirs4all_formats::{open_bytes, open_with_sidecars, AxisKind, InMemorySidecars, SignalType};

const BYTE: u32 = 1;
const CHAR: u32 = 2;
const SHORT: u32 = 3;
const INT: u32 = 4;
const FLOAT: u32 = 5;
const DOUBLE: u32 = 6;
const INT64: u32 = 10;
const UINT64: u32 = 11;

struct Variable {
    name: String,
    dimensions: Vec<u64>,
    kind: u32,
    data: Vec<u8>,
    attributes: Vec<(&'static str, u32, Vec<u8>)>,
}

impl Variable {
    fn shorts(name: &str, dimensions: &[u64], values: &[i16]) -> Self {
        Self {
            name: name.into(),
            dimensions: dimensions.into(),
            kind: SHORT,
            data: shorts(values),
            attributes: vec![],
        }
    }

    fn attr(mut self, name: &'static str, kind: u32, bytes: impl Into<Vec<u8>>) -> Self {
        self.attributes.push((name, kind, bytes.into()));
        self
    }
}

fn shorts(values: &[i16]) -> Vec<u8> {
    values.iter().flat_map(|x| x.to_be_bytes()).collect()
}

fn name(bytes: &mut Vec<u8>, value: &str) {
    bytes.extend((value.len() as u64).to_be_bytes());
    bytes.extend(value.as_bytes());
    bytes.resize(bytes.len().next_multiple_of(4), 0);
}

/// CDF-5 uses big-endian 64-bit counts, dimension IDs and file offsets.
fn cdf5(dimensions: &[(&str, u64)], variables: Vec<Variable>) -> Vec<u8> {
    let mut bytes = b"CDF\x05".to_vec();
    bytes.extend(0_u64.to_be_bytes()); // no unlimited dimension
    bytes.extend(10_u32.to_be_bytes()); // dimensions
    bytes.extend((dimensions.len() as u64).to_be_bytes());
    for (key, size) in dimensions {
        name(&mut bytes, key);
        bytes.extend(size.to_be_bytes());
    }
    bytes.extend([0; 12]); // no global attributes
    bytes.extend(11_u32.to_be_bytes()); // variables
    bytes.extend((variables.len() as u64).to_be_bytes());
    let mut payloads = vec![];
    for variable in variables {
        name(&mut bytes, &variable.name);
        bytes.extend((variable.dimensions.len() as u64).to_be_bytes());
        for dimension in variable.dimensions {
            bytes.extend(dimension.to_be_bytes());
        }
        let tag = if variable.attributes.is_empty() {
            0_u32
        } else {
            12
        };
        bytes.extend(tag.to_be_bytes());
        bytes.extend((variable.attributes.len() as u64).to_be_bytes());
        for (key, kind, data) in variable.attributes {
            name(&mut bytes, key);
            bytes.extend(kind.to_be_bytes());
            let width = match kind {
                BYTE | CHAR => 1,
                SHORT => 2,
                INT => 4,
                DOUBLE | INT64 | UINT64 => 8,
                _ => unreachable!(),
            };
            bytes.extend(((data.len() / width) as u64).to_be_bytes());
            bytes.extend(data);
            bytes.resize(bytes.len().next_multiple_of(4), 0);
        }
        bytes.extend(variable.kind.to_be_bytes());
        bytes.extend((variable.data.len().next_multiple_of(4) as u64).to_be_bytes());
        payloads.push((bytes.len(), variable.data));
        bytes.extend([0; 8]);
    }
    for (position, data) in payloads {
        let start = bytes.len() as u64;
        bytes[position..position + 8].copy_from_slice(&start.to_be_bytes());
        bytes.extend(data);
        bytes.resize(bytes.len().next_multiple_of(4), 0);
    }
    bytes
}

#[test]
fn masks_stored_codes_before_unpacking_and_joins_by_dimension() {
    let bytes = cdf5(
        &[("sample", 2), ("band", 3), ("calibration", 2)],
        vec![
            Variable::shorts("wavelength", &[1], &[2000, 1800, 1600])
                .attr("units", CHAR, "cm-1")
                .attr("scale_factor", DOUBLE, 0.5_f64.to_be_bytes()),
            Variable::shorts("spectra", &[0, 1], &[10, 20, 30, 11, i16::MIN, 31])
                .attr("long_name", CHAR, "Surface reflectance")
                .attr("units", CHAR, "%")
                .attr("scale_factor", DOUBLE, 0.01_f64.to_be_bytes())
                .attr("add_offset", DOUBLE, 1.0_f64.to_be_bytes())
                .attr("_FillValue", SHORT, shorts(&[i16::MIN]))
                .attr("valid_range", SHORT, shorts(&[10, 31]))
                .attr("ancillary_variables", CHAR, "correction")
                .attr("coordinates", CHAR, "site"),
            Variable::shorts("moisture", &[0], &[50, -2])
                .attr("missing_value", SHORT, shorts(&[-1, -2]))
                .attr("scale_factor", DOUBLE, 0.1_f64.to_be_bytes()),
            Variable::shorts("assay", &[0], &[1, 2]).attr("role", CHAR, "target"),
            Variable::shorts("gain", &[2], &[22, 33]),
            Variable::shorts("sample", &[0], &[71, 72]),
            Variable::shorts("site", &[0], &[4, 5]),
            Variable::shorts("correction", &[0], &[6, 7]),
            Variable::shorts("batch", &[0], &[8, 9]).attr("role", CHAR, "metadata"),
            Variable::shorts("quality", &[0], &[0, 1]).attr("flag_meanings", CHAR, "ok bad"),
        ],
    );
    let records = open_bytes("packed.nc", &bytes).unwrap();
    assert_eq!(records.len(), 2);
    let signal = &records[0].signals["reflectance"];
    assert_eq!(signal.signal_type, SignalType::Reflectance);
    assert_eq!(signal.unit.as_deref(), Some("%"));
    assert_eq!(signal.axis.kind, AxisKind::Wavenumber);
    assert_eq!(signal.axis.unit, "cm-1");
    assert_eq!(signal.axis.values, [1000., 900., 800.]);
    assert_eq!(signal.values, [1.1, 1.2, 1.3]);
    assert!(records[0].quality_flags.is_empty());
    let second = &records[1].signals["reflectance"].values;
    assert_eq!(second[0], 1.11);
    assert!(second[1].is_nan());
    assert_eq!(second[2], 1.31);
    assert_eq!(records[1].quality_flags, ["missing_values"]);
    assert_eq!(records[0].targets.len(), 2);
    assert_eq!(records[0].targets["moisture"], 5.0);
    assert!(records[1].targets["moisture"].is_null());
    assert_eq!(records[1].targets["assay"], 2.0);
    assert_eq!(
        records[0].provenance.warnings,
        ["netcdf_inferred_sample_targets: moisture"]
    );
    let aux = &records[1].metadata["sample_variables"];
    assert_eq!(aux["sample"], 72.0);
    assert_eq!(aux["site"], 5.0);
    assert_eq!(aux["correction"], 7.0);
    assert_eq!(aux["batch"], 9.0);
    assert_eq!(aux["quality"], 1.0);
    assert!(aux.get("gain").is_none());
}

#[test]
fn plain_hdf5_has_no_declared_netcdf_dimensions() {
    // The existing HDF5 fixture has spectra, wavelengths and protein, but
    // no dimension scales. The backend synthesises names based on length.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../samples/hdf5/synthetic_nirs.h5");
    let bytes = std::fs::read(path).unwrap();
    let error = open_bytes("plain.nc", &bytes).unwrap_err().to_string();
    assert!(
        error.contains("declared sample and band dimensions"),
        "{error}"
    );
}

#[test]
fn equal_lengths_do_not_make_an_axis_and_missing_coordinates_are_refused() {
    for (dimension, last) in [(0, 502), (1, -99)] {
        let bytes = cdf5(
            &[("sample", 2), ("band", 2)],
            vec![
                Variable::shorts("wavelength", &[dimension], &[501, last]).attr(
                    "_FillValue",
                    SHORT,
                    shorts(&[-99]),
                ),
                Variable::shorts("spectra", &[0, 1], &[1, 2, 3, 4]),
            ],
        );
        let error = open_bytes("invalid.nc", &bytes).unwrap_err().to_string();
        assert!(error.contains("axis"), "{error}");
    }
}

#[test]
fn double_missing_codes_mask_float_measurements_and_free_text_keeps_the_signal_type() {
    let floats =
        |values: &[f32]| -> Vec<u8> { values.iter().flat_map(|x| x.to_be_bytes()).collect() };
    for (units, name, kind) in [
        ("absorbance", "absorbance", SignalType::Absorbance),
        ("1", "spectra", SignalType::Unknown),
    ] {
        let mut spectra = Variable::shorts("spectra", &[0, 1], &[])
            .attr(
                "long_name",
                CHAR,
                "Fourier transform spectra of soil samples",
            )
            .attr("units", CHAR, units)
            .attr("_FillValue", DOUBLE, 1e20_f64.to_be_bytes())
            .attr(
                "missing_value",
                DOUBLE,
                [(-1.1_f64).to_be_bytes(), (-999.9_f64).to_be_bytes()].concat(),
            );
        spectra.kind = FLOAT;
        spectra.data = floats(&[0.5, 1e20, -1.1, -999.9]);
        let bytes = cdf5(
            &[("sample", 1), ("band", 4)],
            vec![
                Variable::shorts("wavelength", &[1], &[501, 502, 503, 504]),
                spectra,
                Variable::shorts("acquired", &[0], &[12]).attr(
                    "units",
                    CHAR,
                    "days since 2021-03-29",
                ),
                Variable::shorts("lat", &[0], &[43]).attr("units", CHAR, "degrees_north"),
            ],
        );
        let records = open_bytes("float.nc", &bytes).unwrap();
        let signal = &records[0].signals[name];
        assert_eq!(signal.signal_type, kind);
        assert_eq!(signal.values[0], 0.5);
        assert!(signal.values[1..].iter().all(|value| value.is_nan()));
        assert_eq!(records[0].quality_flags, ["missing_values"]);
        assert!(records[0].targets.is_empty());
        assert!(records[0].provenance.warnings.is_empty());
        let aux = &records[0].metadata["sample_variables"];
        assert_eq!(aux["acquired"], 12.0);
        assert_eq!(aux["lat"], 43.0);
    }
}

#[test]
fn wide_codes_do_not_mask_adjacent_integers_or_round_measurements_and_targets() {
    let file = |kind, value: u64, target: i64| {
        let mut spectra = Variable::shorts("spectra", &[0, 1], &[]).attr(
            "_FillValue",
            kind,
            ((1_u64 << 53) + 1).to_be_bytes(),
        );
        spectra.kind = kind;
        spectra.data = [value.to_be_bytes(), ((1_u64 << 53) + 1).to_be_bytes()].concat();
        let mut response = Variable::shorts("assay", &[0], &[]);
        response.kind = INT64;
        response.data = target.to_be_bytes().into();
        cdf5(
            &[("sample", 1), ("band", 2)],
            vec![
                Variable::shorts("wavelength", &[1], &[501, 502]),
                spectra,
                response,
            ],
        )
    };
    for kind in [INT64, UINT64] {
        let records = open_bytes("wide.nc", &file(kind, 1 << 53, 5)).unwrap();
        let signal = &records[0].signals["spectra"];
        assert_eq!(signal.signal_type, SignalType::Unknown);
        assert_eq!(signal.values[0], 9007199254740992.0);
        assert!(signal.values[1].is_nan());
        for bytes in [file(kind, (1 << 53) + 3, 5), file(kind, 0, -(1 << 53) - 1)] {
            let error = open_bytes("rounded.nc", &bytes).unwrap_err().to_string();
            assert!(error.contains("cannot be represented exactly"), "{error}");
        }
    }
}

#[test]
fn unsigned_short_masks_and_checks_range_before_scaling() {
    let bytes = cdf5(
        &[("sample", 1), ("band", 7)],
        vec![
            Variable::shorts("wavelength", &[1], &[501, 502, 503, 504, 505, 506, 507]),
            Variable::shorts("spectra", &[0, 1], &[-25536, 20, -4, -3, -2, -1, 0])
                .attr("_Unsigned", CHAR, "true")
                .attr("valid_range", SHORT, shorts(&[1, -2]))
                .attr("_FillValue", SHORT, shorts(&[-2]))
                .attr("missing_value", SHORT, shorts(&[-3, -4]))
                .attr("scale_factor", DOUBLE, 0.0001_f64.to_be_bytes()),
            Variable::shorts("target", &[0], &[-25536])
                .attr("_Unsigned", CHAR, "TRUE")
                .attr("valid_min", SHORT, shorts(&[-25536]))
                .attr("valid_max", INT, 65535_i32.to_be_bytes())
                .attr("add_offset", DOUBLE, (-2.0_f64).to_be_bytes()),
        ],
    );
    let records = open_bytes("packed.nc", &bytes).unwrap();
    let values = &records[0].signals["spectra"].values;
    // The sample's first stored short represents unsigned 40000.
    assert_eq!(values[..2], [4.0, 0.002]);
    assert!(values[2..].iter().all(|value| value.is_nan()));
    assert_eq!(records[0].quality_flags, ["missing_values"]);
    assert_eq!(records[0].targets["target"], 39998.);
}

#[test]
fn unsigned_byte_and_int_reinterpret_the_full_storage_width() {
    let mut spectra = Variable::shorts("spectra", &[0, 1], &[])
        .attr("_Unsigned", CHAR, "true")
        .attr("_FillValue", BYTE, [255]);
    spectra.kind = BYTE;
    spectra.data = vec![128, 254, 255];
    let mut axis = Variable::shorts("wavelength", &[1], &[])
        .attr("_Unsigned", CHAR, "true")
        .attr("valid_max", INT, (-1_i32).to_be_bytes());
    axis.kind = INT;
    axis.data = [1_i32, i32::MIN, -1]
        .into_iter()
        .flat_map(i32::to_be_bytes)
        .collect();
    let bytes = cdf5(&[("sample", 1), ("band", 3)], vec![axis, spectra]);
    let records = open_bytes("unsigned.nc", &bytes).unwrap();
    let signal = &records[0].signals["spectra"];
    assert_eq!(signal.axis.values, [1., 2147483648., 4294967295.]);
    assert_eq!(signal.values[..2], [128., 254.]);
    assert!(signal.values[2].is_nan());
}

#[test]
fn unsigned_flag_and_stored_bounds_must_be_unambiguous() {
    let read = |spectra| {
        let bytes = cdf5(
            &[("sample", 1), ("band", 2)],
            vec![Variable::shorts("wavelength", &[1], &[501, 502]), spectra],
        );
        open_bytes("packed.nc", &bytes)
    };
    let packed =
        |flag: &str| Variable::shorts("spectra", &[0, 1], &[-1, 20]).attr("_Unsigned", CHAR, flag);
    assert_eq!(
        read(packed("false")).unwrap()[0].signals["spectra"].values,
        [-1., 20.]
    );
    let mut wide = packed("true");
    wide.kind = INT64;
    wide.data = [(-1_i64).to_be_bytes(), 20_i64.to_be_bytes()].concat();
    for invalid in [
        wide,
        packed("maybe"),
        packed("true").attr("_FillValue", INT, 65536_i32.to_be_bytes()),
        packed("true").attr("missing_value", DOUBLE, 0.5_f64.to_be_bytes()),
        packed("true").attr("valid_range", SHORT, shorts(&[-1, 0])),
        packed("true")
            .attr("valid_range", SHORT, shorts(&[0, -1]))
            .attr("valid_min", SHORT, shorts(&[1])),
    ] {
        let error = read(invalid).unwrap_err().to_string();
        assert!(
            error.contains("spectra") && error.contains("_Unsigned"),
            "{error}"
        );
    }
}

#[test]
fn microtops_double_channels_honor_stored_codes_and_scaling() {
    let bytes = include_bytes!("fixtures/netcdf_microtops/packed.nc");
    let records = open_bytes("microtops.nc", bytes).unwrap();
    assert_eq!(records.len(), 4);
    assert_eq!(records[0].signals["aot"].axis.values, [440., 870.]);
    assert_eq!(records[0].signals["aot"].values, [0.5, 0.5]);
    assert_eq!(records[0].signals["aot_std"].values, [0.0625, 0.0625]);
    assert_eq!(records[0].metadata["number_obs"], 5);
    assert!(records[1].metadata["number_obs"].is_null());
    assert!(records[0].quality_flags.is_empty());
    for record in &records[1..] {
        assert!(record.signals["aot"]
            .values
            .iter()
            .all(|value| value.is_nan()));
        assert_eq!(record.quality_flags, ["missing_values"]);
    }
    assert!(records[3].signals["aot_std"]
        .values
        .iter()
        .all(|value| value.is_nan()));
}

fn arm_variables(units: &str) -> Vec<Variable> {
    let mut vars = vec![Variable::shorts("time", &[0], &[0, 600]).attr("units", CHAR, units)];
    for prefix in [
        "hemisp_narrowband",
        "diffuse_hemisp_narrowband",
        "direct_normal_narrowband",
        "direct_horizontal_narrowband",
        "alltime_hemisp_narrowband",
        "direct_diffuse_ratio",
    ] {
        for band in 1..=7 {
            let below_minimum = prefix == "hemisp_narrowband" && band == 7;
            let first = if below_minimum { -3 } else { 123 };
            vars.push(
                Variable::shorts(&format!("{prefix}_filter{band}"), &[0], &[first, -9999])
                    .attr("valid_min", SHORT, shorts(&[0]))
                    .attr("_FillValue", SHORT, shorts(&[-9999])),
            );
            if prefix == "hemisp_narrowband" {
                let qc = if below_minimum { 2 } else { 0 };
                vars.push(Variable::shorts(
                    &format!("qc_{prefix}_filter{band}"),
                    &[0],
                    &[qc, 1],
                ));
            }
        }
    }
    vars
}

#[test]
fn arm_cannot_align_filter_or_qc_series_by_length_alone() {
    for name in ["hemisp_narrowband_filter7", "qc_hemisp_narrowband_filter7"] {
        let mut vars = arm_variables("seconds since 2021-03-29");
        vars.iter_mut()
            .find(|var| var.name == name)
            .unwrap()
            .dimensions = vec![1];
        let bytes = cdf5(&[("time", 2), ("calibration", 2)], vars);
        let error = open_bytes("arm.nc", &bytes).unwrap_err().to_string();
        assert!(
            error.contains(name) && error.contains("time dimension"),
            "{error}"
        );
    }
}

#[test]
fn shared_arm_rules_respect_dates_midnight_and_invalid_time_units() {
    let read = |units: &str| {
        let vars = arm_variables(units);
        let sidecars = InMemorySidecars::new().with(
            "arm.yaml",
            b"hemisp_narrowband_filter1:
  Suspect:
    Overnight:
      - 2021-03-28 23:59, 2021-03-29 00:01
  Incorrect:
    Today:
      - 2021-03-29 00:09, 2021-03-29 00:11
    Tomorrow:
      - 2021-03-30 00:09, 2021-03-30 00:11
"
            .to_vec(),
        );
        open_with_sidecars(
            "arm_20210329.nc",
            &cdf5(&[("time", 2)], vars),
            Arc::new(sidecars),
        )
        .unwrap()
    };
    for units in [
        "seconds since 2021-03-29 00:00:00 0:00",
        "seconds since 2021-03-29",
        "seconds since 2021-03-29 02:30:00 +02:30",
    ] {
        let records = read(units);
        let flags = |index: usize| {
            records[index].metadata["arm_mfrsr_qc_sidecar_flags"]
                .as_array()
                .unwrap()
        };
        assert_eq!(flags(0)[0]["reason"], "Overnight");
        assert_eq!(flags(1).len(), 1);
        assert_eq!(flags(1)[0]["reason"], "Today");
        assert_eq!(records[0].signals["hemispheric_irradiance"].values[6], -3.0);
        assert_eq!(records[0].metadata["qc_hemispheric_irradiance"][6], 2);
        assert!(records[0]
            .quality_flags
            .iter()
            .any(|flag| flag == "hemispheric_irradiance_qc_nonzero"));
        assert!(records[1].signals["hemispheric_irradiance"].values[0].is_nan());
        assert!(records[1]
            .quality_flags
            .iter()
            .any(|flag| flag == "missing_values"));
    }
    for record in read("seconds since invalid") {
        assert!(!record.metadata.contains_key("arm_mfrsr_qc_sidecar_flags"));
        assert!(record
            .provenance
            .warnings
            .iter()
            .any(|warning| warning == "arm_mfrsr_qc_skipped_invalid_time_units"));
    }
}
