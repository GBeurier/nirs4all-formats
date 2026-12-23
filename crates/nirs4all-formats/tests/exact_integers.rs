//! 64-bit integers are read exactly or refused, never rounded.
//!
//! 2^53 is the last integer before double precision skips odd numbers, so
//! 2^53 + 1 has no exact value while 2^53 + 2 has one.

use std::path::Path;

use nirs4all_formats::open_bytes;

const EXACT: i64 = (1 << 53) + 2;
const ROUNDED: i64 = (1 << 53) + 1;

/// A NumPy 1.0 file with the given header fields and payload.
fn npy(descr: &str, shape: &str, payload: &[u8]) -> Vec<u8> {
    let mut header = format!("{{'descr': '{descr}', 'fortran_order': False, 'shape': {shape}, }}");
    while !(10 + header.len() + 1).is_multiple_of(64) {
        header.push(' ');
    }
    header.push('\n');
    let mut bytes = b"\x93NUMPY\x01\x00".to_vec();
    bytes.extend((header.len() as u16).to_le_bytes());
    bytes.extend(header.as_bytes());
    bytes.extend(payload);
    bytes
}

fn values(name: &str, bytes: &[u8]) -> Result<Vec<Vec<f64>>, String> {
    open_bytes(Path::new(name), bytes)
        .map(|records| {
            let signal = |r: &nirs4all_formats::SpectralRecord| {
                r.signals.values().next().unwrap().values.clone()
            };
            records.iter().map(signal).collect()
        })
        .map_err(|error| error.to_string())
}

#[test]
fn numpy_integers_are_exact_or_refused() {
    let signed = |value: i64| [value.to_le_bytes(), 3_i64.to_le_bytes()].concat();
    assert_eq!(
        values("x.npy", &npy("<i8", "(1, 2)", &signed(EXACT))).unwrap(),
        [[9007199254740994.0, 3.0]]
    );
    for value in [ROUNDED, -ROUNDED, i64::MAX] {
        let error = values("x.npy", &npy("<i8", "(1, 2)", &signed(value))).unwrap_err();
        assert!(error.contains(&value.to_string()), "{error}");
    }
    let big_endian = [u64::MAX.to_be_bytes(), 3_u64.to_be_bytes()].concat();
    let error = values("x.npy", &npy(">u8", "(1, 2)", &big_endian)).unwrap_err();
    assert!(error.contains("18446744073709551615"), "{error}");
}

#[test]
fn numpy_vectors_and_missing_values_keep_their_shape() {
    let floats =
        |values: &[f64]| -> Vec<u8> { values.iter().flat_map(|v| v.to_le_bytes()).collect() };
    let vector = npy("<f8", "(3,)", &floats(&[0.1, 0.2, 0.1 + 0.2]));
    assert_eq!(
        values("x.npy", &vector).unwrap(),
        [[0.1, 0.2, 0.30000000000000004]]
    );
    let read = values("x.npy", &npy("<f8", "(2, 1)", &floats(&[f64::NAN, 2.5]))).unwrap();
    assert!(read[0][0].is_nan());
    assert_eq!(read[1], [2.5]);
}

#[cfg(feature = "fmt-matlab")]
mod matlab {
    use super::*;

    /// One MATLAB v5 element: type, length and padded data.
    fn element(kind: u32, data: &[u8]) -> Vec<u8> {
        let mut bytes = [kind.to_le_bytes(), (data.len() as u32).to_le_bytes()].concat();
        bytes.extend(data);
        bytes.resize(bytes.len().next_multiple_of(8), 0);
        bytes
    }

    /// A real matrix of the array `class` stored with the `kind` data type.
    fn matrix(name: &str, class: u32, rows: i32, cols: i32, kind: u32, data: &[u8]) -> Vec<u8> {
        let mut body = element(6, &[class.to_le_bytes(), 0_u32.to_le_bytes()].concat());
        body.extend(element(
            5,
            &[rows.to_le_bytes(), cols.to_le_bytes()].concat(),
        ));
        body.extend(element(1, name.as_bytes()));
        body.extend(element(kind, data));
        element(14, &body)
    }

