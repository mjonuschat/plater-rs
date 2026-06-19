# Changelog

All notable changes to this project will be documented in this file.

## [0.11.1] - 2026-06-19

### Bug Fixes

#### Ci
- Match release tag pushes



## [0.11.0] - 2026-06-19

### Features

#### Cli
- Accept inline manifest config
- Resolve manifest entries from project config
- Parse inline manifest files
- Discover inline manifest sources



### Bug Fixes

#### Cli
- Reject multiline inline manifest entries


#### Core
- Center plates with clearance envelope


#### Release
- Generate changelog from repo root



### Documentation

#### General
- Document inline manifest sources



## [0.10.0] - 2026-06-18

### Bug Fixes

#### Core
- Reject unindexable committed placements



### Refactor

#### Cli
- Centralize output path layout
- Move output replacement controls
- Derive packed bed from printer
- Split run orchestration
- Split placement report writers


#### Core
- Split 3mf output writers
- Split nesting geometry and occupancy
- Split candidate search and centering
- Group candidate search invariants
- Simplify occupancy grid cache


#### General
- Tighten module visibility



## [0.9.0] - 2026-06-18

### Features

#### Cli
- Refresh v0.9 argument surface
- Infer project config and generate completions
- Infer placement report format from filename
- Classify runtime exit codes
- Add quiet progress mode
- Keep going across set failures



### Documentation

#### Cli
- Document v0.9 ergonomics



## [0.8.0] - 2026-06-18

### Performance

#### Nesting
- Reuse occupancy grid across tolerances
- Avoid polygon contains during grid rasterization
- Skip candidate sorting
- Reuse indexed anchors for candidates
- Use cell offsets for occupancy stamps
- Skip redundant centering collision checks
- Evaluate candidates in parallel



## [0.7.0] - 2026-06-18

### Features

#### Cli
- Parse circular bed profiles
- Enable orcaslicer multibed output


#### Core
- Model circular bed shape
- Support circular bed containment


#### Output
- Write orcaslicer multibed 3mf



### Bug Fixes

#### Output
- Make orca multibed archives load on matching beds
- Include prusa bed settings in multibed projects
- Share mesh vertices in 3mf output



### Refactor

#### Output
- Clarify 3mf writer names



### Documentation

#### General
- Document v0.7 output validation



## [0.6.0] - 2026-06-18

### Features

#### Cli
- Parse printer bed constraints
- Report bed constraints in placement reports


#### Core
- Add bed constraint model
- Center packed plates in usable bed area
- Enforce rectangular keep-out zones



### Documentation

#### Cli
- Document bed constraints



## [0.5.0] - 2026-06-17

### Features

#### Cli
- Add placement report options
- Write placement reports
- Pack independent sets in parallel


#### Progress
- Identify sets in packing progress


#### Report
- Add placement report writers



### Documentation

#### General
- Document v0.5 execution reporting



### Miscellaneous Tasks

#### Deps
- Allow directories transitive license



## [0.4.0] - 2026-06-17

### Features

#### Config
- Add built-in default printer
- Auto-discover global config


#### Discovery
- Add manifest sources


#### Output
- Add guarded replacement controls



### Documentation

#### General
- Document v0.4 input ergonomics



## [0.3.0] - 2026-06-17

### Features

#### Cli
- Expose version flag
- Add model transform config
- Parse transform filename directives


#### Core
- Add model transform primitive
- Bake model transforms before packing



### Documentation

#### General
- Describe v0.3 transform parity



### Testing

#### Cli
- Cover transformed full run output



## [0.2.0] - 2026-06-16

### Features

#### Cli
- Add output mode option
- Add timestamped progress renderer
- Report packing progress
- Report placement progress


#### Output
- Write multi-bed 3mf projects



### Bug Fixes

#### Core
- Normalize projected triangle winding
- Clean footprint union artifacts



### Performance

#### Core
- Prune placement candidates
- Simplify extracted footprints
- Skip area-saturated plates
- Reject occupied candidates with grid cache
- Defer candidate footprint transforms



### Refactor

#### Cli
- Split output targeting axes



## [0.1.0] - 2026-06-16

### Features

#### Cli
- Parse and merge v0.1 config
- Discover STL directories
- Add v0.1 dry run
- Write packed plate files


#### Core
- Define v0.1 domain types
- Extend packing model
- Load STL meshes
- Extract topology-preserving footprints
- Pack with geo multipolygon feasibility
- Wire pack pipeline
- Write component-based 3MF plates



### Bug Fixes

#### Cli
- Parse quantity directives only as suffixes
- Remove dry-run validation disclaimer



### Documentation

#### General
- Document v0.1 usage and validation



### Miscellaneous Tasks

#### General
- Scaffold plater-rs workspace



[0.10.0]: https://github.com/mjonuschat/plater-rs/compare/v0.9.0...v0.10.0
[0.9.0]: https://github.com/mjonuschat/plater-rs/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/mjonuschat/plater-rs/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/mjonuschat/plater-rs/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/mjonuschat/plater-rs/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/mjonuschat/plater-rs/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/mjonuschat/plater-rs/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/mjonuschat/plater-rs/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/mjonuschat/plater-rs/compare/v0.1.0...v0.2.0

<!-- generated by git-cliff -->
