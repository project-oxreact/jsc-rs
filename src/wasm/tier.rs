// SPDX-License-Identifier: BSD-3-Clause
//! Process-wide switches of the compiled tier of the embedding, for a shell:
//! whether instances use it at all, and whether each instance reports what it
//! did with its functions when it goes away.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

/// Bit 0 stands for `useBBQJIT=false`, bit 1 for `useOMGJIT=false`.
static DISABLED: AtomicU8 = AtomicU8::new(0);
static REPORTING: AtomicBool = AtomicBool::new(false);
static ALL: AtomicBool = AtomicBool::new(false);

thread_local! {
    static REPORTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// The most report lines kept.
const MAX_LINES: usize = 4096;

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

/// Keeps a report of each instance from here on.
pub fn collect_reports() {
    REPORTING.store(true, Ordering::Relaxed);
}

/// The lines of the instances that went away on this thread, and forgets them.
pub fn take_reports() -> Vec<String> {
    REPORTS.with(|reports| std::mem::take(&mut *reports.borrow_mut()))
}

pub(crate) fn record(instance: &crate::wasm_exec::Instance) {
    if !REPORTING.load(Ordering::Relaxed) {
        return;
    }
    let functions = instance.b3_functions();
    REPORTS.with(|reports| {
        let mut reports = reports.borrow_mut();
        let room = MAX_LINES.saturating_sub(reports.len());
        reports.extend(functions.iter().take(room).map(ToString::to_string));
    });
}
