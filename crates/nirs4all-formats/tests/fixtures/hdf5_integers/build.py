#!/usr/bin/env python3
"""Rebuild timestamps.h5: spectra beside a column of 64-bit integers (needs h5py)."""

from pathlib import Path

import h5py

with h5py.File(Path(__file__).with_name("timestamps.h5"), "w") as file:
    file["spectra"] = [[0.1, 0.2, 0.3], [0.4, 0.5, 0.6]]
    file["wavelengths"] = [1000.0, 1100.0, 1200.0]
    file["protein"] = [1.5, 2.5]
    file["acquired_ns"] = [1766419200123456789, 1766419201123456789]
