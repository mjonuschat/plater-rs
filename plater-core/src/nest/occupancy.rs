use geo::{
    BoundingRect, Contains, Coord, Distance, Euclidean, LineString, MultiPolygon, Point, Polygon,
};

use super::geometry::{Bed, IndexedPlacedShape, required_item_clearance};

pub(super) const OCCUPANCY_GRID_CELL_SIZE: f64 = 1.0;
pub(super) const OCCUPANCY_GRID_CANDIDATE_TOLERANCE: f64 = 0.0;

#[derive(Debug, Clone)]
pub(super) struct OccupancyGridCache {
    width: usize,
    height: usize,
    pub(super) cell_size: f64,
    spacing: f64,
    pub(super) spacing_bits: u64,
    candidate_tolerance: f64,
    pub(super) candidate_tolerance_bits: u64,
    cells: Vec<u64>,
}

impl OccupancyGridCache {
    pub(super) fn from_placed(
        bed: &Bed,
        spacing: f64,
        candidate_tolerance: f64,
        placed: &[IndexedPlacedShape],
    ) -> Self {
        let width = (bed.width / OCCUPANCY_GRID_CELL_SIZE).ceil().max(0.0) as usize;
        let height = (bed.height / OCCUPANCY_GRID_CELL_SIZE).ceil().max(0.0) as usize;
        let cell_words = width.saturating_mul(height).div_ceil(64);
        let mut grid = Self {
            width,
            height,
            cell_size: OCCUPANCY_GRID_CELL_SIZE,
            spacing,
            spacing_bits: spacing.to_bits(),
            candidate_tolerance,
            candidate_tolerance_bits: candidate_tolerance.to_bits(),
            cells: vec![0; cell_words],
        };
        for placed in placed {
            grid.rasterize_placed(placed);
        }
        grid
    }

    pub(super) fn rasterize_placed(&mut self, placed: &IndexedPlacedShape) {
        if self.width == 0 || self.height == 0 {
            return;
        }

        let clearance = required_item_clearance(
            self.spacing,
            self.candidate_tolerance,
            placed.simplification_tolerance,
        );
        let min_col = self.clamped_floor_col(placed.bounds.min().x - clearance);
        let max_col = self.clamped_ceil_col(placed.bounds.max().x + clearance);
        let min_row = self.clamped_floor_row(placed.bounds.min().y - clearance);
        let max_row = self.clamped_ceil_row(placed.bounds.max().y + clearance);

        for row in min_row..max_row {
            for col in min_col..max_col {
                if self.cell_is_inside_forbidden_region(col, row, &placed.footprint, clearance) {
                    self.set(col, row);
                }
            }
        }
    }

    pub(super) fn fast_reject(&self, stamp: &CandidateStamp, x: f64, y: f64) -> bool {
        let Some(base_col) = self.stamp_base_index(x) else {
            return false;
        };
        let Some(base_row) = self.stamp_base_index(y) else {
            return false;
        };

        stamp.cells.iter().any(|cell| {
            let Some(col) = base_col.checked_add(cell.col) else {
                return false;
            };
            let Some(row) = base_row.checked_add(cell.row) else {
                return false;
            };
            col < self.width && row < self.height && self.is_set(col, row)
        })
    }

    fn cell_is_inside_forbidden_region(
        &self,
        col: usize,
        row: usize,
        footprint: &MultiPolygon<f64>,
        clearance: f64,
    ) -> bool {
        let half_diagonal = self.cell_size * 2.0_f64.sqrt() / 2.0;
        let center = self.cell_center(col, row);
        if clearance > half_diagonal
            && Euclidean.distance(&center, footprint) <= clearance - half_diagonal
        {
            return true;
        }

        if clearance <= half_diagonal {
            return footprint.contains(&self.cell_polygon(col, row));
        }

        false
    }

    fn cell_polygon(&self, col: usize, row: usize) -> Polygon<f64> {
        let min_x = col as f64 * self.cell_size;
        let min_y = row as f64 * self.cell_size;
        let max_x = min_x + self.cell_size;
        let max_y = min_y + self.cell_size;
        Polygon::new(
            LineString::new(vec![
                Coord { x: min_x, y: min_y },
                Coord { x: max_x, y: min_y },
                Coord { x: max_x, y: max_y },
                Coord { x: min_x, y: max_y },
                Coord { x: min_x, y: min_y },
            ]),
            vec![],
        )
    }

