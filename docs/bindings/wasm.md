# WebAssembly / JS Binding

The WASM binding runs the `nirs4all-formats` sniffers and decoders in the browser or
in Node, from in-memory bytes or an ENVI Standard range source. Parser logic
stays in the Rust core and the binding serializes records to plain JS objects.

## Build & package

Built with `wasm-pack`:

```bash
wasm-pack build bindings/wasm --target web    --release                  # browser (ES modules)
wasm-pack build bindings/wasm --target nodejs --release --out-dir pkg-node  # Node / Bun
```

The published npm package is `@nirs4all/formats-wasm`. Local `wasm-pack`
builds still emit JS glue, the `.wasm` binary and generated TypeScript typings
under `pkg/` / `pkg-node/`.

## API

| Function | Signature | Returns |
|---|---|---|
| `version()` | `() => string` | Crate version, as a string. |
| `features()` | `() => { hdf5: boolean, matlab: boolean, parquet: boolean }` | Which format features this bundle was compiled with. |
| `probeBytes(filename, bytes)` | `(string, Uint8Array) => Probe[]` | Ordered candidate readers (best first). |
| `openBytes(filename, bytes, options?)` | `(string, Uint8Array, ReadOptions?) => SpectralRecord[]` | Decoded records (single-file formats). |
| `openWithSidecars(filename, bytes, sidecars, options?)` | `(string, Uint8Array, Record<string, Uint8Array>, ReadOptions?) => SpectralRecord[]` | Decoded records for sidecar-bearing formats. |

`init()` (the default export) must be awaited once before any call.

The `filename` argument is required because several sniffers disambiguate by
extension (`.lan`, `.spc`, `.hdr`, …). Only the first 8 KB of `bytes` is used for
probing; pass the whole buffer or just the head.

Supply `{ rows: [2, 3], cols: [4, 6], single_record: true }` to read a rectangular cube window. Alternatively, `pixels: [[2, 4], [2, 5]]` requests ordered pixel records. The Rust owner validates the options. Use `sidecarRequirements(filename, bytes)` to discover required and optional companions before opening. `defaultSignal(records)` names the signal to show or load when the user names none, see [default signal](../DATA_MODEL.md#default-signal).

### Shapes

- **Probe** — `{ format, reader, confidence, reason }`.
- **SpectralRecord** — the same JSON shape as `nirs4all-formats read-json`:
  `{ signals, signal_type, targets, metadata, provenance, quality_flags }`. See
  the [data model](../DATA_MODEL.md). JS records can hold non-finite numbers and BigInt metadata. Numeric shape extents are plain JS numbers.

## Example

```ts
import init, { version, features, probeBytes, openBytes, openWithSidecars }
  from "@nirs4all/formats-wasm";

await init();
console.log(version(), features());

const bytes = new Uint8Array(await file.arrayBuffer());
const candidates = probeBytes(file.name, bytes);

try {
  const records = openBytes(file.name, bytes);
  // ... use records[0].signals, .metadata, .provenance
} catch (err) {
  // For a known paired input, supply its companions:
  const records = openWithSidecars("cube.img", imgBytes, { "cube.hdr": hdrBytes });
}
```

## Range reads for ENVI Standard

Pair the header and binary using the same sidecar declaration as
`openWithSidecars`. In a browser worker, pass the immutable binary `File`
as a synchronous byte-range source. The example uses header bytes already
read from the separately selected header file.

```ts
import init, { EnviRangeScene, readEnviCalibration } from "./nirs4all_formats_wasm.js";

await init();
const calibration = readEnviCalibration(headerBytes);
const reader = new FileReaderSync();
const scene = new EnviRangeScene(
  headerFile.name, headerBytes, binaryFile.name, binaryFile.size,
  (offset: number, length: number) =>
    new Uint8Array(reader.readAsArrayBuffer(binaryFile.slice(offset, offset + length))),
);
try {
  const shape = scene.windowShape(4, 6, 15, 20); // [2, 5, bands]
  // Check a host memory budget using the selected extent before decoding.
  const window = scene.readWindow(4, 6, 15, 20);
  // Use window.signals, window.metadata and window.provenance.
} finally {
  scene.free();
}
```

The callback returns exactly the requested number of bytes. Scene admission
hashes the companion once in bounded chunks and subsequent windows read only
their stored voxels. When the caller already verified the full SHA-256 of
the same immutable source, `EnviRangeScene.withVerifiedSha256` accepts the
constructor arguments plus the 32 digest bytes and skips the streaming pass.
`scene.shape()` returns the full extent. `windowShape`
and `readWindow` take zero-based, half-open ranges, with an undefined end
selecting through the corresponding dimension. The returned record has the
same fields as dense `openWithSidecars`. Its `signals.spectrum.values` is a
`Float64Array` in row, column, band order with `NaN` for missing voxels.
The window buffer occupies eight bytes per voxel on each side of the WASM
boundary while being transferred. Use `scene.calibration()` for the typed
header descriptor on an open scene. See the [ENVI range
contract](../formats/envi-sli.md#reusable-range-reads-and-calibration).

## Scope

The WASM build compiles `fmt-hdf5`, `fmt-matlab` and `fmt-parquet` **on**, so
single-file HDF5/NetCDF payloads, MATLAB MAT / RData, Parquet tables and the
HDF5-backed sidecar formats (FGI XML+HDF5, NetCDF MFRSR, Allotrope ADF) all
decode in the browser. The HDF5 stack is pure Rust. The WASM build compiles
bundled C sources for `liblzma-sys` and `zstd-sys` using Clang, and the resulting
bundle runs in the browser. Check `features()` for the features in a given bundle.

For paired formats such as ENVI Standard, ENVI SLI, AVIRIS/ERDAS LAN,
FGI XML+HDF5 and NetCDF MFRSR, use `openWithSidecars` with a
`{ name: Uint8Array }` map of companion files. `openBytes` may return
`unsupported_sidecar` for an identified format, or `unsupported_format` when
detection itself needs the companion.

## Tests

```bash
node bindings/wasm/tests/smoke.js
node bindings/wasm/tests/sidecars.test.js
```
