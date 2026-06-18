use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Instant,
};

use anyhow::{Context, Result};
use plater_core::{PackProgress, PackResult, PrinterProfile};
use rayon::{ThreadPool, ThreadPoolBuilder};

use crate::config::ResolvedSetConfig;
use crate::errors;
use crate::progress::CliProgressEvent;

use super::discovery::DiscoveredSet;
use super::emit_progress;

#[derive(Debug)]
pub(super) struct PackedSet {
    pub(super) index: usize,
    pub(super) set: ResolvedSetConfig,
    pub(super) printer: PrinterProfile,
    pub(super) result: PackResult,
    pub(super) elapsed_seconds: f64,
}

#[derive(Debug)]
pub(super) enum SetOutcome {
    Success(PackedSet),
    Failed(FailedSet),
}

#[derive(Debug)]
pub(super) struct FailedSet {
    pub(super) index: usize,
    pub(super) set: ResolvedSetConfig,
    pub(super) kind: errors::ExitKind,
    pub(super) message: String,
}

pub(super) fn build_packing_pool(threads: Option<usize>) -> Result<ThreadPool> {
    let mut builder = ThreadPoolBuilder::new();
    if let Some(count) = threads {
        builder = builder.num_threads(count);
    }
    builder
        .build()
        .context("could not initialize packing worker pool")
}

pub(super) fn pack_discovered_sets(
    discovered: Vec<DiscoveredSet>,
    merged: &crate::config::ResolvedConfig,
    concurrency: usize,
    quiet: bool,
) -> Result<Vec<PackedSet>> {
    if concurrency == 1 || discovered.len() <= 1 {
        return discovered
            .into_iter()
            .map(|set| pack_one_set(merged, set, quiet))
            .collect();
    }

    pack_discovered_sets_parallel(discovered, merged, concurrency, quiet)
}

pub(super) fn pack_discovered_sets_parallel(
    discovered: Vec<DiscoveredSet>,
    merged: &crate::config::ResolvedConfig,
    concurrency: usize,
    quiet: bool,
) -> Result<Vec<PackedSet>> {
    let worker_count = concurrency.min(discovered.len());
    // We cap sets in flight independently from the Rayon pool size. A plain
    // into_par_iter would let every selected set compete with nested candidate
    // search; this queue keeps set-level concurrency bounded while candidate
    // evaluation can still use the shared pool.
    let queue = Arc::new(Mutex::new(
        discovered.into_iter().collect::<VecDeque<DiscoveredSet>>(),
    ));
    let results = Arc::new(Mutex::new(Vec::new()));

    rayon::scope(|scope| {
        for _ in 0..worker_count {
            let queue = Arc::clone(&queue);
            let results = Arc::clone(&results);
            scope.spawn(move |_| {
                loop {
                    let next = queue.lock().unwrap().pop_front();
                    let Some(discovered_set) = next else {
                        break;
                    };
                    let index = discovered_set.index;
                    let result = pack_one_set(merged, discovered_set, quiet);
                    results.lock().unwrap().push((index, result));
                }
            });
        }
    });

    let results = Arc::try_unwrap(results)
        .expect("all worker result handles should be dropped")
        .into_inner()
        .expect("worker result mutex should not be poisoned");
    order_parallel_results(results)
}

pub(super) fn pack_discovered_sets_best_effort(
    discovered: Vec<DiscoveredSet>,
    merged: &crate::config::ResolvedConfig,
    concurrency: usize,
    quiet: bool,
) -> Vec<SetOutcome> {
    if concurrency == 1 || discovered.len() <= 1 {
        let mut outcomes = discovered
            .into_iter()
            .map(|set| pack_discovered_set_best_effort(merged, set, quiet))
            .collect::<Vec<_>>();
        outcomes.sort_by_key(outcome_index);
        return outcomes;
    }

    pack_discovered_sets_best_effort_parallel(discovered, merged, concurrency, quiet)
}

pub(super) fn pack_discovered_sets_best_effort_parallel(
    discovered: Vec<DiscoveredSet>,
    merged: &crate::config::ResolvedConfig,
    concurrency: usize,
    quiet: bool,
) -> Vec<SetOutcome> {
    let worker_count = concurrency.min(discovered.len());
    // We cap sets in flight independently from the Rayon pool size. A plain
    // into_par_iter would let every selected set compete with nested candidate
    // search; this queue keeps set-level concurrency bounded while candidate
    // evaluation can still use the shared pool.
    let queue = Arc::new(Mutex::new(
        discovered.into_iter().collect::<VecDeque<DiscoveredSet>>(),
    ));
    let outcomes = Arc::new(Mutex::new(Vec::new()));

    rayon::scope(|scope| {
        for _ in 0..worker_count {
            let queue = Arc::clone(&queue);
            let outcomes = Arc::clone(&outcomes);
            scope.spawn(move |_| {
                loop {
                    let next = queue.lock().unwrap().pop_front();
                    let Some(discovered_set) = next else {
                        break;
                    };
                    let outcome = pack_discovered_set_best_effort(merged, discovered_set, quiet);
                    outcomes.lock().unwrap().push(outcome);
                }
            });
        }
    });

    let mut outcomes = Arc::try_unwrap(outcomes)
        .expect("all worker outcome handles should be dropped")
        .into_inner()
        .expect("worker outcome mutex should not be poisoned");
    outcomes.sort_by_key(outcome_index);
    outcomes
}

