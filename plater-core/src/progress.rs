/// Core packing progress events emitted during a normal pack run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackProgress {
    /// One unique STL has been loaded and converted to a footprint.
    PartPrepared {
        current: usize,
        total: usize,
        display_name: String,
    },
    /// All instances have been expanded and nesting is about to start.
    PackingStarted { instance_count: usize },
    /// One expanded part instance is about to be placed.
    PlacementStarted {
        current: usize,
        total: usize,
        display_name: String,
    },
}
