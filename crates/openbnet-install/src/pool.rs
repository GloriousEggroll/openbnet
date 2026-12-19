// SPDX-License-Identifier: GPL-3.0-or-later
//! Doing many things at once, until one fails or the job is stopped.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::thread;

use crate::Error;
use crate::progress::Counters;

/// Connections for many small files.
pub const SMALL: usize = 16;
/// Connections for the game's data.
pub const LARGE: usize = 8;

/// `work` for each of `items`, with the results in the same order.
pub fn map<I: Sync, O: Send>(
    items: &[I],
    threads: usize,
    counters: &Counters,
    work: impl Fn(&I) -> Result<O, Error> + Sync,
) -> Result<Vec<O>, Error> {
    let results = Mutex::new(Vec::with_capacity(items.len()));
    let numbers = (0..items.len()).collect();
    run(numbers, threads, counters, |number, _| {
        let result = work(&items[number])?;
        lock(&results).push((number, result));
        Ok(())
    })?;
    let mut results = results.into_inner().unwrap_or_else(|held| held.into_inner());
    results.sort_by_key(|(number, _)| *number);
    Ok(results.into_iter().map(|(_, result)| result).collect())
}

/// Tasks that may add further tasks, which go first.
pub fn run<I: Send>(
    tasks: VecDeque<I>,
    threads: usize,
    counters: &Counters,
    work: impl Fn(I, &Queue<I>) -> Result<(), Error> + Sync,
) -> Result<(), Error> {
    let left = tasks.len();
    let queue = Queue {
        state: Mutex::new(Tasks { waiting: tasks, left, failed: None }),
        changed: Condvar::new(),
    };
    thread::scope(|scope| {
        for _ in 0..threads.min(left) {
            scope.spawn(|| {
                // Tells the others, also if `work` panics.
                let _leave = Leave(&queue);
                while let Some(task) = queue.next(counters) {
                    let result = work(task, &queue);
                    queue.finish(result);
                }
            });
        }
    });
    let state = queue.state.into_inner().unwrap_or_else(|held| held.into_inner());
    match state.failed {
        Some(error) => Err(error),
        None if counters.is_stopped() => Err(Error::Stopped),
        None => Ok(()),
    }
}

pub struct Queue<I> {
    state: Mutex<Tasks<I>>,
    changed: Condvar,
}

struct Tasks<I> {
    waiting: VecDeque<I>,
    /// Waiting or being worked on.
    left: usize,
    failed: Option<Error>,
}

impl<I> Queue<I> {
    pub fn add(&self, tasks: impl IntoIterator<Item = I>) {
        let mut state = lock(&self.state);
        for task in tasks {
            state.waiting.push_front(task);
            state.left += 1;
        }
        self.changed.notify_all();
    }

    fn next(&self, counters: &Counters) -> Option<I> {
        let mut state = lock(&self.state);
        loop {
            if state.left == 0 || state.failed.is_some() || counters.is_stopped() {
                return None;
            }
            if let Some(task) = state.waiting.pop_front() {
                return Some(task);
            }
            state = self.changed.wait(state).unwrap_or_else(|held| held.into_inner());
        }
    }

    fn finish(&self, result: Result<(), Error>) {
        let mut state = lock(&self.state);
        state.left -= 1;
        if let Err(error) = result {
            state.failed.get_or_insert(error);
        }
        self.changed.notify_all();
    }
}

struct Leave<'a, I>(&'a Queue<I>);

impl<I> Drop for Leave<'_, I> {
    fn drop(&mut self) {
        if thread::panicking() {
            lock(&self.0.state).failed.get_or_insert(Error::Incomplete);
        }
        self.0.changed.notify_all();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|held| held.into_inner())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn results_keep_their_order() {
        let items: Vec<usize> = (0..500).collect();
        let doubled = map(&items, 8, &Counters::new(), |item| Ok(item * 2)).unwrap();
        assert!(doubled.iter().enumerate().all(|(index, value)| *value == index * 2));
    }

    #[test]
    fn tasks_can_add_tasks() {
        let done = AtomicUsize::new(0);
        run(VecDeque::from([4usize]), 4, &Counters::new(), |depth, queue| {
            done.fetch_add(1, Ordering::Relaxed);
            queue.add((0..depth).map(|_| depth - 1));
            Ok(())
        })
        .unwrap();
        // 1 + 4 + 4·3 + 4·3·2 + 4·3·2·1
        assert_eq!(done.into_inner(), 65);
    }

    #[test]
    fn a_failure_or_a_stop_ends_it() {
        let counters = Counters::new();
        let items = [1, 2, 3];
        let failed = map(&items, 2, &counters, |_| Err::<(), _>(Error::Incomplete));
        assert!(matches!(failed, Err(Error::Incomplete)));
        counters.stop();
        assert!(matches!(map(&items, 2, &counters, |_| Ok(())), Err(Error::Stopped)));
    }
}
