use std::cell::Cell;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use nirs4all_formats::{
    open_envi_scene, open_path_with_options, open_with_sidecars_and_options, read_envi_calibration,
    AxisKind, CubeWindow, EnviByteOrder, EnviInterleave, EnviLayoutExpectation, EnviScene,
    EnviSceneOptions, Error, InMemorySidecars, ReadOptions, SourceFile,
};
use sha2::{Digest, Sha256};

const ROWS: usize = 103;
const COLS: usize = 91;
const BANDS: usize = 31;
const OFFSET: usize = 7;

const MAP_INFO: &str = "{UTM, 1, 1, 500000, 4100000, 30, 30, 50, North, WGS-84, units=Meters}";

#[test]
fn envi_micron_wavelengths_agree_in_records_and_calibration() {
    let header = b"ENVI\nfile type = ENVI Standard\nsamples = 1\nlines = 1\nbands = 2\n\
        interleave = bil\ndata type = 12\nbyte order = 0\nheader offset = 0\n\
        wavelength = {0.9, 1.1}\nwavelength units = Microns\n";
    let payload = vec![1, 0, 2, 0];
    let sidecars = Arc::new(InMemorySidecars::new().with("microns.img", payload));
    let records =
        open_with_sidecars_and_options("microns.hdr", header, sidecars, &ReadOptions::default())
            .unwrap();
    let signal = &records[0].signals["spectrum"];
    let calibration = read_envi_calibration(header).unwrap();
    assert_eq!(signal.axis.kind, AxisKind::Wavelength);
    assert_eq!(signal.axis.unit, "um");
    assert_eq!(signal.axis.values, [0.9, 1.1]);
    assert_eq!(calibration.wavelength_units.as_deref(), Some("um"));
    assert_eq!(calibration.wavelength.as_deref(), Some(&[0.9, 1.1][..]));
}

#[test]
fn reviewed_bil_options_resolve_the_alias_and_missing_byte_order_independently() {
    let header = "ENVI\nfile type = ENVI\nsamples = 1\nlines = 1\nbands = 2\n\
        interleave = bil\ndata type = 12\nheader offset = 0\nwavelength = {900, 910}\n\
        wavelength units = nm\n";
    let header_path = Path::new("scene.hdr");
    let binary_path = Path::new("scene.raw");
    let bytes = [1, 2, 3, 4];
    let expected = EnviLayoutExpectation {
        interleave: EnviInterleave::Bil,
        data_type: 12,
        byte_order: EnviByteOrder::Little,
        header_offset: 0,
        exact_length: true,
    };
    let open = |hdr: &str, data: &[u8], options: &EnviSceneOptions| {
        EnviScene::new_with_options(
            header_path,
            hdr.as_bytes(),
            binary_path,
            Cursor::new(data.to_vec()),
            options,
        )
    };
    let mut options = EnviSceneOptions {
        expected_layout: Some(expected),
        ..EnviSceneOptions::default()
    };
    let alias = format!("{header}byte order = 0\n");
    let missing = header.replace("file type = ENVI\n", "file type = ENVI Standard\n");
    assert!(open(&alias, &bytes, &options).is_err());
    assert!(open(&missing, &bytes, &options).is_err());
    options.allow_bil_envi_alias = true;
    assert!(open(&alias, &bytes, &options).is_ok());
    assert!(open(header, &bytes, &options).is_err());
    options.allow_bil_u16_missing_byte_order = true;
    let mut scene = open(header, &bytes, &options).unwrap();
    let record = scene
        .read_window(CubeWindow::new(0, None, 0, None))
        .unwrap();
    assert_eq!(record.signals["spectrum"].values, [513.0, 1027.0]);
    assert_eq!(record.signals["spectrum"].axis.values, [900.0, 910.0]);
    assert_eq!(
        record.provenance.sources[0],
        SourceFile::from_bytes(header_path, header.as_bytes(), "header")
    );
    assert_eq!(record.metadata["envi"]["file_type"], "ENVI");
    assert_eq!(
        record.provenance.warnings,
        [
            "envi_bil_file_type_alias",
            "envi_bil_u16_defaulted_little_endian"
        ]
    );

    let conflict = format!("{header}byte order = 1\n");
    assert!(open(&conflict, &bytes, &options)
        .err()
        .unwrap()
        .to_string()
        .contains("expected ENVI byte order 0"));
    let wrong_interleave = header.replace("interleave = bil", "interleave = bsq");
    assert!(open(&wrong_interleave, &bytes, &options).is_err());
    let wrong_type = missing.replace("data type = 12", "data type = 4");
    let without_expected = EnviSceneOptions {
        expected_layout: None,
        ..options
    };
    assert!(open(&wrong_type, &bytes, &without_expected)
        .err()
        .unwrap()
        .to_string()
        .contains("missing byte order"));
    let offset = header.replace("header offset = 0", "header offset = 1");
    assert!(open(&offset, &bytes, &options)
        .err()
        .unwrap()
        .to_string()
        .contains("expected ENVI header offset declaration 0"));
    assert!(open(header, &[1, 2], &options).is_err());
    assert!(open(header, &[1, 2, 3, 4, 5, 6], &options)
        .err()
        .unwrap()
        .to_string()
        .contains("expected exactly 2"));
}

