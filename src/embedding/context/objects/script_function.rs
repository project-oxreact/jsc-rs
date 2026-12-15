// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSObjectRef.cpp and
// JSValueRef.cpp. See src/embedding/NOTICE. The generated function text follows
// the behavior recorded from the pinned build.
//! Functions compiled from C strings, and `new`, `instanceof` and string
//! conversion of functions held by a realm. Everything runs through the
//! persistent handle layer, so host callbacks may reenter.

use super::{Failure, OpaqueJSContext, RuntimeValue, Value, constructor::InstanceOf};
use crate::compiler::SourceOrigin;
use crate::embedding::context::{Evaluated, OpaqueJSContextGroup, function::Target};
use crate::embedding::evaluator::Evaluator;
use crate::embedding::script::Diagnostic;
use crate::parser;
use crate::values::ValueBits;
use std::sync::Arc;

/// Source accepted for one compiled function, in UTF-16 code units.
const MAX_SOURCE: usize = 1 << 20;

enum CompileFailure {
    /// Its line counts in the generated source; the body starts on line 3.
    Syntax(Diagnostic),
    Failure(Failure),
}

fn units(text: &str) -> impl Iterator<Item = u16> + '_ {
    text.encode_utf16()
}

/// Build `head(parameters\n) {\nbody\n}` and report where the parameters end.
fn assemble(head: &[u16], parameters: &[&[u16]], body: &[u16]) -> (Vec<u16>, usize) {
    let mut text = head.to_vec();
    text.push(u16::from(b'('));
    for (index, parameter) in parameters.iter().enumerate() {
        if index != 0 {
            text.push(u16::from(b','));
        }
        text.extend_from_slice(parameter);
    }
    text.extend(units("\n)"));
    let end = text.len();
    text.extend(units(" {\n"));
    text.extend_from_slice(body);
    text.extend(units("\n}"));
    (text, end)
}

fn parse(text: &[u16], end: usize) -> Result<bool, CompileFailure> {
    match parser::parse_dynamic_function(text, end) {
        // Only a plain or generator function can follow `function `.
        Ok((tree, id)) => Ok(tree.function(id).is_generator),
        Err(error) if parser::unsupported_dynamic_syntax(text, &error) => {
            Err(CompileFailure::Failure(Failure::Unsupported))
        }
        Err(error) => Err(CompileFailure::Syntax(Diagnostic::new(text, error, 1))),
    }
}

/// A script whose completion is the requested function.
fn source(name: &[u16], parameters: &[&[u16]], body: &[u16]) -> Result<Vec<u16>, CompileFailure> {
    let length = name.len() + body.len() + parameters.iter().map(|p| p.len() + 1).sum::<usize>();
    // The quoted name is the longest part: six units for each of its own.
    if length.saturating_add(5 * name.len()) > MAX_SOURCE {
        return Err(CompileFailure::Failure(Failure::Execution));
    }
    if name.is_empty() {
        return Err(CompileFailure::Syntax(Diagnostic {
            message: "Function statements must have a name.".into(),
            line: 1,
        }));
    }
    let head: Vec<_> = units("function ").chain(name.iter().copied()).collect();
    let (text, end) = assemble(&head, parameters, body);
    let generator = parse(&text, end)?;
    // A named function expression is exactly this text, but binds its name
    // inside itself. Use it whenever that binding cannot be observed.
    if !generator && binding_is_unobservable(name, parameters, body) {
        let mut script = units("(").collect::<Vec<_>>();
        script.extend(text);
        script.push(u16::from(b')'));
        return Ok(script);
    }
    // The name is inserted as text. Parameters and body must also stand on
    // their own, since the script below drops the name from that position.
    let keyword = if generator { "function*" } else { "function" };
    let head: Vec<_> = units(keyword).collect();
    let (anonymous, end) = assemble(&head, parameters, body);
    let mut check: Vec<_> = units(keyword).chain(units(" anonymous")).collect();
    let end_of_check = end + " anonymous".len();
    check.extend_from_slice(anonymous.get(head.len()..).unwrap_or_default());
    parse(&check, end_of_check)?;
    // A computed key names the function without binding that name inside it.
    let mut key = String::from("\"");
    for unit in name {
        key.push_str(&format!("\\u{unit:04x}"));
    }
    key.push('"');
    let mut script: Vec<_> = units("({[").chain(units(&key)).chain(units("]:")).collect();
    script.extend(anonymous);
    script.extend(units("})["));
    script.extend(units(&key));
    script.push(u16::from(b']'));
    Ok(script)
}

