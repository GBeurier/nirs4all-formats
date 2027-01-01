//! Synthetic exports exercise reader selection as well as field alignment.
use nirs4all_formats::{open_bytes, AxisKind};

#[test]
fn quoted_fields_do_not_displace_targets_or_bands() {
    let text = concat!(
        "sample,operator,protein,1000,1010,1020\n",
        "s1,\"Smith, John\",12.3,0.1,0.2,0.3\n",
        "s2,\"Lopez, \"\"A\"\"\",10.9,\"0,1\",0.2,0.3\n",
    );
    let rows = open_bytes("x.csv", text.as_bytes()).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].metadata["operator"], "Smith, John");
    assert_eq!(rows[1].metadata["operator"], "Lopez, \"A\"");
    assert_eq!(rows[0].targets["protein"], 12.3);
    for row in rows {
        assert_eq!(row.signals["signal"].values, [0.1, 0.2, 0.3]);
        assert!(row.quality_flags.is_empty());
    }
}

#[test]
fn decimal_commas_and_quoted_delimiters_preserve_the_axis() {
    for text in [
        "1000,5;1010,5;1020,5\n0,11;0,12;0,13\n",
        "1000,5\t1010,5\t1020,5\n0,11\t0,12\t0,13\n",
        "\"a,b,c,d\";1000,5;1010,5;1020,5\n\"a;b\";0,11;0,12;0,13\n",
        "\"a;b;c;d;e\",\"1000,5\",\"1010,5\",\"1020,5\"\n\"a,b\",0.11,0.12,0.13\n",
    ] {
        let rows = open_bytes("x.csv", text.as_bytes()).unwrap();
        let signal = &rows[0].signals["signal"];
        assert_eq!(signal.axis.values, [1000.5, 1010.5, 1020.5]);
        assert_eq!(signal.values, [0.11, 0.12, 0.13]);
    }
}

#[test]
fn refuses_extra_fields_and_malformed_quoting() {
    for text in [
        "id,1000,1010\nA,1,2,3\n",
        "id,1000,1010\n\"A,1,2\n",
        "id,1000,1010\n\"A\"B,1,2\n",
        "id,1000;1010\nA,1;2\n",
        "Wavelength,A,B\n350,1,2\n400,,3,4\n450,5,6\n",
        "Wavelengths:\n350 400\nid,P1,P2\nA,1,2,3\n",
    ] {
        assert!(open_bytes("x.csv", text.as_bytes()).is_err(), "{text}");
    }
}

#[test]
fn row_table_keeps_missing_points_and_later_wavelengths() {
    for gap in ["", "NA", "---", "NaN"] {
        let text = format!(
            "Wavelength,A,B\n350,1,2\n400,3,4\n450,{gap},6\n500,7\n2500,9,10\nEnd of file\n"
        );
        let rows = open_bytes("x.csv", text.as_bytes()).unwrap();
        let row = &rows[0];
        assert_eq!(row.provenance.format, "row-spectral-table");
        assert_eq!(
            row.signals["a"].axis.values,
            [350., 400., 450., 500., 2500.]
        );
        assert!(row.signals["a"].values[2].is_nan());
        assert_eq!(row.signals["b"].values[2], 6.);
        assert!(row.signals["b"].values[3].is_nan());
        assert_eq!(row.signals["b"].values[4], 10.);
        assert_eq!(row.quality_flags, ["missing_spectral_values"]);
        assert!(row.provenance.warnings.is_empty());
    }
}

#[test]
fn row_table_keeps_initial_gaps_and_warns_when_numeric_data_follows_a_footer() {
    let rows = open_bytes(
        "x.asc",
        b"Wavelength\tA\n350\t\n500\t1\n2500\t2\n\t3\n2600\t4\n",
    )
    .unwrap();
    let signal = &rows[0].signals["a"];
    assert_eq!(signal.axis.unit, "nm");
    assert_eq!(signal.axis.values, [350., 500., 2500.]);
    assert!(signal.values[0].is_nan());
    assert_eq!(rows[0].provenance.warnings.len(), 1);
    assert!(rows[0].provenance.warnings[0].contains("line_5"));
}

#[test]
fn explicit_frequency_units_keep_their_prefix_and_native_values() {
    for unit in ["THz", "GHz"] {
        let text = format!("Frequency ({unit});A\n1,5;2\n2,5;3\n");
        let rows = open_bytes("x.txt", text.as_bytes()).unwrap();
        let axis = &rows[0].signals["a"].axis;
        assert_eq!(axis.unit, unit);
        assert_eq!(axis.kind, AxisKind::Frequency);
        assert_eq!(axis.values, [1.5, 2.5]);
    }
}

