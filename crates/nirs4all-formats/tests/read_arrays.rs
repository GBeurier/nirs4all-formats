//! The arrays of `.npy`, `.npz` and `.mat` files: names, shapes and exact numbers.
//!
//! The expected values come from NumPy, SciPy and h5py, or are written by hand.

use std::io::{Cursor, Write};
use std::path::Path;

use nirs4all_formats::{read_arrays, ArrayFile, ArrayFormat, FileArray, NumberKind};
use zip::write::SimpleFileOptions;

fn read(name: &str, bytes: &[u8]) -> Result<ArrayFile, String> {
    read_arrays(Path::new(name), bytes, 1 << 20).map_err(|error| error.to_string())
}

/// A NumPy file whose header is `fields`, as Python writes them.
fn npy(fields: &str, content: &[u8]) -> Vec<u8> {
    let header = format!("{{{fields}}}\n");
    let mut bytes = b"\x93NUMPY\x01\x00".to_vec();
    bytes.extend((header.len() as u16).to_le_bytes());
    bytes.extend(header.as_bytes());
    bytes.extend(content);
    bytes
}

fn array(descr: &str, fortran: &str, shape: &str, content: &[u8]) -> FileArray {
    let fields = format!("'descr': '{descr}', 'fortran_order': {fortran}, 'shape': {shape}, ");
    let mut file = read("a.npy", &npy(&fields, content)).unwrap();
    assert_eq!((file.format, file.arrays.len()), (ArrayFormat::Npy, 1));
    file.arrays.remove(0)
}

/// The shape, the kind and the numbers of an array.
fn content(array: &FileArray) -> (Vec<usize>, NumberKind, Vec<f64>) {
    let numbers = array.numbers.clone().unwrap();
    (array.shape.clone(), numbers.kind, numbers.values)
}

fn bytes_of<const N: usize>(values: &[[u8; N]]) -> Vec<u8> {
    values.concat()
}

#[test]
fn numpy_numbers_keep_their_shape_order_and_kind() {
    let floats = bytes_of(&[1.0_f64, 2.0, 3.0, 4.0, 5.0, 0.1].map(f64::to_be_bytes));
    assert_eq!(
        content(&array(">f8", "False", "(2, 3)", &floats)),
        (
            vec![2, 3],
            NumberKind::Float,
            vec![1.0, 2.0, 3.0, 4.0, 5.0, 0.1]
        )
    );
    // Column by column: the first column is 1, 2.
    assert_eq!(
        content(&array(">f8", "True", "(2, 3)", &floats)),
        (
            vec![2, 3],
            NumberKind::Float,
            vec![1.0, 3.0, 5.0, 2.0, 4.0, 0.1]
        )
    );
    let cube: Vec<u8> = (0..12).collect();
    assert_eq!(
        content(&array("|u1", "True", "(2, 3, 2)", &cube)).2,
        [0, 6, 2, 8, 4, 10, 1, 7, 3, 9, 5, 11].map(f64::from)
    );
    let single = bytes_of(&[0.1_f32, f32::NAN].map(f32::to_le_bytes));
    let (shape, _, values) = content(&array("<f4", "False", "(2,)", &single));
    assert_eq!((shape, values[0]), (vec![2], 0.10000000149011612));
    assert!(values[1].is_nan());
    let half = bytes_of(&[0x3c01_u16, 0x0001, 0xfc00].map(u16::to_le_bytes));
    assert_eq!(
        content(&array("<f2", "False", "(3,)", &half)).2,
        [1.0009765625, 5.960464477539063e-8, f64::NEG_INFINITY]
    );
    assert_eq!(
        content(&array("|b1", "False", "(3,)", &[1, 0, 1])),
        (vec![3], NumberKind::Boolean, vec![1.0, 0.0, 1.0])
    );
    assert_eq!(
        content(&array("<i2", "False", "()", &(-7_i16).to_le_bytes())),
        (vec![], NumberKind::Integer, vec![-7.0])
    );
    assert_eq!(
        content(&array("<f8", "False", "(0, 4)", &[])),
        (vec![0, 4], NumberKind::Float, vec![])
    );
}

#[test]
fn numpy_arrays_without_exact_numbers_say_why() {
    let refused =
        |descr: &str, content: &[u8]| array(descr, "False", "(1,)", content).numbers.unwrap_err();
    let above = ((1_i64 << 53) + 1).to_le_bytes();
    assert!(refused("<i8", &above).contains("9007199254740993"));
    assert_eq!(refused("<c16", &[0; 16]), "it holds complex numbers");
    assert_eq!(refused("<U1", &[97, 0, 0, 0]), "it holds text, not numbers");
    assert_eq!(refused("|O", &[]), "its NumPy type |O is not read");
    assert_eq!(
        refused("<M8[D]", &[0; 8]),
        "its NumPy type <M8[D] is not read"
    );
    assert!(refused("<f8", &[0; 4]).contains("payload"));
    let error = read("a.npy", b"no array").unwrap_err();
    assert!(error.contains("NumPy"), "{error}");
}

