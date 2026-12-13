// SPDX-License-Identifier: BSD-3-Clause
//! Capture active script callers without retaining frames or invoking getters.
//! Native error and captureStackTrace behavior checked against the pinned
//! ErrorConstructor.cpp and Interpreter.cpp in JavaScriptCore.

use super::*;
use crate::interpreter::{METHOD_ATTRIBUTES, RuntimeValue as R};
use std::fmt::Write;

pub(super) struct Sources<'a> {
    script: &'a [u16],
    shell: bool,
    // Index the script only once, even for errors created in a loop.
    lines: Option<Vec<usize>>,
}

fn line_starts(source: &[u16]) -> Vec<usize> {
    let mut lines = vec![0];
    for (i, &unit) in source.iter().enumerate() {
        match unit {
            13 if source.get(i + 1) == Some(&10) => {}
            10 | 13 | 0x2028 | 0x2029 => lines.push(i + 1),
            _ => {}
        }
    }
    lines
}

impl<'a> Sources<'a> {
    pub(super) fn new(script: &'a [u16], shell: bool) -> Self {
        Self {
            script,
            shell,
            lines: None,
        }
    }

    fn location<B>(
        &mut self,
        frame: &Activation<'_, B>,
        budget: &mut usize,
        offset: usize,
    ) -> Result<Option<(&'static str, usize, usize)>, Error> {
        let Some(&(start, end)) = frame.block.expression_spans.get(&frame.call_site) else {
            return Ok(None);
        };
        let source = frame.block.source(self.script);
        let Some(call) = source.get(start..end).filter(|s| !s.is_empty()) else {
            return Ok(None);
        };
        // JSC points at the call parenthesis, or the start of a bare new.
        let pos = start + call.iter().take(256).position(|&c| c == 40).unwrap_or(0);
        let local;
        let (label, lines) = match frame.block {
            Code::Script(_) => (
                "[Command Line]",
                self.lines
                    .get_or_insert_with(|| line_starts(source))
                    .as_slice(),
            ),
            Code::Eval(_) => {
                *budget = budget
                    .checked_sub(pos / 64)
                    .ok_or(Error::BudgetExceeded(offset))?;
                local = line_starts(&source[..pos]);
                ("[eval]", local.as_slice())
            }
        };
        let line = lines.partition_point(|&n| n <= pos);
        Ok(Some((label, line, 1 + pos - lines[line - 1])))
    }

    pub(super) fn capture<B: Copy>(
        &mut self,
        stack: &Stack<'_, B>,
        realm: &Rc<Realm>,
        args: &[R],
        explicit: bool,
        budget: &mut usize,
        offset: usize,
    ) -> Result<(), Error> {
        let Some(target @ R::Object(object)) = args.first() else {
            return Err(Runtime::new(realm).throw_type_error(
                "captureStackTrace expects the first argument to be an object",
                Site { offset, text: &[] },
            ));
        };
        if object.is_proxy() {
            return Err(Error::Unsupported {
                offset,
                opcode: "captureStackTrace proxy target",
            });
        }
        // Data-only embedding exceptions have no shell source location.
        if !self.shell && !explicit {
            return Ok(());
        }
        let mut remaining = realm.trace_limit()?;
        let mut skip = args
            .get(1)
            .and_then(|x| x.object().ok())
            .filter(|o| o.is_callback());
        if !explicit
            && skip.is_some_and(|o| o.host_constructor() == Some(HostConstructor::Error(0)))
        {
            let active = stack.frames[*stack.live.last().ok_or(Error::Heap)?]
                .as_ref()
                .ok_or(Error::Heap)?;
            if args[1] == active.registers[active.block.locals + CALLEE] {
                skip = None;
            }
        }
        let mut trace = String::new();
        let mut top = None;
        for depth in (0..stack.live.len() - 1).rev() {
            let id = stack.live[depth];
            if remaining == 0 {
                break;
            }
            *budget = budget.checked_sub(1).ok_or(Error::BudgetExceeded(offset))?;
            let frame = stack.frames[id].as_ref().ok_or(Error::Heap)?;
            if let Some(caller) = skip {
                // Direct calls of declarations avoid creating a callee cell.
                // Match their code index and lexical owner instead of a name.
                let found = match &frame.registers[frame.block.locals + CALLEE] {
                    R::Object(f) => caller.identity() == f.identity(),
                    _ if depth > 0
                        && let (Some(parent), Some(info)) =
                            (frame.parent, caller.callback_info()) =>
                    {
                        let outer = stack.frames[stack.live[depth - 1]]
                            .as_ref()
                            .ok_or(Error::Heap)?;
                        parent.frame == info.parent.frame
                            && matches!(outer.block.calls.get(&outer.call_site), Some((_, Callee::Function(index))) if *index == info.index)
                    }
                    _ => false,
                };
                if found {
                    skip = None;
                }
                continue;
            }
            if frame.builtin_origin.is_some()
                || matches!(&frame.block, Code::Eval(unit) if unit.1.is_empty())
            {
                continue;
            }
            let regions = &frame.block.native_frames;
            let index = regions.partition_point(|(range, _)| range.end <= frame.call_site);
            if let Some((range, native)) = regions.get(index)
                && range.contains(&frame.call_site)
            {
                if !trace.is_empty() {
                    trace.push('\n');
                }
                write!(trace, "{native}@[native code]").map_err(|_| Error::Heap)?;
                remaining -= 1;
                if remaining == 0 {
                    break;
                }
                *budget = budget.checked_sub(1).ok_or(Error::BudgetExceeded(offset))?;
            }
            let name = match (&frame.block.kind, &frame.block.function_info) {
                (FunctionKind::ClassConstructor(name), _) => name.as_deref().unwrap_or_default(),
                (_, Some(info)) => info.name.as_deref().unwrap_or_default(),
                (_, None) if frame.block.level == 0 => "global code",
                _ => "",
            };
            if name.len() + trace.len() > crate::interpreter::HOST_STRING_LIMIT {
                return Err(Error::Unsupported {
                    offset,
                    opcode: "error stack string limit",
                });
            }
            if !trace.is_empty() {
                trace.push('\n');
            }
            trace.push_str(name);
            trace.push('@');
            if let Some((label, line, column)) = self.location(frame, budget, offset)? {
                if top.is_none() {
                    top = Some((label, line, column));
                }
                write!(trace, "{label}:{line}:{column}").map_err(|_| Error::Heap)?;
            }
            remaining -= 1;
        }
        let put =
            |key: &str, v: R| realm.define_data(target, R::text(key), v, METHOD_ATTRIBUTES, offset);
        if !explicit {
            if trace.is_empty() {
                return Ok(());
            }
            if let Some((label, line, column)) = top {
                put("line", Word::from_u32(line as u32).into())?;
                put("column", Word::from_u32(column as u32).into())?;
                put("sourceURL", R::text(label))?;
            }
        }
        put("stack", R::text(&trace))
    }
}
