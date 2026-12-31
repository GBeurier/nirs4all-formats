// SPDX-License-Identifier: CECILL-2.1 OR AGPL-3.0-or-later
//! Anasys AFM-IR point spectra in gzip-compressed AXZ documents.

use std::collections::BTreeMap;
use std::io::{BufReader, Read, Take};
use std::path::Path;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use flate2::read::GzDecoder;
use nirs4all_formats_core::{
    AxisKind, Confidence, Error, FormatProbe, Result, SignalType, SourceFile, SpectralArray,
    SpectralAxis, SpectralRecord,
};
use quick_xml::encoding::DecodingReader;
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader as XmlReader;
use serde_json::json;

use crate::readers::util::{read_bytes, record_from_signals};
use crate::Reader;

const FORMAT: &str = "anasys-axz";
const READER: &str = "nirs4all_formats::readers::anasys_axz";
const CHANNEL: &str = "Tap IR Amp (mV)";
const RECORD: &str = "IRRenderedSpectra";
const DOCUMENT_LIMIT: u64 = 100_000_000;
const PROBE_XML_LIMIT: u64 = 4096;

pub struct AnasysAxzReader;

impl Reader for AnasysAxzReader {
    fn name(&self) -> &'static str {
        READER
    }

    fn sniff(&self, head: &[u8], path: &Path) -> Option<FormatProbe> {
        if !path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("axz"))
            || !has_gzip_header(head)
        {
            return None;
        }
        let mut reader = xml(head, PROBE_XML_LIMIT);
        let mut buffer = Vec::new();
        loop {
            let event = reader.read_event_into(&mut buffer).ok()?;
            match event {
                Event::Start(root) => {
                    return is_anasys_root(&root).ok()?.then(|| {
                        FormatProbe::new(
                            FORMAT,
                            READER,
                            Confidence::Definite,
                            "gzip-compressed Anasys IR Document v1.0",
                        )
                    });
                }
                Event::Decl(_) | Event::Comment(_) | Event::PI(_) => {}
                Event::Text(text)
                    if text.as_ref().bytes().all(|byte| byte.is_ascii_whitespace()) => {}
                _ => return None,
            }
            buffer.clear();
        }
    }

    fn read_path(&self, path: &Path) -> Result<Vec<SpectralRecord>> {
        self.read_bytes(path, &read_bytes(path)?)
    }

    fn read_bytes(&self, path: &Path, bytes: &[u8]) -> Result<Vec<SpectralRecord>> {
        if !has_gzip_header(bytes) {
            return Err(invalid("expected a gzip-compressed document"));
        }
        let source = SourceFile::from_bytes(path, bytes, "primary");
        decode_document(xml(bytes, DOCUMENT_LIMIT + 1), &source)
    }
}

fn invalid(message: impl std::fmt::Display) -> Error {
    Error::InvalidRecord(format!("Anasys AXZ: {message}"))
}

fn has_gzip_header(bytes: &[u8]) -> bool {
    bytes.len() >= 10 && bytes.starts_with(&[0x1f, 0x8b, 0x08])
}

type AxzXml<'a> = XmlReader<DecodingReader<BufReader<Take<GzDecoder<&'a [u8]>>>>>;

fn xml(bytes: &[u8], limit: u64) -> AxzXml<'_> {
    let gzip = GzDecoder::new(bytes).take(limit);
    XmlReader::from_reader(DecodingReader::new(BufReader::new(gzip)))
}

fn attribute(tag: &BytesStart<'_>, name: &str) -> Result<Option<String>> {
    for attribute in tag.attributes() {
        let attribute = attribute.map_err(invalid)?;
        if attribute.key.as_ref() == name {
            return quick_xml::escape::unescape(&attribute.value)
                .map(|value| Some(value.into_owned()))
                .map_err(invalid);
        }
    }
    Ok(None)
}

fn is_anasys_root(tag: &BytesStart<'_>) -> Result<bool> {
    Ok(tag.name().as_ref() == "Document"
        && attribute(tag, "xmlns")?.as_deref() == Some("www.anasysinstruments.com")
        && attribute(tag, "Version")?.as_deref() == Some("1.0")
        && attribute(tag, "DocType")?.as_deref() == Some("IR"))
}

#[derive(Default)]
struct Rendered {
    fields: BTreeMap<&'static str, String>,
    path: Vec<String>,
    has_channel: bool,
}

