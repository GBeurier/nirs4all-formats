// Node.js smoke test for the WASM binding.
//
// Run with: node bindings/wasm/tests/smoke.js
//
// Requires the `pkg-node` directory built via
// `wasm-pack build --target nodejs --release --out-dir pkg-node`.

const fs = require('node:fs');
const { createHash } = require('node:crypto');
const path = require('node:path');
const assert = require('node:assert/strict');

const wasm = require('../pkg-node/nirs4all_formats_wasm.js');

function repoRoot() {
  return path.resolve(__dirname, '..', '..', '..');
}

function readSample(relative) {
  return fs.readFileSync(path.join(repoRoot(), relative));
}

console.log('version:', wasm.version());
console.log('features:', wasm.features());

// A windowed ENVI read uses the same options and C-order cube as native Rust.
{
  const stem = 'cubescope-mini-cube';
  const image = readSample(`samples/envi_sli/${stem}.img`);
  const sidecars = { [`${stem}.hdr`]: readSample(`samples/envi_sli/${stem}.hdr`) };
  const roi = { rows: [2, 3], cols: [4, 6] };
  const pixels = wasm.openWithSidecars(`${stem}.img`, image, sidecars, roi);
  const [cube] = wasm.openWithSidecars(`${stem}.img`, image, sidecars, { ...roi, single_record: true });
  assert.equal(pixels.length, 2);
  assert.deepEqual(cube.signals.spectrum.shape, [1, 2, 32]);
  assert.deepEqual(cube.signals.spectrum.values, pixels.flatMap(pixel => pixel.signals.spectrum.values));
  cube.signals.spectrum.values = Float64Array.from(cube.signals.spectrum.values);
  const fd = fs.openSync(path.join(repoRoot(), `samples/envi_sli/${stem}.img`), 'r');
  const header = sidecars[`${stem}.hdr`];
  const size = fs.fstatSync(fd).size;
  let bytesRead = 0;
  try {
    const scene = new wasm.EnviRangeScene(`${stem}.hdr`, header, `${stem}.img`, size, (offset, length) => {
      const result = new Uint8Array(length);
      bytesRead += fs.readSync(fd, result, 0, length, offset);
      return result;
    });
    try {
      assert.equal(bytesRead, size, 'admission hashes the source once');
      assert.deepEqual(Array.from(scene.shape()), [48, 48, 32]);
      assert.deepEqual(Array.from(scene.windowShape(2, 3, 4, 6)), [1, 2, 32]);
      assert.equal(bytesRead, size, 'window shape reads no bytes');
      assert.deepEqual(scene.calibration(), wasm.readEnviCalibration(header));
      assert.equal(scene.calibration().wavelength[0], 400);
      assert.throws(() => scene.readWindow(2.5, 3, 4, 6), { code: 'invalid_argument' });
      assert.throws(() => scene.windowShape(2 ** 32 + 2, 3, 4, 6), { code: 'invalid_argument' });
      assert.throws(() => scene.readWindow(2, 2, 4, 6), { code: 'invalid_data' });
      assert.deepEqual(scene.readWindow(2, 3, 4, 6), cube);
      const [otherCube] = wasm.openWithSidecars(`${stem}.img`, image, sidecars, {
        rows: [10, 12], cols: [19, 20], single_record: true
      });
      otherCube.signals.spectrum.values = Float64Array.from(otherCube.signals.spectrum.values);
      assert.deepEqual(scene.readWindow(10, 12, 19, 20), otherCube);
      assert.equal(bytesRead, size + 2 * 1 * 2 * 32 * 2, 'windows read only selected u16 voxels');
    } finally {
      scene.free();
    }
  } finally {
    fs.closeSync(fd);
  }
  assert.throws(
    () => new wasm.EnviRangeScene(`${stem}.hdr`, header, `${stem}.img`, size, () => new Uint8Array()),
    { code: 'io' }
  );
  let verifiedReads = 0;
  const verified = wasm.EnviRangeScene.withVerifiedSha256(
    `${stem}.hdr`, header, `${stem}.img`, size,
    (offset, length) => {
      verifiedReads += length;
      return image.subarray(offset, offset + length);
    },
    createHash('sha256').update(image).digest()
  );
  try {
    assert.equal(verifiedReads, 0, 'previously verified binding reads no voxels');
    assert.deepEqual(verified.readWindow(2, 3, 4, 6), cube);
    assert.equal(verifiedReads, 1 * 2 * 32 * 2);
  } finally {
    verified.free();
  }
  const mat = readSample('samples/matlab/synthetic_nirs_v5.mat');
  assert.throws(() => wasm.openBytes('data.mat', mat, roi), { code: 'unsupported_options' });
  assert.throws(() => wasm.openBytes('data.mat', mat, { row: [0, 1] }), { code: 'invalid_argument' });
}

