// SPDX-License-Identifier: BSD-3-Clause
//! Process-wide switches of the compiled tier of the embedding, for a shell:
//! whether instances use it at all, and whether each instance reports what it
//! did with its functions when it goes away.

use crate::wasm_compiler::FunctionReport;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

/// Bit 0 stands for `useBBQJIT=false`, bit 1 for `useOMGJIT=false`.
static DISABLED: AtomicU8 = AtomicU8::new(0);
static ALL: AtomicBool = AtomicBool::new(false);
static SINK: OnceLock<Sink> = OnceLock::new();
static INSTANCES: AtomicU64 = AtomicU64::new(0);

/// Takes one function of one instance; instances are numbered from 1 in the
/// order they are made, over all threads.
pub type Sink = fn(instance: u64, function: &FunctionReport);

/// Applies the reference's `useBBQJIT` or `useOMGJIT` option, and says whether
/// `name` is one of them. Our one compiled tier stands for both, so it is off
/// only when both are, which is when the reference only interprets.
pub fn set_option(name: &str, enabled: bool) -> bool {
    let bit = match name {
        "useBBQJIT" => 1,
        "useOMGJIT" => 2,
        _ => return false,
    };
    if enabled {
        DISABLED.fetch_and(!bit, Ordering::Relaxed);
    } else {
        DISABLED.fetch_or(bit, Ordering::Relaxed);
    }
    true
}

/// Whether instances made from here on may compile.
pub fn compiled_tier() -> bool {
    DISABLED.load(Ordering::Relaxed) != 3
}

/// Compiles hot functions even where the dispatcher would do most of their
/// work, which the tier otherwise refuses because it is slower. For testing.
pub fn compile_all() {
    ALL.store(true, Ordering::Relaxed);
}

#[cfg(test)]
thread_local! {
    /// [`compile_all`], for this thread's instances only.
    pub(crate) static ALL_HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn compiles_all() -> bool {
    #[cfg(test)]
    if ALL_HERE.get() {
        return true;
    }
    ALL.load(Ordering::Relaxed)
}

/// Gives `sink` every function of each instance that goes away from here on,
/// on the thread it goes away on. Nothing is kept, so a report is never cut
/// short. The first sink stays.
pub fn report_to(sink: Sink) {
    let _ = SINK.set(sink);
}

pub(crate) fn next_instance() -> u64 {
    INSTANCES.fetch_add(1, Ordering::Relaxed) + 1
}

pub(crate) fn record(number: u64, instance: &crate::wasm_exec::Instance) {
    if let Some(sink) = SINK.get() {
        for function in instance.b3_reports() {
            sink(number, &function);
        }
    }
}
