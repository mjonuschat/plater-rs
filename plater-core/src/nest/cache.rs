use crate::{PackablePart, Placement};

use super::{
    geometry::{Bed, IndexedPlacedShape, indexed_placed_shape},
    occupancy::OccupancyGridCache,
};

#[derive(Debug, Clone, Default)]
pub(super) struct PlateCache {
    pub(super) indexed_placed: Vec<IndexedPlacedShape>,
    pub(super) occupancy_grids: Vec<OccupancyGridCache>,
}

impl PlateCache {
    pub(super) fn add_placement(&mut self, part: &PackablePart, placement: Placement) {
        let Some(indexed) = indexed_placed_shape(part, placement) else {
            return;
        };
        for grid in &mut self.occupancy_grids {
            grid.rasterize_placed(&indexed);
        }
        self.indexed_placed.push(indexed);
    }

    pub(super) fn ensure_occupancy_grid(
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