// Window typed transport preserves IEEE signed zero and missing voxels.
{
  const header = Buffer.from(
    'ENVI\nfile type = ENVI Standard\nsamples = 2\nlines = 1\nbands = 2\n' +
    'data type = 4\nbyte order = 1\ninterleave = bip\ndata ignore value = -9999\n'
  );
  const image = Buffer.alloc(16);
  [-0, -9999, Infinity, 42.5].forEach((value, i) => image.writeFloatBE(value, i * 4));
  const scene = new wasm.EnviRangeScene('bits.hdr', header, 'bits.img', image.length,
    (offset, length) => image.subarray(offset, offset + length));
  try {
    const { values } = scene.readWindow(0, 1, 0, 2).signals.spectrum;
    assert.ok(values instanceof Float64Array);
    assert.deepEqual(values, new Float64Array([-0, NaN, NaN, 42.5]));
  } finally {
    scene.free();
  }
}

// Compiled reader catalog - emitted by the Rust registry, not duplicated in JS.
{
  const catalog = wasm.readerCatalog();
  const readers = catalog.map((entry) => entry.reader);
  console.log('reader catalog:', readers.length, 'readers');
  assert.ok(readers.length >= 40, 'expected broad reader coverage in the default bundle');
  assert.ok(readers.includes('nirs4all_formats::readers::jcamp'));
  assert.ok(readers.includes('nirs4all_formats::readers::hdf5'));
  assert.ok(readers.includes('nirs4all_formats::readers::matlab'));
  assert.ok(readers.includes('nirs4all_formats::readers::parquet'));
}

// Delimited CSV - extension-likely sniff
{
  const filename = 'synthetic_nirs.csv';
  const bytes = readSample('samples/csv_tsv/synthetic_nirs.csv');
  const probes = wasm.probeBytes(filename, bytes);
  assert.ok(Array.isArray(probes));
  assert.ok(probes.length > 0, 'expected at least one candidate');
  const top = probes[0];
  console.log('csv probe top:', top);
  assert.equal(top.format, 'delimited-text');
}

// JCAMP-DX - definite signature
{
  const bytes = readSample('samples/jcamp_dx/TESTSPEC.DX');
  const probes = wasm.probeBytes('TESTSPEC.DX', bytes);
  console.log('jcamp probe top:', probes[0]);
  assert.equal(probes[0].format, 'jcamp-dx');
  assert.equal(probes[0].confidence, 'definite');
}

// ASD binary - definite signature
{
  const bytes = readSample('samples/asd/soil.asd');
  const probes = wasm.probeBytes('soil.asd', bytes);
  console.log('asd probe top:', probes[0]);
  assert.equal(probes[0].format, 'asd-fieldspec');
}

// Unknown PDF - no candidates
{
  const bytes = readSample('samples/galactic_spc/spc_format_spec.pdf');
  const probes = wasm.probeBytes('spec.pdf', bytes);
  console.log('pdf probes:', probes.length);
  assert.equal(probes.length, 0);
}

