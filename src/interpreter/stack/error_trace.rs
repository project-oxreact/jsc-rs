// SPDX-License-Identifier: BSD-3-Clause
//! Capture active script callers without retaining frames or invoking getters.
//! Native error and captureStackTrace behavior checked against the pinned
//! ErrorConstructor.cpp and Interpreter.cpp in JavaScriptCore.

use super::*;
use crate::interpreter::{METHOD_ATTRIBUTES, RuntimeValue as R};
use std::fmt::Write;

/// A shell stack trace is a diagnostic, not the Error.stack capture. Cap its
/// frames and bytes even when the realm raised `Error.stackTraceLimit`.
const JSC_STACK_FRAME_LIMIT: usize = 100;
const JSC_STACK_BYTE_LIMIT: usize = 64 * 1024;

fn finish_stack(mut trace: String) -> String {
    if trace.ends_with('\n') {
        trace.pop();
    }
    trace
}

pub(super) enum Capture {
    Explicit,
    Constructor,
    Wasm,
    Implicit { limit: usize },
}

impl<B: Copy> Stack<'_, B> {
    pub(super) fn active_location(
        &mut self,
        offset: usize,
    ) -> Option<crate::observability::StackLocation> {
        let id = *self.live.last()?;
        let frame = self.frames.get(id)?.as_ref()?;
        let mut budget = self.budget;
        let function = self.traces.frame_name(frame).ok()?;
        let (source_url, line, column) =
            self.traces.location(frame, &mut budget, offset).ok()??;
        Some(crate::observability::StackLocation {
            source_url: source_url.to_owned(),
            line,
            column,
            function,
        })
    }

    pub(super) fn format_jsc_stack(&mut self, offset: usize) -> Result<String, Error> {
        let mut budget = self.budget;
        let result = self.traces.jsc_stack(self, &mut budget, offset);
        self.budget = budget;
        result
    }

    pub(super) fn capture_trace(
        &mut self,
        args: &[R],
        kind: Capture,
        offset: usize,
    ) -> Result<(), Error> {
        let mut budget = self.budget;
        let result = self.traces.capture(self, args, kind, &mut budget, offset);
        self.budget = budget;
        result
    }

    pub(super) fn capture_pending(&mut self, site: Option<usize>) -> Result<(), Error> {
        while let Some((value, limit)) = self.traces.realm.pending_trace() {
            if let Some(frame) = self.last_mut() {
                if let Some(site) = site {
                    frame.call_site = site;
                }
                let offset = frame.call_site;
                self.capture_trace(&[value], Capture::Implicit { limit }, offset)?;
            }
        }
        Ok(())
    }
}

