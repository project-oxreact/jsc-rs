// SPDX-License-Identifier: BSD-3-Clause
//! A global environment that outlives its evaluations, for an embedding
//! context. It is not a module session. Its first activation is a root that
//! never runs and is retired at once, the state an indirect eval already
//! relies on after the main script returned, so every later request compiles
//! as a script whose parent is the global environment. The embedder supplies
//! only text and a budget. The frame stack, realm, code tables and job queues
//! stay with this value and run on the shared interpreter loop.
use super::*;

/// Source accepted for one top-level request, in UTF-16 code units.
pub(crate) const MAX_REQUEST_SOURCE: usize = 1 << 20;

/// The end of a request. A script that throws completes with its exception.
#[derive(Debug)]
pub(crate) enum Outcome {
    Value(RuntimeValue),
    Thrown(RuntimeValue),
}

pub(crate) struct Persistent<B: ScriptHost + 'static> {
    realm: Rc<Realm>,
    root: Rc<Block<B>>,
    compiler: EvalCompiler<B>,
    machine: Option<Machine<'static, B>>,
}

impl<B: ScriptHost + Copy + 'static> Persistent<B> {
    /// `root` is never executed. It must carry the global eval compiler so
    /// the retired frame stays reachable to the code that follows it.
    pub(crate) fn new(
        root: Block<B>,
        compiler: EvalCompiler<B>,
        agent: super::super::Agent,
    ) -> Result<Self, Error> {
        let realm = Rc::new(Realm::with_agent(agent));
        realm.enable_shell(false, false);
        realm.enable_session();
        let root = Rc::new(root);
        let mut machine = Machine::new(
            Code::Owned(root.clone()),
            Vec::new(),
            0,
            error_trace::Sources::new(Vec::new(), String::new(), false, realm.clone()),
        )?;
        let Machine {
            stack, available, ..
        } = &mut machine;
        stack.pop(available);
        Ok(Self {
            realm,
            root,
            compiler,
            machine: Some(machine),
        })
    }

    /// Evaluate one script. The instruction budget applies to this request
    /// alone and is replenished by the caller between requests. A refusal or
    /// an exhausted budget leaves the realm usable; a broken invariant ends
    /// the session and every later request reports it.
    pub(crate) fn evaluate(
        &mut self,
        source: &[u16],
        budget: usize,
        print: B,
        host: impl FnMut(B, &[RuntimeValue], Runtime<'_>, &[u16]) -> Result<RuntimeValue, Error>,
    ) -> Result<Outcome, Error> {
        if source.len() > MAX_REQUEST_SOURCE {
            return Err(Error::Unsupported {
                offset: 0,
                opcode: "session source limit",
            });
        }
        let machine = self.machine.as_mut().ok_or(Error::Heap)?;
        machine.stack.budget = budget;
        machine.stack.completion = None;
        if machine.stack.retired_words >= MAX_STACK_WORDS / 16 {
            let Machine {
                stack, available, ..
            } = machine;
            stack.reclaim(&self.realm, available, None)?;
        }
        if let Some(value) = Self::enter(machine, &self.realm, &self.compiler, source)? {
            return Ok(Outcome::Thrown(value));
        }
        let result = drive_in_place(
            machine,
            &self.root,
            self.realm.clone(),
            (&[], "", None),
            print,
            host,
            None,
            #[cfg(feature = "baseline-jit")]
            None,
        );
        match result {
            Ok(_) => match machine.stack.completion.take() {
                Some(Ok(value)) => Ok(Outcome::Value(value)),
                Some(Err(Error::Thrown { value, .. })) => Ok(Outcome::Thrown(value)),
                Some(Err(error)) => Err(self.recover(error)),
                None => Err(self.recover(Error::Heap)),
            },
            Err(error) => Err(self.recover(error)),
        }
    }

    /// Compile and activate the request. A thrown error is the result.
    fn enter(
        machine: &mut Machine<'static, B>,
        realm: &Rc<Realm>,
        compiler: &EvalCompiler<B>,
        source: &[u16],
    ) -> Result<Option<RuntimeValue>, Error> {
        let Machine {
            functions,
            dynamic,
            available,
            stack,
            ..
        } = machine;
        let code = match dynamic.compile(
            Some(compiler),
            (dynamic::Input::Session(source.to_vec()), None),
            functions,
            Runtime::new(realm),
            0,
            &mut stack.budget,
        ) {
            Ok(code) => code,
            Err(Error::Thrown { value, .. }) => return Ok(Some(value)),
            Err(error) => return Err(error),
        };
        let parent = Link {
            frame: 0,
            version: stack.frame(0).version,
        };
        match stack.activate(code, &[], parent, None, realm, available)? {
            Some(child) => {
                stack.push(child);
                Ok(None)
            }
            None => Err(Error::StackOverflow),
        }
    }

    /// Drop the frames and queued work of a request that failed in the engine
    /// and keep the realm. An invariant failure ends the session instead.
    fn recover(&mut self, error: Error) -> Error {
        if matches!(error, Error::Heap) {
            self.machine = None;
        } else if let Some(Machine {
            available, stack, ..
        }) = self.machine.as_mut()
        {
            while !stack.live.is_empty() {
                stack.pop(available);
            }
            stack.tasks.abandon();
            stack.completion = None;
        }
        error
    }
}