fn npz(members: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, content) in members {
        archive.start_file(*name, options).unwrap();
        archive.write_all(content).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

#[test]
fn an_npz_file_gives_its_arrays_in_order_and_within_the_limit() {
    let fields = "'descr': '<f8', 'fortran_order': False, 'shape': (50000,), ";
    let zeros = npy(fields, &vec![0; 400_000]);
    let text = npy(
        "'descr': '<U1', 'fortran_order': False, 'shape': (0,), ",
        &[],
    );
    let file = npz(&[("y.npy", zeros), ("ids.npy", text), ("notes.txt", vec![65])]);
    let read = read("A.NPZ", &file).unwrap();
    let names: Vec<&str> = read
        .arrays
        .iter()
        .map(|array| array.name.as_str())
        .collect();
    assert_eq!(
        (read.format, names),
        (ArrayFormat::Npz, vec!["y", "ids", "notes.txt"])
    );
    assert_eq!(content(&read.arrays[0]).2, vec![0.0; 50_000]);
    assert_eq!(read.arrays[2].numbers, Err("it is no NumPy array".into()));
    assert!(file.len() < 4_000);
    let error = read_arrays(Path::new("a.npz"), &file, 300_000).unwrap_err();
    assert!(error.to_string().contains("maximum 300000"), "{error}");
}

#[test]
fn another_file_is_refused() {
    assert!(read("a.csv", b"1,2")
        .unwrap_err()
        .contains("unsupported format"));
}

#[cfg(not(feature = "fmt-matlab"))]
#[test]
fn a_matlab_file_names_the_feature_that_is_off() {
    assert!(read("a.mat", b"").unwrap_err().contains("fmt-matlab"));
}

#[cfg(feature = "fmt-matlab")]
mod matlab {
    use super::*;

    fn fixture(name: &str) -> ArrayFile {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/matlab_arrays");
        read(name, &std::fs::read(folder.join(name)).unwrap()).unwrap()
    }

    fn quarter_turns() -> Vec<f64> {
        (0..9)
            .map(|step| std::f64::consts::FRAC_PI_4 * f64::from(step))
            .collect()
    }

    #[test]
    fn files_of_matlab_4_and_7_give_the_numbers_of_scipy() {
        let rows = [1, 2, 3, 4, 5, 2, 0, 0, 0, 0, 3, 0, 0, 0, 0].map(f64::from);
        for (name, kind) in [
            ("testmulti_4.2c_SOL2.mat", NumberKind::Float),
            // MATLAB 7 stores small whole numbers in one byte.
            ("testmulti_7.4_GLNX86.mat", NumberKind::Integer),
        ] {
            let file = fixture(name);
            assert_eq!((file.format, file.arrays.len()), (ArrayFormat::Mat, 2));
            assert_eq!(file.arrays[0].name, "a");
            assert_eq!(content(&file.arrays[0]), (vec![3, 5], kind, rows.to_vec()));
            assert_eq!(file.arrays[1].name, "theta");
            assert_eq!(
                content(&file.arrays[1]),
                (vec![1, 9], NumberKind::Float, quarter_turns())
            );
        }
    }

    #[test]
    fn a_text_beside_a_matrix_does_not_stop_the_file() {
        let file = fixture("big_endian.mat");
        let named = |name: &str| file.arrays.iter().find(|array| array.name == name).unwrap();
        assert_eq!(content(named("floats")).2, [2.0, 3.0, 3.0, 4.0]);
        assert_eq!(named("strings").numbers, Err("it is a cell array".into()));
    }

    #[test]
    fn a_file_of_matlab_7_3_gives_the_numbers_of_h5py() {
        let file = fixture("testhdf5_7.4_GLNX86.mat");
        assert_eq!(file.arrays.len(), 1);
        assert_eq!(file.arrays[0].name, "testdouble");
        assert_eq!(
            content(&file.arrays[0]),
            (vec![1, 9], NumberKind::Float, quarter_turns())
        );
    }

    /// One matrix of MATLAB 4: the type, the lengths, the name and the content.
    fn matlab4(kind: i32, rows: i32, columns: i32, imaginary: i32, content: &[u8]) -> Vec<u8> {
        let mut bytes = bytes_of(&[kind, rows, columns, imaginary, 2].map(i32::to_le_bytes));
        bytes.extend(b"X\0");
        bytes.extend(content);
        bytes
    }

    #[test]
    fn matlab_4_reads_each_storage_and_refuses_what_is_no_matrix() {
        let numbers = |bytes: &[u8]| read("a.mat", bytes).unwrap().arrays.remove(0).numbers;
        let small = bytes_of(&[1_i16, -2, 3, 4].map(i16::to_le_bytes));
        let read_back = numbers(&matlab4(30, 2, 2, 0, &small)).unwrap();
        assert_eq!(read_back.kind, NumberKind::Integer);
        assert_eq!(read_back.values, [1.0, 3.0, -2.0, 4.0]);
        assert!(numbers(&matlab4(0, 1, 1, 1, &[0; 16]))
            .unwrap_err()
            .contains("complex"));
        assert!(numbers(&matlab4(51, 1, 1, 0, &[97]))
            .unwrap_err()
            .contains("text"));
        assert!(numbers(&matlab4(2, 1, 3, 0, &[0; 24]))
            .unwrap_err()
            .contains("full()"));
        assert!(read("a.mat", &matlab4(0, 9, 9, 0, &[0; 8]))
            .unwrap_err()
            .contains("damaged"));
        assert!(read("a.mat", &[]).unwrap_err().contains("too short"));
    }
}