#[test]
fn a_probe_ending_inside_a_quoted_matrix_header_still_selects_the_matrix_reader() {
    let axis = (1000..2000)
        .map(|w| format!("\"{w}.00000\""))
        .collect::<Vec<_>>()
        .join(",");
    let text = format!("Export\nid,{axis}\nS1,{}\n", vec!["1"; 1000].join(","));
    let prefix = &text[..8192];
    assert_eq!(prefix.matches('"').count() % 2, 1);
    let rows = open_bytes("x.txt", text.as_bytes()).unwrap();
    assert_eq!(rows[0].provenance.format, "spectral-matrix");
    assert_eq!(rows[0].signals["absorbance"].axis.values.len(), 1000);
    assert!(open_bytes("x.txt", prefix.as_bytes()).is_err());
}

#[test]
fn both_matrix_layouts_keep_partial_rows_and_report_skips() {
    for header in [
        "Wavelengths:\n100 101 102 103 104 105 106 107 108 109\nid;P1;P2;P3;P4;P5;P6;P7;P8;P9;P10",
        "Export\nid;100;101;102;103;104;105;106;107;108;109",
    ] {
        let text = format!(
            "{header}\n\"S;1\";1;;3;4;5;6;7;8;9;10\nS2;1;2\nS3;NA\nS4;1;2;3;4;5;6;7;8;9;10\n"
        );
        let rows = open_bytes("x.csv", text.as_bytes()).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].provenance.format, "spectral-matrix");
        assert_eq!(rows[0].metadata["sample_id"], "S;1");
        assert!(rows[0].signals["absorbance"].values[1].is_nan());
        assert_eq!(rows[0].signals["absorbance"].values[2], 3.);
        assert!(rows[1].signals["absorbance"].values[9].is_nan());
        assert_eq!(rows[1].quality_flags, ["missing_spectral_values"]);
        assert_eq!(rows[2].metadata["row_index"], 3);
        assert!(rows[2].quality_flags.is_empty());
        assert!(rows
            .iter()
            .all(|r| r.provenance.warnings[0].contains("data row 2")));
    }
}

#[test]
fn both_scio_layouts_keep_short_spectra() {
    let bands = (740..772)
        .map(|w| format!("band{w}"))
        .collect::<Vec<_>>()
        .join(",");
    let text = format!("{bands}\n1,2\n,,\n3,4\n");
    let rows = open_bytes("bands.csv", text.as_bytes()).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].metadata["row_index"], 2);
    assert_eq!(rows[1].signals["spectrum"].values[0], 3.);
    assert!(rows[1].signals["spectrum"].values[31].is_nan());
    assert_eq!(rows[1].quality_flags, ["missing_spectral_values"]);
    assert!(rows[1].provenance.warnings[0].contains("data row 1"));

    let text = concat!(
        "num_wavelengths,2\nwavelengths_start,740\n",
        "sample_id,spectrum_740,spectrum_741,wr_raw_740,wr_raw_741,sample_raw_740,sample_raw_741\n",
        "\"s,1\",0.1,0.2,3,4,5\ns2,0.1,0.2,3,4,5,6\n",
    );
    let rows = open_bytes("developer.csv", text.as_bytes()).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].metadata["sample_id"], "s,1");
    assert!(rows[0].signals["sample_raw"].values[1].is_nan());
    assert_eq!(rows[0].quality_flags, ["missing_spectral_values"]);
    assert_eq!(rows[1].signals["sample_raw"].values, [5., 6.]);
    assert!(rows[1].quality_flags.is_empty());
}

#[test]
fn trailing_delimiters_do_not_add_signals_or_refuse_rows() {
    for (name, text) in [
        ("x.csv", "id,1000,1010\nA,1,2,\n"),
        ("x.txt", "Wavelength\tA\n350\t1\t\n400\t2\t\n"),
        ("x.csv", "Wavelength,A,\n350,1,\n400,2,\n"),
        ("x.trt", "Wave;Dark\n350;1;\n400;2;\n"),
    ] {
        let rows = open_bytes(name, text.as_bytes()).unwrap();
        assert_eq!(rows[0].signals.len(), 1, "{text}");
        let signal = rows[0].signals.values().next().unwrap();
        assert_eq!(signal.values, [1., 2.], "{text}");
        assert!(rows[0].quality_flags.is_empty(), "{text}");
    }
}