    fn cell_center(&self, col: usize, row: usize) -> Point<f64> {
        Point::new(
            (col as f64 + 0.5) * self.cell_size,
            (row as f64 + 0.5) * self.cell_size,
        )
    }

    fn stamp_base_index(&self, value: f64) -> Option<usize> {
        if !value.is_finite() {
            return None;
        }
        let base = (value / self.cell_size + 0.5).floor();
        if base < 0.0 {
            None
        } else {
            Some(base as usize)
        }
    }

    fn set(&mut self, col: usize, row: usize) {
        let bit_index = row * self.width + col;
        self.cells[bit_index / 64] |= 1_u64 << (bit_index % 64);
    }

    fn is_set(&self, col: usize, row: usize) -> bool {
        let bit_index = row * self.width + col;
        (self.cells[bit_index / 64] & (1_u64 << (bit_index % 64))) != 0
    }

    fn clamped_floor_col(&self, value: f64) -> usize {
        if !value.is_finite() || value <= 0.0 {
            return 0;
        }
        ((value / self.cell_size).floor() as usize).min(self.width)
    }

    fn clamped_ceil_col(&self, value: f64) -> usize {
        if !value.is_finite() || value <= 0.0 {
            return 0;
        }
        ((value / self.cell_size).ceil() as usize).min(self.width)
    }

    fn clamped_floor_row(&self, value: f64) -> usize {
        if !value.is_finite() || value <= 0.0 {
            return 0;
        }
        ((value / self.cell_size).floor() as usize).min(self.height)
    }

    fn clamped_ceil_row(&self, value: f64) -> usize {
        if !value.is_finite() || value <= 0.0 {
            return 0;
        }
        ((value / self.cell_size).ceil() as usize).min(self.height)
    }
}

#[derive(Debug, Clone)]
pub(super) struct CandidateStamp {
    cells: Vec<StampCell>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct StampCell {
    col: usize,
    row: usize,
}

impl CandidateStamp {
    pub(super) fn from_normalized(shape: &MultiPolygon<f64>, cell_size: f64) -> Option<Self> {
        let bounds = shape.bounding_rect()?;
        let min_col = (bounds.min().x / cell_size).floor().max(0.0) as usize;
        let max_col = (bounds.max().x / cell_size).ceil().max(0.0) as usize;
        let min_row = (bounds.min().y / cell_size).floor().max(0.0) as usize;
        let max_row = (bounds.max().y / cell_size).ceil().max(0.0) as usize;
        let mut cells = Vec::new();
        for row in min_row..max_row {
            for col in min_col..max_col {
                let point = Point::new(
                    (col as f64 + 0.5) * cell_size,
                    (row as f64 + 0.5) * cell_size,
                );
                if shape.contains(&point) {
                    cells.push(StampCell { col, row });
                }
            }
        }
        Some(Self { cells })
    }
}

#[cfg(test)]
mod tests {
    use geo::{Coord, LineString, MultiPolygon, Polygon, Rect};

    use super::super::{NestOptions, nest_parts_with_progress_options};
    use super::*;
    use crate::{BedShape, PackablePart, PlacementRotationStep, Plate, PrinterProfile, UsableRect};

    fn test_bed(width: f64, height: f64) -> Bed {
        Bed {
            width,
            height,
            usable: UsableRect {
                left: 0.0,
                bottom: 0.0,
                right: width,
                top: height,
            },
            shape: BedShape::Rectangle,
            keep_out_zones: vec![],
        }
    }

    #[test]
    fn occupancy_grid_rejects_candidate_with_inner_overlap() {
        let placed = IndexedPlacedShape {
            footprint: MultiPolygon(vec![rectangle(0.0, 0.0, 20.0, 20.0)]),
            bounds: Rect::new(Coord { x: 0.0, y: 0.0 }, Coord { x: 20.0, y: 20.0 }),
            aabb_is_exact: true,
            simplification_tolerance: 0.0,
        };
        let candidate = MultiPolygon(vec![rectangle(0.0, 0.0, 10.0, 10.0)]);
        let cache = OccupancyGridCache::from_placed(&test_bed(40.0, 40.0), 1.0, 0.0, &[placed]);
        let stamp = CandidateStamp::from_normalized(&candidate, 1.0).unwrap();

        assert!(cache.fast_reject(&stamp, 5.0, 5.0));
    }

