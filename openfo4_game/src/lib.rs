use std::sync::Arc;

use openfo4_tasks::TaskPool;

pub mod assets;
pub mod cell;
pub mod components;
pub mod config;
pub mod events;
pub mod loader;
pub mod render;
pub mod save;
pub mod shared;
pub mod state;
pub mod systems;

mod interval;
mod time;

#[derive(Clone, Debug)]
pub struct TaskPoolSet {
    /// The pool used for synchronous work, i.e. work that needs to complete immediately.
    ///
    /// This usually only includes work that needs to complete for the frame to continue.
    pub compute: Arc<TaskPool>,
    /// The pool used for asynchronous operations and load requests.
    ///
    /// This is used for all work that does not block the current frame.
    pub deferred: Arc<TaskPool>,
}

impl TaskPoolSet {
    pub fn new_with_threads(num_compute_threads: usize, num_loading_threads: usize) -> Self {
        let compute = Arc::new(TaskPool::new(num_compute_threads));
        let deferred = Arc::new(TaskPool::new(num_loading_threads));
        Self { compute, deferred }
    }

    pub fn new_single_threaded() -> Self {
        Self::new_with_threads(1, 1)
    }
}
