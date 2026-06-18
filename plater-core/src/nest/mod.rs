use std::cmp::Ordering;

use crate::{PackError, PackProgress, PackablePart, PlacementRotationStep, Plate, PrinterProfile};

mod cache;
mod candidates;
mod centering;
mod geometry;
mod occupancy;

use cache::PlateCache;
use candidates::{DEFAULT_NEST_OPTIONS, NestOptions, PlacementSearch, best_placement_on_plate};
use centering::center_plates;
use geometry::{Bed, plate_has_area_capacity, utilization};

#[cfg(test)]
use geometry::{
    IndexedPlacedShape, bounds_inside_bed_with_clearance, clear_of, indexed_placed_shape,
    required_bed_clearance, required_item_clearance,
};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NestResult {
    pub(crate) plates: Vec<Plate>,
    pub(crate) warnings: Vec<crate::PackWarning>,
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
            plate_caches[plate_index - 1].add_placement(&parts[part_index], placement)?;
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
        plate_cache.add_placement(&parts[part_index], placement)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BedShape, UsableRect};
    use geo::{Area, Coord, LineString, MultiPolygon, Polygon};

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
}
