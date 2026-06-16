# plater-rs

`plater-rs` packs directory-based STL batches into one 3MF file per print plate.

The v0.1 scope is intentionally small:

- read `prints.toml`
- optionally merge a global config
- discover STL files from directories
- parse `_xN` quantity suffixes
- pack repeated instances onto deterministic plates
- write one 3MF file per packed plate

PrusaSlicer is the primary compatibility target. OrcaSlicer is the secondary
compatibility target.

## Example

```toml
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
```

Generated files use:

```text
output/<printer>/<set>/plate_001.3mf
```

v0.1 does not slice, upload, integrate with slicer UIs, or write multi-bed 3MF
projects.