// openBytes: full decode in WASM for a CSV fixture
{
  const bytes = readSample('samples/csv_tsv/synthetic_nirs.csv');
  const records = wasm.openBytes('synthetic_nirs.csv', bytes);
  console.log('csv records:', records.length, 'first signal keys:', Object.keys(records[0].signals));
  assert.equal(records.length, 50);
  const signalKey = Object.keys(records[0].signals)[0];
  assert.ok(Array.isArray(records[0].signals[signalKey].values));
  assert.equal(records[0].signals[signalKey].values.length, 200);
}

// openBytes: JCAMP-DX decode
{
  const bytes = readSample('samples/jcamp_dx/TESTSPEC.DX');
  const records = wasm.openBytes('TESTSPEC.DX', bytes);
  console.log('jcamp records:', records.length);
  assert.ok(records.length >= 1);
  assert.equal(records[0].provenance.format, 'jcamp-dx');
}

// openBytes: ASD binary decode
{
  const bytes = readSample('samples/asd/soil.asd');
  const records = wasm.openBytes('soil.asd', bytes);
  console.log('asd records:', records.length);
  assert.equal(records.length, 1);
  assert.equal(records[0].provenance.format, 'asd-fieldspec');
}

// openBytes refuses ERDAS LAN (sidecar needed)
{
  const bytes = new Uint8Array(128);
  Buffer.from('HEAD74').copy(bytes, 0);
  const sidecars = wasm.sidecarRequirements('synthetic.lan', bytes);
  assert.ok(sidecars.some((s) => s.role === 'wavelength_sidecar' && s.required));
  try {
    wasm.openBytes('synthetic.lan', bytes);
    assert.fail('ERDAS LAN should error without sidecar');
  } catch (err) {
    console.log('ERDAS LAN refusal:', String(err).slice(0, 80));
  }
}

// openBytes refuses PP Systems derived vegetation-index products with the
// domain message, not the generic in-memory/filesystem fallback.
{
  const text = 'SCAN ID,YEAR,DATE,DOY,DegDay,TIME,SITE,EXPERIMENT,BLOCK,TREATMENT,REP,NDVI (MODIS),EVI (MODIS),EVI2 (MODIS),PRI (550 Reference),PRI (570 Ref),WBI,Chl Index,LAI\\n1,2007,2007-06-01,152,0,12:00,A,E,B,T,1,0.1,0.2,0.3,0.4,0.5,0.6,0.7,0.8\\n';
  const bytes = Buffer.from(text);
  const probes = wasm.probeBytes('arc_lter_unispec_dc_2007_2019_indices.csv', bytes);
  assert.equal(probes[0].format, 'pp-systems-unispec-derived-indices');
  try {
    wasm.openBytes('arc_lter_unispec_dc_2007_2019_indices.csv', bytes);
    assert.fail('PP Systems derived indices should be refused as non-spectral');
  } catch (err) {
    const message = String(err);
    console.log('PP Systems refusal:', message.slice(0, 100));
    assert.ok(message.includes('not wavelength-indexed spectra'));
    assert.ok(!message.includes('does not support in-memory reads'));
  }
}

// Decoded records export through Rust and read back, including BigInt metadata and NaN.
{
  const csv = Buffer.from('sample_id,protein,1000,1002,1004\na,12.5,0.5,0.25,0.75\nb,11,0.5,,0.25\n');
  const records = wasm.openBytes('set.csv', csv);
  records[0].metadata.big = 9007199254740993n;
  const targets = wasm.exportTargets();
  assert.ok(targets.formats.some((f) => f.format === 'jcamp-dx'));
  assert.ok(targets.software.some((s) => s.id === 'opus' && s.tested === false));
  const output = wasm.writeRecords([records[0]], 'opus', { base_name: 'set' });
  assert.equal(output.files[0].name, 'set.dx');
  assert.ok(output.files[0].bytes instanceof Uint8Array);
  assert.ok(output.losses.some((loss) => loss.code === 'targets_in_comments'));
  const back = wasm.openBytes(output.files[0].name, output.files[0].bytes);
  assert.deepEqual(Array.from(Object.values(back[0].signals)[0].values), [0.5, 0.25, 0.75]);
  assert.throws(() => wasm.writeRecords(records, 'galactic-spc', undefined), /missing or non-finite/);
  const zip = wasm.writeRecords(records, 'csv', { zip: true });
  assert.equal(zip.files[0].name, 'set.zip');
  assert.throws(() => wasm.writeRecords(records, 'csv', { unknown: 1 }), /invalid export options/);
  assert.deepEqual(output.conversions, []);
}