    /// `X` (one sample, two channels) and its `wavelengths`.
    fn file(class: u32, kind: u32, spectrum: &[u8]) -> Vec<u8> {
        let mut bytes = b"MATLAB 5.0 MAT-file".to_vec();
        bytes.resize(124, b' ');
        bytes.extend([0x00, 0x01, b'I', b'M']);
        bytes.extend(matrix("X", class, 1, 2, kind, spectrum));
        let axis = [1000.0_f64.to_le_bytes(), 1100.0_f64.to_le_bytes()].concat();
        bytes.extend(matrix("wavelengths", 6, 1, 2, 9, &axis));
        bytes
    }

    #[test]
    fn matlab_integers_are_exact_or_refused() {
        const INT64: (u32, u32) = (14, 12);
        let file = |value: i64| {
            file(
                INT64.0,
                INT64.1,
                &[value.to_le_bytes(), 3_i64.to_le_bytes()].concat(),
            )
        };
        assert_eq!(
            values("x.mat", &file(EXACT)).unwrap(),
            [[9007199254740994.0, 3.0]]
        );
        let error = values("x.mat", &file(ROUNDED)).unwrap_err();
        assert!(error.contains("9007199254740993"), "{error}");
    }

    /// A labelled export: two samples, two channels and an unrelated variable.
    fn labelled_file(first: i64, serial: i64) -> Vec<u8> {
        const CHAR: (u32, u32) = (4, 4);
        const INT64: (u32, u32) = (14, 12);
        let text =
            |chars: &str| -> Vec<u8> { chars.encode_utf16().flat_map(u16::to_le_bytes).collect() };
        let integers =
            |values: &[i64]| -> Vec<u8> { values.iter().flat_map(|v| v.to_le_bytes()).collect() };
        let mut bytes = b"MATLAB 5.0 MAT-file".to_vec();
        bytes.resize(124, b' ');
        bytes.extend([0x00, 0x01, b'I', b'M']);
        // MATLAB stores columns first: "1000", "1100" and "s1", "s2".
        bytes.extend(matrix(
            "VarLabels0",
            CHAR.0,
            2,
            4,
            CHAR.1,
            &text("11010000"),
        ));
        bytes.extend(matrix("ObjLabels", CHAR.0, 2, 2, CHAR.1, &text("ss12")));
        let cells = integers(&[first, 3, 2, 4]);
        bytes.extend(matrix("Matrix", INT64.0, 2, 2, INT64.1, &cells));
        bytes.extend(matrix(
            "serial",
            INT64.0,
            1,
            1,
            INT64.1,
            &integers(&[serial]),
        ));
        bytes
    }

    #[test]
    fn a_matlab_variable_that_the_spectra_do_not_need_refuses_nothing() {
        for serial in [7, ROUNDED] {
            assert_eq!(
                values("x.mat", &labelled_file(1, serial)).unwrap(),
                [[1.0, 2.0], [3.0, 4.0]]
            );
        }
        let error = values("x.mat", &labelled_file(ROUNDED, 7)).unwrap_err();
        assert!(
            error.contains("Matrix") && error.contains("9007199254740993"),
            "{error}"
        );
    }

    #[test]
    fn matlab_missing_values_stay_missing() {
        let spectrum = [f64::NAN.to_le_bytes(), 0.1_f64.to_le_bytes()].concat();
        let read = values("x.mat", &file(6, 9, &spectrum)).unwrap();
        assert!(read[0][0].is_nan());
        assert_eq!(read[0][1], 0.1);
    }
}

/// Time stamps in nanoseconds need more digits than double precision has.
#[cfg(feature = "fmt-hdf5")]
#[test]
fn an_hdf5_column_that_would_be_rounded_is_left_out_with_a_warning() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hdf5_integers/timestamps.h5");
    let records = open_bytes(Path::new("timestamps.h5"), &std::fs::read(path).unwrap()).unwrap();
    let samples = [([0.1, 0.2, 0.3], 1.5), ([0.4, 0.5, 0.6], 2.5)];
    for (record, (spectrum, protein)) in records.iter().zip(samples) {
        assert_eq!(record.signals.values().next().unwrap().values, spectrum);
        assert_eq!(record.targets["protein"], protein);
        assert!(!record.targets.contains_key("acquired_ns"));
        let warnings = &record.provenance.warnings;
        assert!(warnings[0].contains("acquired_ns"), "{warnings:?}");
    }
    assert_eq!(records.len(), 2);
}