pub(super) struct Sources<'a> {
    realm: Rc<Realm>,
    pub(super) script: std::borrow::Cow<'a, [u16]>,
    source_url: std::borrow::Cow<'a, str>,
    shell: bool,
    // Index the script only once, even for errors created in a loop.
    lines: std::cell::OnceCell<Vec<usize>>,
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
    pub(super) fn new(
        script: impl Into<std::borrow::Cow<'a, [u16]>>,
        source_url: impl Into<std::borrow::Cow<'a, str>>,
        shell: bool,
        realm: Rc<Realm>,
    ) -> Self {
        Self {
            script: script.into(),
            source_url: source_url.into(),
            shell,
            realm,
            lines: Default::default(),
        }
    }

    fn location<'s, B>(
        &'s self,
        frame: &'s Activation<'_, B>,
        budget: &mut usize,
        offset: usize,
    ) -> Result<Option<(&'s str, usize, usize)>, Error> {
        // A default derived constructor executes the anonymous built-in
        // from BuiltinExecutables.cpp. Its super call has an empty span
        // in the user's script and a divot at '(' in the built-in source.
        if matches!(frame.block.kind, FunctionKind::ClassConstructor(_))
            && frame.block.derived_this.is_some()
            && frame.block.expression_spans.get(&frame.call_site) == Some(&(0, 0))
        {
            const BEFORE_ARGUMENTS: &str = "(function (...args) { super";
            return Ok(Some(("", 1, BEFORE_ARGUMENTS.len() + 1)));
        }
        let locations = &frame.block.locations;
        let index = locations.partition_point(|&(pc, _)| pc <= frame.call_site);
        let Some(&(_, pos)) = locations[..index].last() else {
            return Ok(None);
        };
        let source = frame.block.source(&self.script);
        if pos > source.len() {
            return Ok(None);
        }
        if let Some(module) = frame.block.module_source(frame.call_site) {
            // The linker relocates expression spans into a shared buffer,
            // but sourceURL, lines and columns belong to the defining unit.
            let units = source.get(module.range.clone()).ok_or(Error::Heap)?;
            let Some(position) = pos
                .checked_sub(module.range.start)
                .filter(|&p| p <= units.len())
            else {
                return Ok(None);
            };
            let starts = module.lines.get_or_init(|| line_starts(units));
            let line = starts.partition_point(|&n| n <= position);
            return Ok(Some((&module.id, line, 1 + position - starts[line - 1])));
        }
        let local;
        let (label, lines) = match frame.block {
            Code::Script(_) | Code::Owned(_) => (
                self.source_url.as_ref(),
                self.lines.get_or_init(|| line_starts(source)).as_slice(),
            ),
            Code::Eval(ref unit) => {
                *budget = budget
                    .checked_sub(pos / 64)
                    .ok_or(Error::BudgetExceeded(offset))?;
                local = line_starts(&source[..pos]);
                (
                    if unit.2.label {
                        unit.2.file.as_deref().unwrap_or_default()
                    } else {
                        ""
                    },
                    local.as_slice(),
                )
            }
        };
        let line = lines.partition_point(|&n| n <= pos);
        let offset = match frame.block {
            Code::Eval(ref unit) => unit.2.line_offset as usize,
            _ => 0,
        };
        Ok(Some((label, offset + line, 1 + pos - lines[line - 1])))
    }

    fn frame_name<B: Copy>(&self, frame: &Activation<'_, B>) -> Result<String, Error> {
        let inferred;
        Ok(match (&frame.block.kind, &frame.block.function_info) {
            (FunctionKind::ClassConstructor(name), _) => name.clone().unwrap_or_default(),
            (_, Some(info)) if info.name.is_none() => {
                // Inference for arrows and computed methods happens when the
                // function object is created. Read data only.
                inferred = frame.registers[frame.block.locals + CALLEE]
                    .object()
                    .ok()
                    .and_then(|f| f.own_data_property(&"name".into()).ok())
                    .filter(|p| p.value.is_string_like())
                    .map(|p| p.value.try_display(crate::interpreter::HOST_STRING_LIMIT))
                    .transpose()?;
                inferred.clone().unwrap_or_default()
            }
            (_, Some(info)) => info.name.clone().unwrap_or_default(),
            (_, None) if frame.block.loaded_entry() => "global code".to_owned(),
            (_, None) if matches!(frame.block, Code::Eval(_)) => "eval code".to_owned(),
            (_, None) if frame.block.level == 0 => "global code".to_owned(),
            _ => String::new(),
        })
    }

    fn jsc_stack<B: Copy>(
        &self,
        stack: &Stack<'_, B>,
        budget: &mut usize,
        offset: usize,
    ) -> Result<String, Error> {
        let mut trace = String::from("--> Stack trace:\n");
        trace.push_str("    0   jscStack@[native code]\n");
        let mut index = 1_usize;
        let mut remaining = JSC_STACK_FRAME_LIMIT;
        let mut depth = stack.live.len();
        while depth > 0 && remaining > 0 {
            depth -= 1;
            *budget = budget.checked_sub(1).ok_or(Error::BudgetExceeded(offset))?;
            let frame = stack
                .frames
                .get(stack.live[depth])
                .and_then(Option::as_ref)
                .ok_or(Error::Heap)?;
            if frame.builtin_origin.is_some()
                || matches!(&frame.block, Code::Eval(unit) if unit.1.is_empty())
            {
                continue;
            }
            let regions = &frame.block.native_frames;
            let region = regions.partition_point(|(range, _)| range.end <= frame.call_site);
            let inline = regions
                .get(region)
                .filter(|(range, _)| range.contains(&frame.call_site))
                .map(|(_, name)| *name);
            for native in [
                frame
                    .native_call
                    .filter(|&name| name != super::EMBEDDED_CALL),
                inline.filter(|name| frame.native_call != Some(*name)),
            ]
            .into_iter()
            .flatten()
            {
                let line = format!("    {index}   {native}@[native code]\n");
                if trace.len() + line.len() > JSC_STACK_BYTE_LIMIT {
                    return Ok(finish_stack(trace));
                }
                trace.push_str(&line);
                index += 1;
                remaining -= 1;
                if remaining == 0 {
                    return Ok(finish_stack(trace));
                }
            }
            let name = self.frame_name(frame)?;
            let location = self.location(frame, budget, offset)?;
            let mut line = format!("    {index}   {name}@");
            if let Some((label, line_number, column)) = location
                && !label.is_empty()
            {
                line.push_str(&format!("{label}:{line_number}:{column}"));
            }
            line.push('\n');
            if trace.len() + line.len() > JSC_STACK_BYTE_LIMIT {
                return Ok(finish_stack(trace));
            }
            trace.push_str(&line);
            index += 1;
            remaining -= 1;
        }
        Ok(finish_stack(trace))
    }

    fn capture<B: Copy>(
        &self,
        stack: &Stack<'_, B>,
        args: &[R],
        kind: Capture,
        budget: &mut usize,
        offset: usize,
    ) -> Result<(), Error> {
        let realm = &self.realm;
        let explicit = matches!(kind, Capture::Explicit | Capture::Wasm);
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
        if !self.shell && !explicit && !realm.traces_errors() {
            return Ok(());
        }
        // A VM exception has no constructor activation to skip. The limit was
        // read in its creation global, which can differ from the caller's.
        let (limit, depth_limit) = match kind {
            Capture::Wasm => (realm.trace_limit()?, stack.live.len()),
            Capture::Implicit { limit } => (limit, stack.live.len()),
            _ => (realm.trace_limit()?, stack.live.len().saturating_sub(1)),
        };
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
        let mut depth = depth_limit;
        // The pinned VM applies the same limit separately to the live
        // frames and to their suspended parents. Both spend VM budget.
        let mut live_remaining = limit;
        let mut async_remaining = limit;
        let mut pending = None;
        let mut suspended = std::collections::HashSet::new();
        let mut hosts = stack.tasks.suspended_hosts.len();
        loop {
            let asynchronous = pending.is_some();
            let id = if let Some(id) = pending.take() {
                id
            } else {
                if depth == 0 || live_remaining == 0 {
                    break;
                }
                depth -= 1;
                stack.live[depth]
            };
            *budget = budget.checked_sub(1).ok_or(Error::BudgetExceeded(offset))?;
            let frame = stack
                .frames
                .get(id)
                .and_then(Option::as_ref)
                .ok_or(Error::Heap)?;
            // Count every waiting frame, listed or not, to keep its callee.
            let mut host = None;
            if !asynchronous && frame.native_call == Some(super::EMBEDDED_CALL) {
                hosts = hosts.saturating_sub(1);
                host = embedded_callee(stack.tasks.suspended_hosts.get(hosts))?;
            }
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
            let regions = &frame.block.native_frames;
            let index = regions.partition_point(|(range, _)| range.end <= frame.call_site);
            let inline = regions
                .get(index)
                .filter(|(range, _)| range.contains(&frame.call_site))
                .map(|(_, name)| *name);
            // A builtin that is running a native callee shows the callee first and then
            // itself, as `decodeURI` under `map` does.
            let native = frame
                .native_call
                .filter(|&name| name != super::EMBEDDED_CALL);
            // Each proxy the C function was called through is a frame too.
            let (host, proxies) = match &host {
                Some((name, proxies)) => (Some(name.as_str()), *proxies),
                None => (None, 0),
            };
            let natives = std::iter::once(host.or(native))
                .chain(std::iter::repeat_n(Some(""), proxies))
                .chain([inline.filter(|name| native != Some(*name))]);
            let mut finished = false;
            for native in natives.into_iter().flatten() {
                if asynchronous {
                    break;
                }
                if !trace.is_empty() {
                    trace.push('\n');
                }
                write!(trace, "{native}@[native code]").map_err(|_| Error::Heap)?;
                live_remaining -= 1;
                if live_remaining == 0 {
                    finished = true;
                    break;
                }
                *budget = budget.checked_sub(1).ok_or(Error::BudgetExceeded(offset))?;
            }
            if finished {
                continue;
            }
            // A frame that drives Wasm lists the functions waiting there.
            if let Some(work) = &frame.wasm {
                for line in work.stack_lines()? {
                    if live_remaining == 0 {
                        break;
                    }
                    *budget = budget.checked_sub(1).ok_or(Error::BudgetExceeded(offset))?;
                    if line.len() + trace.len() > crate::interpreter::HOST_STRING_LIMIT {
                        return Err(Error::Unsupported {
                            offset,
                            opcode: "error stack string limit",
                        });
                    }
                    if !trace.is_empty() {
                        trace.push('\n');
                    }
                    trace.push_str(&line);
                    live_remaining -= 1;
                }
                continue;
            }
            if frame.builtin_origin.is_some()
                || matches!(&frame.block, Code::Eval(unit) if unit.1.is_empty())
            {
                continue;
            }
            let inferred;
            let name = match (&frame.block.kind, &frame.block.function_info) {
                (FunctionKind::ClassConstructor(name), _) => name.as_deref().unwrap_or_default(),
                (_, Some(info)) if info.name.is_none() => {
                    // Inference for arrows and computed methods happens
                    // when the function object is created. Read data only.
                    inferred = frame.registers[frame.block.locals + CALLEE]
                        .object()
                        .ok()
                        .and_then(|f| f.own_data_property(&"name".into()).ok())
                        .filter(|p| p.value.is_string_like())
                        .map(|p| p.value.try_display(crate::interpreter::HOST_STRING_LIMIT))
                        .transpose()?;
                    inferred.as_deref().unwrap_or_default()
                }
                (_, Some(info)) => info.name.as_deref().unwrap_or_default(),
                (_, None) if !frame.block.module_sources.is_empty() => "module code",
                (_, None) if matches!(&frame.block, Code::Eval(unit) if unit.2.entry || unit.2.script) => {
                    "global code"
                }
                (_, None) if matches!(frame.block, Code::Eval(_)) => "eval code",
                (_, None) if frame.block.level == 0 => "global code",
                _ => "",
            };
            let location = self.location(frame, budget, offset)?;
            if !trace.is_empty() && matches!(&frame.block, Code::Eval(unit) if unit.2.jsonp) {
                continue;
            }
            // The traps of a C class are not frames of the script.
            if location.is_some_and(|(label, _, _)| label.starts_with('\0')) {
                continue;
            }
            let label_len = location.map_or(0, |(label, _, _)| label.len());
            if name.len() + trace.len() + label_len + 32 > crate::interpreter::HOST_STRING_LIMIT {
                return Err(Error::Unsupported {
                    offset,
                    opcode: "error stack string limit",
                });
            }
            if !trace.is_empty() {
                trace.push('\n');
            }
            if asynchronous {
                trace.push_str("async ");
            }
            trace.push_str(name);
            trace.push('@');
            if let Some((label, line, column)) = location {
                if top.is_none() {
                    top = Some((label, line, column));
                }
                if !label.is_empty() {
                    write!(trace, "{label}:{line}:{column}").map_err(|_| Error::Heap)?;
                }
            }
            if asynchronous {
                async_remaining -= 1;
            } else {
                live_remaining -= 1;
            }
            // A manually drained microtask runs above the drain caller.
            // Insert the suspended parents before returning to that caller.
            if async_remaining != 0
                && let Some(promise) = &frame.async_promise
                && (asynchronous
                    || depth == 0
                    || stack.frames[stack.live[depth - 1]]
                        .as_ref()
                        .is_some_and(|f| f.native_call == Some("drainMicrotasks")))
                && let Some(id) = realm.awaiting_frame(promise)?
                && suspended.insert(id)
            {
                pending = Some(id);
            }
        }
        let put =
            |key: &str, v: R| realm.define_data(target, R::text(key), v, METHOD_ATTRIBUTES, offset);
        if !explicit {
            if trace.is_empty() {
                return Ok(());
            }
            // Dynamic source has a position but no URL. A limit that
            // leaves only native frames exposes zero for both coordinates.
            let (label, line, column) = top.unwrap_or(("", 0, 0));
            if !target.has_own_key(&"line".into())? {
                put("line", Word::from_u32(line as u32).into())?;
            }
            put("column", Word::from_u32(column as u32).into())?;
            if !label.is_empty() && !target.has_own_key(&"sourceURL".into())? {
                put("sourceURL", R::text(label))?;
            }
        }
        put("stack", R::text(&trace))
    }
}

/// The name an embedder's function lists in a stack, and the number of proxies
/// it was called through. Hidden class hooks begin with NUL.
fn embedded_callee(roots: Option<&Vec<R>>) -> Result<Option<(String, usize)>, Error> {
    let Some(R::Object(callee)) = roots.and_then(|roots| roots.first()) else {
        return Ok(None);
    };
    let (function, proxies) = callee.through_proxies();
    let name = match function.own_data_property(&"name".into()) {
        Ok(property) if property.value.is_string_like() => property
            .value
            .try_display(crate::interpreter::HOST_STRING_LIMIT)?,
        // A class instance and a C constructor object have no name.
        _ => String::new(),
    };
    Ok(Some((name, proxies)).filter(|(name, _)| !name.starts_with('\0')))
}
