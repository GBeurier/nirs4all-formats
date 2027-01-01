# CLI Contract

The CLI binary is `nirs4all-formats`.

Current commands:

```bash
nirs4all-formats probe path/to/file
nirs4all-formats read-json path/to/file
nirs4all-formats read-json --rows 10:20 --cols 30:40 path/to/cube.hdr
nirs4all-formats read-json --pixel 10,20 --pixel 11,21 path/to/cube.hdr
nirs4all-formats read-json --pixels-file pixels.txt path/to/cube.hdr
nirs4all-formats scan path/to/directory
nirs4all-formats scan path/to/directory --max-depth 2 --include-unsupported --json
nirs4all-formats read-json path/to/file | nirs4all-formats default-signal
nirs4all-formats targets
nirs4all-formats convert path/to/file --to jcamp-dx --out exported/
```

`probe` prints JSON candidate readers with format, reader, confidence and
reason.

`read-json` opens the file through the native Rust registry and prints the
normalized `SpectralRecord` array as JSON. For image cubes, `--rows` and
`--cols` accept half-open `START:END` pixel windows; an omitted end such as
`10:` means "to the cube edge". For sparse selections, `--pixel ROW,COL` can
be repeated and `--pixels-file PATH` reads one `ROW,COL` pair per non-empty
non-`#` line; both forms preserve caller order and allow duplicates.
Rectangular and sparse selections cannot be combined in the same call. These
options currently apply to ENVI Standard and ERDAS LAN / AVIRIS cube readers.
The installed Python extension calls the Rust registry directly.

`scan` recursively walks a directory (or a single file) and prints one line
per visited entry with status `parsed` / `error` / `unsupported`, an end
summary on stderr, and a structured JSON payload when `--json` is set.
The scanner decodes recognized files and reports the number of records.
By default it skips hidden entries, links below the root and unsupported files.
It follows a root link supplied explicitly. Use `--follow-symlinks` to visit
linked files and subdirectories, including targets outside the tree. Cycles
to ancestor directories are skipped. The same surface is exposed
natively to Python via `nirs4all_formats.walk_path(...)` and to R via
`nirs4allformats_walk_path(...)`.

`default-signal` reads JSON records from standard input and prints the name of
the [default signal](DATA_MODEL.md#default-signal).

`targets` prints the export formats and software presets as JSON. `convert`
reads a file, writes it to a directory (created when missing) and prints a JSON report with
the files and declared losses; see [Exports](EXPORTS.md).

Planned commands:

- `inspect`: summarize records without dumping arrays;
- `validate`: compare against golden output;
- `bench`: run reader-level performance scenarios.
