# plater-rs

`plater-rs` packs directory-based STL batches into PrusaSlicer-compatible 3MF
projects.

The current release scope is intentionally small:

- read `prints.toml`
- auto-discover or explicitly merge a global config
- discover STL files from directories or explicit manifests
- parse terminal `_xN`, `_rN`, and `_sN` filename directives
- apply set-level model rotation and uniform scale defaults before packing
- use an internal `default` 300 mm x 300 mm printer when a set omits `printer`
- support rectangular beds and circular beds with square bounding dimensions
- pack repeated instances onto deterministic plates
- write one multi-bed 3MF project per configured set by default
- optionally write one compatibility 3MF file per packed plate
- optionally replace expected outputs with `--overwrite` or selected plater-rs
  outputs with `--clean-output`
- bound total packing worker threads with `--threads`
- pack independent sets concurrently with `--concurrency`
- optionally write JSON or CSV placement reports for full runs
- optionally continue across set failures with `--keep-going`
- print the compiled version with `plater-rs --version`

PrusaSlicer is the primary compatibility target. OrcaSlicer is the secondary
compatibility target.

## Example

Minimal config uses the internal `default` printer:

```toml
[[sets]]
name = "minimal"
source = { type = "directories", directories = ["./parts"] }
```

plater-rs warns when a set falls back to the internal `default` printer. Define
`[printers.default]` to make that default explicit and remove the warning.

```toml
[defaults]
slicer = "prusaslicer"
layout = "multi"
model_rotation_degrees = 0
scale_percent = 100

[printers.mk4]
bed = { x = 250, y = 210 }

[[sets]]
name = "brackets"
printer = "mk4"
model_rotation_degrees = 90
scale_percent = 75
source = { type = "directories", directories = ["./input/brackets"] }
include = []
exclude = ["draft"]
```

Printer profiles can use rectangular beds, or circular beds expressed as a
diameter:

```toml
[printers.lele]
bed = { x = 300, y = 300 }

[printers.delta]
bed = { shape = "circle", diameter = 220 }
margin = 5
```

`bed = { x = ..., y = ... }` is the shorthand rectangular form. The explicit
rectangular form is `bed = { shape = "rectangle", x = ..., y = ... }`.
Circular beds use the square bounding dimensions `{ diameter, diameter }` for
output and reports, but placement keeps parts inside a conservative inscribed
circle. Circular beds support scalar `margin`; asymmetric margins are rejected.

Printer profiles can reserve unavailable bed area with margins and rectangular
keep-outs:

```toml
[printers.lele]
bed = { x = 300, y = 300 }
margin = 10
keep_out_zones = [
  { left = 10, bottom = 10, right = 30, top = 30 },
]

[printers.uku]
bed = { x = 150, y = 150 }
margin = [8, 10, 8, 10] # top, right, bottom, left
```

`margin` is optional and defaults to `0`; a single number applies to all sides,
and `[top, right, bottom, left]` applies asymmetric margins. `keep_out_zones`
use full-bed coordinates in millimeters. Keep-outs follow the same spacing and
contact rules as part-to-part clearance. Final written 3MF coordinates and
placement report coordinates are post-centering coordinates. If a keep-out zone
blocks the centered target, plater-rs preserves the valid packed layout and
prints a warning.

Manifest sources list exact files in user-specified order. External manifests use
`path`:

```toml
[[sets]]
name = "listed"
source = { type = "manifest", path = "./parts.txt" }
```

Inline manifests use `files`:

```toml
[[sets]]
name = "listed"
source = { type = "manifest", files = [
  "../STLs/parts/gear.stl 2",
  "../STLs/parts/bracket_r90_s50.stl",
  "../STLs/parts/pin_x4.stl",
] }
```

External and inline manifest entries resolve from the project config directory,
not from the external manifest file's directory. Input STL paths may contain
`..` and may resolve outside the project directory, as long as they canonicalize
to existing UTF-8 `.stl` files.

Each inline `files` string uses the same grammar as one external manifest line.
Blank lines and full-line `#` comments are ignored. A final all-digit token is a
line quantity:

```text
parts/gear.stl 2
parts/bracket_r90_s50.stl
parts/pin_x4.stl
```

