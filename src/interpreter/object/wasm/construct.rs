// SPDX-License-Identifier: BSD-3-Clause
//! Constructors and methods whose reads and argument conversions need a script
//! frame. They are run again from the start for each value they have to wait
//! for, with the values they already have, so that each getter and conversion
//! runs once and in the engine's order.
use super::*;

/// The values a construction has read or converted, by name.
pub(super) type Fields = Vec<(&'static str, R)>;

/// What a construction is waiting for.
pub(super) enum Want {
    /// A property that only script can read.
    Get(ObjectRef, &'static str),
    /// The primitive of an object, converted for a number.
    Number(&'static str, R),
    /// The primitive of an object, converted for a string.
    Text(&'static str, R),
    /// The values an iterable yields, as an array.
    List(&'static str, R),
}

/// The name under which the copy of a source buffer is kept.
const SOURCE: &str = "source bytes";

/// The marker of an error that says a construction has to wait.
const WAITING: &str = "wasm wait";

pub(in crate::interpreter) struct Construct {
    realm: Rc<Realm>,
    pub(super) global: usize,
    pub(super) prototype: Option<ObjectRef>,
    function: WasmFunction,
    this: R,
    args: Vec<R>,
    fields: Fields,
    want: Option<Want>,
    /// The name the value of the frame that was run is for.
    awaiting: Option<&'static str>,
    /// `new.target`, until its `prototype` has been read.
    new_target: Option<R>,
}

impl Runtime<'_> {
    /// The field `name` of a descriptor.
    pub(super) fn wasm_field(&self, object: &ObjectRef, name: &'static str) -> Result<R, Error> {
        if let Some(value) = self.wasm_known(name) {
            return Ok(value);
        }
        // A proxy runs its traps in a frame, like a getter.
        if object.is_proxy() {
            return Err(self.wasm_suspend_construction(Want::Get(object.clone(), name)));
        }
        match object.get(&units(name)) {
            Ok(value) => {
                let fields = &self.realm().wasm.fields;
                fields.borrow_mut().push((name, value.clone()));
                Ok(value)
            }
            Err(Error::Accessor(_)) => {
                Err(self.wasm_suspend_construction(Want::Get(object.clone(), name)))
            }
            Err(error) => Err(error),
        }
    }

    pub(super) fn wasm_known(&self, name: &str) -> Option<R> {
        let fields = self.realm().wasm.fields.borrow();
        let found = fields.iter().find(|(known, _)| *known == name);
        found.map(|(_, value)| value.clone())
    }

    /// The bytes of the source argument, copied once: a later read of the
    /// options may run script that changes or detaches the buffer.
    pub(super) fn wasm_kept_source(
        &self,
        value: &R,
        options: bool,
        site: Site<'_>,
    ) -> Result<Vec<u8>, Error> {
        if let Some(R::String(kept)) = self.wasm_known(SOURCE) {
            return Ok(kept.iter().map(|&unit| unit as u8).collect());
        }
        let bytes = self.wasm_source(value, site)?;
        if options {
            let kept: Vec<u16> = bytes.iter().map(|&byte| u16::from(byte)).collect();
            let fields = &self.realm().wasm.fields;
            fields.borrow_mut().push((SOURCE, R::String(kept.into())));
        }
        Ok(bytes)
    }

    /// `value`, made primitive for a number if it is an object. `name` tells
    /// it from the other values of the call.
    pub(super) fn wasm_numeric(&self, name: &'static str, value: &R) -> Result<R, Error> {
        self.wasm_primitive_of(name, value, Want::Number)
    }

    /// As [`wasm_numeric`](Self::wasm_numeric), for a string.
    pub(super) fn wasm_textual(&self, name: &'static str, value: &R) -> Result<R, Error> {
        self.wasm_primitive_of(name, value, Want::Text)
    }

    fn wasm_primitive_of(
        &self,
        name: &'static str,
        value: &R,
        want: fn(&'static str, R) -> Want,
    ) -> Result<R, Error> {
        if !matches!(value, R::Object(_)) {
            return Ok(value.clone());
        }
        match self.wasm_known(name) {
            Some(primitive) => Ok(primitive),
            None => Err(self.wasm_suspend_construction(want(name, value.clone()))),
        }
    }

    /// The array of what `value` iterates.
    pub(super) fn wasm_listed(&self, name: &'static str, value: &R) -> Result<R, Error> {
        match self.wasm_known(name) {
            Some(list) => Ok(list),
            None => Err(self.wasm_suspend_construction(Want::List(name, value.clone()))),
        }
    }

    fn wasm_suspend_construction(&self, want: Want) -> Error {
        self.realm().wasm.wanted.replace(Some(want));
        Error::Unsupported {
            offset: 0,
            opcode: WAITING,
        }
    }

    /// Runs `run` with `fields`. If it has to wait, its work is left to be
    /// run by the frame and the result is `undefined`.
    fn wasm_attempt(
        &self,
        fields: Fields,
        run: impl FnOnce() -> Result<R, Error>,
    ) -> Result<Result<R, (Fields, Want)>, Error> {
        let wasm = &self.realm().wasm;
        let outer = wasm.fields.replace(fields);
        let result = run();
        let fields = wasm.fields.replace(outer);
        match (wasm.wanted.take(), result) {
            (Some(want), _) => Ok(Err((fields, want))),
            (None, result) => result.map(Ok),
        }
    }

    /// The call of a constructor or method that may have to wait.
    pub(super) fn wasm_waiting_call(
        &self,
        function: WasmFunction,
        this: &R,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let attempt = self.wasm_attempt(Fields::new(), || {
            self.wasm_waiting_function(function, this, args, construct, site)
        })?;
        let (fields, want) = match attempt {
            Ok(value) => return Ok(value),
            Err(waiting) => waiting,
        };
        let realm = self.realm();
        let work = Construct {
            realm: Rc::clone(realm),
            global: realm.current_global(),
            prototype: None,
            function,
            this: this.clone(),
            args: args.to_vec(),
            fields,
            want: Some(want),
            awaiting: None,
            new_target: None,
        };
        realm
            .wasm
            .pending
            .replace(Some(WasmWork::Construct(Box::new(work))));
        Ok(UNDEFINED)
    }

    /// Leaves the construction to a frame that reads `target.prototype`
    /// first.
    pub(super) fn wasm_construct_from(
        &self,
        function: WasmFunction,
        this: &R,
        args: &[R],
        target: &R,
    ) -> R {
        let realm = self.realm();
        let want = match target {
            R::Object(object) => Some(Want::Get(object.clone(), PROTOTYPE)),
            _ => None,
        };
        let work = Construct {
            realm: Rc::clone(realm),
            global: realm.current_global(),
            prototype: None,
            function,
            this: this.clone(),
            args: args.to_vec(),
            fields: Fields::new(),
            want,
            awaiting: None,
            new_target: Some(target.clone()),
        };
        realm
            .wasm
            .pending
            .replace(Some(WasmWork::Construct(Box::new(work))));
        UNDEFINED
    }

    fn wasm_waiting_function(
        &self,
        function: WasmFunction,
        this: &R,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        match function {
            WasmFunction::Module => self.construct_wasm_module(args, construct, site),
            WasmFunction::Validate => self.wasm_validate(args, construct, site),
            WasmFunction::Compile => self.wasm_compile(args, construct, site),
            WasmFunction::Instantiate => self.wasm_instantiate_call(args, construct, site),
            WasmFunction::Memory => self.construct_wasm_memory(args, construct, site),
            WasmFunction::Table => self.construct_wasm_table(args, construct, site),
            WasmFunction::Global => self.construct_wasm_global(args, construct, site),
            WasmFunction::Instance => self.construct_wasm_instance(args, construct, site),
            WasmFunction::Tag | WasmFunction::Exception => {
                self.wasm_exception_api(function, this, args, construct, site)
            }
            WasmFunction::MemoryGrow
            | WasmFunction::MemoryBuffer
            | WasmFunction::MemoryToFixedLengthBuffer
            | WasmFunction::MemoryToResizableBuffer => {
                self.wasm_memory_function(function, this, args, construct, site)
            }
            _ => self.wasm_table_function(function, this, args, construct, site),
        }
    }
}

const PROTOTYPE: &str = "prototype";

impl Construct {
    /// The promise of a `compile` or `instantiate`, which a throw while it
    /// waits rejects.
    pub(super) fn rejection(&self) -> Option<(Rc<Realm>, R)> {
        let found = self.fields.iter().find(|(name, _)| *name == "promise");
        found.map(|(_, promise)| (Rc::clone(&self.realm), promise.clone()))
    }

    pub(super) fn realm(&self) -> &Rc<Realm> {
        &self.realm
    }

    pub(super) fn trace(&self, trace: &mut ClosureTrace<'_>) {
        trace.register(&self.this);
        if let Some(target) = &self.new_target {
            trace.register(target);
        }
        for value in self.args.iter().chain(self.fields.iter().map(|(_, v)| v)) {
            trace.register(value);
        }
        if let Some(proto) = &self.prototype {
            trace.register(&R::Object(proto.clone()));
        }
        match &self.want {
            Some(Want::Get(object, _)) => trace.register(&R::Object(object.clone())),
            Some(Want::Number(_, value) | Want::Text(_, value) | Want::List(_, value)) => {
                trace.register(value)
            }
            None => {}
        }
    }

    pub(super) fn advance(&mut self, value: R, site: Site<'_>) -> Result<WasmStep, Error> {
        if let Some(name) = self.awaiting.take() {
            self.fields.retain(|(known, _)| *known != name);
            self.fields.push((name, value));
        }
        if let Some(want) = self.want.take() {
            return Ok(self.ask(want));
        }
        let runtime = Runtime::new(&self.realm);
        // The first value read for such a construction is the prototype.
        if let Some(target) = self.new_target.take() {
            let at = self.fields.iter().position(|(name, _)| *name == PROTOTYPE);
            self.prototype = Some(match at.map(|at| self.fields.remove(at).1) {
                Some(R::Object(prototype)) => prototype,
                _ => runtime.wasm_default_prototype(self.function, &target)?,
            });
        }
        let fields = std::mem::take(&mut self.fields);
        let attempt = runtime.wasm_attempt(fields, || {
            // The receiver of a constructor call is checked already.
            let construct = matches!(
                self.function,
                WasmFunction::Memory
                    | WasmFunction::Table
                    | WasmFunction::Global
                    | WasmFunction::Module
                    | WasmFunction::Instance
                    | WasmFunction::Tag
                    | WasmFunction::Exception
            );
            runtime.wasm_waiting_function(self.function, &self.this, &self.args, construct, site)
        })?;
        match attempt {
            // `instantiate` of a module leaves the reading of its imports.
            Ok(result) => {
                runtime.wasm_derive(self.prototype.clone(), &result)?;
                Ok(WasmStep::Done(result))
            }
            Err((fields, want)) => {
                self.fields = fields;
                Ok(self.ask(want))
            }
        }
    }

    fn ask(&mut self, want: Want) -> WasmStep {
        let (name, frame, args) = match want {
            Want::Get(object, name) => (
                name,
                BuiltinFrame::WasmGet,
                vec![R::Object(object), R::text(name)],
            ),
            Want::Number(name, value) => (name, BuiltinFrame::WasmPrimitive, vec![value]),
            Want::Text(name, value) => (name, BuiltinFrame::WasmString, vec![value]),
            // The frame keeps as many values as the count says.
            Want::List(name, value) => {
                let count = Word::from_u32(1 << 20).into();
                (name, BuiltinFrame::WasmResults, vec![value, count])
            }
        };
        self.awaiting = Some(name);
        WasmStep::Run(frame, UNDEFINED, args)
    }
}
