# plater-rs

`plater-rs` packs directory-based STL batches into PrusaSlicer-compatible 3MF
projects.

The current release scope is intentionally small:

- read `prints.toml`
- optionally merge a global config
- discover STL files from directories
- parse `_xN` quantity suffixes
- pack repeated instances onto deterministic plates
- write one multi-bed 3MF project per configured set by default
- optionally write one compatibility 3MF file per packed plate

PrusaSlicer is the primary compatibility target. OrcaSlicer is the secondary
compatibility target.

## Example

```toml
[defaults]
slicer = "prusaslicer"
layout = "multi"

[printers.mk4]
bed = { x = 250, y = 210 }

[[sets]]
name = "brackets"
printer = "mk4"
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

plater-rs does not slice, upload, or integrate with slicer UIs.
