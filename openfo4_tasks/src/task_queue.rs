use core::fmt;
use std::cell::UnsafeCell;
use std::fmt::{Debug, Formatter};
use std::future::Future;
use std::mem::ManuallyDrop;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};

use atomic_waker::AtomicWaker;
use crossbeam_queue::SegQueue;
use futures_core::Stream;
use futures_lite::FutureExt;
use futures_util::stream::{FuturesUnordered, StreamExt};
use openfo4_common::collections::slab::Slab;
use openfo4_common::define_slab_key;

use crate::arc_waker::create_waker_non_static;
use crate::Task;

#[derive(Debug)]
pub struct TaskQueue<T> {
    tasks: FuturesUnordered<Task<T>>,
}

impl<T> TaskQueue<T> {
    pub fn new() -> Self {
        Self {
            tasks: FuturesUnordered::new(),
        }
    }

    pub fn push(&mut self, task: Task<T>) {
        self.tasks.push(task);
    }

    pub fn pop(&mut self) -> Option<T> {
        let mut cx = Context::from_waker(Waker::noop());

        match self.tasks.next().poll(&mut cx) {
            Poll::Ready(Some(v)) => Some(v),
            Poll::Ready(None) => None,
            Poll::Pending => None,
        }
    }
}

impl<T> Default for TaskQueue<T> {
    fn default() -> Self {
        Self::new()
    }
}

define_slab_key! {
    /// The unique identifier for a future in a [`FuturePool`].
    pub struct TaskId: usize;
}

/// A dynamic pool of futures that may complete in any order.
///
/// This structure behaves simiarly to [`FuturesUnordered`], but additionally supports dynamic
/// removal of futures.
pub struct FuturePool<F> {
    tasks: Slab<TaskId, Arc<TaskState<F>>>,
    /// Queue of futures that are ready to be polled.
    ready: Arc<SegQueue<Arc<TaskState<F>>>>,
    waker: Arc<AtomicWaker>,
}

impl<F> FuturePool<F> {
    /// Creates a new, empty `FuturePool`.
    pub fn new() -> Self {
        Self {
            tasks: Slab::new(),
            ready: Arc::default(),
            waker: Arc::default(),
        }
    }
}

impl<F> FuturePool<F>
where
    F: Future,
{
    /// Inserts a new future into the pool.
    ///
    /// The inserted future will not be polled until [`poll_next`] is called.
    ///
    /// [`poll_next`]: Self::poll_next
    pub fn insert(&mut self, future: F) -> TaskId {
        let id = self.tasks.next_key();

        let state = Arc::new(TaskState {
            id,
            future: UnsafeCell::new(ManuallyDrop::new(future)),
            cancelled: AtomicBool::new(false),
            queue: self.ready.clone(),
            waker: self.waker.clone(),
        });

        self.ready.push(state.clone());

        self.tasks.insert(state)
    }

    /// Cancels and removes future from the pool.
    ///
    /// Once removed the [`TaskId`] is available for new future again.
    pub fn remove(&mut self, id: TaskId) {
        let Some(state) = self.tasks.remove(id) else {
            return;
        };

        state.cancelled.store(true, Ordering::Release);

        // SAFETY:
        // - Only the thread with access to the `FuturePool` is allowed
        //   to touch the future.
        // - All futures in the task slab are initialized.
        unsafe {
            ManuallyDrop::drop(state.future.as_mut_unchecked());
        }
    }

    /// Polls the next future and returns the output if it has completed.
    ///
    /// Calling this function will leave the waker since the last call to [`poll_next`] intact.
    ///
    /// [`poll_next`]: Self::poll_next
    pub fn try_poll(&mut self) -> Option<(TaskId, F::Output)> {
        // Pass `None` instead of a noop waker to keep the current waker intact.
        match self.poll_inner(None) {
            Poll::Pending => None,
            Poll::Ready(value) => value,
        }
    }

    fn poll_inner(&mut self, waker: Option<&Waker>) -> Poll<Option<(TaskId, F::Output)>> {
        if self.tasks.is_empty() {
            return Poll::Ready(None);
        }

        if let Some(waker) = waker {
            self.waker.register(waker);
        }

        while let Some(task) = self.ready.pop() {
            // We write this value on the curent thread, so there
            // are no thread interleavings to consider here.
            if task.cancelled.load(Ordering::Relaxed) {
                continue;
            }

            let waker = task.clone().make_waker();
            let mut cx = Context::from_waker(&waker);

            // SAFETY:
            // - Only the thread with access to the `FuturePool` is allowed
            //   to touch the future.
            // - All futures in the task slab are initialized.
            // - The future is wrapped in an `Arc`, meaning the memory location
            //   will not change. We will never exchange the value of the future.
            //   This effectively makes the future pinned.
            let future = unsafe { task.future.as_mut_unchecked() };
            let future = unsafe { Pin::new_unchecked(&mut **future) };

            if let Poll::Ready(value) = future.poll(&mut cx) {
                self.tasks.remove(task.id);

                // SAFETY:
                // - Only the thread with access to the `FuturePool` is allowed
                //   to touch the future.
                // - All futures in the task slab are initialized.
                unsafe {
                    let mut future = task.future.as_mut_unchecked();
                    ManuallyDrop::drop(&mut future);
                }

                return Poll::Ready(Some((task.id, value)));
            }
        }

        Poll::Pending
    }
}

