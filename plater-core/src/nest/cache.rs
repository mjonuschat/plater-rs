use crate::{PackablePart, Placement};

use super::{
    geometry::{Bed, IndexedPlacedShape, indexed_placed_shape},
    occupancy::OccupancyGridCache,
};

#[derive(Debug, Clone, Default)]
pub(super) struct PlateCache {
    pub(super) indexed_placed: Vec<IndexedPlacedShape>,
    pub(super) occupancy_grid: Option<OccupancyGridCache>,
}

impl PlateCache {
    pub(super) fn add_placement(
        &mut self,
        part: &PackablePart,
        placement: Placement,
    ) -> Result<(), crate::PackError> {
        let Some(indexed) = indexed_placed_shape(part, placement) else {
            return Err(crate::PackError::InternalPackingInvariant {
                message: format!(
                    "placement for part index {} has no indexable footprint",
                    placement.part_index
                ),
            });
        };
        if let Some(grid) = &mut self.occupancy_grid {
            grid.rasterize_placed(&indexed);
        }
        self.indexed_placed.push(indexed);
        Ok(())
    }

    pub(super) fn ensure_occupancy_grid(
        &mut self,
        bed: &Bed,
        spacing: f64,
        candidate_tolerance: f64,
        static_forbidden: &[IndexedPlacedShape],
    ) -> &OccupancyGridCache {
        if self.occupancy_grid.is_none() {
            let mut all_forbidden = static_forbidden.to_vec();
            all_forbidden.extend_from_slice(&self.indexed_placed);
            self.occupancy_grid = Some(OccupancyGridCache::from_placed(
                bed,
                spacing,
                candidate_tolerance,
                &all_forbidden,
            ));
        }
        self.occupancy_grid
            .as_ref()
            .expect("occupancy grid was just initialized")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use geo::MultiPolygon;

    use crate::{Footprint, Mesh, ModelTransform, PackablePart, PartSource, Placement};

    fn empty_part() -> PackablePart {
        PackablePart {
            display_name: "empty".to_owned(),
            source: PartSource::Path("empty.stl".into()),
            transform: ModelTransform::default(),
            mesh: Mesh {
                triangles: Vec::new(),
            },
            footprint: Footprint {
                occupied: MultiPolygon(Vec::new()),
                area: 0.0,
                island_count: 0,
                canonical_fingerprint: String::new(),
                simplification_tolerance: 0.0,
            },
        }
    }

    #[test]
    fn add_placement_rejects_unindexable_committed_geometry() {
        let mut cache = PlateCache::default();
        let error = cache
            .add_placement(
                &empty_part(),
                Placement {
                    part_index: 0,
                    x: 0.0,
                    y: 0.0,
                    rotation_degrees: 0,
                },
            )
            .unwrap_err();

        assert!(
            error
                .to_string()
                .contains("internal packing invariant failed")
        );
    }
}
