"""Generate the synthetic Microtops HDF5 regression fixture from literal values."""

from pathlib import Path

import h5py


with h5py.File(Path(__file__).with_name("packed.nc"), "w") as file:
    for band in [440, 870]:
        aot = file.create_dataset(f"aot_{band}", data=[2.0, -999.0, -998.0, 5.0], dtype="f8")
        aot.attrs["_FillValue"] = -999.0
        aot.attrs["missing_value"] = [-997.0, -998.0]
        aot.attrs["valid_max"] = 4.0
        aot.attrs["scale_factor"] = 0.125
        aot.attrs["add_offset"] = 0.25
        std = file.create_dataset(f"aot_{band}_std", data=[1.0, 1.0, 1.0, -1.0], dtype="f8")
        std.attrs["valid_min"] = 0.0
        std.attrs["scale_factor"] = 0.0625
    counts = file.create_dataset("number_obs", data=[-999, 5, 4, 3], dtype="i4")
    counts.attrs["_FillValue"] = -999