#[test]
fn row_table_headings_match_the_numeric_columns() {
    for (name, text) in [
        (
            "x.csv",
            "Wavelength (nm);Reflectance, %\n350;0,1\n400;0,2\n",
        ),
        (
            "x.csv",
            "Wavelength range,350-2500 nm\nWavelength,Reflectance\n350,0.1\n400,0.2\n",
        ),
        (
            "x.txt",
            "Wavelength Reflectance\n3 replicates\n350 0.1\n400 0.2\n",
        ),
    ] {
        let rows = open_bytes(name, text.as_bytes()).unwrap();
        assert_eq!(rows[0].signals.len(), 1, "{text}");
        let (label, signal) = rows[0].signals.iter().next().unwrap();
        assert!(label.starts_with("reflectance"), "{text}");
        assert_eq!(signal.axis.values, [350., 400.], "{text}");
        assert_eq!(signal.values, [0.1, 0.2], "{text}");
    }
    // The heading has three words, so its labels cannot be paired with columns.
    assert!(open_bytes("x.txt", b"Wavelength (nm) A\n350 1\n400 2\n").is_err());
}

#[test]
fn a_probe_ending_inside_a_quoted_cell_still_selects_the_row_table_reader() {
    let mut text = "Wavelength,A\n".to_string();
    for w in 1000..2000 {
        text.push_str(&format!("\"{w}.00000\",\"1\"\n"));
    }
    assert_eq!(text[..8192].matches('"').count() % 2, 1);
    let rows = open_bytes("x.csv", text.as_bytes()).unwrap();
    assert_eq!(rows[0].provenance.format, "row-spectral-table");
    assert_eq!(rows[0].signals["a"].values.len(), 1000);
}

#[test]
fn free_preamble_text_and_boundary_tabs_do_not_hide_the_table() {
    let text = concat!(
        "Cell 5\" cup; range 1100, 2500\nWavelengths:\n",
        "\t100\t101\t102\t103\t104\t105\t106\t107\t108\t109\t\n",
        "id\tP1\tP2\tP3\tP4\tP5\tP6\tP7\tP8\tP9\tP10\n",
        "S1\t1\t2\t3\t4\t5\t6\t7\t8\t9\t10\n",
    );
    let rows = open_bytes("x.txt", text.as_bytes()).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].provenance.format, "spectral-matrix");
    assert_eq!(rows[0].metadata["sample_id"], "S1");
    let signal = &rows[0].signals["absorbance"];
    assert_eq!(signal.axis.values[9], 109.);
    assert_eq!(signal.values[9], 10.);

    let text = concat!(
        "scan_name,12; raw\nnum_wavelengths,2\nwavelengths_start,740\n",
        "sample_id,spectrum_740,spectrum_741,wr_raw_740,wr_raw_741,sample_raw_740,sample_raw_741\n",
        "s1,0.1,0.2,3,4,5,6\n",
    );
    let rows = open_bytes("developer.csv", text.as_bytes()).unwrap();
    assert_eq!(rows[0].provenance.format, "scio-csv");
    assert_eq!(rows[0].metadata["scan_name"], "12; raw");
}

#[test]
fn avantes_accepts_vendor_headings_without_claiming_generic_text_tables() {
    for (name, header, format) in [
        ("x.trt", "Wavelength", "avantes-ascii"),
        ("x.TTT", "Wave [nm]", "avantes-ascii"),
        ("x.txt", "Wavelength", "row-spectral-table"),
    ] {
        let text = format!("{header};Sample\n350;1\n400;2\n");
        let rows = open_bytes(name, text.as_bytes()).unwrap();
        assert_eq!(rows[0].provenance.format, format);
        assert_eq!(rows[0].signals["sample"].values, [1., 2.]);
    }
}

#[test]
fn refuses_delimited_files_without_a_numeric_spectrum() {
    for text in ["id,350,400\n", "id,350,400\ns1,,\ns2,NaN,---\n"] {
        let error = open_bytes("x.csv", text.as_bytes()).unwrap_err();
        assert!(error.to_string().contains("no numeric spectral values"));
    }
}

#[test]
fn avantes_keeps_short_rows_and_the_first_point_without_a_units_row() {
    let rows = open_bytes("x.trt", b"Wave;Dark;Sample\n350;1;2\n400;3\n450;4;5\n").unwrap();
    assert_eq!(rows[0].signals["dark"].values, [1., 3., 4.]);
    assert!(rows[0].signals["sample"].values[1].is_nan());
    assert_eq!(rows[0].quality_flags, ["missing_spectral_values"]);
    assert!(open_bytes("x.trt", b"Wave;Dark\n350;1\nbad;2\n").is_err());
}
