use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use js_sys::{Float64Array, Function, Reflect, Uint8Array};
use nirs4all_formats::{CubeWindow, EnviScene};
use serde::Serialize;
use wasm_bindgen::prelude::*;

use crate::{js_serializer, read_error};

struct JsRangeSource {
    len: u64,
    position: u64,
    read_at: Function,
}

impl Read for JsRangeSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let length = self.len.saturating_sub(self.position).min(buf.len() as u64) as usize;
        if length == 0 {
            return Ok(0);
        }
        let bytes = self
            .read_at
            .call2(
                &JsValue::UNDEFINED,
                &JsValue::from_f64(self.position as f64),
                &JsValue::from_f64(length as f64),
            )
            .map_err(|error| {
                let message = error
                    .dyn_ref::<js_sys::Error>()
                    .and_then(|error| error.message().as_string())
                    .or_else(|| error.as_string())
                    .unwrap_or_else(|| "JavaScript range reader failed".to_string());
                io::Error::other(message)
            })?
            .dyn_into::<Uint8Array>()
            .map_err(|_| io::Error::other("range reader must return a Uint8Array"))?;
        if bytes.length() as usize != length {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "range reader returned a different byte length than requested",
            ));
        }
        bytes.copy_to(&mut buf[..length]);
        self.position += length as u64;
        Ok(length)
    }
}

impl Seek for JsRangeSource {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.position = match pos {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::End(delta) => self.len.checked_add_signed(delta),
            SeekFrom::Current(delta) => self.position.checked_add_signed(delta),
        }
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid range seek"))?;
        Ok(self.position)
    }
}

/// A reusable ENVI Standard scene over a synchronous JavaScript byte range source.
#[wasm_bindgen]
pub struct EnviRangeScene {
    scene: EnviScene<JsRangeSource>,
}

#[wasm_bindgen]
impl EnviRangeScene {
    /// Bind an immutable source and hash it in bounded chunks once.
    ///
    /// `readAt(offset, length)` must return precisely the requested bytes as
    /// a Uint8Array. Use a Blob and FileReaderSync from a browser worker.
    #[wasm_bindgen(constructor)]
    pub fn new(
        header_name: &str,
        header_bytes: &[u8],
        binary_name: &str,
        binary_size: f64,
        read_at: Function,
    ) -> Result<EnviRangeScene, JsValue> {
        Self::bind(
            header_name,
            header_bytes,
            binary_name,
            binary_size,
            read_at,
            None,
        )
    }

    /// Bind an immutable source using its full SHA-256 already verified by the caller.
    #[wasm_bindgen(js_name = withVerifiedSha256)]
    pub fn with_verified_sha256(
        header_name: &str,
        header_bytes: &[u8],
        binary_name: &str,
        binary_size: f64,
        read_at: Function,
        sha256: &[u8],
    ) -> Result<EnviRangeScene, JsValue> {
        let digest = sha256.try_into().map_err(|_| {
            crate::error_with_code("SHA-256 must contain exactly 32 bytes", "invalid_argument")
        })?;
        Self::bind(
            header_name,
            header_bytes,
            binary_name,
            binary_size,
            read_at,
            Some(digest),
        )
    }

    /// Original extent as [rows, columns, bands].
    pub fn shape(&self) -> Vec<u32> {
        self.scene.shape().map(|size| size as u32).to_vec()
    }

    /// Selected extent as [rows, columns, bands], without reading voxels.
    #[wasm_bindgen(js_name = windowShape)]
    pub fn window_shape(
        &self,
        row_start: f64,
        row_end: Option<f64>,
        col_start: f64,
        col_end: Option<f64>,
    ) -> Result<Vec<u32>, JsValue> {
        self.scene
            .window_shape(&window_from_js(row_start, row_end, col_start, col_end)?)
            .map(|shape| shape.map(|size| size as u32).to_vec())
            .map_err(read_error)
    }

    /// Typed declarations in source band order.
    pub fn calibration(&self) -> Result<JsValue, JsValue> {
        serialize(&self.scene.calibration().map_err(read_error)?)
    }

    /// Read one half-open window as a dense SpectralRecord with Float64Array voxels.
    #[wasm_bindgen(js_name = readWindow)]
    pub fn read_window(
        &mut self,
        row_start: f64,
        row_end: Option<f64>,
        col_start: f64,
        col_end: Option<f64>,
    ) -> Result<JsValue, JsValue> {
        let mut record = self
            .scene
            .read_window(window_from_js(row_start, row_end, col_start, col_end)?)
            .map_err(read_error)?;
        let spectrum_name = JsValue::from_str("spectrum");
        let spectrum = record
            .signals
            .get_mut("spectrum")
            .expect("an ENVI window has one spectrum signal");
        let voxels = std::mem::take(&mut spectrum.values);
        let object = serialize(&record)?;
        let signals = Reflect::get(&object, &JsValue::from_str("signals"))?;
        let spectrum = Reflect::get(&signals, &spectrum_name)?;
        let values = Float64Array::from(voxels.as_slice());
        Reflect::set(&spectrum, &JsValue::from_str("values"), values.as_ref())?;
        Ok(object)
    }
}

impl EnviRangeScene {
    fn bind(
        header_name: &str,
        header_bytes: &[u8],
        binary_name: &str,
        binary_size: f64,
        read_at: Function,
        verified_sha256: Option<[u8; 32]>,
    ) -> Result<Self, JsValue> {
        const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
        if !(0.0..=MAX_SAFE_INTEGER).contains(&binary_size) || binary_size.fract() != 0.0 {
            return Err(crate::error_with_code(
                "binary size must be a nonnegative safe integer",
                "invalid_argument",
            ));
        }
        let source = JsRangeSource {
            len: binary_size as u64,
            position: 0,
            read_at,
        };
        let header_path = Path::new(header_name);
        let binary_path = Path::new(binary_name);
        let scene = match verified_sha256 {
            Some(digest) => EnviScene::with_verified_sha256(
                header_path,
                header_bytes,
                binary_path,
                source,
                digest,
            ),
            None => EnviScene::new(header_path, header_bytes, binary_path, source),
        }
        .map_err(read_error)?;
        Ok(Self { scene })
    }
}

fn window_from_js(
    row_start: f64,
    row_end: Option<f64>,
    col_start: f64,
    col_end: Option<f64>,
) -> Result<CubeWindow, JsValue> {
    let coordinate = |value: f64, field| {
        if (0.0..=f64::from(u32::MAX)).contains(&value) && value.fract() == 0.0 {
            Ok(value as usize)
        } else {
            Err(crate::error_with_code(
                format!("{field} must be a nonnegative coordinate representable as u32"),
                "invalid_argument",
            ))
        }
    };
    Ok(CubeWindow::new(
        coordinate(row_start, "row start")?,
        row_end
            .map(|value| coordinate(value, "row end"))
            .transpose()?,
        coordinate(col_start, "column start")?,
        col_end
            .map(|value| coordinate(value, "column end"))
            .transpose()?,
    ))
}

/// Read declared ENVI Standard calibration without a binary source.
#[wasm_bindgen(js_name = readEnviCalibration)]
pub fn read_envi_calibration(header_bytes: &[u8]) -> Result<JsValue, JsValue> {
    let calibration = nirs4all_formats::read_envi_calibration(header_bytes).map_err(read_error)?;
    serialize(&calibration)
}

fn serialize(value: &impl Serialize) -> Result<JsValue, JsValue> {
    value
        .serialize(&js_serializer())
        .map_err(|error| JsError::new(&error.to_string()).into())
}
