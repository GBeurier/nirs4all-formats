# Synthetic Microtops HDF5 channels

`build.py` generates `packed.nc` with h5py from literal arrays under the
repository license. The two double-precision channels cover stored fill codes,
multiple missing codes and valid bounds before scaling. The standard deviation
channels have independent bounds and scaling.
