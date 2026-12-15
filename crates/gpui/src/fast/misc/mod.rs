//! Small fixes to upstream behavior, each too small for a topic of its own.
//! One file per scenario.

pub(crate) mod drop_guard;
#[cfg(feature = "profiler")]
pub(crate) mod nested_task_timing;
pub(crate) mod reentrant_window;
pub(crate) mod system_power;
pub(crate) mod touch_fling;