A manifest entry must not combine a line quantity with filename `_xN` quantity.
Filename `_rN` and `_sN` transforms stay active with or without line quantities.
Manifest `include` and `exclude` filters are ignored with a warning because the
manifest is already an explicit list.

Run:

```sh
plater-rs
plater-rs prints.toml
plater-rs -n
plater-rs prints.toml -n
plater-rs prints.toml --set brackets
plater-rs prints.toml -S brackets
plater-rs prints.toml -o output
plater-rs prints.toml --layout per-plate
plater-rs prints.toml --slicer prusaslicer --layout multi
plater-rs prints.toml -o output --overwrite
plater-rs prints.toml --set brackets --clean-output
plater-rs prints.toml -t 4
plater-rs prints.toml -j 2
plater-rs prints.toml -q
plater-rs prints.toml --placement-report
plater-rs prints.toml --placement-report placements.csv
plater-rs prints.toml --keep-going --placement-report failures.json
plater-rs completions zsh > ~/.zfunc/_plater-rs
plater-rs --version
```

Default generated files use:

```text
output/<printer>/<set>.3mf
```

The compatibility per-plate mode uses:

```text
output/<printer>/<set>/plate_001.3mf
```

`slicer = "orcaslicer"` is accepted for per-plate output and for multi-plate
arrangement-only output. OrcaSlicer multi-plate output writes Bambu/Orca plate
membership metadata and minimal project bed settings so OrcaSlicer uses the
configured printable area. OrcaSlicer may ask you to confirm that included
printer settings are safe. plater-rs does not embed slicer profiles, materials,
thumbnails, G-code, or upload metadata.

Global config loading:

- `--config <path>` loads that explicit global config before the project config.
- `--no-global-config` disables global config loading.
- With neither flag, plater-rs looks for a default platform config and then
  `~/.config/plater-rs/config.toml` on Unix-like systems.

Output replacement:

- Without replacement flags, output path collisions are hard errors.
- `--overwrite` replaces only the exact output files this run is about to write.
- `--clean-output` removes only plater-rs-recognized outputs for selected sets:
  `output/<printer>/<set>.3mf` and `output/<printer>/<set>/plate_*.3mf`.
- `--clean-output` does not remove arbitrary files under `output_dir`.

Execution and reports:

- `--threads N` controls the total Rayon packing worker pool. Omit the flag to
  let Rayon choose the worker count. `--threads 1` forces one packing worker.
- `--concurrency N` controls how many independent sets may be packed at once.
  The default is `2`; `--concurrency 1` keeps set packing sequential.
- Parallel placement remains deterministic across worker counts.
- `-q, --quiet` suppresses progress lines but still prints errors.
- `--keep-going` writes successful sets and reports failed sets at the end; the
  command exits nonzero if any set fails.
- `--placement-report` writes `report.json` under `output_dir`.
- `--placement-report <filename>` writes that plain filename under `output_dir`.
  Paths are rejected. The format is inferred from `.json` or `.csv`.
- `--placement-report NAME` treats the next token as the report filename. Put
  `PROJECT_CONFIG` before flags when passing it positionally, or use
  `--placement-report=NAME` when in doubt.
- With `--keep-going`, JSON placement reports include failed sets with
  structured error details. CSV placement reports remain success-only instance
  tables.
- Reports are only available for full runs, not `--dry-run`.
- Existing report files are hard errors unless `--overwrite` is set.
- `--clean-output` does not remove placement reports.

If `PROJECT_CONFIG` is omitted, plater-rs looks for exactly one of
`plater.toml` or `prints.toml` in the current directory.

Filename directives are lowercase terminal suffix tokens:

```text
gear_x4.stl            -> 4 copies
gear_r90.stl           -> model Z rotation 90 degrees
gear_s50.stl           -> uniform 50% scale
gear_r90_s50_x4.stl    -> all three directives, display name "gear"
gear_x_axis_r90.stl    -> display name "gear_x_axis", model rotation 90 degrees
```

`_rN` does not change print face. plater-rs never rotates models around X/Y for
v0.3; source STLs are expected to already have the intended print face down.

plater-rs does not slice, upload, or integrate with slicer UIs.