impl Rendered {
    fn field(&self) -> Option<&'static str> {
        let mut path = self.path.iter().map(String::as_str);
        match (path.next(), path.next(), path.next()) {
            (Some("Label"), None, None) => Some("label"),
            (Some("CoAverages"), None, None) => Some("coaverages"),
            (Some("StartWavenumber"), None, None) => Some("start_wavenumber"),
            (Some("EndWavenumber"), None, None) => Some("end_wavenumber"),
            (Some("Location"), Some("X"), None) => Some("location_x"),
            (Some("Location"), Some("Y"), None) => Some("location_y"),
            (Some("OffsetWavenumber"), None, None) => Some("offset"),
            (Some("DataPoints"), None, None) => Some("points"),
            (Some("DataChannels"), Some("Start"), None) => Some("start"),
            (Some("DataChannels"), Some("Resolution"), None) => Some("resolution"),
            (Some("DataChannels"), Some("SampleBase64"), None) => Some("base64"),
            _ => None,
        }
    }

    fn start(&mut self, tag: &BytesStart<'_>) -> Result<()> {
        if self.field().is_some() {
            return Err(invalid("nested elements inside a scalar IR field"));
        }
        let name = tag.local_name();
        if self.path.is_empty() && name.as_ref() == "DataChannels" {
            if self.has_channel || attribute(tag, "Name")?.as_deref() != Some(CHANNEL) {
                return Err(invalid(format!("expected exactly one {CHANNEL:?} channel")));
            }
            self.has_channel = true;
        }
        self.path.push(name.as_ref().to_owned());
        if let Some(field) = self.field() {
            if self.fields.insert(field, String::new()).is_some() {
                return Err(invalid(format!("duplicate IR field {field}")));
            }
        }
        Ok(())
    }

    fn append(&mut self, value: &str) {
        if let Some(field) = self.field() {
            self.fields.get_mut(field).unwrap().push_str(value);
        }
    }

    fn text(&self, field: &str) -> Result<&str> {
        self.fields
            .get(field)
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| invalid(format!("missing IR field {field}")))
    }

    fn number(&self, field: &str) -> Result<f64> {
        self.text(field)?
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .ok_or_else(|| invalid(format!("invalid numeric IR field {field}")))
    }

    fn positive_integer(&self, field: &str) -> Result<u64> {
        self.text(field)?
            .parse::<u64>()
            .ok()
            .filter(|value| *value > 0)
            .ok_or_else(|| invalid(format!("invalid positive integer IR field {field}")))
    }

    fn finish(self, source: &SourceFile) -> Result<SpectralRecord> {
        let count = usize::try_from(self.positive_integer("points")?).map_err(invalid)?;
        let payload = BASE64.decode(self.text("base64")?).map_err(invalid)?;
        if count < 2 || count.checked_mul(4) != Some(payload.len()) {
            return Err(invalid(
                "IR sample payload differs from the declared point count",
            ));
        }
        let start = self.number("start")?;
        let step = self.number("resolution")?;
        let first = self.number("start_wavenumber")?;
        let last = self.number("end_wavenumber")?;
        if self.number("offset")? != 0.0 || step == 0.0 {
            return Err(invalid(
                "unsupported native IR offset or zero spectral step",
            ));
        }
        let axis = (0..count)
            .map(|index| start + step * index as f64)
            .collect::<Vec<_>>();
        let agrees = |actual: f64, declared: f64| {
            actual.is_finite()
                && (actual - declared).abs()
                    <= 4.0 * f64::EPSILON * actual.abs().max(declared.abs())
        };
        if !agrees(axis[0], first) || !agrees(axis[count - 1], last) {
            return Err(invalid(
                "native IR grid disagrees with reported wavenumber endpoints",
            ));
        }
        let values = payload
            .chunks_exact(4)
            .map(|chunk| f64::from(f32::from_le_bytes(chunk.try_into().unwrap())))
            .collect::<Vec<_>>();
        if values.iter().any(|value| !value.is_finite()) {
            return Err(invalid("nonfinite native IR amplitude"));
        }
        let signal = SpectralArray::new(
            SpectralAxis::new(axis, "cm-1", AxisKind::Wavenumber)?,
            values,
            vec!["x".into()],
            SignalType::Unknown,
            Some("mV".into()),
            CHANNEL,
            "file",
        )?;
        let metadata = BTreeMap::from([
            ("label".into(), json!(self.text("label")?)),
            (
                "coaverages".into(),
                json!(self.positive_integer("coaverages")?),
            ),
            ("location_x".into(), json!(self.number("location_x")?)),
            ("location_y".into(), json!(self.number("location_y")?)),
            ("native_channel".into(), json!(CHANNEL)),
            ("start_wavenumber".into(), json!(first)),
            ("end_wavenumber".into(), json!(last)),
            ("wavenumber_step".into(), json!(step)),
        ]);
        record_from_signals(
            FORMAT,
            READER,
            source.clone(),
            BTreeMap::from([("tap_ir_amp".into(), signal)]),
            SignalType::Unknown,
            metadata,
            Vec::new(),
        )
    }
}

