//! Reader for the legacy, single-row WinSpec SPE exports of the LF-785 series.

use std::collections::BTreeMap;
use std::path::Path;

use nirs4all_formats_core::{
    AxisKind, Confidence, Error, FormatProbe, Result, SignalType, SourceFile, SpectralRecord,
};
use serde_json::json;

use crate::readers::util::{read_bytes, single_signal_record, SingleSignalSpec};
use crate::Reader;

const FORMAT: &str = "winspec-spe";
const HEADER_BYTES: usize = 4100;
const CHANNELS: usize = 1340;
const FILE_BYTES: usize = HEADER_BYTES + CHANNELS * size_of::<i32>();
const X_DIMENSION: usize = 42;
const DATA_TYPE: usize = 108;
const Y_DIMENSION: usize = 656;
const FRAME_COUNT: usize = 1446;
const HEADER_VERSION: usize = 1992;
const WINVIEW_ID: usize = 2996;
const SIGNED_LONG: u16 = 1;
const VERSION_2_2: [u8; 4] = 2.2_f32.to_le_bytes();
const WINVIEW_MAGIC: u32 = 0x0123_4567;

pub struct WinSpecReader;

impl Reader for WinSpecReader {
    fn name(&self) -> &'static str {
        "nirs4all_formats::readers::winspec"
    }

    fn sniff(&self, head: &[u8], path: &Path) -> Option<FormatProbe> {
        if !path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("spe"))
            || !supported_header(head)
        {
            return None;
        }
        // The registry supplies a prefix. Confirm the full size on decode.
        Some(FormatProbe::new(
            FORMAT,
            self.name(),
            Confidence::Definite,
            "WinView signature and LF-785 SPE 2.2 single-frame signed int32 layout",
        ))
    }

    fn read_path(&self, path: &Path) -> Result<Vec<SpectralRecord>> {
        self.read_bytes(path, &read_bytes(path)?)
    }

    fn read_bytes(&self, path: &Path, bytes: &[u8]) -> Result<Vec<SpectralRecord>> {
        if !supported_header(bytes) || bytes.len() != FILE_BYTES {
            return Err(Error::InvalidRecord(
                "WinSpec SPE requires the LF-785 layout: a version 2.2 header followed by one 1340-pixel signed int32 row"
                    .into(),
            ));
        }
        let values = bytes[HEADER_BYTES..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&value| f64::from(i32::from_le_bytes(value)))
            .collect();
        let record = single_signal_record(
            FORMAT,
            self.name(),
            SourceFile::from_bytes(path, bytes, "primary"),
            SingleSignalSpec {
                axis_values: (0..CHANNELS).map(|pixel| pixel as f64).collect(),
                axis_unit: "index".into(),
                axis_kind: AxisKind::Index,
                values,
                signal_name: "raw_counts".into(),
                signal_type: SignalType::RawCounts,
                signal_unit: None,
                role: "raw_counts".into(),
            },
            BTreeMap::new(),
            BTreeMap::from([
                ("container".into(), json!("winspec_spe")),
                ("profile".into(), json!("lf785_single_row")),
                ("xdim".into(), json!(CHANNELS)),
                ("ydim".into(), json!(1)),
                ("datatype".into(), json!(SIGNED_LONG)),
                ("frame_count".into(), json!(1)),
                ("header_version".into(), json!(2.2)),
            ]),
            vec!["WinSpec SPE calibration is not applied in the LF-785 profile; the axis contains zero-based pixel indices in stored order".into()],
        )?;
        Ok(vec![record])
    }
}

