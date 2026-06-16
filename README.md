# plater-rs

`plater-rs` packs directory-based STL batches into PrusaSlicer-compatible 3MF
projects.

The current release scope is intentionally small:

- read `prints.toml`
- optionally merge a global config
- discover STL files from directories
- parse terminal `_xN`, `_rN`, and `_sN` filename directives
- apply set-level model rotation and uniform scale defaults before packing
- pack repeated instances onto deterministic plates
- write one multi-bed 3MF project per configured set by default
- optionally write one compatibility 3MF file per packed plate
- print the compiled version with `plater-rs --version`

PrusaSlicer is the primary compatibility target. OrcaSlicer is the secondary
compatibility target.

## Example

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

Run:

```sh
plater-rs prints.toml
plater-rs prints.toml --dry-run
plater-rs prints.toml --set brackets
plater-rs prints.toml --output-dir output
plater-rs prints.toml --layout per-plate
plater-rs prints.toml --slicer prusaslicer --layout multi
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

`slicer = "orcaslicer"` is accepted for per-plate output. OrcaSlicer multi-plate
output is not implemented yet.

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