    #[test]
    fn occupancy_grid_does_not_reject_boundary_ambiguous_candidate() {
        let placed = IndexedPlacedShape {
            footprint: MultiPolygon(vec![rectangle(0.0, 0.0, 20.0, 20.0)]),
            bounds: Rect::new(Coord { x: 0.0, y: 0.0 }, Coord { x: 20.0, y: 20.0 }),
            aabb_is_exact: true,
            simplification_tolerance: 0.0,
        };
        let candidate = MultiPolygon(vec![rectangle(0.0, 0.0, 10.0, 10.0)]);
        let cache = OccupancyGridCache::from_placed(&test_bed(40.0, 40.0), 1.0, 0.0, &[placed]);
        let stamp = CandidateStamp::from_normalized(&candidate, 1.0).unwrap();

        assert!(!cache.fast_reject(&stamp, 20.5, 0.0));
    }

    #[test]
    fn occupancy_grid_preserves_pack_result() {
        let parts = vec![
            test_part(
                "large",
                MultiPolygon(vec![rectangle(0.0, 0.0, 24.0, 18.0)]),
                432.0,
            ),
            test_part(
                "medium",
                MultiPolygon(vec![rectangle(0.0, 0.0, 16.0, 16.0)]),
                256.0,
            ),
            test_part(
                "small",
                MultiPolygon(vec![rectangle(0.0, 0.0, 8.0, 8.0)]),
                64.0,
            ),
        ];
        let printer = PrinterProfile {
            name: "test".to_owned(),
            bed: crate::BedSize { x: 50.0, y: 50.0 },
            bed_shape: crate::BedShape::Rectangle,
            constraints: Default::default(),
        };
        let instances = [0, 0, 1, 1, 2, 2, 2, 2];

        let with_grid = nest_parts_with_progress_options(
            &printer,
            0.5,
            PlacementRotationStep::Ninety,
            &parts,
            &instances,
            &|_| {},
            NestOptions {
                occupancy_grid: true,
            },
        )
        .unwrap();
        let without_grid = nest_parts_with_progress_options(
            &printer,
            0.5,
            PlacementRotationStep::Ninety,
            &parts,
            &instances,
            &|_| {},
            NestOptions {
                occupancy_grid: false,
            },
        )
        .unwrap();

        assert_eq!(
            placement_signature(&with_grid.plates),
            placement_signature(&without_grid.plates)
        );
    }

    fn rectangle(x: f64, y: f64, width: f64, height: f64) -> Polygon<f64> {
        Polygon::new(
            LineString::new(vec![
                Coord { x, y },
                Coord { x: x + width, y },
                Coord {
                    x: x + width,
                    y: y + height,
                },
                Coord { x, y: y + height },
                Coord { x, y },
            ]),
            vec![],
        )
    }

    fn test_part(name: &str, occupied: MultiPolygon<f64>, area: f64) -> PackablePart {
        let island_count = occupied.0.len();
        PackablePart {
            display_name: name.to_owned(),
            source: crate::PartSource::Path(format!("{name}.stl").into()),
            transform: crate::ModelTransform::default(),
            mesh: crate::Mesh { triangles: vec![] },
            footprint: crate::Footprint {
                occupied,
                area,
                island_count,
                canonical_fingerprint: name.to_owned(),
                simplification_tolerance: 0.0,
            },
        }
    }

    fn placement_signature(plates: &[Plate]) -> Vec<Vec<(usize, f64, f64, u16)>> {
        plates
            .iter()
            .map(|plate| {
                plate
                    .placements
                    .iter()
                    .map(|placement| {
                        (
                            placement.part_index,
                            placement.x,
                            placement.y,
                            placement.rotation_degrees,
                        )
                    })
                    .collect()
            })
            .collect()
    }
}
