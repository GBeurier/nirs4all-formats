#!/usr/bin/env python3
"""Build the synthetic HDF5 spectral group and unit regression fixture."""

from pathlib import Path

import h5py


with h5py.File(Path(__file__).with_name("splits.h5"), "w") as file:
    test = file.create_group("test")
    test["wavelengths"] = [900.0, 1000.0, 1100.0]
    test["spectra"] = [[2.0, 3.0, 4.0]]
    test["spectra"].attrs["units"] = "Absolute irradiance"
    test["reflectance"] = [[0.25, 0.50, 0.75]]
    test["reflectance"].attrs["units"] = "1"
    test["reflectances"] = [[25.0, 50.0, 75.0]]
    test["reflectances"].attrs["units"] = "%"

    train = file.create_group("train")
    train["wavelengths"] = [900.0, 1000.0, 1100.0]
    train["spectra"] = [[20.0, 30.0, 40.0]]