/// Only a plain identifier can name a function expression verbatim. Its own
/// binding is invisible when no code can spell that identifier: not directly,
/// not with escapes, and not through a direct eval.
fn binding_is_unobservable(name: &[u16], parameters: &[&[u16]], body: &[u16]) -> bool {
    let identifier = char::decode_utf16(name.iter().copied())
        .enumerate()
        .all(|(index, c)| {
            c.is_ok_and(|c| {
                c == '_' || c == '$' || c.is_alphabetic() || index != 0 && c.is_alphanumeric()
            })
        });
    // Whole words only: `throw` does not spell `thr`.
    let part = |unit: Option<&u16>| {
        unit.is_some_and(|&u| {
            char::from_u32(u32::from(u)).is_none_or(|c| c == '_' || c == '$' || c.is_alphanumeric())
        })
    };
    let contains = |text: &[u16], word: &[u16]| {
        text.windows(word.len()).enumerate().any(|(at, window)| {
            window == word
                && !part(at.checked_sub(1).and_then(|i| text.get(i)))
                && !part(text.get(at + word.len()))
        })
    };
    let eval: Vec<_> = units("eval").collect();
    identifier
        && parameters.iter().copied().chain([body]).all(|text| {
            !contains(text, name) && !contains(text, &eval) && !text.contains(&u16::from(b'\\'))
        })
}

impl OpaqueJSContext {
    /// Compile a function in this context's realm and return its live handle,
    /// or the value the realm threw while doing so.
    pub(in crate::embedding) fn compile_function(
        self: &Arc<Self>,
        name: &[u16],
        parameters: &[&[u16]],
        body: &[u16],
        origin: SourceOrigin,
    ) -> Result<Result<Evaluated, Diagnostic>, Failure> {
        match source(name, parameters, body) {
            Ok(script) => self
                .evaluate_with_receiver(&script, 0, origin, true)
                .map(Ok),
            Err(CompileFailure::Syntax(failure)) => Ok(Err(failure)),
            Err(CompileFailure::Failure(failure)) => Err(failure),
        }
    }

    /// The context whose realm holds this live object.
    pub(in crate::embedding) fn realm_of(&self, object: usize) -> Option<Arc<Self>> {
        OpaqueJSContextGroup::realm(self.live_owner(object)?)
            .filter(|context| context.group_id == self.group_id)
    }

    pub(super) fn worker(&self) -> Result<&Evaluator, Failure> {
        self.evaluator
            .get_or_init(Evaluator::spawn)
            .as_ref()
            .ok_or(Failure::Execution)
    }

    /// Evaluate a private operator in the realm of `function` and call it with
    /// `operands`, so no user-visible lookup or iteration takes part.
    pub(super) fn apply(
        &self,
        function: usize,
        operator: &str,
        operands: Vec<usize>,
    ) -> Result<Evaluated, Failure> {
        // An object which no realm has seen yet converts in the calling one.
        let context = self
            .realm_of(function)
            .or_else(|| Self::lookup(self.context_token()))
            .ok_or(Failure::Unsupported)?;
        // Nothing else may collect the unprotected operator before its call.
        let _request = context.worker()?.request()?;
        let source: Vec<_> = units(operator).collect();
        // Only these internal expressions may opt into compiled-code reuse.
        // The expression runs anew before every call, including on reentry.
        let action = crate::embedding::context::dispatch::Action::Operator(source);
        let Evaluated::Normal(operator) = context.drive(action, true)? else {
            return Err(Failure::Execution);
        };
        let global = context.global_object().ok_or(Failure::Execution)?;
        context.call_script(operator, global, operands, true)
    }