#[test]
fn reviewed_bsq_option_preserves_zero_counts_without_changing_default_missingness() {
    let header = "ENVI\nfile type = ENVI Standard\nsamples = 2\nlines = 1\nbands = 1\n\
        interleave = bsq\ndata type = 12\nbyte order = 0\nheader offset = 0\n\
        data ignore value = 0.000e0\n";
    let path = Path::new("masked.hdr");
    let binary = Path::new("masked.raw");
    let bytes = [0, 0, 1, 2];
    let window = CubeWindow::new(0, None, 0, None);
    let mut strict = EnviScene::new(path, header.as_bytes(), binary, Cursor::new(bytes)).unwrap();
    assert!(strict.read_window(window.clone()).unwrap().signals["spectrum"].values[0].is_nan());
    let options = EnviSceneOptions {
        preserve_bsq_u16_zero: true,
        ..EnviSceneOptions::default()
    };
    let counts = ReadCounts::default();
    let mut raw = EnviScene::with_verified_sha256_and_options(
        path,
        header.as_bytes(),
        binary,
        MeasuredSource {
            bytes: Cursor::new(&bytes),
            counts: counts.clone(),
        },
        Sha256::digest(bytes).into(),
        &options,
    )
    .unwrap();
    assert_eq!(counts.get(), (0, 0, 0));
    let record = raw.read_window(window).unwrap();
    assert_eq!(record.signals["spectrum"].values, [0.0, 513.0]);
    assert_eq!(record.metadata["envi"]["data_ignore_value"], 0);
    assert!(record
        .provenance
        .warnings
        .iter()
        .any(|warning| warning == "envi_bsq_u16_preserved_zero_ignore_value"));
    for conflicting in [
        header.replace("bsq", "bil"),
        header.replace("0.000e0", "513"),
    ] {
        assert!(EnviScene::new_with_options(
            path,
            conflicting.as_bytes(),
            binary,
            Cursor::new(bytes),
            &options
        )
        .is_err());
    }
}

type ReadCounts = Rc<Cell<(usize, usize, usize)>>;

struct MeasuredSource<'a> {
    bytes: Cursor<&'a [u8]>,
    counts: ReadCounts,
}

impl Read for MeasuredSource<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.bytes.read(buf)?;
        let (total, largest, calls) = self.counts.get();
        self.counts.set((total + n, largest.max(n), calls + 1));
        Ok(n)
    }
}

impl Seek for MeasuredSource<'_> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.bytes.seek(pos)
    }
}

