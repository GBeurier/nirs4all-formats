# Raman Open Database

The `raman-open-database` reader accepts single-spectrum `.rod` records in
the Raman Open Database CIF layout. It reads the Raman-shift and intensity
loop and preserves scalar source fields in metadata. The scope is the ROD
spectral layout. General CIF structures and multi-spectrum records are outside
the supported profile.

A synthetic two-point record under `samples/rod/` is dedicated to the public
domain under CC0-1.0 and exercises the reader's axis and scalar metadata. The
initial qualification also covered 219 public ROD records across ten axis
groups. [Raman Open Database](https://solsa.crystallography.net/rod/)