// Conversion plans: Formats names the steps, nirs4all-methods computes them.
{
  const targets = wasm.exportTargets();
  const winisi = targets.requirements.find((r) => r.format === 'foss-winisi-nir');
  assert.deepEqual(winisi.signal_types, ['absorbance']);
  assert.deepEqual(winisi.grids.map((g) => g.points), [700, 1050]);
  const records = wasm.openBytes('whiteref.ProcSpec', readSample('samples/ocean_optics/whiteref.ProcSpec'));
  const plan = wasm.planConversion(records, 'winisi', {});
  assert.equal(plan.status, 'ready');
  assert.equal(plan.source_signal, 'reflectance');
  assert.deepEqual(plan.steps.map((s) => s.method_id), [
    'preprocessing.signal_conversion.to_absorbance',
    'preprocessing.resampling.resampler',
  ]);
  const raw = wasm.planConversion(records, 'winisi', { signal: 'sample' });
  assert.equal(raw.steps[0].inputs.white_reference, 'white_reference');
  const view = wasm.planConversion(records, null, { signal_type: 'absorbance' });
  assert.equal(view.output.name, 'absorbance (from reflectance)');
  assert.throws(() => wasm.planConversion(records, 'winisi', { grid_step: -1 }), /grid_step/);
  assert.throws(() => wasm.planConversion(records, 'winisi', { unknown: 1 }), /invalid plan options/);

  // A converted signal carries its steps to the writers.
  const record = structuredClone(records[0]);
  record.signals = { converted: { ...record.signals.reflectance, signal_type: 'absorbance', unit: null } };
  record.metadata.conversions = [{
    signal: 'converted', step: 'signal_conversion',
    method_id: 'preprocessing.signal_conversion.to_absorbance', methods_version: '1.5.1',
    params: { is_percent: true },
  }];
  const output = wasm.writeRecords([record], 'jcamp-dx', {});
  assert.equal(output.conversions.length, 1);
  const text = new TextDecoder().decode(output.files[0].bytes);
  assert.match(text, /##\$CONVERSION 1 METHOD=preprocessing\.signal_conversion\.to_absorbance/);
}

// Caller-supplied records follow the same contract for planning and writing.
{
  const records = wasm.openBytes('TESTSPEC.DX', readSample('samples/jcamp_dx/TESTSPEC.DX'));
  const signal = Object.values(records[0].signals)[0];
  signal.shape = [1];
  const error = { code: 'invalid_data', message: /record 1: signal.*shape product/ };
  assert.throws(() => wasm.planConversion(records, 'records-json', {}), error);
  assert.throws(() => wasm.writeRecords(records, 'records-json', {}), error);
}

// The default signal of each sample file is the one of Rust, Python and R.
{
  const table = JSON.parse(readSample('tests/fixtures/default_signals.json'));
  for (const [file, expected] of Object.entries(table)) {
    const records = wasm.openBytes(path.basename(file), readSample(file));
    assert.equal(wasm.defaultSignal(records), expected, file);
  }
  assert.equal(wasm.defaultSignal([]), undefined);
  assert.throws(() => wasm.defaultSignal([{}]), { code: 'invalid_argument' });
}

console.log('OK: WASM smoke tests passed (probe + open_bytes + export + plans)');
