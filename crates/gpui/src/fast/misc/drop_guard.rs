//! Polyfill for `std::mem::DropGuard` (stabilized in Rust 1.100) so `gpui` builds on Rust 1.98/1.99.

use std::mem::ManuallyDrop;
use std::ops::{Deref, DerefMut};

pub(crate) struct DropGuard<T, F: FnOnce(T)> {
    value: ManuallyDrop<T>,
    f: ManuallyDrop<F>,
}

impl<T, F: FnOnce(T)> DropGuard<T, F> {
    pub(crate) fn new(value: T, f: F) -> Self {
        Self {
            value: ManuallyDrop::new(value),
            f: ManuallyDrop::new(f),
        }
    }
}

impl<T, F: FnOnce(T)> Deref for DropGuard<T, F> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T, F: FnOnce(T)> DerefMut for DropGuard<T, F> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.value
    }
}

impl<T, F: FnOnce(T)> Drop for DropGuard<T, F> {
    fn drop(&mut self) {
        // SAFETY: Both fields are initialized in `new` and taken once here.
        let value = unsafe { ManuallyDrop::take(&mut self.value) };
        let f = unsafe { ManuallyDrop::take(&mut self.f) };
        f(value);
    }
}
