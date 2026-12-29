use crate::tool::{Tool, ToolError, stop_if_cancelled};
use std::num::NonZeroUsize;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;

#[derive(Debug)]
pub enum JobEvent {
    Started {
        job: usize,
    },
    Finished {
        job: usize,
        result: Result<PathBuf, ToolError>,
    },
}

pub fn run_jobs(
    tool: &dyn Tool,
    inputs: &[PathBuf],
    output_dir: Option<&Path>,
    workers: NonZeroUsize,
    cancel: &AtomicBool,
    report: &(dyn Fn(JobEvent) + Sync),
) {
    let next_job = AtomicUsize::new(0);
    let work = || {
        loop {
            let job = next_job.fetch_add(1, Ordering::Relaxed);
            let Some(input) = inputs.get(job) else { break };
            let result = stop_if_cancelled(cancel).and_then(|()| {
                report(JobEvent::Started { job });
                let own_folder = input.parent().unwrap_or(Path::new(""));
                run_contained(tool, input, output_dir.unwrap_or(own_folder), cancel)
            });
            report(JobEvent::Finished { job, result });
        }
    };
    thread::scope(|scope| {
        for _ in 0..workers.get().min(inputs.len()) {
            scope.spawn(work);
        }
    });
}

fn run_contained(
    tool: &dyn Tool,
    input: &Path,
    output_dir: &Path,
    cancel: &AtomicBool,
) -> Result<PathBuf, ToolError> {
    catch_unwind(AssertUnwindSafe(|| tool.run(input, output_dir, cancel)))
        .unwrap_or(Err(ToolError::Crashed))
}