fn supported_header(bytes: &[u8]) -> bool {
    bytes.len() >= HEADER_BYTES
        && bytes[X_DIMENSION..X_DIMENSION + 2] == (CHANNELS as u16).to_le_bytes()
        && bytes[DATA_TYPE..DATA_TYPE + 2] == SIGNED_LONG.to_le_bytes()
        && bytes[Y_DIMENSION..Y_DIMENSION + 2] == 1_u16.to_le_bytes()
        && bytes[FRAME_COUNT..FRAME_COUNT + 4] == 1_u32.to_le_bytes()
        && bytes[HEADER_VERSION..HEADER_VERSION + 4] == VERSION_2_2
        && bytes[WINVIEW_ID..WINVIEW_ID + 4] == WINVIEW_MAGIC.to_le_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> Vec<u8> {
        let mut bytes = vec![0; FILE_BYTES];
        bytes[X_DIMENSION..X_DIMENSION + 2].copy_from_slice(&(CHANNELS as u16).to_le_bytes());
        bytes[DATA_TYPE..DATA_TYPE + 2].copy_from_slice(&SIGNED_LONG.to_le_bytes());
        bytes[Y_DIMENSION..Y_DIMENSION + 2].copy_from_slice(&1_u16.to_le_bytes());
        bytes[FRAME_COUNT..FRAME_COUNT + 4].copy_from_slice(&1_u32.to_le_bytes());
        bytes[HEADER_VERSION..HEADER_VERSION + 4].copy_from_slice(&VERSION_2_2);
        bytes[WINVIEW_ID..WINVIEW_ID + 4].copy_from_slice(&WINVIEW_MAGIC.to_le_bytes());
        for (index, value) in [
            (0, i32::MIN),
            (1, -258),
            (4, 1025),
            (CHANNELS - 1, i32::MAX),
        ] {
            let start = HEADER_BYTES + index * 4;
            bytes[start..start + 4].copy_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn reads_signed_counts_in_native_order_with_an_index_axis() {
        let path = Path::new("lf785.SPE");
        let bytes = frame();
        let reader = WinSpecReader;
        assert_eq!(reader.sniff(&bytes[..8192], path).unwrap().format, FORMAT);
        let records = reader.read_bytes(path, &bytes).unwrap();
        assert_eq!(records.len(), 1);
        let record = &records[0];
        let signal = &record.signals["raw_counts"];
        assert_eq!(signal.signal_type, SignalType::RawCounts);
        assert_eq!(signal.axis.kind, AxisKind::Index);
        assert_eq!(signal.axis.unit, "index");
        assert_eq!(
            signal.axis.values,
            (0..CHANNELS).map(|i| i as f64).collect::<Vec<_>>()
        );
        assert_eq!(signal.values.len(), CHANNELS);
        assert_eq!(signal.values[0], f64::from(i32::MIN));
        assert_eq!(signal.values[1], -258.0);
        assert_eq!(signal.values[4], 1025.0);
        assert_eq!(signal.values[CHANNELS - 1], f64::from(i32::MAX));
        assert_eq!(record.provenance.sources[0].path, "lf785.SPE");
    }

    #[test]
    fn refuses_other_extensions_headers_and_payload_lengths() {
        let path = Path::new("lf785.spe");
        let reader = WinSpecReader;
        let bytes = frame();
        assert!(reader.sniff(&bytes, Path::new("lf785.bin")).is_none());
        assert!(reader.sniff(&bytes[..HEADER_BYTES - 1], path).is_none());
        assert!(reader.sniff(&vec![0; FILE_BYTES], path).is_none());
        for offset in [
            X_DIMENSION,
            DATA_TYPE,
            Y_DIMENSION,
            FRAME_COUNT,
            HEADER_VERSION,
            WINVIEW_ID,
        ] {
            let mut invalid = bytes.clone();
            invalid[offset] ^= 0x80;
            assert!(reader.sniff(&invalid, path).is_none());
            assert!(reader.read_bytes(path, &invalid).is_err());
        }
        assert!(reader.read_bytes(path, &bytes[..FILE_BYTES - 1]).is_err());
        let mut trailing = bytes;
        trailing.push(0);
        assert!(reader.read_bytes(path, &trailing).is_err());
    }
}
