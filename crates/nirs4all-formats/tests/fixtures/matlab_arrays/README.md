# MATLAB files

All but the last come from the tests of SciPy 1.17.1 (`scipy/io/matlab/tests/data`), copied without a change.
Copyright (c) 2001-2002 Enthought, Inc. 2003, SciPy Developers, [BSD-3-Clause](../../../../../LICENSES/BSD-3-Clause.txt).
They are used by `tests/read_arrays.rs` only and are not part of the library.

| File | What it checks |
|---|---|
| `testmulti_4.2c_SOL2.mat` | MATLAB 4, big endian, two matrices |
| `big_endian.mat` | MATLAB 5 to 7, big endian, compressed, a text beside a matrix |
| `testmulti_7.4_GLNX86.mat` | MATLAB 7, two compressed variables without filling between them |
| `teststringarray_4.2c_SOL2.mat` | MATLAB 4, texts |
| `teststringarray_7.4_GLNX86.mat` | MATLAB 7, texts |
| `testhdf5_7.4_GLNX86.mat` | MATLAB 7.3: HDF5 after a header of 512 bytes, with a version 2 layout |
| `texts_7.3.mat` | MATLAB 7.3: texts in rows and in cells, a cell with a number and a string object. Written for this test with h5py 3 and the attributes of MATLAB |
