# SPDX-License-Identifier: BSD-3-Clause
"""Build temporary counters in CARGO_TARGET_DIR. No edits to production sources."""
from pathlib import Path
import os
import shutil
import subprocess as sp
import tempfile

here = Path(__file__).resolve().parent


def build():
    target = Path(os.environ["CARGO_TARGET_DIR"]) / "04-2" / "instrumented"
    target.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=target) as tmp:
        root = Path(tmp)
        for file in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml"):
            shutil.copy(file, root)
        src = root / "src"
        shutil.copytree("src", src)
        (root / "tests").symlink_to(Path("tests").resolve(), target_is_directory=True)

        def replace(file, marker, text):
            path = src / file
            original = path.read_text()
            if original.count(marker) != 1:
                raise RuntimeError((file, marker, original.count(marker)))
            path.write_text(original.replace(marker, text))

        shutil.copy(here / "counters.rs", src / "bytecode")
        replace("bytecode.rs", "mod operand;", "mod operand;\npub mod counters;")
        replace("bin/jsc.rs", "fn main() -> ExitCode {", """
fn main() -> ExitCode {
    let status = measured_main();
    jsc_rs::bytecode::counters::report();
    status
}
fn measured_main() -> ExitCode {""")
        replace("emitter.rs", "let width = encoding::write(&mut self.code.bytes, op, values, minimum)?;",
                "let width = encoding::write(&mut self.code.bytes, op, values, crate::bytecode::counters::minimum(minimum))?;")
        replace("emitter.rs", "Ok(self.code)", """
        for decoded in crate::bytecode::instructions(&self.code.bytes) {
            crate::bytecode::counters::record(decoded.map_err(EmitError::InvalidStream)?, "emitted");
        }
        Ok(self.code)""")

        # Commit an inline instruction at the next loop header, including
        # continue paths. Record transfers to the stack separately from returns.
        vm = "interpreter.rs"
        replace(vm, "match self.resume_at(stream, pc, budget, realm, arguments, source, cache, &mut at) {", """
        let mut pending = None;
        let outcome = self.resume_at(stream, pc, budget, realm, arguments, source, cache, &mut at, &mut pending);
        if let Some(site) = pending {
            let event = match &outcome {
                Ok(Exit::Return(_)) => "completed",
                Ok(_) => "transfer",
                Err(Error::Unsupported { .. }) => "unsupported",
                Err(Error::Thrown { .. } | Error::SymbolType(_)) => "threw",
                Err(_) => "other_error",
            };
            bytecode::counters::record(bytecode::decode_at(stream, site)?, event);
        }
        match outcome {""")
        replace(vm, "at: &mut usize,\n    ) -> Result<Exit, Error> {",
                "at: &mut usize, pending: &mut Option<usize>,\n    ) -> Result<Exit, Error> {")
        replace(vm, "loop {\n            #[cfg(feature = \"baseline-jit\")]\n            if source.stop_at", """
        loop {
            if let Some(site) = pending.take() {
                bytecode::counters::record(bytecode::decode_at(stream, site)?, "completed");
            }
            #[cfg(feature = "baseline-jit")]
            if source.stop_at""")
        replace(vm, "let opcode = inst.opcode().name;", """
            *pending = Some(pc);
            bytecode::counters::step(inst, 0);
            let opcode = inst.opcode().name;""")

        # Record the actual transitions within the fused Rust handlers.
        # Native cursor open installs its cursor instead of a JS .next lookup.
        def before(marker, index):
            replace(vm, marker, f"bytecode::counters::step(inst, {index});\n" + marker)

        before("return Ok(Exit::Call {\n                        offset,\n                        resume: pc,", 1)
        before("self.write(reg(0)?, state)?;\n                    self.write(reg(1)?, Word::from_u32(0).into())?;", 1)
        before("self.write(reg(0)?, Word::FALSE.into())?;\n                        self.write(reg(3)?, Word::from_u32(index).into())?;", 1)
        before("let value = if matches!(target, RuntimeValue::Object(_)) {", 2)
        before("self.write(reg(0)?, Word::from_bool(step.is_none()).into())?;", 1)
        before("self.write(reg(3)?, Word::from_u32(index).into())?;\n                        self.write(reg(1)?, item)?;", 2)
        replace(vm, "realm.instance_of(&value, &constructor, offset, text, budget)?",
                "realm.instance_of(&value, &constructor, offset, text, budget, |step| bytecode::counters::step(inst, step))?")
        obj = "interpreter/object/constructors.rs"
        replace(obj, "budget: &mut usize,\n    ) -> Result<Option<bool>, Error> {",
                "budget: &mut usize, trace: impl Fn(usize),\n    ) -> Result<Option<bool>, Error> {")
        replace(obj, 'let R::Object(prototype) = constructor.get(&R::text("prototype"))? else {',
                'trace(1); let R::Object(prototype) = constructor.get(&R::text("prototype"))? else {')
        replace(obj, "let mut current = object.identity();", "trace(2); let mut current = object.identity();")

        # Observe the integrated host implementation as well as the dispatch.
        replace(obj, 'let parent = match base.get(&R::text("prototype"))?', """
            if std::env::var_os("TRACE_SYMBOL").is_some() {
                eprintln!("heritage accepted\\t{}", String::from_utf16_lossy(site.text));
            }
            let parent = match base.get(&R::text("prototype"))?""")
        replace(obj, 'return Err(self.throw_type_error("The superclass is not a constructor.", site));', """
            if std::env::var_os("TRACE_SYMBOL").is_some() {
                eprintln!("heritage rejected\\t{}", String::from_utf16_lossy(site.text));
            }
            return Err(self.throw_type_error("The superclass is not a constructor.", site));""")
        replace("interpreter/stack.rs", 'Some("Symbol")', """
                        if std::env::var_os("TRACE_SYMBOL").is_some() {
                            eprintln!("construct Symbol\\tpc={offset}\\targc={}", args.len());
                        }
                        Some("Symbol")""")
        replace(obj, "let mut parts = error_description(target);", """
        if std::env::var_os("TRACE_SYMBOL").is_some() {
            eprintln!("not_constructor\\tsuper={super_call}\\t{text}");
        }
        let mut parts = error_description(target);""")
        replace("compiler/builtins.rs", "Host::Symbol(method) => {\n                if self.construct {", """
            Host::Symbol(method) => {
                if std::env::var_os("TRACE_SYMBOL").is_some() {
                    eprintln!("direct Symbol\\tconstruct={}\\t{}", self.construct, call_text(site));
                }
                if self.construct {""")

        sp.run(["cargo", "build", "--locked", "--lib", "--bin", "jsc",
                "--target-dir", str(target)], cwd=root, check=True)

    # Replay the independent one-opcode frames through the same counters.
    raw = (here.parent / "raw_frames.rs").read_text()
    assert raw.count("    Ok(())\n}") == 1
    raw = raw.replace("    Ok(())\n}", "    jsc_rs::bytecode::counters::report();\n    Ok(())\n}")
    (target / "raw.rs").write_text(raw)
    deps = target / "debug" / "deps"
    sp.run(["rustc", "--edition", "2024", "--extern", f"jsc_rs={deps}/libjsc_rs.rlib",
            "-L", f"dependency={deps}", target / "raw.rs", "-o", target / "raw"], check=True)
    return target


if __name__ == "__main__":
    build()
