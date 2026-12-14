// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSScriptRef.cpp.
// See src/embedding/NOTICE for the original terms and notices.

use super::context::fresh_id;
#[cfg(test)]
use super::{Completion, Failure, INSTRUCTION_BUDGET, execute};
#[cfg(test)]
use crate::compiler;
use crate::parser;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

mod diagnostic;
pub(super) use diagnostic::Diagnostic;

/// An opaque token names a script in the registry. The group ID is unique
/// even after retirement and does not keep a group or its objects alive.
pub struct OpaqueJSScript {
    group: usize,
    pub(super) source: Arc<[u16]>,
    #[cfg(test)]
    program: parser::Program,
}

struct Retained {
    script: Arc<OpaqueJSScript>,
    references: usize,
}

static SCRIPTS: LazyLock<Mutex<HashMap<usize, Retained>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

impl OpaqueJSScript {
    pub(super) fn create(
        group: usize,
        source: Arc<[u16]>,
        line: i32,
    ) -> Result<Option<usize>, Diagnostic> {
        let _program =
            parser::parse(&source).map_err(|error| Diagnostic::new(&source, error, line))?;
        let Some(id) = fresh_id() else {
            return Ok(None);
        };
        let script = Arc::new(Self {
            group,
            source,
            #[cfg(test)]
            program: _program,
        });
        let Ok(mut scripts) = SCRIPTS.lock() else {
            return Ok(None);
        };
        scripts.insert(
            id,
            Retained {
                script,
                references: 1,
            },
        );
        Ok(Some(id))
    }

    pub(super) fn retain(id: usize) -> Option<()> {
        let mut scripts = SCRIPTS.lock().ok()?;
        let entry = scripts.get_mut(&id)?;
        entry.references = entry.references.checked_add(1)?;
        Some(())
    }

    pub(super) fn release(id: usize) {
        let Ok(mut scripts) = SCRIPTS.lock() else {
            return;
        };
        if let Some(entry) = scripts.get_mut(&id) {
            entry.references -= 1;
            if entry.references == 0 {
                let retired = scripts.remove(&id);
                drop(scripts);
                drop(retired);
            }
        }
    }

    pub(super) fn lookup(id: usize, group: usize) -> Option<Arc<Self>> {
        let scripts = SCRIPTS.lock().ok()?;
        let script = &scripts.get(&id)?.script;
        (script.group == group).then(|| script.clone())
    }

    #[cfg(test)]
    pub(super) fn evaluate(&self) -> Result<Completion, Failure> {
        // Compiled constants can carry thread-local interpreter handles.
        // Only immutable syntax and UTF-16 text survive between evaluations.
        execute(
            compiler::compile_parsed(&self.program, self.source.clone(), false),
            INSTRUCTION_BUDGET,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embedding::{OpaqueJSContextGroup, ValueBits};

    fn source(s: &str) -> Arc<[u16]> {
        s.encode_utf16().collect()
    }

    #[test]
    fn final_release_retires_the_token_but_not_in_flight_source() {
        let group = OpaqueJSContextGroup::create().unwrap();
        let text = source("function twice(x) {return x * 2} twice(21)");
        let weak = Arc::downgrade(&text);
        let id = OpaqueJSScript::create(group, text, 1).unwrap().unwrap();
        OpaqueJSScript::retain(id).unwrap();
        OpaqueJSScript::release(id);
        let first = OpaqueJSScript::lookup(id, group).unwrap();
        let second = OpaqueJSScript::lookup(id, group).unwrap();
        OpaqueJSScript::release(id);
        assert!(OpaqueJSScript::lookup(id, group).is_none());
        assert!(OpaqueJSScript::retain(id).is_none());
        assert!(weak.upgrade().is_some());
        let workers = [first, second].map(|script| {
            std::thread::spawn(move || {
                assert_eq!(
                    script.evaluate(),
                    Ok(Completion::Normal(ValueBits::from_i32(42).into()))
                );
            })
        });
        for worker in workers {
            worker.join().unwrap();
        }
        assert!(weak.upgrade().is_none());
        OpaqueJSContextGroup::release(group);
    }

    #[test]
    fn scripts_do_not_own_groups_or_cross_group_boundaries() {
        let group = OpaqueJSContextGroup::create().unwrap();
        let id = OpaqueJSScript::create(group, source("print(1)"), 1)
            .unwrap()
            .unwrap();
        let script = OpaqueJSScript::lookup(id, group).unwrap();
        // A parseable program may use a shell-only builtin.
        assert_eq!(script.evaluate(), Err(Failure::Unsupported));
        assert_eq!(script.evaluate(), Err(Failure::Unsupported));
        drop(script);
        OpaqueJSContextGroup::release(group);
        assert!(!OpaqueJSContextGroup::is_live(group));
        let next = OpaqueJSContextGroup::create().unwrap();
        assert_ne!(group, next);
        assert!(OpaqueJSScript::lookup(id, next).is_none());
        assert!(OpaqueJSScript::lookup(next, next).is_none());
        OpaqueJSScript::release(id);
        OpaqueJSContextGroup::release(next);
    }

    #[test]
    fn syntax_failure_releases_source_and_clamps_line_numbers() {
        let group = OpaqueJSContextGroup::create().unwrap();
        for (start, expected) in [(i32::MIN, 3), (0, 3), (11, 13), (i32::MAX, i32::MAX)] {
            let text = source("'λ';\r\n\u{2029}1 +");
            let weak = Arc::downgrade(&text);
            let err = OpaqueJSScript::create(group, text, start).unwrap_err();
            assert_eq!(err.line, expected);
            assert_eq!(err.message, "Unexpected end of script");
            assert!(weak.upgrade().is_none());
        }
        OpaqueJSContextGroup::release(group);
    }
}