pub(super) fn pack_discovered_set_best_effort(
    merged: &crate::config::ResolvedConfig,
    discovered_set: DiscoveredSet,
    quiet: bool,
) -> SetOutcome {
    let index = discovered_set.index;
    let set = discovered_set.set.clone();
    match pack_one_set(merged, discovered_set, quiet) {
        Ok(packed) => SetOutcome::Success(packed),
        Err(error) => SetOutcome::Failed(FailedSet {
            index,
            set,
            kind: errors::ExitKind::Packing,
            message: format!("{error:#}"),
        }),
    }
}

pub(super) fn pack_one_set(
    merged: &crate::config::ResolvedConfig,
    discovered_set: DiscoveredSet,
    quiet: bool,
) -> Result<PackedSet> {
    let set = discovered_set.set;
    let parts = discovered_set.parts;
    let printer_config = &merged.printers[&set.printer];
    let printer = printer_config
        .to_profile(&set.printer)
        .with_context(|| format!("invalid printer profile {}", set.printer))?;
    let set_started = Instant::now();
    let file_count = parts.len();
    let instance_count = parts.iter().map(|part| part.quantity).sum::<usize>();
    emit_progress(
        quiet,
        CliProgressEvent::SetStarted {
            set_name: &set.name,
            file_count,
            instance_count,
        },
    )?;

    let request = plater_core::PackRequest {
        set_name: set.name.clone(),
        printer: printer.clone(),
        spacing: merged.defaults.spacing,
        rotation_step: merged.defaults.placement_rotation_step_degrees.into(),
        parts,
    };

    let result = plater_core::pack_with_progress(request, &|event| match event {
        PackProgress::PartPrepared {
            current,
            total,
            display_name,
        } => {
            let _ = emit_progress(
                quiet,
                CliProgressEvent::PartPrepared {
                    set_name: &set.name,
                    current,
                    total,
                    display_name: &display_name,
                },
            );
        }
        PackProgress::PackingStarted { instance_count } => {
            let _ = emit_progress(
                quiet,
                CliProgressEvent::PackingStarted {
                    set_name: &set.name,
                    instance_count,
                },
            );
        }
        PackProgress::PlacementStarted {
            current,
            total,
            display_name,
        } => {
            let _ = emit_progress(
                quiet,
                CliProgressEvent::PlacementStarted {
                    set_name: &set.name,
                    current,
                    total,
                    display_name: &display_name,
                },
            );
        }
    })
    .with_context(|| format!("failed to pack set {}", set.name))?;

    Ok(PackedSet {
        index: discovered_set.index,
        set,
        printer,
        result,
        elapsed_seconds: set_started.elapsed().as_secs_f64(),
    })
}

pub(super) fn order_parallel_results<T>(mut results: Vec<(usize, Result<T>)>) -> Result<Vec<T>> {
    results.sort_by_key(|(index, _)| *index);

    let mut ordered = Vec::with_capacity(results.len());
    for (_, result) in results {
        ordered.push(result?);
    }

    Ok(ordered)
}

pub(super) fn outcome_index(outcome: &SetOutcome) -> usize {
    match outcome {
        SetOutcome::Success(packed) => packed.index,
        SetOutcome::Failed(failed) => failed.index,
    }
}

pub(super) fn final_failure_kind(failures: &[&FailedSet]) -> errors::ExitKind {
    if failures
        .iter()
        .any(|failure| failure.kind == errors::ExitKind::Output)
    {
        errors::ExitKind::Output
    } else if failures
        .iter()
        .any(|failure| failure.kind == errors::ExitKind::Usage)
    {
        errors::ExitKind::Usage
    } else if failures
        .iter()
        .any(|failure| failure.kind == errors::ExitKind::Packing)
    {
        errors::ExitKind::Packing
    } else {
        errors::ExitKind::Environment
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_results_report_lowest_index_error() {
        let results = vec![
            (1, Ok("later")),
            (0, Err(anyhow::anyhow!("first failure"))),
            (2, Err(anyhow::anyhow!("second failure"))),
        ];

        let error = order_parallel_results(results).unwrap_err();

        assert!(error.to_string().contains("first failure"));
    }

    #[test]
    fn ordered_results_return_values_by_index() {
        let results = vec![(2, Ok("third")), (0, Ok("first")), (1, Ok("second"))];

        let ordered = order_parallel_results(results).unwrap();

        assert_eq!(ordered, vec!["first", "second", "third"]);
    }
}