fn float_value(row: usize, col: usize, band: usize) -> f32 {
    match (row, col, band) {
        (4, 5, 0) => -0.0,
        (4, 6, 0) => -9999.0,
        (4, 7, 0) => f32::INFINITY,
        (4, 8, 0) => f32::NAN,
        _ => (row * 100_000 + col * 100 + band) as f32 * 0.125,
    }
}

fn fixture(interleave: &str, big_endian: bool) -> (String, Vec<u8>) {
    let wavelength = (0..BANDS)
        .map(|band| (900 + 5 * band).to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let header = format!(
        "ENVI\nfile type = ENVI Standard\nlines = {ROWS}\nsamples = {COLS}\nbands = {BANDS}\n\
         data type = 4\nbyte order = {}\nheader offset = {OFFSET}\ninterleave = {interleave}\n\
         wavelength = {{{wavelength}}}\nwavelength units = Nanometers\ndata ignore value = -9999\n\
         map info = {MAP_INFO}\n",
        u8::from(big_endian)
    );
    let mut bytes = vec![0xA5; OFFSET];
    let mut put = |row, col, band| {
        let value = float_value(row, col, band);
        let encoded = if big_endian {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        };
        bytes.extend(encoded);
    };
    match interleave {
        "bsq" => {
            for band in 0..BANDS {
                for row in 0..ROWS {
                    for col in 0..COLS {
                        put(row, col, band);
                    }
                }
            }
        }
        "bil" => {
            for row in 0..ROWS {
                for band in 0..BANDS {
                    for col in 0..COLS {
                        put(row, col, band);
                    }
                }
            }
        }
        "bip" => {
            for row in 0..ROWS {
                for col in 0..COLS {
                    for band in 0..BANDS {
                        put(row, col, band);
                    }
                }
            }
        }
        _ => unreachable!(),
    }
    bytes.extend([0x42; 4]);
    (header, bytes)
}

#[test]
fn repeated_range_reads_match_dense_records_in_every_layout_and_byte_order() {
    let header_path = Path::new("measurements/scene.hdr");
    let binary_path = Path::new("measurements/scene.img");
    for interleave in ["bsq", "bil", "bip"] {
        for big_endian in [false, true] {
            let (header, bytes) = fixture(interleave, big_endian);
            let counts = ReadCounts::default();
            let source = MeasuredSource {
                bytes: Cursor::new(&bytes),
                counts: counts.clone(),
            };
            let mut scene =
                EnviScene::new(header_path, header.as_bytes(), binary_path, source).unwrap();
            let (total, largest, calls) = counts.get();
            assert_eq!(total, bytes.len());
            assert!(largest < total && calls > 1);
            assert_eq!(scene.shape(), [ROWS, COLS, BANDS]);
            assert_eq!(
                scene.calibration().unwrap().wavelength_units.as_deref(),
                Some("nm")
            );
            assert!(scene
                .read_window(CubeWindow::new(0, Some(0), 0, None))
                .is_err());
            let empty_columns = scene
                .read_window(CubeWindow::new(0, None, 5, Some(5)))
                .unwrap_err();
            assert!(empty_columns.to_string().contains("column window 5..5"));

            let sidecars = Arc::new(InMemorySidecars::new().with("scene.img", bytes.clone()));
            for (row_start, row_end, col_start, col_end) in [(4, 6, 5, 10), (77, 80, 31, 33)] {
                let window = CubeWindow::new(row_start, Some(row_end), col_start, Some(col_end));
                let options = ReadOptions::default()
                    .with_cube_window(window.clone())
                    .single_record();
                let expected = open_with_sidecars_and_options(
                    header_path,
                    header.as_bytes(),
                    sidecars.clone(),
                    &options,
                )
                .unwrap()
                .pop()
                .unwrap();

                counts.set((0, 0, 0));
                assert_eq!(
                    scene.window_shape(&window).unwrap(),
                    [row_end - row_start, col_end - col_start, BANDS]
                );
                assert_eq!(counts.get(), (0, 0, 0));
                let actual = scene.read_window(window.clone()).unwrap();
                assert_eq!(actual.provenance, expected.provenance);
                assert_eq!(actual.metadata, expected.metadata);
                assert_eq!(
                    serde_json::to_value(&actual).unwrap(),
                    serde_json::to_value(&expected).unwrap()
                );
                let signal = &actual.signals["spectrum"];
                assert_eq!(signal.coords["row"].values[0], row_start as f64);
                assert_eq!(signal.coords["col"].values[0], col_start as f64);
                assert_eq!(signal.axis.values[0], 900.0);
                assert_eq!(signal.axis.values[BANDS - 1], 1050.0);
                let mut values = signal.values.iter();
                for row in row_start..row_end {
                    for col in col_start..col_end {
                        for band in 0..BANDS {
                            let expected = float_value(row, col, band);
                            let actual = values.next().unwrap();
                            if !expected.is_finite() || expected == -9999.0 {
                                assert!(actual.is_nan());
                            } else {
                                assert_eq!(actual.to_bits(), f64::from(expected).to_bits());
                            }
                        }
                    }
                }
                assert_eq!(
                    counts.get().0,
                    (row_end - row_start) * (col_end - col_start) * BANDS * 4
                );
            }
        }
    }
}

#[test]
fn verified_source_reads_only_the_requested_voxels_across_scratch_boundaries() {
    const SCRATCH: usize = 1024 * 1024;
    const BANDS: usize = 3;
    for (interleave, cols, calls) in [
        ("bip", SCRATCH / (4 * BANDS) + 8, 2),
        ("bil", SCRATCH / 4 + 8, 2 * BANDS),
        ("bsq", SCRATCH / 4 + 8, 2 * BANDS),
    ] {
        let header = format!(
            "ENVI\nfile type = ENVI Standard\nlines = 1\nsamples = {cols}\nbands = {BANDS}\n\
             data type = 4\nbyte order = 0\ninterleave = {interleave}\n"
        );
        let mut bytes = Vec::with_capacity(cols * BANDS * 4);
        for voxel in 0..cols * BANDS {
            bytes.extend((voxel as f32).to_le_bytes());
        }
        let digest = Sha256::digest(&bytes);
        let mut verified_digest = [0; 32];
        verified_digest.copy_from_slice(&digest);
        let counts = ReadCounts::default();
        let source = MeasuredSource {
            bytes: Cursor::new(&bytes),
            counts: counts.clone(),
        };
        let mut scene = EnviScene::with_verified_sha256(
            Path::new("scene.hdr"),
            header.as_bytes(),
            Path::new("scene.img"),
            source,
            verified_digest,
        )
        .unwrap();
        assert_eq!(counts.get(), (0, 0, 0));
        let record = scene
            .read_window(CubeWindow::new(0, None, 1, Some(cols - 1)))
            .unwrap();
        assert_eq!(counts.get(), ((cols - 2) * BANDS * 4, SCRATCH, calls));
        let values = &record.signals["spectrum"].values;
        for (index, value) in values.iter().copied().enumerate() {
            let column = index / BANDS + 1;
            let band = index % BANDS;
            let expected = if interleave == "bip" {
                column * BANDS + band
            } else {
                band * cols + column
            };
            assert_eq!(value, expected as f64);
        }
        assert_eq!(
            record.provenance.sources[1].sha256,
            digest
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
    }
}

#[test]
fn native_open_matches_header_and_binary_primary_pairing_and_provenance() {
    let dir = tempfile::tempdir().unwrap();
    let header_path = dir.path().join("scene.hdr");
    let source_path = dir.path().join("scene.DAT");
    let (header, bytes) = fixture("bil", true);
    std::fs::write(&header_path, &header).unwrap();
    std::fs::write(&source_path, &bytes).unwrap();
    let window = CubeWindow::new(3, Some(7), 12, Some(15));
    let options = ReadOptions::default()
        .with_cube_window(window.clone())
        .single_record();
    for path in [&header_path, &source_path] {
        let ranged = open_envi_scene(path)
            .unwrap()
            .read_window(window.clone())
            .unwrap();
        let plain = open_path_with_options(path, &options)
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(ranged, plain);
    }

    let explicit_path = dir.path().join("camera-raw");
    std::fs::rename(&source_path, &explicit_path).unwrap();
    let header = header + "data file = camera-raw\n";
    std::fs::write(&header_path, header).unwrap();
    let ranged = open_envi_scene(&header_path)
        .unwrap()
        .read_window(window)
        .unwrap();
    let plain = open_path_with_options(&header_path, &options)
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(ranged, plain);
}

#[test]
fn native_path_uses_existing_sidecar_resolution_for_parent_paths_and_directories() {
    let dir = tempfile::tempdir().unwrap();
    let scene_dir = dir.path().join("scene");
    std::fs::create_dir(&scene_dir).unwrap();
    let header = scene_dir.join("scene.hdr");
    let outside = dir.path().join("outside.img");
    std::fs::write(&outside, 17.0_f32.to_le_bytes()).unwrap();
    let layout = "ENVI\nfile type = ENVI Standard\nsamples = 1\nlines = 1\nbands = 1\n\
                  data type = 4\nbyte order = 0\n";
    let window = CubeWindow::new(0, None, 0, None);
    let options = ReadOptions::default().single_record();
    let absolute = outside.display().to_string();
    let references = ["../outside.img", absolute.as_str()];
    #[cfg(unix)]
    let references = {
        std::os::unix::fs::symlink(&outside, scene_dir.join("linked.img")).unwrap();
        references.into_iter().chain(["linked.img"])
    };
    for reference in references {
        std::fs::write(&header, format!("{layout}data file = {reference}\n")).unwrap();
        let ordinary = open_path_with_options(&header, &options)
            .unwrap()
            .pop()
            .unwrap();
        let ranged = open_envi_scene(&header)
            .unwrap()
            .read_window(window.clone())
            .unwrap();
        assert_eq!(ranged, ordinary);
        assert_eq!(ranged.signals["spectrum"].values, [17.0]);
    }

    std::fs::write(&header, layout).unwrap();
    let directory = scene_dir.join("scene.img");
    std::fs::create_dir(&directory).unwrap();
    std::fs::write(scene_dir.join("scene.dat"), 23.0_f32.to_le_bytes()).unwrap();
    let ordinary_error = open_path_with_options(&header, &options).unwrap_err();
    let range_error = open_envi_scene(&header).err().unwrap();
    for error in [ordinary_error, range_error] {
        assert!(matches!(error, Error::Io { path, .. } if path == directory));
    }
}

#[test]
fn legacy_envi_admission_keeps_its_error_order_and_payload_diagnostics() {
    let header_path = Path::new("broken.hdr");
    let binary_path = Path::new("broken.img");
    let header = |samples, lines, bands, data_type, order, offset| {
        format!(
            "ENVI\nfile type = ENVI Standard\nsamples = {samples}\nlines = {lines}\nbands = {bands}\n\
             data type = {data_type}\nbyte order = {order}\nheader offset = {offset}\n"
        )
    };
    let options = ReadOptions::default().single_record();
    let missing = open_with_sidecars_and_options(
        header_path,
        header(1, 1, 1, 99, 0, "0").as_bytes(),
        Arc::new(InMemorySidecars::new()),
        &options,
    )
    .unwrap_err();
    assert!(matches!(missing, Error::UnsupportedSidecar { .. }));

    for (header, bytes, expected) in [
        (
            header(1, 1, 1, 99, 0, "7"),
            vec![0; 6],
            "ENVI Standard header offset 7 exceeds payload length 6",
        ),
        (
            header(usize::MAX, usize::MAX, 2, 99, 0, "0"),
            vec![0; 6],
            "ENVI Standard dimensions overflow",
        ),
        (
            header(1, 1, 1, 99, 0, "0"),
            vec![0; 6],
            "ENVI data type 99 is not supported yet",
        ),
        (
            header(1, 1, 1, 4, 2, "0"),
            vec![0; 6],
            "invalid ENVI byte order: 2",
        ),
        (
            header(1, 1, 1, 4, 0, "0"),
            vec![0; 6],
            "ENVI payload length 6 is not aligned to 4-byte values",
        ),
        (
            header(2, 1, 1, 4, 0, "0"),
            vec![0; 4],
            "ENVI Standard payload has 1 values; expected 2",
        ),
        (
            header(1, 1, 1, 4, 0, "7.0"),
            vec![0; 4],
            "invalid ENVI header offset: 7.0",
        ),
        (
            header(1, 1, 1, 4, 0, "-1"),
            vec![0; 4],
            "invalid ENVI header offset: -1",
        ),
    ] {
        let ordinary_error = open_with_sidecars_and_options(
            header_path,
            header.as_bytes(),
            Arc::new(InMemorySidecars::new().with(binary_path, bytes.clone())),
            &options,
        )
        .unwrap_err();
        let range_error = EnviScene::new(
            header_path,
            header.as_bytes(),
            binary_path,
            Cursor::new(bytes),
        )
        .err()
        .unwrap();
        for error in [ordinary_error, range_error] {
            assert!(
                matches!(error, Error::InvalidRecord(ref message) if message == expected),
                "{error}"
            );
        }
    }

    let mut binary = vec![0; 7];
    binary.extend_from_slice(&13.0_f32.to_le_bytes());
    for offset in ["7", " 7 ", "+7"] {
        let header = header(1, 1, 1, 4, 0, offset);
        let mut scene = EnviScene::new(
            header_path,
            header.as_bytes(),
            binary_path,
            Cursor::new(binary.as_slice()),
        )
        .unwrap();
        let range = scene
            .read_window(CubeWindow::new(0, None, 0, None))
            .unwrap();
        let ordinary = open_with_sidecars_and_options(
            header_path,
            header.as_bytes(),
            Arc::new(InMemorySidecars::new().with(binary_path, binary.clone())),
            &options,
        )
        .unwrap()
        .pop()
        .unwrap();
        assert_eq!(range, ordinary);
        assert_eq!(range.signals["spectrum"].values, [13.0]);
    }
}

#[test]
fn range_reads_preserve_camera_integer_extrema_and_ignore_values() {
    for (data_type, sentinel, bytes, expected) in [
        (
            2,
            "-32768",
            [
                i16::MIN.to_be_bytes(),
                (-37_i16).to_be_bytes(),
                i16::MAX.to_be_bytes(),
            ]
            .concat(),
            [-37.0, f64::from(i16::MAX)],
        ),
        (
            12,
            "65535",
            [
                u16::MAX.to_be_bytes(),
                27_u16.to_be_bytes(),
                65534_u16.to_be_bytes(),
            ]
            .concat(),
            [27.0, 65534.0],
        ),
        (
            13,
            "17",
            [
                17_u32.to_be_bytes(),
                16_u32.to_be_bytes(),
                u32::MAX.to_be_bytes(),
            ]
            .concat(),
            [16.0, f64::from(u32::MAX)],
        ),
    ] {
        let header = format!(
            "ENVI\nfile type = ENVI Standard\nsamples = 1\nlines = 3\nbands = 1\n\
             data type = {data_type}\ninterleave = bil\nbyte order = 1\ndata ignore value = {sentinel}\n"
        );
        let mut scene = EnviScene::new(
            Path::new("camera.hdr"),
            header.as_bytes(),
            Path::new("camera.img"),
            Cursor::new(bytes),
        )
        .unwrap();
        let full = scene
            .read_window(CubeWindow::new(0, None, 0, None))
            .unwrap();
        let signal = &full.signals["spectrum"];
        assert!(signal.values[0].is_nan());
        assert_eq!(signal.values[1..], expected);
        let last = scene
            .read_window(CubeWindow::new(2, None, 0, None))
            .unwrap();
        assert_eq!(last.signals["spectrum"].values, [expected[1]]);
        assert_eq!(last.signals["spectrum"].coords["row"].values, [2.0]);
    }
}

#[test]
fn calibration_compares_typed_fields_across_independent_headers() {
    let layout = "ENVI\nfile type = ENVI Standard\nsamples = 1\nlines = 1\nbands = 2\n\
                  data type = 12\nbyte order = 0\n";
    let common = "wavelength = {900, 910}\ndata units = {W/(m^2 sr um)}\nbbl = {1, 0}\n\
                  fwhm = {4, 4.5}\ndata offset values = {-2, 0}\n\
                  data reflectance gain values = {0.00001, 0.00002}\n\
                  data reflectance offset values = {0.01, 0.02}\n";
    let first = format!(
        "{layout}{common}description = left camera\nwavelength units = Nanometers\n\
         data gain values = {{0.5, 0.25}}\nreflectance scale factor = 10000\n"
    );
    let second = format!(
        "{layout}description = right camera\nreflectance scale factor = 1e4\n\
         wavelength units = nm\ndata gain values = {{5e-1,\n.25}}\n{common}"
    );
    let metadata = read_envi_calibration(first.as_bytes()).unwrap();
    assert_eq!(metadata, read_envi_calibration(second.as_bytes()).unwrap());
    assert_eq!(
        metadata.wavelength.as_deref(),
        Some([900.0, 910.0].as_slice())
    );
    assert_eq!(metadata.bad_band_list.as_deref(), Some([1, 0].as_slice()));
    assert_eq!(metadata.fwhm.as_deref(), Some([4.0, 4.5].as_slice()));
    assert_eq!(
        metadata.data_gain_values.as_deref(),
        Some([0.5, 0.25].as_slice())
    );
    assert_eq!(
        metadata.data_offset_values.as_deref(),
        Some([-2.0, 0.0].as_slice())
    );
    assert_eq!(
        metadata.data_reflectance_gain_values.as_deref(),
        Some([0.00001, 0.00002].as_slice())
    );
    assert_eq!(
        metadata.data_reflectance_offset_values.as_deref(),
        Some([0.01, 0.02].as_slice())
    );
    assert_eq!(metadata.data_units.as_deref(), Some("W/(m^2 sr um)"));
    assert_eq!(metadata.reflectance_scale_factor, Some(10000.0));

    let conflicting = read_envi_calibration(second.replace("5e-1", "6e-1").as_bytes()).unwrap();
    assert_ne!(metadata.data_gain_values, conflicting.data_gain_values);
    for (original, malformed, field) in [
        ("{900, 910}", "{900, nan}", "wavelength"),
        ("{4, 4.5}", "{4}", "fwhm"),
        ("{5e-1,\n.25}", "{5e-1,, .25}", "data gain values"),
        ("{1, 0}", "{1, 2}", "bbl"),
        ("1e4", "0", "reflectance scale factor"),
    ] {
        let header = second.replace(original, malformed);
        let error = read_envi_calibration(header.as_bytes()).unwrap_err();
        assert!(error.to_string().contains(field), "{error}");
    }

    let bad_bbl = first.replace("{1, 0}", "{1, 2}");
    let mut scene = EnviScene::new(
        Path::new("x.hdr"),
        bad_bbl.as_bytes(),
        Path::new("x.img"),
        Cursor::new([1_u8, 0, 2, 0]),
    )
    .unwrap();
    assert!(scene.calibration().unwrap_err().to_string().contains("bbl"));
    let record = scene
        .read_window(CubeWindow::new(0, None, 0, None))
        .unwrap();
    assert_eq!(record.signals["spectrum"].values, [1.0, 2.0]);
    assert!(record
        .provenance
        .warnings
        .iter()
        .any(|w| w == "envi_standard_invalid_bad_band_list"));
}
