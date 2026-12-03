use std::future::Future;
use std::marker::PhantomData;

use crossbeam_queue::SegQueue;

use crate::{Task, TaskPool};

impl TaskPool {
    /// Enters a new scope for spawning tasks.
    ///
    /// This function will block until all spawned tasks are completed.
    pub fn scope<'env, F, T>(&self, f: F) -> T
    where
        F: for<'scope> FnOnce(&Scope<'scope, 'env>) -> T,
    {
        let scope = Scope {
            pool: self,
            tasks: SegQueue::new(),
            scope: PhantomData,
            env: PhantomData,
        };

        f(&scope)
    }
}

/// A scope for spawning tasks.
pub struct Scope<'scope, 'env: 'scope> {
    pool: &'scope TaskPool,
    tasks: SegQueue<Task<()>>,
    // Make `Scope` invariant over 'scope and 'env.
    // See `std::thread::Scope` for details.
    /// ```compile_fail
    /// use crate::{TaskPool};
    /// fn x(pool: &TaskPool) {
    ///     pool.scope(|s| {
    ///         s.spawn(async move {
    ///             s.spawn(async move {});
    ///         });
    ///     });
    /// }
    /// ```
    scope: PhantomData<&'scope mut &'scope ()>,
    env: PhantomData<&'env mut &'env ()>,
}

impl<'scope, 'env> Scope<'scope, 'env> {
    /// Spawns a new future on the [`TaskPool`].
    pub fn spawn<F>(&self, future: F)
    where
        F: Future + Send + 'scope,
        F::Output: Send + 'scope,
    {
        let task = unsafe {
            self.pool.spawn_unchecked(async move {
                future.await;
            })
        };

        self.tasks.push(task);
    }
}

impl<'scope, 'env> Drop for Scope<'scope, 'env> {
    fn drop(&mut self) {
        while let Some(task) = self.tasks.pop() {
            self.pool.block_on(task);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::TaskPool;

    #[test]
    fn spawn_scoped() {
        let pool = TaskPool::new(2);

        let msg = String::from("Hello World");
        pool.scope(|s| {
            s.spawn(async {
                println!("{}", msg);
            });

            s.spawn(async {
                println!("{}", msg);
            });
        });
    }
}
