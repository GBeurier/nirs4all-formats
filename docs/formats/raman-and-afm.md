# WinSpec and Anasys instrument profiles

## WinSpec SPE 2.2

The LF-785 profile accepts a WinView signature with the 2.2 header, a
single frame, one row and 1,340 signed 32-bit counts. The axis is the
zero-based detector index in file order. No wavelength calibration is
applied. Other dimensions, data types and inconsistent lengths are refused.
The registry requires the SPE extension and the header signature.

## Anasys AXZ

The AXZ reader checks the gzip and UTF-16 document signatures and the
Anasys IR document version. Each rendered spectrum has one Tap IR Amp
channel in mV. Its little-endian float32 payload must agree with the point
count. Start and resolution must reproduce the stated wavenumber endpoints
in cm⁻¹. The reader preserves label, XY location and coaverages. Nonzero
offsets, multiple channels and nonfinite amplitudes are unsupported.
This operation returns spectra only. It does not reconstruct topography.

## Evidence

Synthetic Rust tests cover both profiles and invalid layouts. Local checks
use 75 LF-785 acquisitions and four polymer AXZ files. The instrument files
stay with their owners.
