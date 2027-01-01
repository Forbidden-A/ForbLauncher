//! Locks, and telling the window when something changed.

use std::sync::{Mutex, MutexGuard, PoisonError, atomic::Ordering};

use crate::forb::InnerForb;

/// Locks `mutex`, even if something panicked while it had the lock.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl InnerForb {
    /// Changes something that the frontend shows, then wakes everyone in `wait_for_change`.
    pub(crate) fn change<T, R>(&self, shown: &Mutex<T>, change: impl FnOnce(&mut T) -> R) -> R {
        let mut shown = lock(shown);
        let result = change(&mut shown);
        self.change_counter.fetch_add(1, Ordering::SeqCst);
        drop(shown);
        self.change_event.notify(usize::MAX);
        result
    }
}