fn decode_document(mut reader: AxzXml<'_>, source: &SourceFile) -> Result<Vec<SpectralRecord>> {
    let mut buffer = Vec::new();
    let mut root_seen = false;
    let mut depth = 0usize;
    let mut active = None::<Rendered>;
    let mut records = Vec::new();
    loop {
        match reader.read_event_into(&mut buffer).map_err(invalid)? {
            Event::Start(tag) => {
                if depth == 0 {
                    if root_seen || !is_anasys_root(&tag)? {
                        return Err(invalid("unexpected document root or IR version"));
                    }
                    root_seen = true;
                } else if tag.local_name().as_ref() == RECORD {
                    if active.is_some() {
                        return Err(invalid("nested IR spectra"));
                    }
                    active = Some(Rendered::default());
                } else if let Some(record) = &mut active {
                    record.start(&tag)?;
                }
                depth += 1;
            }
            Event::Empty(tag) => {
                if depth == 0 {
                    return Err(invalid("empty AXZ document or trailing root element"));
                }
                if tag.local_name().as_ref() == RECORD {
                    return Err(invalid("empty IR spectrum"));
                }
                if let Some(record) = &mut active {
                    record.start(&tag)?;
                    record.path.pop();
                }
            }
            Event::End(tag) => {
                if depth == 0 {
                    return Err(invalid("unmatched XML end tag"));
                }
                if let Some(record) = &mut active {
                    if record.path.pop().is_none() {
                        if tag.local_name().as_ref() != RECORD {
                            return Err(invalid("unexpected closing element for IR spectrum"));
                        }
                        records.push(active.take().unwrap().finish(source)?);
                    }
                }
                depth -= 1;
            }
            Event::Text(text) => {
                if let Some(record) = &mut active {
                    record.append(&text);
                } else if depth == 0 && !text.trim().is_empty() {
                    return Err(invalid("unexpected text outside the XML root"));
                }
            }
            Event::CData(text) => {
                if let Some(record) = &mut active {
                    record.append(&text);
                } else if depth == 0 {
                    return Err(invalid("unexpected CDATA outside the XML root"));
                }
            }
            Event::GeneralRef(reference) => {
                if depth == 0 {
                    return Err(invalid("unexpected entity outside the XML root"));
                }
                if let Some(record) = &mut active {
                    if let Some(character) = reference.resolve_char_ref().map_err(invalid)? {
                        record.append(character.encode_utf8(&mut [0u8; 4]));
                    } else {
                        let entity = quick_xml::escape::resolve_predefined_entity(&reference)
                            .ok_or_else(|| invalid("unsupported XML entity"))?;
                        record.append(entity);
                    }
                }
            }
            Event::DocType(_) => return Err(invalid("XML document types are unsupported")),
            Event::Eof => break,
            Event::Decl(_) | Event::Comment(_) | Event::PI(_) => {}
        }
        buffer.clear();
    }
    if reader.into_inner().into_inner().into_inner().limit() == 0 {
        return Err(invalid("decompressed XML exceeds the AXZ reader budget"));
    }
    if !root_seen || depth != 0 || active.is_some() {
        return Err(invalid("incomplete IR document"));
    }
    if records.is_empty() {
        return Err(invalid(
            "document contains no IRRenderedSpectra acquisitions",
        ));
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write;

    const ROOT: &str = r#"<Document xmlns:xsd="http://www.w3.org/2001/XMLSchema" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" Version="1.0" DocType="IR" xmlns="www.anasysinstruments.com">"#;

    fn gzip(bytes: &[u8]) -> Vec<u8> {
        let mut writer = GzEncoder::new(Vec::new(), Compression::fast());
        writer.write_all(bytes).unwrap();
        writer.finish().unwrap()
    }

    fn utf16_axz(body: &str) -> Vec<u8> {
        let text = format!(r#"<?xml version="1.0" encoding="utf-16"?>{ROOT}{body}</Document>"#);
        let mut bytes = vec![0xff, 0xfe];
        bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        gzip(&bytes)
    }

    fn acquisition(label: &str, start: f64, step: f64, last: f64, offset: f64) -> String {
        let b64 = BASE64.encode(
            [1.5_f32, -2.0, 3.25]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect::<Vec<_>>(),
        );
        format!(
            r#"<IRRenderedSpectra><Label>{label}</Label><Location><X>1.25</X><Y>-3</Y></Location><CoAverages>64</CoAverages>
            <StartWavenumber>{start}</StartWavenumber><EndWavenumber>{last}</EndWavenumber>
            <OffsetWavenumber>{offset}</OffsetWavenumber><DataPoints>3</DataPoints><DataChannels Name="Tap IR Amp (mV)">
            <Start>{start}</Start><Resolution>{step}</Resolution><SampleBase64>{b64}</SampleBase64></DataChannels>
            </IRRenderedSpectra>"#
        )
    }

    #[test]
    fn opens_utf16_axz_with_native_grids_units_and_locations() {
        let body = format!(
            "<HeightMaps><HeightMap>ignored surface samples</HeightMap></HeightMaps><Spectra>{}{}</Spectra>",
            acquisition("Position &amp; trace", 1000.0, 2.0, 1004.0, 0.0),
            acquisition("Trace β", 1200.0, -4.0, 1192.0, 0.0),
        );
        let bytes = utf16_axz(&body);
        let path = Path::new("measurement.AXZ");
        assert_eq!(AnasysAxzReader.sniff(&bytes, path).unwrap().format, FORMAT);
        let data = AnasysAxzReader.read_bytes(path, &bytes).unwrap();
        assert_eq!(data.len(), 2);
        let first = &data[0];
        let signal = &first.signals["tap_ir_amp"];
        assert_eq!(signal.axis.values, [1000.0, 1002.0, 1004.0]);
        assert_eq!(signal.axis.unit, "cm-1");
        assert_eq!(signal.values, [1.5, -2.0, 3.25]);
        assert_eq!(signal.unit.as_deref(), Some("mV"));
        assert_eq!(signal.signal_type, SignalType::Unknown);
        assert_eq!(first.metadata["label"], "Position & trace");
        assert_eq!(first.metadata["coaverages"], 64);
        assert_eq!(first.metadata["location_x"], 1.25);
        assert_eq!(first.metadata["location_y"], -3.0);
        assert_eq!(data[1].metadata["label"], "Trace β");
        assert_eq!(
            data[1].signals["tap_ir_amp"].axis.values,
            [1200.0, 1196.0, 1192.0]
        );
    }

    #[test]
    fn sniff_rejects_plain_xml_and_unrelated_renamed_gzip() {
        let path = Path::new("something.axz");
        let body = format!("<unrelated><!-- {ROOT} --><IRRenderedSpectra/></unrelated>");
        assert!(AnasysAxzReader.sniff(body.as_bytes(), path).is_none());
        assert!(AnasysAxzReader
            .sniff(&gzip(body.as_bytes()), path)
            .is_none());
        let wrong_vendor = r#"<Document Version="1.0" DocType="IR" xmlns="unrelated.com"/>"#;
        assert!(AnasysAxzReader
            .sniff(&gzip(wrong_vendor.as_bytes()), path)
            .is_none());
    }

    #[test]
    fn sniff_uses_the_vendor_root_before_large_surface_payloads() {
        let surface = (0..24_000)
            .map(|index| {
                let value = (index as u32)
                    .wrapping_mul(2_246_822_519)
                    .rotate_left((index % 31) as u32);
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
                    [(value % 64) as usize]
            })
            .collect::<Vec<_>>();
        let surface = std::str::from_utf8(&surface).unwrap();
        let body = format!(
            "<HeightMaps><HeightMap>{surface}</HeightMap></HeightMaps>{}",
            acquisition("point", 1000.0, 2.0, 1004.0, 0.0),
        );
        let bytes = utf16_axz(&body);
        let prefix = &bytes[..bytes.len().min(8192)];
        assert!(AnasysAxzReader
            .sniff(prefix, Path::new("measurement.axz"))
            .is_some());
    }

    #[test]
    fn rejects_bad_endpoints_nonzero_offsets_and_truncated_streams() {
        let path = Path::new("bad.axz");
        for (end, offset) in [(1005.0, 0.0), (1004.0, 1.0)] {
            let bytes = utf16_axz(&acquisition("point", 1000.0, 2.0, end, offset));
            assert!(AnasysAxzReader.read_bytes(path, &bytes).is_err());
        }
        let mut bytes = utf16_axz(&acquisition("point", 1000.0, 2.0, 1004.0, 0.0));
        bytes.truncate(bytes.len() - 3);
        assert!(AnasysAxzReader.read_bytes(path, &bytes).is_err());
    }

    #[test]
    fn rejects_declared_sample_counts_that_do_not_match_the_payload() {
        let body = acquisition("point", 1000.0, 2.0, 1004.0, 0.0)
            .replace("<DataPoints>3</DataPoints>", "<DataPoints>4</DataPoints>");
        let error = AnasysAxzReader
            .read_bytes(Path::new("bad.axz"), &utf16_axz(&body))
            .unwrap_err();
        assert!(error.to_string().contains("point count"));
    }
}