    /// `IsConstructor` of a function held by a realm.
    pub(in crate::embedding) fn is_live_constructor(&self, function: usize) -> bool {
        if !self.is_live_function(function) {
            return false;
        }
        let Some(context) = self.realm_of(function) else {
            return false;
        };
        let owner = Arc::clone(&context);
        context.worker().and_then(|worker| {
            worker.call(move |session| {
                let session = session.as_mut().ok_or(Failure::Execution)?;
                let value = owner.import(session, function)?;
                Ok::<_, Failure>(matches!(value, RuntimeValue::Object(o) if o.is_constructor()))
            })?
        }) == Ok(true)
    }

    /// `new function(...arguments)` in the function's own realm.
    pub(in crate::embedding) fn construct_function(
        &self,
        function: usize,
        arguments: &[usize],
    ) -> Result<Evaluated, Failure> {
        let context = self
            .realm_of(function)
            .or_else(|| Self::lookup(self.context_token()))
            .ok_or(Failure::Unsupported)?;
        // Nothing else may collect the unprotected function before its call.
        let _request = context.worker()?.request()?;
        // The realm's own Reflect.construct, whatever a script has done to the
        // global. A call from a script would put the call's source text in an
        // error, which the C call has not got, so this one is made from here.
        let construct = context.new_live_builtin(|global| global.embedding_reflect_construct())?;
        let list = match self.apply(function, "(function(...a){return a})", arguments.to_vec())? {
            Evaluated::Normal(list) => list,
            other => return Ok(other),
        };
        let undefined = context
            .immediate(ValueBits::UNDEFINED)
            .ok_or(Failure::Execution)?;
        context.call_script(construct, undefined, vec![function, list], true)
    }

    /// `value instanceof function` for a function held by a realm.
    pub(in crate::embedding) fn function_has_instance(
        &self,
        value: usize,
        function: usize,
    ) -> Result<InstanceOf, Failure> {
        // A detached or foreign object has no identity in this realm.
        // Its published chain can still share prototype handles with it.
        let detached = matches!(
            self.decode(value).ok_or(Failure::Unsupported)?,
            Value::Object(_) | Value::Exception(_)
        ) && self.live_owner(value) != self.live_owner(function)
            && !matches!(self.call_target(value), Some(Target::Callback(_)));
        if detached {
            let prototype: Vec<_> = units("prototype").collect();
            let prototype = self.get_property(function, &prototype)?;
            return self.inherits_from(value, prototype);
        }
        let operator = "(function(v,f){return v instanceof f})";
        match self.apply(function, operator, vec![value, function])? {
            Evaluated::Normal(answer) => Ok(InstanceOf::Answer(matches!(
                self.decode(answer),
                Some(Value::Boolean(true))
            ))),
            Evaluated::Thrown(thrown) => Ok(InstanceOf::Thrown(thrown)),
            Evaluated::Discarded => Err(Failure::Execution),
        }
    }

    /// ToString of a function held by a realm, which may run user code.
    pub(in crate::embedding) fn function_to_string(
        &self,
        function: usize,
    ) -> Result<Evaluated, Failure> {
        let operator = "(function(f){return `${f}`})";
        self.apply(function, operator, vec![function])
    }

    /// ToNumeric of a value, through its prototype chain.
    pub(in crate::embedding) fn instance_to_number(
        &self,
        instance: usize,
    ) -> Result<Evaluated, Failure> {
        self.apply(instance, "(function(o){return o++})", vec![instance])
    }
}
