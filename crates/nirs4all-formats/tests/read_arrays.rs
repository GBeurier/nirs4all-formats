//! The arrays of `.npy`, `.npz` and `.mat` files: names, shapes, exact numbers and texts.
//!
//! The expected values come from NumPy, SciPy and h5py, or are written by hand.

use std::io::{Cursor, Write};
use std::path::Path;

use nirs4all_formats::{
    read_arrays, ArrayFile, ArrayFormat, ArrayNumbers, ArrayValues, FileArray, NumberKind,
};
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
    match array.values.clone().unwrap() {
        ArrayValues::Numbers(ArrayNumbers { kind, values, .. }) => {
            (array.shape.clone(), kind, values)
        }
        ArrayValues::Texts(texts) => panic!("{} holds texts: {texts:?}", array.name),
    }
}

/// The shape and the texts of an array.
fn texts(array: &FileArray) -> (Vec<usize>, Vec<String>) {
    match array.values.clone().unwrap() {
        ArrayValues::Texts(texts) => (array.shape.clone(), texts),
        ArrayValues::Numbers(numbers) => panic!("{} holds numbers: {numbers:?}", array.name),
    }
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
    let floats = array("<f4", "False", "(2,)", &single);
    let Ok(ArrayValues::Numbers(numbers)) = &floats.values else {
        unreachable!()
    };
    assert_eq!(numbers.item_size, Some(4));
    let (shape, _, values) = content(&floats);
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
fn numpy_texts_are_those_that_were_saved() {
    let wide = |text: &str| -> Vec<u8> {
        let codes = text
            .chars()
            .map(|character| (character as u32).to_be_bytes());
        codes.collect::<Vec<_>>().concat()
    };
    // Column by column. Only the zeros that fill a text go.
    let stored = wide("a\0 é\0\0€ ");
    assert_eq!(
        texts(&array(">U2", "True", "(2, 2)", &stored)),
        (vec![2, 2], ["a", "", " é", "€ "].map(String::from).to_vec())
    );
    assert_eq!(
        texts(&array("|S3", "False", "(2,)", "low\u{e9}\0".as_bytes())),
        (vec![2], vec!["low".to_string(), "é".to_string()])
    );
    let latin = array("|S1", "False", "(2,)", b"\xe8\xe9").values;
    assert_eq!(latin, Err("it holds bytes that are no UTF-8 text".into()));
}

#[test]
fn numpy_arrays_without_exact_numbers_say_why() {
    let refused =
        |descr: &str, content: &[u8]| array(descr, "False", "(1,)", content).values.unwrap_err();
    let above = ((1_i64 << 53) + 1).to_le_bytes();
    assert!(refused("<i8", &above).contains("9007199254740993"));
    assert_eq!(refused("<c16", &[0; 16]), "it holds complex numbers");
    assert_eq!(refused("<U0", &[]), "its NumPy type <U0 is not read");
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
    assert_eq!(texts(&read.arrays[1]), (vec![0], vec![]));
    assert_eq!(read.arrays[2].values, Err("it is no NumPy array".into()));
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

#[cfg(not(feature = "mat-arrays"))]
#[test]
fn a_matlab_file_names_the_feature_that_is_off() {
    assert!(read("a.mat", b"").unwrap_err().contains("mat-arrays"));
}

#[cfg(feature = "mat-arrays")]
mod matlab {
    use super::*;
    use nirs4all_formats::open_hdf5_bytes;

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
            // The declared double class survives compact one-byte storage.
            ("testmulti_7.4_GLNX86.mat", NumberKind::Float),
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
    fn texts_are_the_rows_of_characters_and_the_cells_of_scipy() {
        for name in [
            "teststringarray_4.2c_SOL2.mat",
            "teststringarray_7.4_GLNX86.mat",
        ] {
            let words = ["one", "two", "three"].map(String::from).to_vec();
            assert_eq!(texts(&fixture(name).arrays[0]), (vec![3], words), "{name}");
        }
        let file = fixture("big_endian.mat");
        assert_eq!(content(&file.arrays[0]).2, [2.0, 3.0, 3.0, 4.0]);
        let words = ["hello", "world"].map(String::from).to_vec();
        assert_eq!(texts(&file.arrays[1]), (vec![2, 1], words));
    }

    #[test]
    fn matlab_7_3_gives_the_texts_of_its_rows_and_cells() {
        let file = fixture("texts_7.3.mat");
        let named = |name: &str| file.arrays.iter().find(|array| array.name == name).unwrap();
        assert_eq!(
            texts(named("rows")),
            (vec![3], ["low", "é€", " high"].map(String::from).to_vec())
        );
        assert_eq!(
            texts(named("cells")),
            (
                vec![2, 2],
                ["low", "", "high ", "é"].map(String::from).to_vec()
            )
        );
        let refused = |name: &str| named(name).values.clone().unwrap_err();
        assert!(refused("mixed").contains("cell array"));
        assert!(refused("string").contains("cellstr()"));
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

    #[test]
    fn hdf5_byte_opener_reads_original_matlab_user_blocks() {
        let bytes = include_bytes!("fixtures/matlab_arrays/testhdf5_7.4_GLNX86.mat");
        let file = open_hdf5_bytes(bytes).unwrap();
        assert_eq!(file.superblock().base_address, 512);
        let dataset = file.dataset("/testdouble").unwrap();
        let values = dataset.read_array::<f64>().unwrap();
        assert_eq!(values.iter().copied().collect::<Vec<_>>(), quarter_turns());

        // This fixture uses a version-0 superblock and an eight-byte base address.
        let mut malformed = bytes.to_vec();
        malformed[512 + 24..512 + 32].fill(0);
        assert!(matches!(
            open_hdf5_bytes(&malformed),
            Err(error) if error.to_string().contains("differs from its signature offset")
        ));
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
        let first = |bytes: &[u8]| read("a.mat", bytes).unwrap().arrays.remove(0);
        let refused = |bytes: &[u8]| first(bytes).values.unwrap_err();
        let small = bytes_of(&[1_i16, -2, 3, 4].map(i16::to_le_bytes));
        assert_eq!(
            content(&first(&matlab4(30, 2, 2, 0, &small))),
            (vec![2, 2], NumberKind::Integer, vec![1.0, 3.0, -2.0, 4.0])
        );
        assert!(refused(&matlab4(0, 1, 1, 1, &[0; 16])).contains("complex"));
        assert_eq!(
            texts(&first(&matlab4(51, 2, 2, 0, b"ab\xe9 "))),
            (vec![2], vec!["aé".to_string(), "b".to_string()])
        );
        assert!(refused(&matlab4(2, 1, 3, 0, &[0; 24])).contains("full()"));
        assert!(read("a.mat", &matlab4(0, 9, 9, 0, &[0; 8]))
            .unwrap_err()
            .contains("damaged"));
        assert!(read("a.mat", &[]).unwrap_err().contains("too short"));
    }
}

#[test]
#[cfg(feature = "mat-arrays")]
fn incomplete_zlib_requires_one_complete_independently_pinned_matrix() {
    use flate2::{write::ZlibEncoder, Compression};
    use nirs4all_formats::read_pinned_mat5;
    use sha2::{Digest, Sha256};
    // Little-endian scalar double named X, including its miMATRIX tag.
    let mut expanded = bytes_of(
        &[14_u32, 56, 6, 8, 6, 0, 5, 8, 1, 1, 0x0001_0001, 88, 9, 8].map(u32::to_le_bytes),
    );
    expanded.extend(2.5_f64.to_le_bytes());
    let file = |data: &[u8], missing: usize| {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).unwrap();
        let compressed = encoder.finish().unwrap();
        let mut file = vec![b' '; 126];
        file.extend(b"IM");
        file.extend(15_u32.to_le_bytes());
        file.extend(((compressed.len() - missing) as u32).to_le_bytes());
        file.extend(&compressed[..compressed.len() - missing]);
        file
    };
    let pin = Sha256::digest(&expanded).into();
    let original = file(&expanded, 0);
    assert!(read("sample.mat", &original).is_ok());
    assert!(read_pinned_mat5(&original, 1024, pin).is_err());
    let mut short = file(&expanded, 4);
    assert!(read("sample.mat", &short).is_err());
    assert!(read_pinned_mat5(&short, 1024, [0; 32]).is_err());
    assert!(read_pinned_mat5(&short, 0, pin).is_err());
    let decoded = read_pinned_mat5(&short, 1024, pin).unwrap();
    assert_eq!(decoded.arrays[0].name, "X");
    assert_eq!(content(&decoded.arrays[0]).2, [2.5]);
    short.extend_from_within(128..);
    assert!(read_pinned_mat5(&short, 1024, pin).is_err());
    expanded.pop();
    let broken = file(&expanded, 4);
    assert!(read_pinned_mat5(&broken, 1024, Sha256::digest(&expanded).into()).is_err());
}
