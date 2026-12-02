#!/usr/bin/env python3
"""Generate the project-authored ERDAS LAN/SPC/GIS public test scene."""

from pathlib import Path
from struct import Struct, pack_into

SIDE = 145
BANDS = 220


def header(bands: int, pixel_type: int) -> bytearray:
    data = bytearray(128)
    data[:6] = b"HEAD74"
    pack_into("<HI", data, 6, pixel_type, bands)
    pack_into("<II", data, 16, SIDE, SIDE)
    return data


def main() -> None:
    output = Path(__file__).resolve().parents[1] / "samples/hyperspectral_cubes/synthetic"
    output.mkdir(parents=True, exist_ok=True)
    band_line = Struct(f"<{SIDE}H")
    with (output / "synthetic_aviris.lan").open("wb") as lan:
        lan.write(header(BANDS, 2))
        for row in range(SIDE):
            for band in range(BANDS):
                lan.write(band_line.pack(*(row * 181 + band * 103 + col for col in range(SIDE))))

    wavelengths = [400 + index for index in range(BANDS)]
    wavelengths[1], wavelengths[2] = wavelengths[2], wavelengths[1]
    spc = "FILE synthetic_aviris\n-----\n" + "".join(f"{wavelength}\n" for wavelength in wavelengths)
    (output / "synthetic_aviris.spc").write_bytes(spc.encode("ascii"))

    gis = header(1, 0)
    gis.extend((row * 7 + col * 3) % 17 for row in range(SIDE) for col in range(SIDE))
    (output / "92AV3GT.GIS").write_bytes(gis)


if __name__ == "__main__":
    main()
