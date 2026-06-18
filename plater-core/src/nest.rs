use std::cmp::Ordering;

use geo::{
    BoundingRect, Contains, Coord, Distance, Euclidean, Intersects, LineString, MultiPolygon,
    Point, Polygon, Rect,
};
use rayon::prelude::*;

use crate::footprint::{
    CANDIDATE_QUANTIZATION_STEP, GEOMETRY_CLEARANCE_EPSILON, open_ring_coords, quantize,
};
use crate::{
    BedShape, KeepOutZone, PackError, PackProgress, PackablePart, Placement, PlacementRotationStep,
    Plate, PrinterProfile, UsableRect,
};

const AREA_CAPACITY_EPSILON: f64 = 0.000_001;
const CIRCLE_RADIAL_LOSS_TARGET: f64 = 0.25;
const CIRCLE_MIN_SEGMENTS: usize = 64;
const CIRCLE_BOUNDARY_SEED_COUNT: usize = 16;
const OCCUPANCY_GRID_CELL_SIZE: f64 = 1.0;
const OCCUPANCY_GRID_CANDIDATE_TOLERANCE: f64 = 0.0;

#[derive(Debug, Clone, PartialEq)]
struct Bed {
    width: f64,
    height: f64,
    usable: UsableRect,
    shape: BedShape,
    keep_out_zones: Vec<KeepOutZone>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NestResult {
    pub plates: Vec<Plate>,
    pub warnings: Vec<crate::PackWarning>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Candidate {
    x: f64,
    y: f64,
    angle_degrees: u16,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct CandidateChoice {
    placement: Placement,
    bounds: Rect<f64>,
    candidate_index: usize,
}

#[derive(Debug, Clone)]
struct IndexedPlacedShape {
    footprint: MultiPolygon<f64>,
    bounds: Rect<f64>,
    aabb_is_exact: bool,
    simplification_tolerance: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BoundsPrefilter {
    Reject,
    Clear,
    NeedsExact,
}

#[derive(Debug, Clone, Copy)]
struct NestOptions {
    occupancy_grid: bool,
}

const DEFAULT_NEST_OPTIONS: NestOptions = NestOptions {
    occupancy_grid: true,
};

#[derive(Debug, Clone, Default)]
struct PlateCache {
    indexed_placed: Vec<IndexedPlacedShape>,
    occupancy_grids: Vec<OccupancyGridCache>,
}

impl PlateCache {
    fn add_placement(&mut self, part: &PackablePart, placement: Placement) {
        let Some(indexed) = indexed_placed_shape(part, placement) else {
            return;
        };
        for grid in &mut self.occupancy_grids {
            grid.rasterize_placed(&indexed);
        }
        self.indexed_placed.push(indexed);
    }

    fn ensure_occupancy_grid(
        &mut self,
        bed: &Bed,
        spacing: f64,
        candidate_tolerance: f64,
        static_forbidden: &[IndexedPlacedShape],
    ) -> usize {
        let spacing_bits = spacing.to_bits();
        let candidate_tolerance_bits = candidate_tolerance.to_bits();
        if let Some(index) = self.occupancy_grids.iter().position(|grid| {
            grid.spacing_bits == spacing_bits
                && grid.candidate_tolerance_bits == candidate_tolerance_bits
        }) {
            return index;
        }

        let mut all_forbidden = static_forbidden.to_vec();
        all_forbidden.extend_from_slice(&self.indexed_placed);
        let grid =
            OccupancyGridCache::from_placed(bed, spacing, candidate_tolerance, &all_forbidden);
        self.occupancy_grids.push(grid);
        self.occupancy_grids.len() - 1
    }
}

#[derive(Debug, Clone)]
struct OccupancyGridCache {
    width: usize,
    height: usize,
    cell_size: f64,
    spacing: f64,
    spacing_bits: u64,
    candidate_tolerance: f64,
    candidate_tolerance_bits: u64,
    cells: Vec<u64>,
}

impl OccupancyGridCache {
    fn from_placed(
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

    fn rasterize_placed(&mut self, placed: &IndexedPlacedShape) {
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

    fn fast_reject(&self, stamp: &CandidateStamp, x: f64, y: f64) -> bool {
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
struct CandidateStamp {
    cells: Vec<StampCell>,
}

#[derive(Debug, Clone, Copy)]
struct StampCell {
    col: usize,
    row: usize,
}

impl CandidateStamp {
    fn from_normalized(shape: &MultiPolygon<f64>, cell_size: f64) -> Option<Self> {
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

#[derive(Debug, Clone)]
struct CandidateProfile {
    width: f64,
    height: f64,
    aabb_is_exact: bool,
    stamp: Option<CandidateStamp>,
}

impl CandidateProfile {
    fn new(
        shape: &MultiPolygon<f64>,
        angle_degrees: u16,
        stamp_cell_size: Option<f64>,
    ) -> Option<Self> {
        let normalized = transform(
            shape,
            Placement {
                part_index: 0,
                x: 0.0,
                y: 0.0,
                rotation_degrees: angle_degrees,
            },
        );
        let bounds = normalized.bounding_rect()?;
        let stamp = stamp_cell_size
            .and_then(|cell_size| CandidateStamp::from_normalized(&normalized, cell_size));
        Some(Self {
            width: bounds.max().x - bounds.min().x,
            height: bounds.max().y - bounds.min().y,
            aabb_is_exact: footprint_matches_bounds(&normalized, bounds),
            stamp,
        })
    }

    fn bounds_at(&self, x: f64, y: f64) -> Rect<f64> {
        Rect::new(
            Coord { x, y },
            Coord {
                x: x + self.width,
                y: y + self.height,
            },
        )
    }
}

struct PlacementSearch<'a> {
    plate: &'a Plate,
    bed: &'a Bed,
    spacing: f64,
    rotation_step: PlacementRotationStep,
    parts: &'a [PackablePart],
    part_index: usize,
    plate_cache: &'a mut PlateCache,
    options: NestOptions,
}

/// Packs requested part instances onto deterministic one-or-more plates.
pub fn nest_parts(
    printer: &PrinterProfile,
    spacing: f64,
    rotation_step: PlacementRotationStep,
    parts: &[PackablePart],
    instances: &[usize],
) -> Result<Vec<Plate>, PackError> {
    Ok(
        nest_parts_with_progress_result(
            printer,
            spacing,
            rotation_step,
            parts,
            instances,
            &|_| {},
        )?
        .plates,
    )
}

/// Packs requested part instances and reports per-instance placement progress.
pub fn nest_parts_with_progress(
    printer: &PrinterProfile,
    spacing: f64,
    rotation_step: PlacementRotationStep,
    parts: &[PackablePart],
    instances: &[usize],
    progress: &(dyn Fn(PackProgress) + Sync),
) -> Result<Vec<Plate>, PackError> {
    Ok(nest_parts_with_progress_result(
        printer,
        spacing,
        rotation_step,
        parts,
        instances,
        progress,
    )?
    .plates)
}

pub(crate) fn nest_parts_with_progress_result(
    printer: &PrinterProfile,
    spacing: f64,
    rotation_step: PlacementRotationStep,
    parts: &[PackablePart],
    instances: &[usize],
    progress: &(dyn Fn(PackProgress) + Sync),
) -> Result<NestResult, PackError> {
    nest_parts_with_progress_options(
        printer,
        spacing,
        rotation_step,
        parts,
        instances,
        progress,
        DEFAULT_NEST_OPTIONS,
    )
}

fn nest_parts_with_progress_options(
    printer: &PrinterProfile,
    spacing: f64,
    rotation_step: PlacementRotationStep,
    parts: &[PackablePart],
    instances: &[usize],
    progress: &(dyn Fn(PackProgress) + Sync),
    options: NestOptions,
) -> Result<NestResult, PackError> {
    let usable =
        printer
            .validate_constraints()
            .map_err(|message| PackError::InvalidPrinterConstraints {
                printer: printer.name.clone(),
                message,
            })?;
    let bed = Bed {
        width: printer.bed.x,
        height: printer.bed.y,
        usable,
        shape: printer.bed_shape,
        keep_out_zones: printer.constraints.keep_out_zones.clone(),
    };
    let mut ordered = instances.to_vec();
    ordered.sort_by(|left, right| compare_instances(parts, *left, *right));
    let total_instances = ordered.len();

    let mut plates: Vec<Plate> = Vec::new();
    let mut plate_caches: Vec<PlateCache> = Vec::new();
    for (instance_index, part_index) in ordered.into_iter().enumerate() {
        let current = instance_index + 1;
        progress(PackProgress::PlacementStarted {
            current,
            total: total_instances,
            display_name: parts[part_index].display_name.clone(),
        });

        let mut selected = None;
        for plate_offset in 0..plates.len() {
            let plate = &plates[plate_offset];
            if !plate_has_area_capacity(plate, parts, part_index, &bed) {
                continue;
            }
            let plate_cache = &mut plate_caches[plate_offset];
            if let Some(placement) = best_placement_on_plate(PlacementSearch {
                plate,
                bed: &bed,
                spacing,
                rotation_step,
                parts,
                part_index,
                plate_cache,
                options,
            }) {
                selected = Some((plate.index, placement));
                break;
            }
        }

        if let Some((plate_index, placement)) = selected {
            let plate = plates
                .iter_mut()
                .find(|plate| plate.index == plate_index)
                .expect("selected plate must still exist");
            plate.placements.push(placement);
            plate.utilization = utilization(plate, parts, printer);
            plate_caches[plate_index - 1].add_placement(&parts[part_index], placement);
            continue;
        }

        let mut plate = Plate {
            index: plates.len() + 1,
            placements: Vec::new(),
            utilization: 0.0,
        };
        let mut plate_cache = PlateCache::default();
        let placement = best_placement_on_plate(PlacementSearch {
            plate: &plate,
            bed: &bed,
            spacing,
            rotation_step,
            parts,
            part_index,
            plate_cache: &mut plate_cache,
            options,
        })
        .ok_or_else(|| PackError::PartDoesNotFit {
            part: parts[part_index].display_name.clone(),
        })?;
        plate.placements.push(placement);
        plate.utilization = utilization(&plate, parts, printer);
        plate_cache.add_placement(&parts[part_index], placement);
        plates.push(plate);
        plate_caches.push(plate_cache);
    }

    let warnings = center_plates(&printer.name, &mut plates, parts, &bed, spacing)?;
    Ok(NestResult { plates, warnings })
}

fn compare_instances(parts: &[PackablePart], left: usize, right: usize) -> Ordering {
    let left_part = &parts[left];
    let right_part = &parts[right];
    right_part
        .footprint
        .area
        .total_cmp(&left_part.footprint.area)
        .then_with(|| left_part.display_name.cmp(&right_part.display_name))
        .then_with(|| left_part.source.cmp(&right_part.source))
}

fn best_placement_on_plate(search: PlacementSearch<'_>) -> Option<Placement> {
    let PlacementSearch {
        plate,
        bed,
        spacing,
        rotation_step,
        parts,
        part_index,
        plate_cache,
        options,
    } = search;

    debug_assert_eq!(plate.placements.len(), plate_cache.indexed_placed.len());

    let candidate_shape = &parts[part_index].footprint.occupied;
    let candidate_tolerance = parts[part_index].footprint.simplification_tolerance;
    let static_forbidden = indexed_keep_out_shapes(bed);
    let occupancy_grid_index = options.occupancy_grid.then(|| {
        plate_cache.ensure_occupancy_grid(
            bed,
            spacing,
            OCCUPANCY_GRID_CANDIDATE_TOLERANCE,
            &static_forbidden,
        )
    });
    let mut indexed_forbidden = static_forbidden;
    indexed_forbidden.extend_from_slice(&plate_cache.indexed_placed);
    let indexed_placed = &indexed_forbidden;
    let occupancy_grid = occupancy_grid_index.map(|index| &plate_cache.occupancy_grids[index]);
    let mut best: Option<(Placement, Rect<f64>)> = None;

    for angle_degrees in rotation_step.angles() {
        let Some(candidate_profile) = CandidateProfile::new(
            candidate_shape,
            angle_degrees,
            occupancy_grid.map(|grid| grid.cell_size),
        ) else {
            continue;
        };
        let candidates = generate_candidates(
            bed,
            spacing,
            indexed_placed,
            candidate_shape,
            candidate_tolerance,
            angle_degrees,
        );

        let angle_best = candidates
            .par_iter()
            .enumerate()
            .filter_map(|(candidate_index, candidate)| {
                candidate_choice_if_feasible(CandidateEvaluation {
                    candidate: *candidate,
                    candidate_index,
                    part_index,
                    candidate_profile: &candidate_profile,
                    bed,
                    spacing,
                    candidate_tolerance,
                    indexed_placed,
                    candidate_shape,
                    occupancy_grid,
                    best,
                })
            })
            .reduce_with(better_candidate_choice);

        if let Some(choice) = angle_best
            && best.as_ref().is_none_or(|(current, current_bounds)| {
                compare_placement_key(choice.bounds, choice.placement, *current_bounds, *current)
                    == Ordering::Less
            })
        {
            best = Some((choice.placement, choice.bounds));
        }
    }

    best.map(|(placement, _)| placement)
}

struct CandidateEvaluation<'a> {
    candidate: Candidate,
    candidate_index: usize,
    part_index: usize,
    candidate_profile: &'a CandidateProfile,
    bed: &'a Bed,
    spacing: f64,
    candidate_tolerance: f64,
    indexed_placed: &'a [IndexedPlacedShape],
    candidate_shape: &'a MultiPolygon<f64>,
    occupancy_grid: Option<&'a OccupancyGridCache>,
    best: Option<(Placement, Rect<f64>)>,
}

fn candidate_choice_if_feasible(input: CandidateEvaluation<'_>) -> Option<CandidateChoice> {
    let CandidateEvaluation {
        candidate,
        candidate_index,
        part_index,
        candidate_profile,
        bed,
        spacing,
        candidate_tolerance,
        indexed_placed,
        candidate_shape,
        occupancy_grid,
        best,
    } = input;
    let placement = Placement {
        part_index,
        x: candidate.x,
        y: candidate.y,
        rotation_degrees: candidate.angle_degrees,
    };
    let bounds = candidate_profile.bounds_at(placement.x, placement.y);
    if !placement_can_improve_best(bounds, placement, best) {
        return None;
    }

    let feasible = match bounds_prefilter(
        bed,
        spacing,
        candidate_tolerance,
        indexed_placed,
        bounds,
        candidate_profile.aabb_is_exact,
    ) {
        BoundsPrefilter::Reject => false,
        BoundsPrefilter::Clear => true,
        BoundsPrefilter::NeedsExact => {
            if let (Some(grid), Some(stamp)) = (occupancy_grid, candidate_profile.stamp.as_ref())
                && grid.fast_reject(stamp, placement.x, placement.y)
            {
                return None;
            }

            let transformed = transform(candidate_shape, placement);
            exact_feasible_transformed(
                bed,
                spacing,
                candidate_tolerance,
                indexed_placed,
                &transformed,
            )
        }
    };
    feasible.then_some(CandidateChoice {
        placement,
        bounds,
        candidate_index,
    })
}

fn better_candidate_choice(left: CandidateChoice, right: CandidateChoice) -> CandidateChoice {
    match compare_placement_key(left.bounds, left.placement, right.bounds, right.placement) {
        Ordering::Less => left,
        Ordering::Greater => right,
        Ordering::Equal => {
            if left.candidate_index <= right.candidate_index {
                left
            } else {
                right
            }
        }
    }
}

fn placement_can_improve_best(
    candidate_bounds: Rect<f64>,
    candidate: Placement,
    best: Option<(Placement, Rect<f64>)>,
) -> bool {
    best.is_none_or(|(current, current_bounds)| {
        compare_placement_key(candidate_bounds, candidate, current_bounds, current)
            == Ordering::Less
    })
}

fn keep_out_polygon(zone: KeepOutZone) -> Polygon<f64> {
    Polygon::new(
        LineString::new(vec![
            Coord {
                x: zone.left,
                y: zone.bottom,
            },
            Coord {
                x: zone.right,
                y: zone.bottom,
            },
            Coord {
                x: zone.right,
                y: zone.top,
            },
            Coord {
                x: zone.left,
                y: zone.top,
            },
            Coord {
                x: zone.left,
                y: zone.bottom,
            },
        ]),
        vec![],
    )
}

fn keep_out_shape(zone: KeepOutZone) -> MultiPolygon<f64> {
    MultiPolygon(vec![keep_out_polygon(zone)])
}

fn indexed_keep_out_shapes(bed: &Bed) -> Vec<IndexedPlacedShape> {
    bed.keep_out_zones
        .iter()
        .filter_map(|zone| {
            let footprint = keep_out_shape(*zone);
            let bounds = footprint.bounding_rect()?;
            Some(IndexedPlacedShape {
                footprint,
                bounds,
                aabb_is_exact: true,
                simplification_tolerance: 0.0,
            })
        })
        .collect()
}

fn compare_placement_key(
    left_bounds: Rect<f64>,
    left: Placement,
    right_bounds: Rect<f64>,
    right: Placement,
) -> Ordering {
    quantize(left_bounds.max().y)
        .total_cmp(&quantize(right_bounds.max().y))
        .then_with(|| quantize(left_bounds.max().x).total_cmp(&quantize(right_bounds.max().x)))
        .then_with(|| quantize(left.y).total_cmp(&quantize(right.y)))
        .then_with(|| quantize(left.x).total_cmp(&quantize(right.x)))
        .then_with(|| left.rotation_degrees.cmp(&right.rotation_degrees))
}

fn indexed_placed_shape(part: &PackablePart, placement: Placement) -> Option<IndexedPlacedShape> {
    indexed_placed_shape_from_parts(
        &part.footprint.occupied,
        placement,
        part.footprint.simplification_tolerance,
    )
}

fn indexed_placed_shape_from_parts(
    footprint: &MultiPolygon<f64>,
    placement: Placement,
    simplification_tolerance: f64,
) -> Option<IndexedPlacedShape> {
    let footprint = transform(footprint, placement);
    let bounds = footprint.bounding_rect()?;
    let aabb_is_exact = footprint_matches_bounds(&footprint, bounds);
    Some(IndexedPlacedShape {
        footprint,
        bounds,
        aabb_is_exact,
        simplification_tolerance,
    })
}

fn bounds_prefilter(
    bed: &Bed,
    spacing: f64,
    candidate_tolerance: f64,
    placed: &[IndexedPlacedShape],
    candidate_bounds: Rect<f64>,
    candidate_aabb_is_exact: bool,
) -> BoundsPrefilter {
    let bed_clearance = required_bed_clearance(spacing, candidate_tolerance);
    if !bounds_inside_bed_with_clearance(bed, candidate_bounds, bed_clearance) {
        return BoundsPrefilter::Reject;
    }

    let overlapping: Vec<&IndexedPlacedShape> = placed
        .iter()
        .filter(|existing| {
            let clearance = required_item_clearance(
                spacing,
                candidate_tolerance,
                existing.simplification_tolerance,
            );
            !aabb_clear(candidate_bounds, existing.bounds, clearance)
        })
        .collect();
    if overlapping.is_empty() {
        return if bed_is_rectangular(bed) {
            BoundsPrefilter::Clear
        } else {
            BoundsPrefilter::NeedsExact
        };
    }

    if bed_is_rectangular(bed)
        && candidate_aabb_is_exact
        && overlapping.iter().all(|existing| {
            let clearance = required_item_clearance(
                spacing,
                candidate_tolerance,
                existing.simplification_tolerance,
            );
            existing.aabb_is_exact
                && rectangle_distance(candidate_bounds, existing.bounds) > clearance
        })
    {
        BoundsPrefilter::Clear
    } else if candidate_aabb_is_exact
        && overlapping.iter().any(|existing| {
            let clearance = required_item_clearance(
                spacing,
                candidate_tolerance,
                existing.simplification_tolerance,
            );
            existing.aabb_is_exact
                && rectangle_distance(candidate_bounds, existing.bounds) <= clearance
        })
    {
        BoundsPrefilter::Reject
    } else {
        BoundsPrefilter::NeedsExact
    }
}

fn bounds_inside_bed_with_clearance(bed: &Bed, bounds: Rect<f64>, clearance: f64) -> bool {
    bounds.min().x > bed.usable.left + clearance
        && bounds.min().y > bed.usable.bottom + clearance
        && bounds.max().x < bed.usable.right - clearance
        && bounds.max().y < bed.usable.top - clearance
}

fn aabb_clear(left: Rect<f64>, right: Rect<f64>, clearance: f64) -> bool {
    left.max().x + clearance < right.min().x
        || right.max().x + clearance < left.min().x
        || left.max().y + clearance < right.min().y
        || right.max().y + clearance < left.min().y
}

fn rectangle_distance(left: Rect<f64>, right: Rect<f64>) -> f64 {
    let x_gap = if left.max().x < right.min().x {
        right.min().x - left.max().x
    } else if right.max().x < left.min().x {
        left.min().x - right.max().x
    } else {
        0.0
    };
    let y_gap = if left.max().y < right.min().y {
        right.min().y - left.max().y
    } else if right.max().y < left.min().y {
        left.min().y - right.max().y
    } else {
        0.0
    };

    x_gap.hypot(y_gap)
}

fn circle_segments(radius: f64) -> usize {
    if !radius.is_finite() || radius <= 0.0 {
        return CIRCLE_MIN_SEGMENTS;
    }
    let ratio = (1.0 - CIRCLE_RADIAL_LOSS_TARGET / radius).clamp(-1.0, 1.0);
    let angle = ratio.acos();
    if angle <= 0.0 || !angle.is_finite() {
        CIRCLE_MIN_SEGMENTS
    } else {
        CIRCLE_MIN_SEGMENTS.max((std::f64::consts::PI / angle).ceil() as usize)
    }
}

fn circle_polygon(center_x: f64, center_y: f64, radius: f64) -> Option<MultiPolygon<f64>> {
    if !center_x.is_finite() || !center_y.is_finite() || !radius.is_finite() || radius <= 0.0 {
        return None;
    }
    let segments = circle_segments(radius);
    let mut coords = Vec::with_capacity(segments + 1);
    for index in 0..segments {
        let angle = std::f64::consts::TAU * index as f64 / segments as f64;
        coords.push(Coord {
            x: center_x + radius * angle.cos(),
            y: center_y + radius * angle.sin(),
        });
    }
    coords.push(coords[0]);
    Some(MultiPolygon(vec![Polygon::new(
        LineString::new(coords),
        vec![],
    )]))
}

fn circular_inner_bed(bed: &Bed, clearance: f64) -> Option<MultiPolygon<f64>> {
    let BedShape::Circle { .. } = bed.shape else {
        return None;
    };
    let center_x = bed.usable.center_x();
    let center_y = bed.usable.center_y();
    let radius = bed.usable.width().min(bed.usable.height()) / 2.0 - clearance;
    circle_polygon(center_x, center_y, radius)
}

fn bed_is_rectangular(bed: &Bed) -> bool {
    matches!(bed.shape, BedShape::Rectangle)
}

fn generate_candidates(
    bed: &Bed,
    spacing: f64,
    placed: &[IndexedPlacedShape],
    candidate: &MultiPolygon<f64>,
    candidate_tolerance: f64,
    angle_degrees: u16,
) -> Vec<Candidate> {
    let bed_seed_clearance =
        required_bed_clearance(spacing, candidate_tolerance) + CANDIDATE_QUANTIZATION_STEP;
    let Some(candidate_bounds) = transform(
        candidate,
        Placement {
            part_index: 0,
            x: 0.0,
            y: 0.0,
            rotation_degrees: angle_degrees,
        },
    )
    .bounding_rect() else {
        return vec![];
    };

    let bed_xs = [
        bed.usable.left + bed_seed_clearance - candidate_bounds.min().x,
        bed.usable.right - bed_seed_clearance - candidate_bounds.max().x,
    ];
    let bed_ys = [
        bed.usable.bottom + bed_seed_clearance - candidate_bounds.min().y,
        bed.usable.top - bed_seed_clearance - candidate_bounds.max().y,
    ];

    let mut candidates = Vec::new();
    for x in bed_xs {
        for y in bed_ys {
            push_candidate(&mut candidates, bed, x, y, angle_degrees);
        }
    }
    if matches!(bed.shape, BedShape::Circle { .. }) {
        push_circular_bed_seeds(&mut candidates, bed, &candidate_bounds, angle_degrees);
    }

    for placed_shape in placed {
        let item_seed_clearance = required_item_clearance(
            spacing,
            candidate_tolerance,
            placed_shape.simplification_tolerance,
        ) + CANDIDATE_QUANTIZATION_STEP;
        for anchor in ring_anchors(&placed_shape.footprint) {
            let mut anchor_xs = Vec::with_capacity(4);
            for corner_x in [candidate_bounds.min().x, candidate_bounds.max().x] {
                anchor_xs.push(anchor.x - corner_x - item_seed_clearance);
                anchor_xs.push(anchor.x - corner_x + item_seed_clearance);
            }
            let mut anchor_ys = Vec::with_capacity(4);
            for corner_y in [candidate_bounds.min().y, candidate_bounds.max().y] {
                anchor_ys.push(anchor.y - corner_y - item_seed_clearance);
                anchor_ys.push(anchor.y - corner_y + item_seed_clearance);
            }

            for x in &anchor_xs {
                for y in bed_ys {
                    push_candidate(&mut candidates, bed, *x, y, angle_degrees);
                }
                for y in &anchor_ys {
                    push_candidate(&mut candidates, bed, *x, *y, angle_degrees);
                }
            }
            for x in bed_xs {
                for y in &anchor_ys {
                    push_candidate(&mut candidates, bed, x, *y, angle_degrees);
                }
            }
        }
    }

    // The search scans every candidate and keeps the minimum placement key, so
    // candidate ordering is not part of the result contract.
    candidates
}

fn push_circular_bed_seeds(
    candidates: &mut Vec<Candidate>,
    bed: &Bed,
    candidate_bounds: &Rect<f64>,
    angle_degrees: u16,
) {
    let center_x = bed.usable.center_x();
    let center_y = bed.usable.center_y();
    let candidate_center_x = (candidate_bounds.min().x + candidate_bounds.max().x) / 2.0;
    let candidate_center_y = (candidate_bounds.min().y + candidate_bounds.max().y) / 2.0;
    push_candidate(
        candidates,
        bed,
        center_x - candidate_center_x,
        center_y - candidate_center_y,
        angle_degrees,
    );

    let radius = bed.usable.width().min(bed.usable.height()) / 2.0;
    if !radius.is_finite() || radius <= 0.0 {
        return;
    }
    for index in 0..CIRCLE_BOUNDARY_SEED_COUNT {
        let angle = std::f64::consts::TAU * index as f64 / CIRCLE_BOUNDARY_SEED_COUNT as f64;
        let anchor = Coord {
            x: center_x + radius * angle.cos(),
            y: center_y + radius * angle.sin(),
        };
        for corner_x in [candidate_bounds.min().x, candidate_bounds.max().x] {
            push_candidate(
                candidates,
                bed,
                anchor.x - corner_x,
                center_y - candidate_center_y,
                angle_degrees,
            );
        }
        for corner_y in [candidate_bounds.min().y, candidate_bounds.max().y] {
            push_candidate(
                candidates,
                bed,
                center_x - candidate_center_x,
                anchor.y - corner_y,
                angle_degrees,
            );
        }
    }
}

fn push_candidate(candidates: &mut Vec<Candidate>, bed: &Bed, x: f64, y: f64, angle_degrees: u16) {
    let candidate = Candidate {
        x: quantize(x),
        y: quantize(y),
        angle_degrees,
    };
    if candidate.x.is_finite()
        && candidate.y.is_finite()
        && candidate.x >= 0.0
        && candidate.y >= 0.0
        && candidate.x <= bed.width
        && candidate.y <= bed.height
    {
        candidates.push(candidate);
    }
}

fn exact_feasible_transformed(
    bed: &Bed,
    spacing: f64,
    candidate_tolerance: f64,
    placed: &[IndexedPlacedShape],
    transformed: &MultiPolygon<f64>,
) -> bool {
    if !spacing.is_finite() || spacing < 0.0 {
        return false;
    }

    let bed_clearance = required_bed_clearance(spacing, candidate_tolerance);
    if !inside_bed_with_clearance(bed, transformed, bed_clearance) {
        return false;
    }
    let Some(candidate_bounds) = transformed.bounding_rect() else {
        return false;
    };

    placed
        .iter()
        .filter(|existing| {
            let clearance = required_item_clearance(
                spacing,
                candidate_tolerance,
                existing.simplification_tolerance,
            );
            !aabb_clear(candidate_bounds, existing.bounds, clearance)
        })
        .all(|existing| {
            let clearance = required_item_clearance(
                spacing,
                candidate_tolerance,
                existing.simplification_tolerance,
            );
            clear_of(transformed, &existing.footprint, clearance)
        })
}

fn clear_of(left: &MultiPolygon<f64>, right: &MultiPolygon<f64>, clearance: f64) -> bool {
    if left.intersects(right) {
        return false;
    }
    multi_polygon_distance(left, right) > clearance
}

fn multi_polygon_distance(left: &MultiPolygon<f64>, right: &MultiPolygon<f64>) -> f64 {
    left.0
        .iter()
        .flat_map(|left_polygon| {
            right
                .0
                .iter()
                .map(move |right_polygon| Euclidean.distance(left_polygon, right_polygon))
        })
        .fold(f64::INFINITY, f64::min)
}

fn inside_bed_with_clearance(bed: &Bed, shape: &MultiPolygon<f64>, clearance: f64) -> bool {
    let Some(bounds) = shape.bounding_rect() else {
        return false;
    };
    if !bounds_inside_bed_with_clearance(bed, bounds, clearance) {
        return false;
    }
    if matches!(bed.shape, BedShape::Circle { .. }) {
        let Some(inner) = circular_inner_bed(bed, clearance) else {
            return false;
        };
        let Some(circle) = inner.0.first() else {
            return false;
        };
        return shape.0.iter().all(|polygon| circle.contains(polygon));
    }
    true
}

#[derive(Debug, Default)]
struct PlateValidation {
    bounds: bool,
    keep_out: bool,
    collision: bool,
}

impl PlateValidation {
    fn is_valid(&self) -> bool {
        !self.bounds && !self.keep_out && !self.collision
    }

    fn only_keep_out(&self) -> bool {
        self.keep_out && !self.bounds && !self.collision
    }
}

fn center_plates(
    printer_name: &str,
    plates: &mut [Plate],
    parts: &[PackablePart],
    bed: &Bed,
    spacing: f64,
) -> Result<Vec<crate::PackWarning>, PackError> {
    let mut warnings = Vec::new();
    for plate in plates {
        if plate.placements.is_empty() {
            continue;
        }
        debug_assert!(
            validate_plate_layout(plate, parts, bed, spacing).is_ok(),
            "packed plate {} is invalid before centering",
            plate.index
        );

        let Some(bounds) = plate_bounds(plate, parts) else {
            continue;
        };
        let dx = quantize(bed.usable.center_x() - (bounds.min().x + bounds.max().x) / 2.0);
        let dy = quantize(bed.usable.center_y() - (bounds.min().y + bounds.max().y) / 2.0);
        let mut centered = plate.clone();
        for placement in &mut centered.placements {
            placement.x += dx;
            placement.y += dy;
        }

        match validate_plate_position_constraints(&centered, parts, bed, spacing) {
            Ok(()) => *plate = centered,
            Err(validation) if !bed.keep_out_zones.is_empty() && validation.only_keep_out() => {
                warnings.push(crate::PackWarning::CenteringSkipped { plate: plate.index });
            }
            Err(validation) => {
                return Err(PackError::InvalidPrinterConstraints {
                    printer: printer_name.to_owned(),
                    message: format!(
                        "centering produced invalid plate {}: {validation:?}",
                        plate.index
                    ),
                });
            }
        }
    }
    Ok(warnings)
}

fn validate_plate_position_constraints(
    plate: &Plate,
    parts: &[PackablePart],
    bed: &Bed,
    spacing: f64,
) -> Result<(), PlateValidation> {
    let mut validation = PlateValidation::default();
    let keep_outs = indexed_keep_out_shapes(bed);

    for placement in &plate.placements {
        let part = &parts[placement.part_index];
        let shape = transform(&part.footprint.occupied, *placement);
        let bed_clearance =
            required_bed_clearance(spacing, part.footprint.simplification_tolerance);
        if !inside_bed_with_clearance(bed, &shape, bed_clearance) {
            validation.bounds = true;
        }

        let Some(candidate_bounds) = shape.bounding_rect() else {
            validation.bounds = true;
            continue;
        };
        for keep_out in &keep_outs {
            let clearance = required_item_clearance(
                spacing,
                part.footprint.simplification_tolerance,
                keep_out.simplification_tolerance,
            );
            if !aabb_clear(candidate_bounds, keep_out.bounds, clearance)
                && !clear_of(&shape, &keep_out.footprint, clearance)
            {
                validation.keep_out = true;
            }
        }
    }

    if validation.is_valid() {
        Ok(())
    } else {
        Err(validation)
    }
}

fn validate_plate_layout(
    plate: &Plate,
    parts: &[PackablePart],
    bed: &Bed,
    spacing: f64,
) -> Result<(), PlateValidation> {
    let mut validation = PlateValidation::default();
    let mut shapes = Vec::new();
    for placement in &plate.placements {
        let part = &parts[placement.part_index];
        let shape = transform(&part.footprint.occupied, *placement);
        let bed_clearance =
            required_bed_clearance(spacing, part.footprint.simplification_tolerance);
        if !inside_bed_with_clearance(bed, &shape, bed_clearance) {
            validation.bounds = true;
        }
        shapes.push((placement.part_index, shape));
    }

    let keep_outs = indexed_keep_out_shapes(bed);
    for (part_index, shape) in &shapes {
        let Some(candidate_bounds) = shape.bounding_rect() else {
            validation.bounds = true;
            continue;
        };
        for keep_out in &keep_outs {
            let clearance = required_item_clearance(
                spacing,
                parts[*part_index].footprint.simplification_tolerance,
                keep_out.simplification_tolerance,
            );
            if !aabb_clear(candidate_bounds, keep_out.bounds, clearance)
                && !clear_of(shape, &keep_out.footprint, clearance)
            {
                validation.keep_out = true;
            }
        }
    }

    for left_index in 0..shapes.len() {
        for right_index in (left_index + 1)..shapes.len() {
            let (left_part_index, left_shape) = &shapes[left_index];
            let (right_part_index, right_shape) = &shapes[right_index];
            let clearance = required_item_clearance(
                spacing,
                parts[*left_part_index].footprint.simplification_tolerance,
                parts[*right_part_index].footprint.simplification_tolerance,
            );
            if !clear_of(left_shape, right_shape, clearance) {
                validation.collision = true;
            }
        }
    }

    if validation.is_valid() {
        Ok(())
    } else {
        Err(validation)
    }
}

fn plate_bounds(plate: &Plate, parts: &[PackablePart]) -> Option<Rect<f64>> {
    let mut bounds = None;
    for placement in &plate.placements {
        let shape = transform(&parts[placement.part_index].footprint.occupied, *placement);
        let shape_bounds = shape.bounding_rect()?;
        bounds = Some(match bounds {
            None => shape_bounds,
            Some(current) => rect_union(current, shape_bounds),
        });
    }
    bounds
}

fn rect_union(left: Rect<f64>, right: Rect<f64>) -> Rect<f64> {
    Rect::new(
        Coord {
            x: left.min().x.min(right.min().x),
            y: left.min().y.min(right.min().y),
        },
        Coord {
            x: left.max().x.max(right.max().x),
            y: left.max().y.max(right.max().y),
        },
    )
}

fn footprint_matches_bounds(shape: &MultiPolygon<f64>, bounds: Rect<f64>) -> bool {
    if shape.0.len() != 1 {
        return false;
    }
    let polygon = &shape.0[0];
    if !polygon.interiors().is_empty() {
        return false;
    }

    let mut coords = open_ring_coords(polygon.exterior());
    coords.sort_by(|left, right| {
        left.x
            .total_cmp(&right.x)
            .then_with(|| left.y.total_cmp(&right.y))
    });
    coords.dedup_by(|left, right| approx_eq(left.x, right.x) && approx_eq(left.y, right.y));

    let expected = [
        Coord {
            x: bounds.min().x,
            y: bounds.min().y,
        },
        Coord {
            x: bounds.min().x,
            y: bounds.max().y,
        },
        Coord {
            x: bounds.max().x,
            y: bounds.min().y,
        },
        Coord {
            x: bounds.max().x,
            y: bounds.max().y,
        },
    ];

    coords.len() == expected.len()
        && coords.iter().zip(expected).all(|(actual, expected)| {
            approx_eq(actual.x, expected.x) && approx_eq(actual.y, expected.y)
        })
}

fn approx_eq(left: f64, right: f64) -> bool {
    (left - right).abs() <= CANDIDATE_QUANTIZATION_STEP
}

fn ring_anchors(shape: &MultiPolygon<f64>) -> Vec<Coord<f64>> {
    let mut anchors = Vec::new();
    for polygon in &shape.0 {
        anchors.extend(open_ring_coords(polygon.exterior()));
        for ring in polygon.interiors() {
            anchors.extend(open_ring_coords(ring));
        }
    }
    anchors
}

fn transform(shape: &MultiPolygon<f64>, placement: Placement) -> MultiPolygon<f64> {
    let rotated = MultiPolygon(
        shape
            .0
            .iter()
            .map(|polygon| {
                Polygon::new(
                    rotate_ring(polygon.exterior(), placement.rotation_degrees),
                    polygon
                        .interiors()
                        .iter()
                        .map(|ring| rotate_ring(ring, placement.rotation_degrees))
                        .collect(),
                )
            })
            .collect(),
    );

    let Some(rotated_bounds) = rotated.bounding_rect() else {
        return rotated;
    };
    let dx = placement.x - rotated_bounds.min().x;
    let dy = placement.y - rotated_bounds.min().y;

    MultiPolygon(
        rotated
            .0
            .iter()
            .map(|polygon| {
                Polygon::new(
                    translate_ring(polygon.exterior(), dx, dy),
                    polygon
                        .interiors()
                        .iter()
                        .map(|ring| translate_ring(ring, dx, dy))
                        .collect(),
                )
            })
            .collect(),
    )
}

fn rotate_ring(ring: &LineString<f64>, angle_degrees: u16) -> LineString<f64> {
    let angle = (angle_degrees as f64).to_radians();
    let (sin, cos) = angle.sin_cos();
    LineString::new(
        ring.0
            .iter()
            .map(|coord| Coord {
                x: coord.x * cos - coord.y * sin,
                y: coord.x * sin + coord.y * cos,
            })
            .collect(),
    )
}

fn translate_ring(ring: &LineString<f64>, dx: f64, dy: f64) -> LineString<f64> {
    LineString::new(
        ring.0
            .iter()
            .map(|coord| Coord {
                x: coord.x + dx,
                y: coord.y + dy,
            })
            .collect(),
    )
}

fn required_bed_clearance(spacing: f64, simplification_tolerance: f64) -> f64 {
    required_clearance(spacing) + simplification_tolerance
}

fn required_item_clearance(
    spacing: f64,
    left_simplification_tolerance: f64,
    right_simplification_tolerance: f64,
) -> f64 {
    required_clearance(spacing) + left_simplification_tolerance + right_simplification_tolerance
}

fn required_clearance(spacing: f64) -> f64 {
    spacing + GEOMETRY_CLEARANCE_EPSILON
}

fn plate_has_area_capacity(
    plate: &Plate,
    parts: &[PackablePart],
    part_index: usize,
    bed: &Bed,
) -> bool {
    let used = plate_used_area(plate, parts);
    let next = parts[part_index].footprint.area;
    used + next <= bed.usable.area() + AREA_CAPACITY_EPSILON
}

fn utilization(plate: &Plate, parts: &[PackablePart], printer: &PrinterProfile) -> f64 {
    plate_used_area(plate, parts) / (printer.bed.x * printer.bed.y)
}

fn plate_used_area(plate: &Plate, parts: &[PackablePart]) -> f64 {
    plate
        .placements
        .iter()
        .map(|placement| parts[placement.part_index].footprint.area)
        .sum::<f64>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo::Area;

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
    fn circle_segment_count_respects_radial_loss_target() {
        let radius = 300.0;
        let segments = circle_segments(radius);
        let radial_loss = radius * (1.0 - (std::f64::consts::PI / segments as f64).cos());

        assert!(segments >= CIRCLE_MIN_SEGMENTS);
        assert!(
            radial_loss <= CIRCLE_RADIAL_LOSS_TARGET,
            "radial loss {radial_loss} exceeded target {CIRCLE_RADIAL_LOSS_TARGET}"
        );
    }

    #[test]
    fn keep_out_anchor_shapes_use_full_bed_coordinates() {
        let mut bed = test_bed(60.0, 60.0);
        bed.keep_out_zones = vec![KeepOutZone {
            left: 20.0,
            bottom: 15.0,
            right: 30.0,
            top: 25.0,
        }];

        let anchor_shapes = indexed_keep_out_shapes(&bed);
        let bounds = anchor_shapes[0].bounds;

        assert!(approx_eq(bounds.min().x, 20.0));
        assert!(approx_eq(bounds.min().y, 15.0));
        assert!(approx_eq(bounds.max().x, 30.0));
        assert!(approx_eq(bounds.max().y, 25.0));
    }

    #[test]
    fn candidate_generation_scales_linearly_with_anchor_count() {
        let placed = indexed_placed_shape_from_parts(
            &subdivided_rectangle(60.0, 40.0, 100),
            Placement {
                part_index: 0,
                x: 20.0,
                y: 20.0,
                rotation_degrees: 0,
            },
            0.0,
        )
        .unwrap();
        let candidate = subdivided_rectangle(10.0, 10.0, 1);
        let anchor_count = ring_anchors(&placed.footprint).len();

        let candidates =
            generate_candidates(&test_bed(150.0, 150.0), 0.0, &[placed], &candidate, 0.0, 0);

        assert_eq!(anchor_count, 400);
        assert!(
            candidates.len() <= anchor_count * 40 + 4,
            "generated {} candidates from {anchor_count} anchors",
            candidates.len()
        );
    }

    #[test]
    fn candidate_key_rejects_placements_that_cannot_improve_current_best() {
        let best = Placement {
            part_index: 0,
            x: 0.001,
            y: 0.001,
            rotation_degrees: 0,
        };
        let best_bounds = Rect::new(
            Coord { x: 0.001, y: 0.001 },
            Coord {
                x: 10.001,
                y: 10.001,
            },
        );
        let worse = Placement {
            part_index: 0,
            x: 3.0,
            y: 3.0,
            rotation_degrees: 0,
        };
        let worse_bounds = Rect::new(Coord { x: 3.0, y: 3.0 }, Coord { x: 13.0, y: 13.0 });

        assert!(!placement_can_improve_best(
            worse_bounds,
            worse,
            Some((best, best_bounds))
        ));
        assert!(placement_can_improve_best(worse_bounds, worse, None));
    }

    #[test]
    fn candidate_choice_reducer_prefers_lower_key_then_stable_index() {
        let lower_key = CandidateChoice {
            placement: Placement {
                part_index: 0,
                x: 2.0,
                y: 1.0,
                rotation_degrees: 0,
            },
            bounds: Rect::new(Coord { x: 2.0, y: 1.0 }, Coord { x: 12.0, y: 11.0 }),
            candidate_index: 2,
        };
        let higher_key = CandidateChoice {
            placement: Placement {
                part_index: 0,
                x: 4.0,
                y: 4.0,
                rotation_degrees: 0,
            },
            bounds: Rect::new(Coord { x: 4.0, y: 4.0 }, Coord { x: 14.0, y: 14.0 }),
            candidate_index: 1,
        };
        let same_key_later = CandidateChoice {
            candidate_index: 4,
            ..lower_key
        };

        assert_eq!(
            better_candidate_choice(lower_key, higher_key),
            lower_key,
            "placement key wins before generation index"
        );
        assert_eq!(
            better_candidate_choice(same_key_later, lower_key),
            lower_key,
            "generation index breaks exact key ties deterministically"
        );
    }

    #[test]
    fn area_capacity_gate_rejects_only_provably_full_plate() {
        let parts = vec![
            part_with_area("placed", 60.0),
            part_with_area("exact-fill", 40.0),
            part_with_area("too-much", 40.001),
        ];
        let plate = Plate {
            index: 1,
            placements: vec![Placement {
                part_index: 0,
                x: 0.0,
                y: 0.0,
                rotation_degrees: 0,
            }],
            utilization: 0.6,
        };
        let bed = test_bed(10.0, 10.0);

        assert!(plate_has_area_capacity(&plate, &parts, 1, &bed));
        assert!(!plate_has_area_capacity(&plate, &parts, 2, &bed));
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
        let profile = CandidateProfile::new(&candidate, 0, Some(1.0)).unwrap();
        let stamp = profile.stamp.as_ref().unwrap();

        assert!(cache.fast_reject(stamp, 5.0, 5.0));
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
        let profile = CandidateProfile::new(&candidate, 0, Some(1.0)).unwrap();
        let stamp = profile.stamp.as_ref().unwrap();

        assert!(!cache.fast_reject(stamp, 20.5, 0.0));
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

    #[test]
    fn dense_non_rectangular_pack_result_is_golden_and_exactly_feasible() {
        let parts = dense_non_rectangular_parts();
        let printer = PrinterProfile {
            name: "dense".to_owned(),
            bed: crate::BedSize { x: 80.0, y: 70.0 },
            bed_shape: crate::BedShape::Rectangle,
            constraints: Default::default(),
        };
        let instances = [0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 2];
        let spacing = 0.5;

        let optimized = nest_parts_with_progress_options(
            &printer,
            spacing,
            PlacementRotationStep::Ninety,
            &parts,
            &instances,
            &|_| {},
            NestOptions {
                occupancy_grid: true,
            },
        )
        .unwrap();
        let exact_path = nest_parts_with_progress_options(
            &printer,
            spacing,
            PlacementRotationStep::Ninety,
            &parts,
            &instances,
            &|_| {},
            NestOptions {
                occupancy_grid: false,
            },
        )
        .unwrap();

        assert_eq!(optimized, exact_path);
        assert_eq!(
            placement_snapshot(&optimized.plates),
            vec![
                vec![
                    "0:1.49875:1.24825:0",
                    "0:24.00000:1.24825:0",
                    "0:46.50125:1.24825:0",
                    "1:1.49875:23.74950:0",
                    "1:42.00000:23.74950:0",
                    "1:12.00000:30.25075:180",
                    "1:52.50125:30.25075:180",
                    "2:32.00000:51.74950:180",
                    "2:1.49875:52.75200:0",
                    "2:53.00250:52.75200:0",
                ],
                vec!["2:20.74950:27.00000:0", "2:39.25075:27.00000:180"],
            ],
        );
        assert_eq!(total_placements(&optimized.plates), instances.len());
        assert_exactly_feasible(&optimized.plates, &parts, &printer, spacing);
    }

    #[test]
    fn dense_pack_result_is_identical_across_rayon_worker_counts() {
        let single_thread = dense_pack_result_with_worker_count(1);
        let four_threads = dense_pack_result_with_worker_count(4);

        assert_eq!(single_thread, four_threads);
    }

    #[test]
    fn analytic_candidate_bounds_match_transformed_bounds() {
        let shape = MultiPolygon(vec![rectangle(2.0, 3.0, 10.0, 4.0)]);
        for angle_degrees in [0, 90, 180, 270] {
            let profile = CandidateProfile::new(&shape, angle_degrees, None).unwrap();
            let placement = Placement {
                part_index: 0,
                x: 7.25,
                y: 11.5,
                rotation_degrees: angle_degrees,
            };
            let transformed = transform(&shape, placement);
            let transformed_bounds = transformed.bounding_rect().unwrap();
            let analytic_bounds = profile.bounds_at(placement.x, placement.y);

            assert_close(analytic_bounds.min().x, transformed_bounds.min().x);
            assert_close(analytic_bounds.min().y, transformed_bounds.min().y);
            assert_close(analytic_bounds.max().x, transformed_bounds.max().x);
            assert_close(analytic_bounds.max().y, transformed_bounds.max().y);
        }
    }

    fn part_with_area(name: &str, area: f64) -> PackablePart {
        PackablePart {
            display_name: name.to_owned(),
            source: crate::PartSource::Path(format!("{name}.stl").into()),
            transform: crate::ModelTransform::default(),
            mesh: crate::Mesh { triangles: vec![] },
            footprint: crate::Footprint {
                occupied: MultiPolygon(vec![]),
                area,
                island_count: 0,
                canonical_fingerprint: name.to_owned(),
                simplification_tolerance: 0.0,
            },
        }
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

    fn dense_non_rectangular_parts() -> Vec<PackablePart> {
        vec![
            polygon_part(
                "frame",
                Polygon::new(
                    LineString::new(vec![
                        Coord { x: 0.0, y: 0.0 },
                        Coord { x: 22.0, y: 0.0 },
                        Coord { x: 22.0, y: 22.0 },
                        Coord { x: 0.0, y: 22.0 },
                        Coord { x: 0.0, y: 0.0 },
                    ]),
                    vec![LineString::new(vec![
                        Coord { x: 7.0, y: 7.0 },
                        Coord { x: 15.0, y: 7.0 },
                        Coord { x: 15.0, y: 15.0 },
                        Coord { x: 7.0, y: 15.0 },
                        Coord { x: 7.0, y: 7.0 },
                    ])],
                ),
            ),
            polygon_part(
                "pocket",
                Polygon::new(
                    LineString::new(vec![
                        Coord { x: 0.0, y: 0.0 },
                        Coord { x: 26.0, y: 0.0 },
                        Coord { x: 26.0, y: 6.0 },
                        Coord { x: 10.0, y: 6.0 },
                        Coord { x: 10.0, y: 16.0 },
                        Coord { x: 26.0, y: 16.0 },
                        Coord { x: 26.0, y: 22.0 },
                        Coord { x: 0.0, y: 22.0 },
                        Coord { x: 0.0, y: 0.0 },
                    ]),
                    vec![],
                ),
            ),
            polygon_part(
                "angled",
                Polygon::new(
                    LineString::new(vec![
                        Coord { x: 0.0, y: 0.0 },
                        Coord { x: 18.0, y: 0.0 },
                        Coord { x: 20.0, y: 5.0 },
                        Coord { x: 16.0, y: 13.0 },
                        Coord { x: 7.0, y: 16.0 },
                        Coord { x: 0.0, y: 10.0 },
                        Coord { x: 0.0, y: 0.0 },
                    ]),
                    vec![],
                ),
            ),
        ]
    }

    fn dense_pack_result_with_worker_count(worker_count: usize) -> NestResult {
        let parts = dense_non_rectangular_parts();
        let printer = PrinterProfile {
            name: "dense".to_owned(),
            bed: crate::BedSize { x: 80.0, y: 70.0 },
            bed_shape: crate::BedShape::Rectangle,
            constraints: Default::default(),
        };
        let instances = [0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 2];

        rayon::ThreadPoolBuilder::new()
            .num_threads(worker_count)
            .build()
            .unwrap()
            .install(|| {
                nest_parts_with_progress_options(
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
                .unwrap()
            })
    }

    fn polygon_part(name: &str, polygon: Polygon<f64>) -> PackablePart {
        let area = polygon.unsigned_area();
        test_part(name, MultiPolygon(vec![polygon]), area)
    }

    fn total_placements(plates: &[Plate]) -> usize {
        plates.iter().map(|plate| plate.placements.len()).sum()
    }

    fn assert_exactly_feasible(
        plates: &[Plate],
        parts: &[PackablePart],
        printer: &PrinterProfile,
        spacing: f64,
    ) {
        let bed = test_bed(printer.bed.x, printer.bed.y);
        for plate in plates {
            let mut placed: Vec<IndexedPlacedShape> = Vec::new();
            for placement in &plate.placements {
                let part = &parts[placement.part_index];
                let indexed = indexed_placed_shape(part, *placement).unwrap();
                assert!(
                    bounds_inside_bed_with_clearance(
                        &bed,
                        indexed.bounds,
                        required_bed_clearance(spacing, part.footprint.simplification_tolerance),
                    ),
                    "placement {placement:?} is outside the bed",
                );
                for existing in &placed {
                    let clearance = required_item_clearance(
                        spacing,
                        part.footprint.simplification_tolerance,
                        existing.simplification_tolerance,
                    );
                    assert!(
                        clear_of(&indexed.footprint, &existing.footprint, clearance),
                        "placement {placement:?} violates clearance",
                    );
                }
                placed.push(indexed);
            }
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

    fn placement_snapshot(plates: &[Plate]) -> Vec<Vec<String>> {
        plates
            .iter()
            .map(|plate| {
                plate
                    .placements
                    .iter()
                    .map(|placement| {
                        format!(
                            "{}:{:.5}:{:.5}:{}",
                            placement.part_index,
                            placement.x,
                            placement.y,
                            placement.rotation_degrees
                        )
                    })
                    .collect()
            })
            .collect()
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 0.000_001,
            "expected {actual} to be close to {expected}",
        );
    }

    fn subdivided_rectangle(
        width: f64,
        height: f64,
        segments_per_side: usize,
    ) -> MultiPolygon<f64> {
        let mut coords = Vec::new();
        for index in 0..segments_per_side {
            coords.push(Coord {
                x: width * index as f64 / segments_per_side as f64,
                y: 0.0,
            });
        }
        for index in 0..segments_per_side {
            coords.push(Coord {
                x: width,
                y: height * index as f64 / segments_per_side as f64,
            });
        }
        for index in (0..segments_per_side).rev() {
            coords.push(Coord {
                x: width * index as f64 / segments_per_side as f64,
                y: height,
            });
        }
        for index in (0..segments_per_side).rev() {
            coords.push(Coord {
                x: 0.0,
                y: height * index as f64 / segments_per_side as f64,
            });
        }
        coords.push(coords[0]);

        MultiPolygon(vec![Polygon::new(LineString::new(coords), vec![])])
    }
}