impl<F> Stream for FuturePool<F>
where
    F: Future,
{
    type Item = (TaskId, F::Output);

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.poll_inner(Some(cx.waker()))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.tasks.len(), Some(self.tasks.len()))
    }
}

impl<F> Drop for FuturePool<F> {
    fn drop(&mut self) {
        for (_, task) in self.tasks.iter_mut() {
            // SAFETY:
            // - Only the thread with access to the `FuturePool` is allowed
            //   to touch the future.
            // - All futures in the task slab are initialized.
            unsafe {
                ManuallyDrop::drop(task.future.as_mut_unchecked());
            }
        }
    }
}

impl<F> Debug for FuturePool<F>
where
    F: Debug,
{
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let mut map = f.debug_map();
        for (id, task) in &self.tasks {
            // SAFETY:
            // - Only the thread with access to the `FuturePool` is allowed
            //   to touch the future.
            // - All futures in the task slab are initialized.
            let future = unsafe { task.future.as_ref_unchecked() };

            map.entry(&id, future);
        }

        map.finish()
    }
}

impl<F> Default for FuturePool<F> {
    fn default() -> Self {
        Self::new()
    }
}

impl<F> Extend<F> for FuturePool<F>
where
    F: Future,
{
    fn extend<I>(&mut self, iter: I)
    where
        I: IntoIterator<Item = F>,
    {
        for future in iter {
            self.insert(future);
        }
    }
}

impl<F> FromIterator<F> for FuturePool<F>
where
    F: Future,
{
    fn from_iter<I>(iter: I) -> Self
    where
        I: IntoIterator<Item = F>,
    {
        let mut pool = Self::new();
        pool.extend(iter);
        pool
    }
}

// We need to allocate some state for our waker which might outlive the `FuturePool`.
// We also need to allocate our future `F` so that we can pin it, without affecting
// the other futures.
// To reduce allocations we combine both allocations into one, but each part of the
// allocations is used by different threads.
struct TaskState<F> {
    /// The ID of the task.
    id: TaskId,
    /// The future to poll. Only accessed by the thread that owns the [`FuturePool`]. The
    /// [`FuturePool`] must drop it once done, therefore no `Send + Sync` requirements.
    ///
    /// There is no `'static` requirement on the future, even thought the allocation
    /// may outlive `F`. The [`FuturePool`] must ensure that this holds.
    future: UnsafeCell<ManuallyDrop<F>>,
    cancelled: AtomicBool,
    queue: Arc<SegQueue<Arc<Self>>>,
    waker: Arc<AtomicWaker>,
}

impl<F> TaskState<F> {
    fn make_waker(self: Arc<Self>) -> Waker {
        // SAFETY: `F` is the only non-static type and manually dropped by the `FuturePool`
        // when the `FuturePool` itself is dropped.
        // `F` is never accessed from the `Wake` implementation.
        unsafe { create_waker_non_static(self) }
    }
}

unsafe impl<F> Send for TaskState<F> {}
unsafe impl<F> Sync for TaskState<F> {}

impl<F> Wake for TaskState<F> {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        // Cancellation is best-effect only.
        if !self.cancelled.load(Ordering::Acquire) {
            self.queue.push(self.clone());
            self.waker.wake();
        }
    }
}

#[cfg(test)]
mod tests {
    use event_listener::Event;
    use futures_lite::future::block_on;
    use futures_lite::StreamExt;

    use crate::task_queue::FuturePool;

    async fn count_to(n: usize, event: &Event) {
        for _ in 0..n {
            event.listen().await;
        }
    }

    #[test]
    fn future_pool() {
        let event = Event::new();
        let mut pool = FuturePool::new();

        let t0 = pool.insert(count_to(2, &event));
        let t1 = pool.insert(count_to(1, &event));

        assert_eq!(pool.try_poll(), None);

        event.notify(event.total_listeners());
        assert_eq!(block_on(pool.next()), Some((t1, ())));

        event.notify(event.total_listeners());
        assert_eq!(block_on(pool.next()), Some((t0, ())));

        assert_eq!(block_on(pool.next()), None);
    }

    #[test]
    fn future_pool_try_pool() {
        let event = Event::new();
        let mut pool = FuturePool::new();

        let t0 = pool.insert(count_to(4, &event));
        let t1 = pool.insert(count_to(1, &event));
        let t2 = pool.insert(count_to(2, &event));

        assert_eq!(pool.try_poll(), None);

        event.notify(event.total_listeners());
        assert_eq!(pool.try_poll(), Some((t1, ())));
        assert_eq!(pool.try_poll(), None);

        event.notify(event.total_listeners());
        assert_eq!(pool.try_poll(), Some((t2, ())));
        assert_eq!(pool.try_poll(), None);

        event.notify(event.total_listeners());
        assert_eq!(pool.try_poll(), None);

        event.notify(event.total_listeners());
        assert_eq!(pool.try_poll(), Some((t0, ())));
        assert_eq!(pool.try_poll(), None);
    }
}
