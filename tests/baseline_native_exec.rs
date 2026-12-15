// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use jsc_rs::baseline::x86_64::{Condition, Gpr, X86_64Encoder, Xmm};
use jsc_rs::baseline::{CompileError, compile_script_function};
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use jsc_rs::baseline::{
    NativeExecution, RefusalReason, SlowExitReason, compile_baseline_candidate,
    compile_script_entry,
};
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use jsc_rs::bytecode::decode_at;
use jsc_rs::compiler::compile;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use jsc_rs::interpreter::{self, RuntimeValue};
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use jsc_rs::tiering::Event;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use jsc_rs::values::ValueBits;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use std::fs;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use std::path::{Path, PathBuf};
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use std::process::Command;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
struct TempFile {
    path: PathBuf,
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
impl TempFile {
    fn new(prefix: &str, ext: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"));
        fs::create_dir_all(dir).expect("create cargo target tmp dir");
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = dir.join(format!("{prefix}_{pid}_{id}.{ext}"));
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn assemble_x86_64_intel(asm: &str) -> Vec<u8> {
    let src = TempFile::new("baseline_native_asm", "s");
    let obj = TempFile::new("baseline_native_asm", "o");
    let bin = TempFile::new("baseline_native_asm", "bin");

    let full_src = format!(".intel_syntax noprefix\n.text\n{asm}\n");
    fs::write(src.path(), full_src).expect("write reference assembly");

    let as_out = Command::new("as")
        .arg("--64")
        .arg(src.path())
        .arg("-o")
        .arg(obj.path())
        .output()
        .expect("invoke GNU as");
    assert!(
        as_out.status.success(),
        "as failed for:\n{asm}\nstderr: {}",
        String::from_utf8_lossy(&as_out.stderr)
    );

    let objcopy_out = Command::new("objcopy")
        .args(["-O", "binary", "-j", ".text"])
        .arg(obj.path())
        .arg(bin.path())
        .output()
        .expect("invoke objcopy");
    assert!(
        objcopy_out.status.success(),
        "objcopy failed: {}",
        String::from_utf8_lossy(&objcopy_out.stderr)
    );

    fs::read(bin.path()).expect("read assembled binary")
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn verify_objdump_decodes_all(bytes: &[u8]) {
    let bin = TempFile::new("baseline_native_disasm", "bin");
    fs::write(bin.path(), bytes).expect("write raw machine code for objdump");

    let output = Command::new("objdump")
        .args(["-D", "-b", "binary", "-m", "i386:x86-64", "-M", "intel"])
        .arg(bin.path())
        .output()
        .expect("invoke objdump");
    assert!(
        output.status.success(),
        "objdump failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("utf-8 objdump");
    assert!(!stdout.contains("(bad)"), "invalid encoding:\n{stdout}");

    let mut decoded_bytes = 0usize;
    for line in stdout.lines() {
        let trimmed = line.trim();
        let Some((addr_part, rest)) = trimmed.split_once(":\t") else {
            continue;
        };
        if usize::from_str_radix(addr_part.trim(), 16).is_err() {
            continue;
        }
        let hex_part = rest.split('\t').next().unwrap_or("").trim();
        decoded_bytes += hex_part.split_whitespace().count();
    }
    assert_eq!(
        decoded_bytes,
        bytes.len(),
        "objdump decoded {decoded_bytes} of {} bytes:\n{stdout}",
        bytes.len()
    );
}

fn compile_js(source: &str) -> jsc_rs::compiler::Script {
    let utf16: Vec<u16> = source.encode_utf16().collect();
    compile(&utf16).expect("compile js")
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn i32_val(v: i32) -> RuntimeValue {
    RuntimeValue::Scalar(ValueBits::from_i32(v))
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn str_val(s: &str) -> RuntimeValue {
    RuntimeValue::String(s.encode_utf16().collect::<Vec<_>>().into())
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn disassemble_text(bytes: &[u8]) -> String {
    let bin = TempFile::new("baseline_native_disasm", "bin");
    fs::write(bin.path(), bytes).expect("write raw machine code for objdump");
    let output = Command::new("objdump")
        .args(["-D", "-b", "binary", "-m", "i386:x86-64", "-M", "intel"])
        .arg(bin.path())
        .output()
        .expect("invoke objdump");
    assert!(
        output.status.success(),
        "objdump failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("utf-8 objdump")
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn extended_x86_64_function_encodings_match_gnu_as() {
    let mut enc = X86_64Encoder::new();
    let mut asm = String::new();

    for reg in [Gpr::Rbx, Gpr::Rbp, Gpr::R12, Gpr::R13, Gpr::R14, Gpr::R15] {
        enc.push_r(reg);
        asm.push_str(&format!("push {}\n", reg.name()));
        enc.pop_r(reg);
        asm.push_str(&format!("pop {}\n", reg.name()));
    }

    // Memory loads/stores covering no-disp, disp8, disp32, rbp (noBase), and r12 (SIB).
    for base in [Gpr::Rbx, Gpr::Rbp, Gpr::R12, Gpr::R15] {
        for disp in [0, 8, -8, 127, -128, 128, 4096] {
            enc.movq_mr(disp, base, Gpr::Rax);
            asm.push_str(&format!("mov rax, [{} + {disp}]\n", base.name()));
            enc.movq_mr(disp, base, Gpr::R10);
            asm.push_str(&format!("mov r10, [{} + {disp}]\n", base.name()));
            enc.movq_rm(Gpr::Rsi, disp, base);
            asm.push_str(&format!("mov [{} + {disp}], rsi\n", base.name()));
            enc.movq_i32m(1, disp, base);
            asm.push_str(&format!("mov qword ptr [{} + {disp}], 1\n", base.name()));
        }
    }

    enc.movl_i32r(10, Gpr::Rax);
    asm.push_str("mov eax, 10\n");
    enc.movl_i32r(1000, Gpr::R10);
    asm.push_str("mov r10d, 1000\n");
    enc.movq_i64r(0xfffe_0000_0000_0000, Gpr::R14);
    asm.push_str("movabs r14, 0xfffe000000000000\n");
    enc.xorl_rr(Gpr::Rax, Gpr::Rax);
    asm.push_str("xor eax, eax\n");

    for imm in [-129, -128, -1, 1, 8, 127, 128, 1000] {
        enc.subl_ir(imm, Gpr::Rax);
        asm.push_str(&format!("sub eax, {imm}\n"));
        enc.subl_ir(imm, Gpr::R10);
        asm.push_str(&format!("sub r10d, {imm}\n"));
        enc.addq_ir(imm, Gpr::Rsp);
        asm.push_str(&format!("add rsp, {imm}\n"));
        enc.subq_ir(imm, Gpr::Rsp);
        asm.push_str(&format!("sub rsp, {imm}\n"));
        enc.cmpq_ir(imm, Gpr::Rsi);
        asm.push_str(&format!("cmp rsi, {imm}\n"));
        enc.cmpq_ir(imm, Gpr::Rax);
        asm.push_str(&format!("cmp rax, {imm}\n"));
    }

    enc.decq_r(Gpr::R13);
    asm.push_str("dec r13\n");
    enc.cmpl_rr(Gpr::Rdx, Gpr::Rsi);
    asm.push_str("cmp esi, edx\n");
    enc.testl_rr(Gpr::Rsi, Gpr::Rsi);
    asm.push_str("test esi, esi\n");
    enc.testq_rr(Gpr::R13, Gpr::R13);
    asm.push_str("test r13, r13\n");

    for (cond, mnem) in [
        (Condition::Less, "setl"),
        (Condition::LessOrEqual, "setle"),
        (Condition::Greater, "setg"),
        (Condition::GreaterOrEqual, "setge"),
        (Condition::Equal, "sete"),
        (Condition::NotEqual, "setne"),
    ] {
        enc.setcc_r(cond, Gpr::Rax);
        asm.push_str(&format!("{mnem} al\n"));
        enc.setcc_r(cond, Gpr::Rsi);
        asm.push_str(&format!("{mnem} sil\n"));
        enc.setcc_r(cond, Gpr::R10);
        asm.push_str(&format!("{mnem} r10b\n"));
    }
    enc.movzbl_rr(Gpr::Rax, Gpr::Rax);
    asm.push_str("movzx eax, al\n");
    enc.movzbl_rr(Gpr::Rsi, Gpr::Rax);
    asm.push_str("movzx eax, sil\n");
    enc.movzbl_rr(Gpr::R10, Gpr::R11);
    asm.push_str("movzx r11d, r10b\n");
    enc.ret();
    asm.push_str("ret\n");

    let expected = assemble_x86_64_intel(&asm);
    assert_eq!(enc.bytes(), expected.as_slice());
    verify_objdump_decodes_all(enc.bytes());
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_mapping_enforces_strict_wx_rx_only() {
    let script = compile_js("function add(a, b) { return a + b; }");
    let compiled = compile_script_function(&script, 0).expect("compile add");
    verify_objdump_decodes_all(compiled.code_bytes());

    let (start, end) = compiled.mapping_range();
    assert!(start < end && start != 0);

    let maps = fs::read_to_string("/proc/self/maps").expect("read /proc/self/maps");
    let mut found = false;
    for line in maps.lines() {
        let mut fields = line.split_whitespace();
        let Some(range) = fields.next() else { continue };
        let Some(perms) = fields.next() else { continue };
        let Some((lo, hi)) = range.split_once('-') else {
            continue;
        };
        let Ok(lo) = usize::from_str_radix(lo, 16) else {
            continue;
        };
        let Ok(hi) = usize::from_str_radix(hi, 16) else {
            continue;
        };
        if lo <= start && end <= hi {
            assert_eq!(
                perms, "r-xp",
                "JIT mapping must be strictly RX (W^X), never RWX: {line}"
            );
            found = true;
            break;
        }
    }
    assert!(
        found,
        "compiled code range {start:#x}-{end:#x} not found in /proc/self/maps"
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_executes_arithmetic_comparisons_branches_loops_and_non_scalar_passthrough() {
    let script = compile_js(
        "function arith(a, b) {
             let x = a + b;
             let y = x - 7;
             y++;
             y--;
             return y + 1000;
         }
         function cmpAll(a, b) {
             let mask = 0;
             if (a < b) mask = mask + 1;
             if (a <= b) mask = mask + 2;
             if (a > b) mask = mask + 4;
             if (a >= b) mask = mask + 8;
             if (a == b) mask = mask + 16;
             if (a != b) mask = mask + 32;
             if (a === b) mask = mask + 64;
             if (a !== b) mask = mask + 128;
             return mask;
         }
         function sumTo(n) {
             let s = 0;
             let i = 0;
             while (i < n) {
                 s = s + i;
                 i++;
             }
             return s;
         }
         function fibIter(n) {
             let a = 0;
             let b = 1;
             for (var i = 0; i < n; i++) {
                 let next = a + b;
                 a = b;
                 b = next;
             }
             return a;
         }
         function pick(flag, left, right) {
             if (flag) return left;
             return right;
         }",
    );

    // 0: arith
    let arith = compile_script_function(&script, 0).expect("compile arith");
    verify_objdump_decodes_all(arith.code_bytes());
    let NativeExecution::Return { value, .. } = arith
        .execute_entry(&[i32_val(19), i32_val(23)], 10_000)
        .unwrap()
    else {
        panic!("expected native return");
    };
    assert_eq!(value, i32_val(1035));

    // 1: cmpAll (less, equal, greater, signed extremes)
    let cmp_all = compile_script_function(&script, 1).expect("compile cmpAll");
    verify_objdump_decodes_all(cmp_all.code_bytes());
    for (a, b, expected) in [
        (-5, 3, 1 + 2 + 32 + 128),
        (7, 7, 2 + 8 + 16 + 64),
        (10, -2, 4 + 8 + 32 + 128),
        (i32::MIN, i32::MAX, 1 + 2 + 32 + 128),
    ] {
        let NativeExecution::Return { value, .. } = cmp_all
            .execute_entry(&[i32_val(a), i32_val(b)], 10_000)
            .unwrap()
        else {
            panic!("expected native return for cmpAll({a}, {b})");
        };
        assert_eq!(value, i32_val(expected));
    }

    // 2: sumTo(100) = 4950
    let sum_to = compile_script_function(&script, 2).expect("compile sumTo");
    verify_objdump_decodes_all(sum_to.code_bytes());
    let NativeExecution::Return { value, .. } =
        sum_to.execute_entry(&[i32_val(100)], 100_000).unwrap()
    else {
        panic!("expected native return for sumTo");
    };
    assert_eq!(value, i32_val(4950));

    // 3: fibIter(20) = 6765
    let fib = compile_script_function(&script, 3).expect("compile fibIter");
    verify_objdump_decodes_all(fib.code_bytes());
    let NativeExecution::Return { value, .. } = fib.execute_entry(&[i32_val(20)], 100_000).unwrap()
    else {
        panic!("expected native return for fibIter");
    };
    assert_eq!(value, i32_val(6765));

    // 4: pick with Int32 truthiness + non-scalar string passthrough
    let pick = compile_script_function(&script, 4).expect("compile pick");
    let NativeExecution::Return { value, .. } = pick
        .execute_entry(&[i32_val(1), str_val("yes"), str_val("no")], 10_000)
        .unwrap()
    else {
        panic!("expected native return for pick(1, ...)");
    };
    assert_eq!(value, str_val("yes"));

    let NativeExecution::Return { value, .. } = pick
        .execute_entry(&[i32_val(0), str_val("yes"), str_val("no")], 10_000)
        .unwrap()
    else {
        panic!("expected native return for pick(0, ...)");
    };
    assert_eq!(value, str_val("no"));
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_large_frame_initializes_all_locals_and_preserves_slow_exit_state() {
    // >16 locals exercises the looped op_enter undefined initializer.
    let mut body = String::from("function big(a, b) {");
    for i in 0..24 {
        body.push_str(&format!("let v{i} = {i};"));
    }
    body.push_str("let sum = v23 + a; return sum + b; }");
    let script = compile_js(&body);
    let compiled = compile_script_function(&script, 0).expect("compile big");
    assert!(compiled.locals() > 16);

    let NativeExecution::Return { value, .. } = compiled
        .execute_entry(&[i32_val(10), i32_val(9)], 10_000)
        .unwrap()
    else {
        panic!("expected native return");
    };
    assert_eq!(value, i32_val(42));

    // Overflow stays in the compiled frame, but non-numbers must leave
    // all the earlier stores intact for the interpreter.
    assert_number(
        compiled
            .execute_entry(&[i32_val(10), i32_val(i32::MAX)], 10_000)
            .unwrap(),
        f64::from(i32::MAX) + 33.,
    );
    let mut locals = vec![RuntimeValue::Scalar(ValueBits::UNDEFINED); compiled.locals()];
    let outcome = compiled
        .execute_entry_with_locals(&mut locals, &[i32_val(10), str_val("x")], 10_000)
        .unwrap();
    let NativeExecution::SlowExit {
        pc,
        reason,
        remaining_budget,
    } = outcome
    else {
        panic!("expected non-number slow exit, got {outcome:?}");
    };
    assert_eq!(reason, SlowExitReason::RhsNotInt32);
    assert!(remaining_budget < 10_000);
    let inst = decode_at(&script.function_block(0).unwrap().bytecode().bytes, pc).unwrap();
    assert_eq!(inst.opcode().name, "op_add");
    // Prior local `sum = 23 + 10 = 33` must be visible in the synced locals slice!
    assert!(locals.contains(&i32_val(33)));
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_slow_exit_covers_increment_overflow_strings_and_non_int32_conditions() {
    let script = compile_js(
        "function addSub(a, b) { let s = a + 1; return s - b; }
         function incOv(x) { x++; return x; }
         function condTest(c) { if (c) return 1; return 2; }",
    );
    let add_sub = compile_script_function(&script, 0).unwrap();
    let inc_ov = compile_script_function(&script, 1).unwrap();
    let cond_test = compile_script_function(&script, 2).unwrap();

    let neg_zero = RuntimeValue::Scalar(ValueBits::from_number_purified(-0.0));
    assert_number(
        add_sub
            .execute_entry(&[neg_zero.clone(), i32_val(5)], 10000)
            .unwrap(),
        -4.,
    );
    let NativeExecution::SlowExit { pc, reason, .. } = add_sub
        .execute_entry(&[str_val("a"), i32_val(5)], 10_000)
        .unwrap()
    else {
        panic!("expected lhs tag mismatch slow exit");
    };
    assert_eq!(reason, SlowExitReason::LhsNotInt32);
    assert_eq!(
        decode_at(&script.function_block(0).unwrap().bytecode().bytes, pc)
            .unwrap()
            .opcode()
            .name,
        "op_add"
    );

    // String on RHS of `s - b` after `s = a + 1` succeeded natively!
    let mut locals = vec![RuntimeValue::Scalar(ValueBits::UNDEFINED); add_sub.locals()];
    let NativeExecution::SlowExit { pc, reason, .. } = add_sub
        .execute_entry_with_locals(&mut locals, &[i32_val(41), str_val("3")], 10_000)
        .unwrap()
    else {
        panic!("expected rhs tag mismatch slow exit");
    };
    assert_eq!(reason, SlowExitReason::RhsNotInt32);
    assert_eq!(
        decode_at(&script.function_block(0).unwrap().bytecode().bytes, pc)
            .unwrap()
            .opcode()
            .name,
        "op_sub"
    );
    assert!(locals.contains(&i32_val(42)));

    // op_inc on i32::MAX promotes natively to canonical Double(2147483648.0), while a non-number
    // operand slow-exits before modifying the local.
    let NativeExecution::Return { value, .. } =
        inc_ov.execute_entry(&[i32_val(i32::MAX)], 10_000).unwrap()
    else {
        panic!("expected native double promotion on i32::MAX++");
    };
    assert_eq!(
        value.as_scalar().unwrap().raw(),
        ValueBits::from_number_purified(2_147_483_648.0).raw()
    );
    let NativeExecution::SlowExit { pc, reason, .. } =
        inc_ov.execute_entry(&[str_val("5")], 10_000).unwrap()
    else {
        panic!("expected slow exit for non-number op_inc/op_to_numeric");
    };
    assert_eq!(reason, SlowExitReason::LhsNotInt32);
    assert!(matches!(
        decode_at(&script.function_block(1).unwrap().bytecode().bytes, pc)
            .unwrap()
            .opcode()
            .name,
        "op_to_numeric" | "op_inc"
    ));

    // Null, undefined, -0.0, and NaN are handled natively as falsy in `if (c)` (`op_jfalse`),
    // non-zero doubles (`1.5`, `±Infinity`) are natively truthy, while strings (`"ok"`, `""`)
    // take `NonInt32OrBooleanCondition` slow exits.
    for falsy in [
        RuntimeValue::Scalar(ValueBits::NULL),
        RuntimeValue::Scalar(ValueBits::UNDEFINED),
        neg_zero,
        RuntimeValue::Scalar(ValueBits::nan()),
    ] {
        let NativeExecution::Return { value, .. } =
            cond_test.execute_entry(&[falsy], 10_000).unwrap()
        else {
            panic!("expected native falsy return in op_jfalse");
        };
        assert_eq!(value, i32_val(2));
    }
    for truthy in [
        RuntimeValue::Scalar(ValueBits::from_number_purified(1.5)),
        RuntimeValue::Scalar(ValueBits::from_number_purified(f64::INFINITY)),
        RuntimeValue::Scalar(ValueBits::from_number_purified(f64::NEG_INFINITY)),
    ] {
        let NativeExecution::Return { value, .. } =
            cond_test.execute_entry(&[truthy], 10_000).unwrap()
        else {
            panic!("expected native truthy return in op_jfalse");
        };
        assert_eq!(value, i32_val(1));
    }

    for val in [str_val("ok"), str_val("")] {
        let NativeExecution::SlowExit { pc, reason, .. } =
            cond_test.execute_entry(&[val], 10_000).unwrap()
        else {
            panic!("expected NonInt32OrBooleanCondition slow exit");
        };
        assert_eq!(reason, SlowExitReason::NonInt32OrBooleanCondition);
        assert_eq!(
            decode_at(&script.function_block(2).unwrap().bytecode().bytes, pc)
                .unwrap()
                .opcode()
                .name,
            "op_jfalse"
        );
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_enforces_exact_budget_parity_with_interpreter_on_hot_and_infinite_loops() {
    let script = compile_js(
        "let s = 0;
         let i = 0;
         while (i < 500) {
             s = s + i;
             i++;
         }
         s;",
    );
    let compiled = compile_script_entry(&script).expect("compile script entry");

    for budget in [0usize, 1, 2, 5, 17, 100, 500] {
        let interp_err = script.execute_interpreted_value(budget).unwrap_err();
        let native_out = compiled.execute_entry(&[], budget).unwrap();
        let interpreter::Error::BudgetExceeded(expected_pc) = interp_err else {
            panic!("expected interpreter BudgetExceeded for budget={budget}, got {interp_err:?}");
        };
        assert_eq!(
            native_out,
            NativeExecution::BudgetExceeded { pc: expected_pc },
            "native budget exit pc must match interpreter exactly for budget={budget}"
        );
    }

    // Infinite loop must exit deterministically without hanging.
    let inf = compile_js("while (true) {}");
    let inf_compiled = compile_script_entry(&inf).expect("compile infinite loop");
    let interpreter::Error::BudgetExceeded(expected_pc) = inf.execute_value(250).unwrap_err()
    else {
        panic!("expected interpreter BudgetExceeded on infinite loop");
    };
    assert_eq!(
        inf_compiled.execute_entry(&[], 250).unwrap(),
        NativeExecution::BudgetExceeded { pc: expected_pc }
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn baseline_candidate_osr_loop_entry_and_refusals() {
    // Warm up a hot loop so Script::baseline_candidates() emits an Event::Loop candidate.
    let script = compile_js(
        "let s = 0;
         let i = 0;
         while (i < 600) {
             s = s + i;
             i = i + 1;
         }
         s;",
    );
    assert_eq!(script.execute_value(100_000).unwrap(), i32_val(179_700));
    let candidates: Vec<_> = script.baseline_candidates().collect();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].function_index(), None);
    assert_eq!(candidates[0].opportunity().event, Event::Loop);

    let compiled = compile_baseline_candidate(candidates[0]).expect("compile OSR candidate");
    let loop_offset = compiled.osr_bytecode_offset().expect("OSR loop entry");
    assert_eq!(loop_offset, candidates[0].opportunity().offset);

    // Run full entry natively and confirm exact match with interpreter.
    let NativeExecution::Return { value, .. } = compiled.execute_entry(&[], 100_000).unwrap()
    else {
        panic!("expected native return");
    };
    assert_eq!(value, i32_val(179_700));

    // Also verify OSR entry resumes mid-loop when entered at `loop_offset` with pre-populated locals
    // and rejects invalid OSR offsets.
    assert!(
        compiled
            .execute_osr_with_locals(0, &mut vec![i32_val(0); compiled.locals()], &[], 100)
            .is_err()
    );
    let mut osr_locals = vec![RuntimeValue::Scalar(ValueBits::UNDEFINED); compiled.locals()];
    // Run until budget expires right at `loop_offset` to capture an authentic mid-loop frame!
    let mut probe_budget = 1usize;
    loop {
        let mut frame = vec![RuntimeValue::Scalar(ValueBits::UNDEFINED); compiled.locals()];
        if let NativeExecution::BudgetExceeded { pc } = compiled
            .execute_entry_with_locals(&mut frame, &[], probe_budget)
            .unwrap()
            && pc == loop_offset
        {
            osr_locals = frame;
            break;
        }
        probe_budget += 1;
        assert!(
            probe_budget < 200,
            "failed to reach op_loop_hint within 200 steps"
        );
    }
    let NativeExecution::Return { value, .. } = compiled
        .execute_osr_with_locals(loop_offset, &mut osr_locals, &[], 100_000)
        .unwrap()
    else {
        panic!("expected OSR entry to complete loop and return");
    };
    assert_eq!(value, i32_val(179_700));

    // Exception handlers now compile natively and slow-exit cleanly on `op_throw`.
    let with_try = compile_js(
        "function f(x) { try { if (x < 0) throw x; return x + 1; } catch (e) { return -e; } }",
    );
    let compiled_try = compile_script_function(&with_try, 0).expect("try/catch compiles");
    assert!(compiled_try.has_exception_handlers());
    let NativeExecution::Return {
        value,
        remaining_budget,
    } = compiled_try.execute_entry(&[i32_val(5)], 50).unwrap()
    else {
        panic!("expected Return on non-throwing try path");
    };
    assert_eq!(value, i32_val(6));
    assert!(remaining_budget > 0 && remaining_budget < 50);
    let NativeExecution::SlowExit { reason, .. } =
        compiled_try.execute_entry(&[i32_val(-3)], 50).unwrap()
    else {
        panic!("expected SlowExit::Throw on negative input");
    };
    assert_eq!(reason, SlowExitReason::Throw);

    // Refusals: eval sites, async/constructor kinds, unsupported opcodes, out-of-range.

    let with_eval = compile_js("function e(s) { return eval(s); }");
    assert_eq!(
        compile_script_function(&with_eval, 0).unwrap_err(),
        CompileError::Refused(RefusalReason::HasEvalSites)
    );

    let with_async = compile_js("async function a(x) { return x + 1; }");
    assert_eq!(
        compile_script_function(&with_async, 0).unwrap_err(),
        CompileError::Refused(RefusalReason::UnsupportedFunctionKind("async"))
    );

    let with_class = compile_js("class Box { constructor(x) { this.x = x; } }");
    assert_eq!(
        compile_script_function(&with_class, 0).unwrap_err(),
        CompileError::Refused(RefusalReason::UnsupportedFunctionKind("class constructor"))
    );

    let with_prop = compile_js("function g(o) { return o.x; }");
    let compiled_prop = compile_script_function(&with_prop, 0).expect("property read compiles");
    assert_eq!(compiled_prop.property_resume_offsets().len(), 1);

    let with_delete = compile_js("function d(o) { return delete o.x; }");
    assert!(matches!(
        compile_script_function(&with_delete, 0),
        Err(CompileError::Refused(
            RefusalReason::UnsupportedOpcode { .. }
        ))
    ));

    assert!(matches!(
        compile_script_function(&with_prop, 99),
        Err(CompileError::Refused(RefusalReason::FunctionOutOfRange {
            index: 99,
            len: 1
        }))
    ));
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_executes_bitwise_and_shift_ops_with_exact_js_semantics_and_slow_exits() {
    let source = "
        function mixBits(a, b) {
            let t1 = (a & b) | (a ^ b);
            let t2 = ~t1;
            let t3 = (t2 & 0x0f0f0f0f) ^ (a & -1);
            let t4 = (t3 | 0) ^ 0;
            let s1 = (a << b) ^ (b >> 1);
            let s2 = (a >>> 1) ^ (1 << (b & 7));
            let s3 = (a << 0) ^ (a >> 0) ^ (a << 33);
            return (t4 ^ s1 ^ s2 ^ s3) | 0;
        }
        function ushr(a, b) {
            return a >>> b;
        }
        function bitAndAlias(a, b) {
            let x = a;
            x = x & b;
            return x;
        }
        function bitNot(a) {
            return ~a;
        }
        function negInt(a) {
            return -a;
        }
    ";
    let script = compile_js(source);

    let mix = compile_script_function(&script, 0).expect("compile mixBits");
    verify_objdump_decodes_all(mix.code_bytes());
    for (a, b) in [
        (0, 0),
        (1, 3),
        (-1, 1),
        (-1, -1),
        (i32::MAX, 31),
        (i32::MIN, 32),
        (0x1234_5678, 33),
        (-0x55aa_55aa, -5),
    ] {
        let call_src = format!("{source}\nmixBits({a}, {b});");
        let expected = compile_js(&call_src)
            .execute_interpreted_value(100_000)
            .unwrap();
        let NativeExecution::Return { value, .. } = mix
            .execute_entry(&[i32_val(a), i32_val(b)], 100_000)
            .unwrap()
        else {
            panic!("expected native return for mixBits({a}, {b})");
        };
        assert_eq!(value, expected, "mismatch for mixBits({a}, {b})");
    }

    // Verify op_urshift + op_unsigned: fast path for non-negative u32, exact Int32Overflow
    // slow exit at op_unsigned when MSB is set (e.g. (-1) >>> 0 === 4294967295).
    let ushr = compile_script_function(&script, 1).expect("compile ushr");
    verify_objdump_decodes_all(ushr.code_bytes());
    let NativeExecution::Return { value, .. } = ushr
        .execute_entry(&[i32_val(-1), i32_val(1)], 10_000)
        .unwrap()
    else {
        panic!("expected fast native return for (-1) >>> 1");
    };
    assert_eq!(value, i32_val(i32::MAX));

    let NativeExecution::Return { value, .. } = ushr
        .execute_entry(&[i32_val(42), i32_val(0)], 10_000)
        .unwrap()
    else {
        panic!("expected fast native return for 42 >>> 0");
    };
    assert_eq!(value, i32_val(42));

    let NativeExecution::SlowExit { pc, reason, .. } = ushr
        .execute_entry(&[i32_val(-1), i32_val(0)], 10_000)
        .unwrap()
    else {
        panic!("expected op_unsigned slow exit for (-1) >>> 0");
    };
    assert_eq!(reason, SlowExitReason::Int32Overflow);
    let inst = decode_at(&script.function_block(1).unwrap().bytecode().bytes, pc).unwrap();
    assert_eq!(inst.opcode().name, "op_unsigned");

    // Non-Int32 slow exits preserve aliased destination local untouched.
    let alias = compile_script_function(&script, 2).expect("compile bitAndAlias");
    let mut locals = vec![RuntimeValue::Scalar(ValueBits::UNDEFINED); alias.locals()];
    let NativeExecution::SlowExit { pc, reason, .. } = alias
        .execute_entry_with_locals(
            &mut locals,
            &[
                i32_val(77),
                RuntimeValue::Scalar(ValueBits::from_number_purified(3.5)),
            ],
            10_000,
        )
        .unwrap()
    else {
        panic!("expected RhsNotInt32 slow exit for 77 & 3.5");
    };
    assert_eq!(reason, SlowExitReason::RhsNotInt32);
    let inst = decode_at(&script.function_block(2).unwrap().bytecode().bytes, pc).unwrap();
    assert_eq!(inst.opcode().name, "op_bitand");
    // `x` was initialized to 77 before `x = x & b` faulted and must still be 77.
    assert!(locals.contains(&i32_val(77)));

    // op_bitnot fast path and -0.0 / string slow exits.
    let bitnot = compile_script_function(&script, 3).expect("compile bitNot");
    let NativeExecution::Return { value, .. } =
        bitnot.execute_entry(&[i32_val(0)], 10_000).unwrap()
    else {
        panic!("expected fast return for ~0");
    };
    assert_eq!(value, i32_val(-1));

    for bad in [
        RuntimeValue::Scalar(ValueBits::from_number_purified(-0.0)),
        str_val("5"),
        RuntimeValue::Scalar(ValueBits::UNDEFINED),
    ] {
        let NativeExecution::SlowExit { pc, reason, .. } =
            bitnot.execute_entry(&[bad], 10_000).unwrap()
        else {
            panic!("expected LhsNotInt32 slow exit for ~non-int");
        };
        assert_eq!(reason, SlowExitReason::LhsNotInt32);
        let inst = decode_at(&script.function_block(3).unwrap().bytecode().bytes, pc).unwrap();
        assert_eq!(inst.opcode().name, "op_bitnot");
    }

    // A zero or an overflowing negation promotes to a double.
    let neg = compile_script_function(&script, 4).expect("compile negInt");
    verify_objdump_decodes_all(neg.code_bytes());
    let NativeExecution::Return { value, .. } = neg.execute_entry(&[i32_val(42)], 10_000).unwrap()
    else {
        panic!("expected fast return for -42");
    };
    assert_eq!(value, i32_val(-42));
    for boundary in [0, i32::MIN] {
        assert_number(
            neg.execute_entry(&[i32_val(boundary)], 10_000).unwrap(),
            -f64::from(boundary),
        );
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_executes_mul_div_mod_with_exact_js_semantics_and_slow_exits() {
    let source = "
        function mulVar(a, b) { return a * b; }
        function mulConsts(x) {
            let a = x * 1;
            let b = a * 3;
            let c = b * (0 - 2);
            let d = (x * 0) + (0 * 5);
            return c + d;
        }
        function divVar(a, b) { return a / b; }
        function divConsts(x) {
            let a = x / 1;
            let b = a / 2;
            let c = b / (0 - 3);
            return c;
        }
        function modVar(a, b) { return a % b; }
        function modConsts(x) {
            let a = x % 4;
            let b = x % 7;
            let c = x % 1;
            let d = 100 % (x + 10);
            return a + b + c + d;
        }
        function aliasMul(a) {
            let x = a;
            x = x * x;
            return x;
        }
        function divByConstZero(x) { return x / 0; }
        function modByConstZero(x) { return x % 0; }
    ";
    let script = compile_js(source);
    let mul_var = compile_script_function(&script, 0).expect("compile mulVar");
    let mul_consts = compile_script_function(&script, 1).expect("compile mulConsts");
    let div_var = compile_script_function(&script, 2).expect("compile divVar");
    let div_consts = compile_script_function(&script, 3).expect("compile divConsts");
    let mod_var = compile_script_function(&script, 4).expect("compile modVar");
    let mod_consts = compile_script_function(&script, 5).expect("compile modConsts");
    let alias_mul = compile_script_function(&script, 6).expect("compile aliasMul");
    let div_zero = compile_script_function(&script, 7).expect("compile divByConstZero");
    let mod_zero = compile_script_function(&script, 8).expect("compile modByConstZero");

    for compiled in [
        &mul_var,
        &mul_consts,
        &div_var,
        &div_consts,
        &mod_var,
        &mod_consts,
        &alias_mul,
        &div_zero,
        &mod_zero,
    ] {
        verify_objdump_decodes_all(compiled.code_bytes());
    }

    // op_mul fast paths (including +0 * +0, 0 * pos, pos * 0, negative * negative).
    for (a, b, expect) in [
        (0, 0, 0),
        (0, 9, 0),
        (9, 0, 0),
        (6, 7, 42),
        (-6, 7, -42),
        (-6, -7, 42),
        (i32::MAX, 1, i32::MAX),
        (i32::MIN, 1, i32::MIN),
        (46340, 46340, 2_147_395_600),
    ] {
        let NativeExecution::Return { value, .. } = mul_var
            .execute_entry(&[i32_val(a), i32_val(b)], 10_000)
            .unwrap()
        else {
            panic!("expected fast native return for mulVar({a}, {b})");
        };
        assert_eq!(value, i32_val(expect));
    }

    // Numeric edge cases continue in the floating-point path.
    for (a, b) in [
        (0, -5),
        (-5, 0),
        (0, -1),
        (-1, 0),
        (i32::MIN, -1),
        (i32::MAX, 2),
        (65536, 65536),
        (46341, 46341),
    ] {
        assert_number(
            mul_var
                .execute_entry(&[i32_val(a), i32_val(b)], 10_000)
                .unwrap(),
            f64::from(a) * f64::from(b),
        );
    }

    // Constant multiplication including a negative operand times zero.
    let NativeExecution::Return { value, .. } =
        mul_consts.execute_entry(&[i32_val(5)], 10_000).unwrap()
    else {
        panic!("expected fast return for mulConsts(5)");
    };
    assert_eq!(value, i32_val(-30));
    assert_number(
        mul_consts.execute_entry(&[i32_val(-5)], 10000).unwrap(),
        30.0,
    );

    // op_div fast paths (exact integer quotients only, including 0 / pos and i32::MIN / 2).
    for (a, b, expect) in [
        (0, 5, 0),
        (0, 1, 0),
        (42, 7, 6),
        (-42, 7, -6),
        (-42, -7, 6),
        (i32::MIN, 2, -1_073_741_824),
        (i32::MIN, 1, i32::MIN),
        (i32::MIN, i32::MIN, 1),
    ] {
        let NativeExecution::Return { value, .. } = div_var
            .execute_entry(&[i32_val(a), i32_val(b)], 10_000)
            .unwrap()
        else {
            panic!("expected fast return for divVar({a}, {b})");
        };
        assert_eq!(value, i32_val(expect));
    }

    // Numeric edge cases continue in the floating-point path.
    for (a, b) in [
        (5, 0),
        (-5, 0),
        (0, 0),
        (i32::MIN, -1),
        (7, 3),
        (1, -2),
        (0, -5),
        (0, -1),
    ] {
        assert_number(
            div_var
                .execute_entry(&[i32_val(a), i32_val(b)], 10_000)
                .unwrap(),
            f64::from(a) / f64::from(b),
        );
    }

    let NativeExecution::Return { value, .. } =
        div_consts.execute_entry(&[i32_val(12)], 10_000).unwrap()
    else {
        panic!("expected fast return for divConsts(12)");
    };
    assert_eq!(value, i32_val(-2));
    assert_number(
        div_zero.execute_entry(&[i32_val(5)], 10_000).unwrap(),
        f64::INFINITY,
    );

    // op_mod fast paths (including 0 % neg -> +0, neg % pos/neg with non-zero rem).
    for (a, b, expect) in [
        (0, 5, 0),
        (0, -5, 0),
        (17, 5, 2),
        (-17, 5, -2),
        (17, -5, 2),
        (-17, -5, -2),
        (i32::MIN + 1, 4, -3),
        (-1, i32::MIN, -1),
        (1, i32::MIN, 1),
    ] {
        let NativeExecution::Return { value, .. } = mod_var
            .execute_entry(&[i32_val(a), i32_val(b)], 10_000)
            .unwrap()
        else {
            panic!("expected fast return for modVar({a}, {b})");
        };
        assert_eq!(value, i32_val(expect));
    }

    // op_mod slow exits: mod-by-zero, i32::MIN % -1, negative dividend with zero remainder (-0.0).
    for (a, b) in [
        (5, 0),
        (0, 0),
        (i32::MIN, -1),
        (-4, 2),
        (-4, -2),
        (-6, 3),
        (-1, 1),
        (-1, -1),
        (i32::MIN, 2),
        (i32::MIN, i32::MIN),
    ] {
        let NativeExecution::SlowExit { pc, reason, .. } = mod_var
            .execute_entry(&[i32_val(a), i32_val(b)], 10_000)
            .unwrap()
        else {
            panic!("expected slow exit for modVar({a}, {b})");
        };
        assert_eq!(reason, SlowExitReason::Int32Overflow);
        let inst = decode_at(&script.function_block(4).unwrap().bytecode().bytes, pc).unwrap();
        assert_eq!(inst.opcode().name, "op_mod");
    }

    let NativeExecution::Return { value, .. } =
        mod_consts.execute_entry(&[i32_val(15)], 10_000).unwrap()
    else {
        panic!("expected fast return for modConsts(15)");
    };
    assert_eq!(value, i32_val(4)); // (15 % 4) + (15 % 7) + (15 % 1) + (100 % 25)
    assert!(matches!(
        mod_zero.execute_entry(&[i32_val(5)], 10_000).unwrap(),
        NativeExecution::SlowExit {
            reason: SlowExitReason::Int32Overflow,
            ..
        }
    ));

    // Read both aliased operands before writing the promoted result.
    assert_number(
        alias_mul.execute_entry(&[i32_val(50_000)], 10_000).unwrap(),
        2_500_000_000.,
    );
    let mut locals = vec![RuntimeValue::Scalar(ValueBits::UNDEFINED); alias_mul.locals()];
    let NativeExecution::SlowExit { pc, reason, .. } = alias_mul
        .execute_entry_with_locals(&mut locals, &[str_val("7")], 10_000)
        .unwrap()
    else {
        panic!("expected non-number exit")
    };
    assert_eq!(reason, SlowExitReason::LhsNotInt32);
    assert_eq!(
        decode_at(&script.function_block(6).unwrap().bytecode().bytes, pc)
            .unwrap()
            .opcode()
            .name,
        "op_mul"
    );
    assert!(locals.contains(&str_val("7")));
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_executes_broadened_comparison_branches_nullish_not_and_switch() {
    let source = "
        function nullishPick(a, fallback) {
            return a ?? fallback;
        }
        function invertFlag(x) {
            if (!x) return 10;
            return 20;
        }
        function switchDispatch(k) {
            switch (k) {
                case 0: return 100;
                case 1: return 200;
                case null: return 300;
                case undefined: return 400;
                case true: return 500;
                default: return 999;
            }
        }
        function strictPair(a, b) {
            return a === b;
        }
        function looseNull(a) {
            if (a == null) return 1;
            return 0;
        }
    ";
    let script = compile_js(source);
    let nullish = compile_script_function(&script, 0).expect("compile nullishPick");
    let invert = compile_script_function(&script, 1).expect("compile invertFlag");
    let switch_fn = compile_script_function(&script, 2).expect("compile switchDispatch");
    let strict_pair = compile_script_function(&script, 3).expect("compile strictPair");
    let loose_null = compile_script_function(&script, 4).expect("compile looseNull");

    for compiled in [&nullish, &invert, &switch_fn, &strict_pair, &loose_null] {
        verify_objdump_decodes_all(compiled.code_bytes());
    }

    // `a ?? fallback` executes natively across null, undefined, 0, false, and strings!
    for (input, expect) in [
        (RuntimeValue::Scalar(ValueBits::NULL), i32_val(77)),
        (RuntimeValue::Scalar(ValueBits::UNDEFINED), i32_val(77)),
        (i32_val(0), i32_val(0)),
        (
            RuntimeValue::Scalar(ValueBits::from_bool(false)),
            RuntimeValue::Scalar(ValueBits::from_bool(false)),
        ),
        (str_val("keep"), str_val("keep")),
    ] {
        let NativeExecution::Return { value, .. } = nullish
            .execute_entry(&[input, i32_val(77)], 10_000)
            .unwrap()
        else {
            panic!("expected native return for nullishPick");
        };
        assert_eq!(value, expect);
    }

    // `!x` (`op_not`) executes natively for int32, bool, null, undefined; slow-exits on string.
    for (input, expect) in [
        (i32_val(0), 10),
        (i32_val(5), 20),
        (RuntimeValue::Scalar(ValueBits::from_bool(false)), 10),
        (RuntimeValue::Scalar(ValueBits::from_bool(true)), 20),
        (RuntimeValue::Scalar(ValueBits::NULL), 10),
        (RuntimeValue::Scalar(ValueBits::UNDEFINED), 10),
    ] {
        let NativeExecution::Return { value, .. } = invert.execute_entry(&[input], 10_000).unwrap()
        else {
            panic!("expected native return for invertFlag");
        };
        assert_eq!(value, i32_val(expect));
    }
    assert!(matches!(
        invert.execute_entry(&[str_val("x")], 10_000).unwrap(),
        NativeExecution::SlowExit {
            reason: SlowExitReason::NonInt32OrBooleanCondition,
            ..
        }
    ));

    // `switch (k)` (`op_jstricteq`) executes natively for Int32, null, undefined, true, false!
    for (input, expect) in [
        (i32_val(0), 100),
        (i32_val(1), 200),
        (RuntimeValue::Scalar(ValueBits::NULL), 300),
        (RuntimeValue::Scalar(ValueBits::UNDEFINED), 400),
        (RuntimeValue::Scalar(ValueBits::from_bool(true)), 500),
        (RuntimeValue::Scalar(ValueBits::from_bool(false)), 999),
        (i32_val(42), 999),
    ] {
        let NativeExecution::Return { value, .. } =
            switch_fn.execute_entry(&[input], 10_000).unwrap()
        else {
            panic!("expected native return for switchDispatch");
        };
        assert_eq!(value, i32_val(expect));
    }

    // Variable `a === b`: fast path for Int32 and misc immediates against any JSValue,
    // slow exit for doubles (`-0.0`, `NaN`) and two strings.
    for (a, b, expect) in [
        (i32_val(5), i32_val(5), true),
        (
            RuntimeValue::Scalar(ValueBits::NULL),
            RuntimeValue::Scalar(ValueBits::NULL),
            true,
        ),
        (
            RuntimeValue::Scalar(ValueBits::NULL),
            RuntimeValue::Scalar(ValueBits::UNDEFINED),
            false,
        ),
        (
            RuntimeValue::Scalar(ValueBits::from_bool(true)),
            i32_val(1),
            false,
        ),
        (
            RuntimeValue::Scalar(ValueBits::NULL),
            str_val("null"),
            false,
        ),
    ] {
        let NativeExecution::Return { value, .. } =
            strict_pair.execute_entry(&[a, b], 10_000).unwrap()
        else {
            panic!("expected native return for strictPair");
        };
        assert_eq!(value, RuntimeValue::Scalar(ValueBits::from_bool(expect)));
    }
    // Two flat primitive strings compare natively; mixed string vs number still slow-exits.
    let NativeExecution::Return { value, .. } = strict_pair
        .execute_entry(&[str_val("a"), str_val("a")], 10_000)
        .unwrap()
    else {
        panic!("expected native string strict equality return");
    };
    assert_eq!(value, RuntimeValue::Scalar(ValueBits::from_bool(true)));
    assert!(matches!(
        strict_pair
            .execute_entry(&[str_val("1"), i32_val(1)], 10_000)
            .unwrap(),
        NativeExecution::SlowExit {
            reason: SlowExitReason::LhsNotInt32,
            ..
        }
    ));

    // `a == null` executes natively across all JSValues including strings and doubles.
    for (input, expect) in [
        (RuntimeValue::Scalar(ValueBits::NULL), 1),
        (RuntimeValue::Scalar(ValueBits::UNDEFINED), 1),
        (i32_val(0), 0),
        (str_val(""), 0),
        (
            RuntimeValue::Scalar(ValueBits::from_number_purified(-0.0)),
            0,
        ),
    ] {
        let NativeExecution::Return { value, .. } =
            loose_null.execute_entry(&[input], 10_000).unwrap()
        else {
            panic!("expected native return for looseNull");
        };
        assert_eq!(value, i32_val(expect));
    }
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
#[test]
fn unsupported_platform_returns_explicit_platform_error() {
    use jsc_rs::baseline::PlatformError;

    let script = compile_js("function add(a, b) { return a + b; }");
    assert_eq!(
        compile_script_function(&script, 0).unwrap_err(),
        CompileError::Platform(PlatformError::UnsupportedPlatform)
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn assert_number(result: NativeExecution, expected: f64) {
    let NativeExecution::Return { value, .. } = result else {
        panic!("expected native return, got {result:?}")
    };
    let actual = value.as_scalar().unwrap().as_number().unwrap();
    if expected.is_nan() {
        assert!(actual.is_nan());
    } else {
        assert_eq!(
            actual.to_bits(),
            expected.to_bits(),
            "{actual} vs {expected}"
        );
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_mixed_numbers_return_canonical_values_without_exits() {
    let script = compile_js(
        "
        function add(a,b){return a+b}
        function sub(a,b){return a-b}
        function mul(a,b){return a*b}
        function div(a,b){return a/b}
        function neg(a){return -a}
        function constants(a){return (a+0.25)*(-1.5)}
    ",
    );
    let functions = (0..6)
        .map(|i| compile_script_function(&script, i).unwrap())
        .collect::<Vec<_>>();
    let values = [
        0.,
        -0.,
        1.,
        -1.,
        3.125,
        -0.5,
        f64::from(i32::MIN),
        f64::from(i32::MAX),
        2147483648.,
        f64::from_bits(1),
        f64::MAX,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
    ];
    let scalar = |v| RuntimeValue::Scalar(ValueBits::from_number_purified(v));
    for a in values {
        for b in values {
            for (function, expected) in
                functions
                    .iter()
                    .zip([a + b, a - b, a * b, a / b, -a, (a + 0.25) * (-1.5)])
            {
                let outcome = function
                    .execute_entry(&[scalar(a), scalar(b)], 10_000)
                    .unwrap();
                let NativeExecution::Return { value, .. } = outcome else {
                    panic!("unexpected exit for {a}, {b}: {outcome:?}");
                };
                assert_eq!(
                    value.as_scalar().unwrap().raw(),
                    ValueBits::from_number_purified(expected).raw(),
                    "{a}, {b}"
                );
            }
        }
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_mixed_number_comparisons_and_branches_cover_full_edge_matrix() {
    use jsc_rs::bytecode::decode_at;

    let script = compile_js(
        "
        function vLt(a, b) { return a < b; }
        function vLe(a, b) { return a <= b; }
        function vGt(a, b) { return a > b; }
        function vGe(a, b) { return a >= b; }
        function vEq(a, b) { return a == b; }
        function vNe(a, b) { return a != b; }
        function vSeq(a, b) { return a === b; }
        function vSne(a, b) { return a !== b; }

        function bLt(a, b) { if (a < b) return 1; return 0; }
        function bLe(a, b) { if (a <= b) return 1; return 0; }
        function bGt(a, b) { if (a > b) return 1; return 0; }
        function bGe(a, b) { if (a >= b) return 1; return 0; }
        function bEq(a, b) { if (a == b) return 1; return 0; }
        function bNe(a, b) { if (a != b) return 1; return 0; }
        function bSeq(a, b) { if (a === b) return 1; return 0; }
        function bSne(a, b) { if (a !== b) return 1; return 0; }

        function nLt(a, b) { if (!(a < b)) return 1; return 0; }
        function nLe(a, b) { if (!(a <= b)) return 1; return 0; }
        function nGt(a, b) { if (!(a > b)) return 1; return 0; }
        function nGe(a, b) { if (!(a >= b)) return 1; return 0; }

        function constCmp(a) {
            let r = 0;
            if (a < 0) r = r + 1;
            if (0 < a) r = r + 2;
            if (a <= 1.5) r = r + 4;
            if (1.5 <= a) r = r + 8;
            if (a === 0) r = r + 16;
            if (a === 1.5) r = r + 32;
            if (a == 0) r = r + 64;
            if (a != 1.5) r = r + 128;
            if (a !== 0) r = r + 256;
            return r;
        }

        function truthiness(a) {
            let r = 0;
            if (a) r = r + 1;
            let negated = !a; if (negated) r = r + 2;
            if (!!a) r = r + 4;
            if (a || 0) r = r + 8;
            return r;
        }

        function switchNum(a) {
            switch (a) {
                case 0: return 10;
                case 1.5: return 20;
                case -1: return 30;
                default: return 40;
            }
        }
        ",
    );

    // Confirm real compiler-emitted comparison, branch, switch, and truthiness opcodes.
    let mut emitted_ops = std::collections::BTreeSet::new();
    for idx in 0..23 {
        let bytes = &script.function_block(idx).unwrap().bytecode().bytes;
        let mut pc = 0;
        while pc < bytes.len() {
            let inst = decode_at(bytes, pc).unwrap();
            emitted_ops.insert(inst.opcode().name);
            pc += inst.size();
        }
    }
    for required in [
        "op_less",
        "op_lesseq",
        "op_greater",
        "op_greatereq",
        "op_eq",
        "op_neq",
        "op_stricteq",
        "op_nstricteq",
        "op_jstricteq",
        "op_jtrue",
        "op_jfalse",
        "op_not",
    ] {
        assert!(
            emitted_ops.contains(required),
            "expected bytecode fixture to exercise {required}, emitted: {emitted_ops:?}"
        );
    }

    let compiled: Vec<_> = (0..23)
        .map(|i| compile_script_function(&script, i).unwrap())
        .collect();
    let values = [
        f64::NEG_INFINITY,
        -2_147_483_649.0,
        f64::from(i32::MIN),
        -1.5,
        -1.0,
        -0.0,
        0.0,
        1.0,
        1.5,
        f64::from(i32::MAX),
        2_147_483_648.0,
        f64::INFINITY,
        f64::NAN,
    ];
    let scalar = |v| RuntimeValue::Scalar(ValueBits::from_number_purified(v));

    for a in values {
        for b in values {
            let args = [scalar(a), scalar(b)];
            let expected_values = [a < b, a <= b, a > b, a >= b, a == b, a != b, a == b, a != b];
            for (idx, expect) in expected_values.into_iter().enumerate() {
                let NativeExecution::Return { value, .. } =
                    compiled[idx].execute_entry(&args, 10_000).unwrap()
                else {
                    panic!("unexpected exit in value cmp fn {idx} for ({a}, {b})");
                };
                assert_eq!(
                    value,
                    RuntimeValue::Scalar(ValueBits::from_bool(expect)),
                    "value cmp fn {idx} failed for ({a}, {b})"
                );
            }

            let expected_branches = [
                a < b,
                a <= b,
                a > b,
                a >= b,
                a == b,
                a != b,
                a == b,
                a != b,
                a >= b || a.is_nan() || b.is_nan(),
                a > b || a.is_nan() || b.is_nan(),
                a <= b || a.is_nan() || b.is_nan(),
                a < b || a.is_nan() || b.is_nan(),
            ];
            for (offset, expect) in expected_branches.into_iter().enumerate() {
                let idx = 8 + offset;
                let NativeExecution::Return { value, .. } =
                    compiled[idx].execute_entry(&args, 10_000).unwrap()
                else {
                    panic!("unexpected exit in branch cmp fn {idx} for ({a}, {b})");
                };
                assert_eq!(
                    value,
                    i32_val(i32::from(expect)),
                    "branch cmp fn {idx} failed for ({a}, {b})"
                );
            }
        }

        // Constant-operand mixed comparisons.
        let mut expect_const = 0;
        if a < 0.0 {
            expect_const += 1;
        }
        if 0.0 < a {
            expect_const += 2;
        }
        if a <= 1.5 {
            expect_const += 4;
        }
        if 1.5 <= a {
            expect_const += 8;
        }
        if a == 0.0 {
            expect_const += 16;
        }
        if a == 1.5 {
            expect_const += 32;
        }
        if a == 0.0 {
            expect_const += 64;
        }
        if a != 1.5 {
            expect_const += 128;
        }
        if a != 0.0 {
            expect_const += 256;
        }
        let NativeExecution::Return { value, .. } =
            compiled[20].execute_entry(&[scalar(a)], 10_000).unwrap()
        else {
            panic!("unexpected exit in constCmp for {a}");
        };
        assert_eq!(value, i32_val(expect_const), "constCmp failed for {a}");

        // Double truthiness in `if (a)`, `if (!a)`, `if (!!a)`, `if (a || 0)` (`op_jtrue`).
        let is_truthy = a != 0.0 && !a.is_nan();
        let expect_truth = if is_truthy { 1 + 4 + 8 } else { 2 };
        let NativeExecution::Return { value, .. } =
            compiled[21].execute_entry(&[scalar(a)], 10_000).unwrap()
        else {
            panic!("unexpected exit in truthiness for {a}");
        };
        assert_eq!(value, i32_val(expect_truth), "truthiness failed for {a}");

        // Switch dispatch (`op_jstricteq`) across Int32 and Double cases (`-0.0 === 0` -> 10!).
        let expect_switch = if a == 0.0 {
            10
        } else if a == 1.5 {
            20
        } else if a == -1.0 {
            30
        } else {
            40
        };
        let NativeExecution::Return { value, .. } =
            compiled[22].execute_entry(&[scalar(a)], 10_000).unwrap()
        else {
            panic!("unexpected exit in switchNum for {a}");
        };
        assert_eq!(value, i32_val(expect_switch), "switchNum failed for {a}");
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_mixed_comparisons_preserve_non_number_slow_exits_and_budget_parity() {
    use jsc_rs::bytecode::decode_at;

    let script = compile_js(
        "
        function ltVal(a, b) { let r = 77; r = a < b; return r; }
        function eqBranch(a, b) { if (a == b) return 1; return 0; }
        function strictConstDouble(a) { if (a === 1.5) return 1; return 0; }
        function strictPair(a, b) { return a === b; }
        function strictConstInt(a) { return a === 0; }
        ",
    );
    let lt_val = compile_script_function(&script, 0).unwrap();
    let eq_branch = compile_script_function(&script, 1).unwrap();
    let strict_const_double = compile_script_function(&script, 2).unwrap();
    let strict_pair = compile_script_function(&script, 3).unwrap();
    let strict_const_int = compile_script_function(&script, 4).unwrap();

    // Non-number operand on `<` slow-exits BEFORE modifying `r` (77) and with exact PC & reason.
    let mut locals = vec![RuntimeValue::Scalar(ValueBits::UNDEFINED); lt_val.locals()];
    let NativeExecution::SlowExit {
        pc,
        reason,
        remaining_budget,
    } = lt_val
        .execute_entry_with_locals(
            &mut locals,
            &[
                RuntimeValue::Scalar(ValueBits::from_number_purified(1.5)),
                str_val("2.5"),
            ],
            100,
        )
        .unwrap()
    else {
        panic!("expected RhsNotInt32 slow exit on double < string");
    };
    assert_eq!(reason, SlowExitReason::RhsNotInt32);
    assert_eq!(
        decode_at(&script.function_block(0).unwrap().bytecode().bytes, pc)
            .unwrap()
            .opcode()
            .name,
        "op_less"
    );
    assert!(
        locals.contains(&i32_val(77)),
        "destination local must stay untouched on slow exit"
    );
    // Remaining budget must equal `100 - instructions_before_pc` (straight-line prefix).
    let lt_bytes = &script.function_block(0).unwrap().bytecode().bytes;
    let mut prefix_ops = 0usize;
    let mut cursor = 0usize;
    while cursor < pc {
        prefix_ops += 1;
        cursor += decode_at(lt_bytes, cursor).unwrap().size();
    }
    assert_eq!(cursor, pc);
    assert_eq!(remaining_budget, 100 - prefix_ops);

    // Loose `1.0 == true` and `1.5 == "1.5"` must slow-exit at `op_eq` with untouched budget.
    let eq_bytes = &script.function_block(1).unwrap().bytecode().bytes;
    for (lhs, rhs, expected_reason) in [
        (
            RuntimeValue::Scalar(ValueBits::from_number_purified(1.5)),
            RuntimeValue::Scalar(ValueBits::from_bool(true)),
            SlowExitReason::RhsNotInt32,
        ),
        (
            str_val("1.5"),
            RuntimeValue::Scalar(ValueBits::from_number_purified(1.5)),
            SlowExitReason::LhsNotInt32,
        ),
        (
            RuntimeValue::Scalar(ValueBits::from_bool(false)),
            RuntimeValue::Scalar(ValueBits::from_number_purified(-0.0)),
            SlowExitReason::LhsNotInt32,
        ),
    ] {
        let NativeExecution::SlowExit {
            pc,
            reason,
            remaining_budget,
        } = eq_branch.execute_entry(&[lhs, rhs], 50).unwrap()
        else {
            panic!("expected slow exit on non-number loose equality");
        };
        assert_eq!(reason, expected_reason);
        let op = decode_at(eq_bytes, pc).unwrap().opcode().name;
        assert!(
            matches!(op, "op_eq" | "op_jeq" | "op_jneq"),
            "unexpected exit op {op}"
        );
        let mut eq_prefix_ops = 0usize;
        let mut eq_cursor = 0usize;
        while eq_cursor < pc {
            eq_prefix_ops += 1;
            eq_cursor += decode_at(eq_bytes, eq_cursor).unwrap().size();
        }
        assert_eq!(eq_cursor, pc);
        assert_eq!(remaining_budget, 50 - eq_prefix_ops);
    }

    // Strict equality with misc immediates vs doubles executes natively with zero slow exits.
    for val in [
        RuntimeValue::Scalar(ValueBits::NULL),
        RuntimeValue::Scalar(ValueBits::UNDEFINED),
        RuntimeValue::Scalar(ValueBits::from_bool(true)),
        RuntimeValue::Scalar(ValueBits::from_bool(false)),
        RuntimeValue::Scalar(ValueBits::nan()),
        RuntimeValue::Scalar(ValueBits::from_number_purified(-0.0)),
    ] {
        let NativeExecution::Return { value, .. } =
            strict_const_double.execute_entry(&[val], 100).unwrap()
        else {
            panic!("expected native return for strictConstDouble");
        };
        assert_eq!(value, i32_val(0));
    }
    let NativeExecution::Return { value, .. } = strict_const_double
        .execute_entry(
            &[RuntimeValue::Scalar(ValueBits::from_number_purified(1.5))],
            100,
        )
        .unwrap()
    else {
        panic!("expected native return for 1.5 === 1.5");
    };
    assert_eq!(value, i32_val(1));

    // Variable `a === b` handles mixed Int32/Double, NaN, -0.0, and misc immediates natively,
    // while `"1.5" === 1.5` safely slow-exits.
    let NativeExecution::Return { value, .. } = strict_pair
        .execute_entry(
            &[
                i32_val(0),
                RuntimeValue::Scalar(ValueBits::from_number_purified(-0.0)),
            ],
            100,
        )
        .unwrap()
    else {
        panic!("expected native return for 0 === -0.0");
    };
    assert_eq!(value, RuntimeValue::Scalar(ValueBits::from_bool(true)));

    let NativeExecution::Return { value, .. } = strict_const_int
        .execute_entry(
            &[RuntimeValue::Scalar(ValueBits::from_number_purified(-0.0))],
            100,
        )
        .unwrap()
    else {
        panic!("expected native return for -0.0 === 0");
    };
    assert_eq!(value, RuntimeValue::Scalar(ValueBits::from_bool(true)));

    assert!(matches!(
        strict_pair
            .execute_entry(
                &[
                    RuntimeValue::Scalar(ValueBits::from_number_purified(1.5)),
                    str_val("1.5"),
                ],
                100,
            )
            .unwrap(),
        NativeExecution::SlowExit {
            reason: SlowExitReason::RhsNotInt32,
            ..
        }
    ));

    // Exact budget parity against interpreter across a mixed double comparison & branch script.
    let loop_script = compile_js(
        "
        let x = 0.5;
        let acc = 0;
        while (x < 10.5) {
            if (x === 3.5 || x >= 8.5) {
                acc = acc + x;
            }
            x = x + 1.0;
        }
        acc;
        ",
    );
    let compiled_loop = compile_script_entry(&loop_script).unwrap();
    for budget in 0..=60 {
        let interp = loop_script.execute_interpreted_value(budget);
        let native = compiled_loop.execute_entry(&[], budget).unwrap();
        match interp {
            Err(interpreter::Error::BudgetExceeded(expected_pc)) => {
                assert_eq!(
                    native,
                    NativeExecution::BudgetExceeded { pc: expected_pc },
                    "budget exit mismatch at budget={budget}"
                );
            }
            Ok(expected_val) => {
                let NativeExecution::Return { value, .. } = native else {
                    panic!("expected native return at budget={budget}, got {native:?}");
                };
                assert_eq!(value, expected_val, "value mismatch at budget={budget}");
            }
            Err(other) => panic!("unexpected interpreter error at budget={budget}: {other:?}"),
        }
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_inc_and_dec_promote_overflow_and_doubles_with_exact_exits() {
    use jsc_rs::bytecode::decode_at;

    let script = compile_js(
        "
        function preInc(x) { return ++x; }
        function postInc(x) { let old = x++; return old + x; }
        function preDec(x) { return --x; }
        function postDec(x) { let old = x--; return old + x; }
        function incLoopCrossMax(start, end) {
            let acc = 0;
            for (let i = start; i < end; i++) {
                acc = acc + 1;
            }
            return acc;
        }
        function decLoopCrossMin(start, end) {
            let acc = 0;
            for (let i = start; i > end; i--) {
                acc = acc + 1;
            }
            return acc;
        }
        ",
    );
    let pre_inc = compile_script_function(&script, 0).unwrap();
    let post_inc = compile_script_function(&script, 1).unwrap();
    let pre_dec = compile_script_function(&script, 2).unwrap();
    let post_dec = compile_script_function(&script, 3).unwrap();
    let inc_cross = compile_script_function(&script, 4).unwrap();
    let dec_cross = compile_script_function(&script, 5).unwrap();

    let scalar = |v: f64| RuntimeValue::Scalar(ValueBits::from_number_purified(v));
    let edges = [
        f64::NEG_INFINITY,
        -9_007_199_254_740_992.0,
        -2_147_483_649.0,
        f64::from(i32::MIN),
        -1.5,
        -1.0,
        -0.0,
        0.0,
        0.5,
        1.0,
        f64::from(i32::MAX),
        2_147_483_648.0,
        9_007_199_254_740_992.0,
        f64::INFINITY,
        f64::NAN,
    ];

    for x in edges {
        let NativeExecution::Return { value, .. } =
            pre_inc.execute_entry(&[scalar(x)], 10_000).unwrap()
        else {
            panic!("unexpected exit in preInc({x})");
        };
        assert_eq!(
            value.as_scalar().unwrap().raw(),
            ValueBits::from_number_purified(x + 1.0).raw(),
            "preInc({x})"
        );

        let NativeExecution::Return { value, .. } =
            post_inc.execute_entry(&[scalar(x)], 10_000).unwrap()
        else {
            panic!("unexpected exit in postInc({x})");
        };
        assert_eq!(
            value.as_scalar().unwrap().raw(),
            ValueBits::from_number_purified(x + (x + 1.0)).raw(),
            "postInc({x})"
        );

        let NativeExecution::Return { value, .. } =
            pre_dec.execute_entry(&[scalar(x)], 10_000).unwrap()
        else {
            panic!("unexpected exit in preDec({x})");
        };
        assert_eq!(
            value.as_scalar().unwrap().raw(),
            ValueBits::from_number_purified(x - 1.0).raw(),
            "preDec({x})"
        );

        let NativeExecution::Return { value, .. } =
            post_dec.execute_entry(&[scalar(x)], 10_000).unwrap()
        else {
            panic!("unexpected exit in postDec({x})");
        };
        assert_eq!(
            value.as_scalar().unwrap().raw(),
            ValueBits::from_number_purified(x + (x - 1.0)).raw(),
            "postDec({x})"
        );
    }

    // Crossing i32::MAX upward and i32::MIN downward in native loops with zero slow exits.
    let NativeExecution::Return { value, .. } = inc_cross
        .execute_entry(&[i32_val(2_147_483_640), scalar(2_147_483_660.0)], 50_000)
        .unwrap()
    else {
        panic!("expected native return in incLoopCrossMax");
    };
    assert_eq!(value, i32_val(20));

    let NativeExecution::Return { value, .. } = dec_cross
        .execute_entry(&[i32_val(-2_147_483_640), scalar(-2_147_483_660.0)], 50_000)
        .unwrap()
    else {
        panic!("expected native return in decLoopCrossMin");
    };
    assert_eq!(value, i32_val(20));

    // Non-number operands must slow-exit cleanly with exact PC and pre-op budget.
    let bytes = &script.function_block(0).unwrap().bytecode().bytes;
    for bad in [
        str_val("5"),
        RuntimeValue::Scalar(ValueBits::UNDEFINED),
        RuntimeValue::Scalar(ValueBits::NULL),
        RuntimeValue::Scalar(ValueBits::from_bool(true)),
    ] {
        let NativeExecution::SlowExit {
            pc,
            reason,
            remaining_budget,
        } = pre_inc.execute_entry(&[bad], 50).unwrap()
        else {
            panic!("expected slow exit in preInc for non-number");
        };
        assert_eq!(reason, SlowExitReason::LhsNotInt32);
        let op = decode_at(bytes, pc).unwrap().opcode().name;
        assert!(matches!(op, "op_to_numeric" | "op_inc"), "unexpected {op}");
        let mut prefix_ops = 0usize;
        let mut cursor = 0usize;
        while cursor < pc {
            prefix_ops += 1;
            cursor += decode_at(bytes, cursor).unwrap().size();
        }
        assert_eq!(cursor, pc);
        assert_eq!(remaining_budget, 50 - prefix_ops);
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_op_call_handoff_materializes_args_receiver_and_resumes_continuation() {
    use jsc_rs::baseline::{ExecError, FIRST_ARGUMENT_REGISTER};
    use jsc_rs::bytecode::{Value, decode_at};

    let script = compile_js(
        "
        function leaf(a, b) { return a * 10 + b; }
        function caller(x, y, tag) {
            let live = x + 5;
            let r1 = leaf(live, y);
            let r2 = leaf(y, r1);
            if (r2 > 0) return r2 + live;
            return tag;
        }
        function unsupportedDelete(o) { return delete o.x; }
        function unsupportedRegex() { return /abc/; }
        ",
    );
    let caller = compile_script_function(&script, 1).expect("compile caller with op_call");
    let bytes = &script.function_block(1).unwrap().bytecode().bytes;

    // Two op_call sites -> two distinct continuation entry offsets.
    assert_eq!(caller.call_resume_offsets().len(), 2);
    for &resume_pc in &caller.call_resume_offsets() {
        assert!(caller.has_call_resume_offset(resume_pc));
    }

    // Unsupported opcodes (`op_del_by_id`, `op_new_reg_exp`) remain safely refused.
    assert!(matches!(
        compile_script_function(&script, 2),
        Err(CompileError::Refused(
            RefusalReason::UnsupportedOpcode { .. }
        ))
    ));
    assert!(matches!(
        compile_script_function(&script, 3),
        Err(CompileError::Refused(
            RefusalReason::UnsupportedOpcode { .. }
        ))
    ));

    let decode_call = |pc: usize| {
        let inst = decode_at(bytes, pc).unwrap();
        assert_eq!(inst.opcode().name, "op_call");
        let Value::Register(dst_reg) = inst.operands().next().unwrap().value else {
            panic!("expected dst register");
        };
        assert!(dst_reg < 0);
        let dst_slot = (!dst_reg) as usize;
        let Value::Unsigned(argc) = inst.operands().nth(2).unwrap().value else {
            panic!("expected argc");
        };
        let Value::Unsigned(argv) = inst.operands().nth(3).unwrap().value else {
            panic!("expected argv");
        };
        let end = (argv as usize) - (FIRST_ARGUMENT_REGISTER as usize);
        (inst.size(), dst_slot, argc as usize, end)
    };

    // 1. Run from entry -> CallHandoff #1 -> materialize args -> CallResume #1 -> CallHandoff #2 -> CallResume #2 -> Return.
    let args = [i32_val(3), i32_val(7), str_val("fallback")];
    let mut locals = vec![RuntimeValue::Scalar(ValueBits::UNDEFINED); caller.locals()];
    let NativeExecution::CallHandoff {
        pc: pc1,
        resume_pc: res1,
        remaining_budget: b1,
    } = caller
        .execute_entry_with_locals(&mut locals, &args, 100)
        .unwrap()
    else {
        panic!("expected first CallHandoff");
    };
    let (size1, dst1, argc1, end1) = decode_call(pc1);
    assert_eq!(res1, pc1 + size1);
    assert!(caller.has_call_resume_offset(res1));
    assert_eq!(argc1, 3); // this + 2 args
    assert_eq!(locals[end1], RuntimeValue::Scalar(ValueBits::UNDEFINED));
    let call1_args: Vec<_> = (end1 - (argc1 - 1)..end1)
        .rev()
        .map(|s| locals[s].clone())
        .collect();
    assert_eq!(call1_args, vec![i32_val(8), i32_val(7)]);

    // Pre-call budget check: exact budget equal to instructions before `pc1` must stop at `pc1`.
    let spent_before_call1 = 100 - b1;
    assert_eq!(
        caller.execute_entry(&args, spent_before_call1).unwrap(),
        NativeExecution::BudgetExceeded { pc: pc1 }
    );

    // Invalid continuation offsets are rejected cleanly without entering native code.
    assert_eq!(
        caller
            .execute_call_resume_with_locals(0, &mut locals, &args, 100)
            .unwrap_err(),
        ExecError::MissingCallResumeEntry(0)
    );
    assert_eq!(
        caller
            .execute_call_resume_with_locals(pc1, &mut locals, &args, 100)
            .unwrap_err(),
        ExecError::MissingCallResumeEntry(pc1)
    );

    // Simulate VM executing `op_call` #1: charge 1 instruction and write `leaf(8, 7) = 87`.
    locals[dst1] = i32_val(87);
    let NativeExecution::CallHandoff {
        pc: pc2,
        resume_pc: res2,
        remaining_budget: b2,
    } = caller
        .execute_call_resume_with_locals(res1, &mut locals, &args, b1 - 1)
        .unwrap()
    else {
        panic!("expected second CallHandoff");
    };
    let (size2, dst2, argc2, end2) = decode_call(pc2);
    assert_eq!(res2, pc2 + size2);
    assert_eq!(argc2, 3);
    assert_eq!(locals[end2], RuntimeValue::Scalar(ValueBits::UNDEFINED));
    let call2_args: Vec<_> = (end2 - (argc2 - 1)..end2)
        .rev()
        .map(|s| locals[s].clone())
        .collect();
    assert_eq!(call2_args, vec![i32_val(7), i32_val(87)]);

    // Simulate VM executing `op_call` #2 with positive result `157`: continuation computes `157 + live(8) = 165`.
    let mut locals_pos = locals.clone();
    locals_pos[dst2] = i32_val(157);
    let NativeExecution::Return {
        value: val_pos,
        remaining_budget: b3,
    } = caller
        .execute_call_resume_with_locals(res2, &mut locals_pos, &args, b2 - 1)
        .unwrap()
    else {
        panic!("expected native Return after second continuation");
    };
    assert_eq!(val_pos, i32_val(165));
    assert!(b3 < b2 - 1);

    // Simulate VM executing `op_call` #2 with non-positive result `0`: continuation returns non-scalar `tag`.
    let mut locals_neg = locals;
    locals_neg[dst2] = i32_val(0);
    let NativeExecution::Return { value: val_neg, .. } = caller
        .execute_call_resume_with_locals(res2, &mut locals_neg, &args, b2 - 1)
        .unwrap()
    else {
        panic!("expected native Return of non-scalar tag after continuation");
    };
    assert_eq!(val_neg, str_val("fallback"));
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_property_handoff_and_continuation_preserve_state_and_budgets() {
    use jsc_rs::baseline::{ExecError, PropertyAccessKind};
    use jsc_rs::bytecode::{Value, decode_at};

    let script = compile_js(
        "
        function bump(o, delta) {
            let prev = o.x;
            o.x = prev + delta;
            return prev + o.x;
        }
        ",
    );
    let bump = compile_script_function(&script, 0).expect("compile bump with property ops");
    let bytes = &script.function_block(0).unwrap().bytecode().bytes;
    // Three property operations and two possible string-add materializations.
    assert_eq!(bump.property_resume_offsets().len(), 5);

    let args = [str_val("obj-handle"), i32_val(5)];
    let mut locals = vec![RuntimeValue::Scalar(ValueBits::UNDEFINED); bump.locals()];

    // Handoff #1: `prev = o.x` (`op_get_by_val`)
    let NativeExecution::PropertyHandoff {
        pc: pc1,
        resume_pc: res1,
        kind: kind1,
        remaining_budget: b1,
    } = bump
        .execute_entry_with_locals(&mut locals, &args, 100)
        .unwrap()
    else {
        panic!("expected first PropertyHandoff");
    };
    assert_eq!(kind1, PropertyAccessKind::GetByVal);
    let inst1 = decode_at(bytes, pc1).unwrap();
    assert_eq!(res1, pc1 + inst1.size());
    let Value::Register(dst1_reg) = inst1.operands().next().unwrap().value else {
        panic!("expected dst register");
    };
    assert_eq!(
        bump.execute_entry(&args, 100 - b1).unwrap(),
        NativeExecution::BudgetExceeded { pc: pc1 }
    );
    assert_eq!(
        bump.execute_property_resume_with_locals(pc1, &mut locals, &args, 100)
            .unwrap_err(),
        ExecError::MissingPropertyResumeEntry(pc1)
    );

    // VM returns `10` for `o.x`.
    locals[(!dst1_reg) as usize] = i32_val(10);
    let NativeExecution::PropertyHandoff {
        pc: pc2,
        resume_pc: res2,
        kind: kind2,
        remaining_budget: b2,
    } = bump
        .execute_property_resume_with_locals(res1, &mut locals, &args, b1 - 1)
        .unwrap()
    else {
        panic!("expected PutByVal PropertyHandoff");
    };
    assert_eq!(kind2, PropertyAccessKind::PutByVal);
    let inst2 = decode_at(bytes, pc2).unwrap();
    assert_eq!(res2, pc2 + inst2.size());
    // Stored value `prev + delta = 15` must already be materialized in locals!
    assert!(locals.contains(&i32_val(15)));
    assert!(locals.contains(&i32_val(10)));

    // VM completes `o.x = 15`, continuation reaches second `o.x` read.
    let NativeExecution::PropertyHandoff {
        pc: pc3,
        resume_pc: res3,
        kind: kind3,
        remaining_budget: b3,
    } = bump
        .execute_property_resume_with_locals(res2, &mut locals, &args, b2 - 1)
        .unwrap()
    else {
        panic!("expected second GetByVal PropertyHandoff");
    };
    assert_eq!(kind3, PropertyAccessKind::GetByVal);
    let inst3 = decode_at(bytes, pc3).unwrap();
    let Value::Register(dst3_reg) = inst3.operands().next().unwrap().value else {
        panic!("expected dst3 register");
    };

    // VM returns `15` for second `o.x` -> continuation returns `prev(10) + 15 = 25`.
    locals[(!dst3_reg) as usize] = i32_val(15);
    let NativeExecution::Return { value, .. } = bump
        .execute_property_resume_with_locals(res3, &mut locals, &args, b3 - 1)
        .unwrap()
    else {
        panic!("expected Return after third property continuation");
    };
    assert_eq!(value, i32_val(25));
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_scope_handoff_tdz_and_continuation_preserve_state_and_budgets() {
    use jsc_rs::baseline::{ExecError, ScopeAccessKind};
    use jsc_rs::bytecode::{Value, decode_at};

    let script = compile_js(
        "
        function outer(init) {
            let acc = init;
            function add(delta) {
                acc = acc + delta;
                return acc;
            }
            return add;
        }
        ",
    );
    // Function 1 is `add` (nested inside `outer`).
    let add = compile_script_function(&script, 1).expect("compile closure with scope ops + TDZ");
    let bytes = &script.function_block(1).unwrap().bytecode().bytes;
    assert!(
        add.scope_resume_offsets().len() >= 3,
        "expected TDZ + get + put scope sites: {:?}",
        add.scope_resume_offsets()
    );

    // 1. Test TDZ slow exit when ready flag is false.
    let args = [i32_val(7)];
    let mut locals = vec![RuntimeValue::Scalar(ValueBits::UNDEFINED); add.locals()];
    let NativeExecution::ScopeHandoff {
        pc: tdz_pc,
        resume_pc: tdz_res,
        kind: tdz_kind,
        remaining_budget: b1,
    } = add
        .execute_entry_with_locals(&mut locals, &args, 100)
        .unwrap()
    else {
        panic!("expected TDZ flag GetFromScope handoff");
    };
    assert_eq!(tdz_kind, ScopeAccessKind::GetFromScope);
    let tdz_inst = decode_at(bytes, tdz_pc).unwrap();
    let Value::Register(tdz_dst) = tdz_inst.operands().next().unwrap().value else {
        panic!("expected register dst");
    };
    assert_eq!(
        add.execute_entry(&args, 100 - b1).unwrap(),
        NativeExecution::BudgetExceeded { pc: tdz_pc }
    );
    assert_eq!(
        add.execute_scope_resume_with_locals(tdz_pc, &mut locals, &args, 100)
            .unwrap_err(),
        ExecError::MissingScopeResumeEntry(tdz_pc)
    );

    // Supply `false` for TDZ flag -> native op_jtrue falls through into op_throw_static_error SlowExit!
    let mut tdz_locals = locals.clone();
    tdz_locals[(!tdz_dst) as usize] = RuntimeValue::Scalar(ValueBits::from_bool(false));
    let NativeExecution::SlowExit {
        pc: throw_pc,
        reason,
        ..
    } = add
        .execute_scope_resume_with_locals(tdz_res, &mut tdz_locals, &args, b1 - 1)
        .unwrap()
    else {
        panic!("expected ThrowStaticError slow exit on uninitialized TDZ flag");
    };
    assert_eq!(reason, SlowExitReason::ThrowStaticError);
    assert_eq!(
        decode_at(bytes, throw_pc).unwrap().opcode().name,
        "op_throw_static_error"
    );

    // 2. Supply `true` for TDZ flag -> drive all scope handoffs to native Return!
    let mut captured_acc = i32_val(10);
    locals[(!tdz_dst) as usize] = RuntimeValue::Scalar(ValueBits::from_bool(true));
    let mut resume = tdz_res;
    let mut budget = b1 - 1;
    let mut handoffs = 1usize;
    let final_value = loop {
        match add
            .execute_scope_resume_with_locals(resume, &mut locals, &args, budget)
            .unwrap()
        {
            NativeExecution::ScopeHandoff {
                pc,
                resume_pc,
                kind,
                remaining_budget,
            } => {
                handoffs += 1;
                let inst = decode_at(bytes, pc).unwrap();
                match kind {
                    ScopeAccessKind::GetFromScope => {
                        let Value::Register(dst) = inst.operands().next().unwrap().value else {
                            panic!("expected dst reg");
                        };
                        let slot_idx = inst.operands().nth(5).unwrap().raw;
                        let tdz_slot_idx = tdz_inst.operands().nth(5).unwrap().raw;
                        locals[(!dst) as usize] = if slot_idx == tdz_slot_idx {
                            RuntimeValue::Scalar(ValueBits::from_bool(true))
                        } else {
                            captured_acc.clone()
                        };
                    }
                    ScopeAccessKind::PutToScope => {
                        let Value::Register(src) = inst.operands().nth(2).unwrap().value else {
                            panic!("expected src reg");
                        };
                        captured_acc = locals[(!src) as usize].clone();
                    }
                    other => panic!("unexpected scope kind {other:?}"),
                }
                resume = resume_pc;
                budget = remaining_budget - 1;
            }
            NativeExecution::Return { value, .. } => break value,
            other => panic!("unexpected native exit: {other:?}"),
        }
    };
    assert!(handoffs >= 3);
    assert_eq!(captured_acc, i32_val(17));
    assert_eq!(final_value, i32_val(17));
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_indexed_array_loops_keep_integer_keys_in_the_compiled_frame() {
    use jsc_rs::baseline::PropertyAccessKind;
    use jsc_rs::bytecode::{Value, decode_at};

    let script = compile_js(
        "
        function sum_and_bump(arr, n) {
            let total = 0;
            for (let i = 0; i < n; i++) {
                let v = arr[i];
                arr[i] = v + 1;
                total = total + v;
            }
            return total;
        }
        ",
    );
    let compiled = compile_script_function(&script, 0)
        .expect("indexed array loop with op_is_object + op_to_property_key must compile");
    let bytes = &script.function_block(0).unwrap().bytecode().bytes;

    // Drive `sum_and_bump(arr, 3)` natively with a synthetic non-string, non-scalar
    // array marker and verify numeric keys stay in native code through the get and put handoffs.
    let mut backing = vec![10i32, 20, 30];
    let arr_marker = RuntimeValue::BigInt(std::sync::Arc::new(jsc_rs::bigint::BigInt::from(1i64)));
    let args = [arr_marker, i32_val(3)];
    let mut locals = vec![RuntimeValue::Scalar(ValueBits::UNDEFINED); compiled.locals()];
    let mut get_val_handoffs = 0usize;
    let mut put_val_handoffs = 0usize;

    let mut next = compiled
        .execute_entry_with_locals(&mut locals, &args, 500)
        .unwrap();
    let final_val = loop {
        match next {
            NativeExecution::PropertyHandoff {
                pc,
                resume_pc,
                kind,
                remaining_budget,
            } => {
                let inst = decode_at(bytes, pc).unwrap();
                match kind {
                    PropertyAccessKind::GetByVal => {
                        get_val_handoffs += 1;
                        let Value::Register(dst) = inst.operands().next().unwrap().value else {
                            panic!("expected dst local");
                        };
                        let Value::Register(key_reg) = inst.operands().nth(2).unwrap().value else {
                            panic!("expected key vreg");
                        };
                        let idx = locals[(!key_reg) as usize]
                            .as_scalar()
                            .unwrap()
                            .as_i32()
                            .unwrap() as usize;
                        locals[(!dst) as usize] = i32_val(backing[idx]);
                    }
                    PropertyAccessKind::PutByVal => {
                        put_val_handoffs += 1;
                        let Value::Register(key_reg) = inst.operands().nth(1).unwrap().value else {
                            panic!("expected key vreg");
                        };
                        let Value::Register(val_reg) = inst.operands().nth(2).unwrap().value else {
                            panic!("expected val vreg");
                        };
                        let idx = locals[(!key_reg) as usize]
                            .as_scalar()
                            .unwrap()
                            .as_i32()
                            .unwrap() as usize;
                        let v = locals[(!val_reg) as usize]
                            .as_scalar()
                            .unwrap()
                            .as_i32()
                            .unwrap();
                        backing[idx] = v;
                    }
                    other => panic!("unexpected property kind {other:?}"),
                }
                next = compiled
                    .execute_property_resume_with_locals(
                        resume_pc,
                        &mut locals,
                        &args,
                        remaining_budget - 1,
                    )
                    .unwrap();
            }
            NativeExecution::Return { value, .. } => break value,
            other => panic!("unexpected exit in indexed loop: {other:?}"),
        }
    };
    assert_eq!(get_val_handoffs, 3);
    assert_eq!(put_val_handoffs, 3);
    assert_eq!(final_val, i32_val(60));
    assert_eq!(backing, vec![11, 21, 31]);
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_pow_uses_repeated_squaring_sqrt_and_exact_slow_exits() {
    let script = compile_js(
        "
        function powVar(a, e) { return a ** e; }
        function powTwo(a) { return a ** 2; }
        function powHalf(a) { return a ** 0.5; }
        function powNegHalf(a) { return a ** -0.5; }
        function powFractional(a) { return a ** 1.5; }
        function powLiteral() { return 2 ** 10; }
        ",
    );
    // `op_pow` used to refuse the whole block. Every function here must now compile.
    for index in 0..6 {
        compile_script_function(&script, index)
            .unwrap_or_else(|err| panic!("function {index} refused: {err:?}"));
    }

    let number = |v: f64| RuntimeValue::Scalar(ValueBits::from_number_purified(v));
    let observed = |value: &RuntimeValue| {
        value
            .as_scalar()
            .and_then(ValueBits::as_number)
            .expect("numeric pow result")
    };
    let same_number = |a: f64, b: f64| (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits();

    let variable = compile_script_function(&script, 0).expect("compile powVar");
    let cases: &[(f64, f64)] = &[
        (2.0, 3.0),
        (-2.0, 3.0),
        (2.0, 0.0),
        (2.0, 1000.0),
        (4.0, 0.5),
        (4.0, -0.5),
        (-0.0, 2.0),
        (3.0, 4.0),
    ];
    for &(base, exponent) in cases {
        let args = [number(base), number(exponent)];
        let NativeExecution::Return {
            value,
            remaining_budget,
        } = variable.execute_entry(&args, 100).unwrap()
        else {
            panic!("expected native Return for {base} ** {exponent}");
        };
        assert!(
            same_number(observed(&value), jsc_rs::numeric::pow(base, exponent)),
            "{base} ** {exponent}: {} != {}",
            observed(&value),
            jsc_rs::numeric::pow(base, exponent)
        );
        assert!(remaining_budget < 100, "pow must charge the instruction");
    }

    // NaN base still runs natively through repeated squaring and boxes canonically.
    let NativeExecution::Return { value, .. } = variable
        .execute_entry(&[number(f64::NAN), number(2.0)], 100)
        .unwrap()
    else {
        panic!("expected native Return for NaN ** 2");
    };
    assert!(observed(&value).is_nan());

    // Fractional, negative and oversized dynamic exponents must exit precisely at the pow
    // instruction, leaving the whole instruction to the interpreter (which charges it).
    for &(base, exponent) in &[(2.0, 1.5), (2.0, -2.0), (2.0, 1001.0)] {
        let outcome = variable
            .execute_entry(&[number(base), number(exponent)], 100)
            .unwrap();
        let NativeExecution::SlowExit {
            pc,
            reason,
            remaining_budget,
        } = outcome
        else {
            panic!("expected slow exit for {base} ** {exponent}");
        };
        assert_eq!(reason, SlowExitReason::VmHelper, "{base} ** {exponent}");
        assert!(pc > 0);
        assert!(remaining_budget <= 100);
    }

    // Non-number operand: the ToNumeric guard sends it to the interpreter.
    let NativeExecution::SlowExit { reason, .. } = variable
        .execute_entry(&[str_val("3"), number(2.0)], 100)
        .unwrap()
    else {
        panic!("expected slow exit for string base");
    };
    assert_eq!(reason, SlowExitReason::LhsNotInt32);

    // Constant exponent fast paths return natively and use real SSE2 repeated squaring and
    // square root instructions.
    let two = compile_script_function(&script, 1).expect("compile powTwo");
    let half = compile_script_function(&script, 2).expect("compile powHalf");
    let neg_half = compile_script_function(&script, 3).expect("compile powNegHalf");
    for &base in &[
        0.0,
        -0.0,
        2.0,
        -3.0,
        1.5,
        1e6,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ] {
        for (compiled, exponent) in [(&two, 2.0), (&half, 0.5), (&neg_half, -0.5)] {
            let NativeExecution::Return { value, .. } =
                compiled.execute_entry(&[number(base)], 100).unwrap()
            else {
                panic!("expected native Return for {base} ** {exponent}");
            };
            assert!(
                same_number(observed(&value), jsc_rs::numeric::pow(base, exponent)),
                "{base} ** {exponent}: {} != {}",
                observed(&value),
                jsc_rs::numeric::pow(base, exponent)
            );
        }
    }
    let half_text = disassemble_text(half.code_bytes());
    assert!(
        half_text.contains("sqrtsd"),
        "sqrt path not emitted:\n{half_text}"
    );
    assert!(two_text_has_multiply(&two));

    // An unsupported constant exponent still compiles the block and delegates only the op.
    let fractional = compile_script_function(&script, 4).expect("compile powFractional");
    let NativeExecution::SlowExit { reason, .. } =
        fractional.execute_entry(&[number(4.0)], 100).unwrap()
    else {
        panic!("expected delegated slow exit for 4 ** 1.5");
    };
    assert_eq!(reason, SlowExitReason::VmHelper);

    // Two numeric constants fold at compile time without any exit.
    let literal = compile_script_function(&script, 5).expect("compile powLiteral");
    let NativeExecution::Return { value, .. } = literal.execute_entry(&[], 100).unwrap() else {
        panic!("expected folded native Return for 2 ** 10");
    };
    assert_eq!(observed(&value), 1024.0);
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn two_text_has_multiply(compiled: &jsc_rs::baseline::CompiledBaselineBlock) -> bool {
    disassemble_text(compiled.code_bytes()).contains("mulsd")
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn native_inc_dec_numeric_overflow_and_double_promotion_match_interpreter() {
    let script = compile_js(
        "
        function step_inc(x) {
            let v = x;
            v++;
            return v;
        }
        function step_dec(x) {
            let v = x;
            v--;
            return v;
        }
        ",
    );
    let inc = compile_script_function(&script, 0).expect("compile step_inc");
    let dec = compile_script_function(&script, 1).expect("compile step_dec");

    let cases: &[(f64, f64, f64)] = &[
        (0.0, 1.0, -1.0),
        (-0.0, 1.0, -1.0),
        (f64::from(i32::MAX), 2_147_483_648.0, 2_147_483_646.0),
        (f64::from(i32::MIN), -2_147_483_647.0, -2_147_483_649.0),
        (1.5, 2.5, 0.5),
        (-1.5, -0.5, -2.5),
        (
            9_007_199_254_740_992.0,
            9_007_199_254_740_992.0,
            9_007_199_254_740_991.0,
        ),
        (f64::INFINITY, f64::INFINITY, f64::INFINITY),
        (f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY),
    ];
    for &(input, exp_inc, exp_dec) in cases {
        let arg = RuntimeValue::Scalar(ValueBits::from_number_purified(input));
        let NativeExecution::Return { value: v_inc, .. } =
            inc.execute_entry(std::slice::from_ref(&arg), 50).unwrap()
        else {
            panic!("expected native Return from step_inc({input})");
        };
        let NativeExecution::Return { value: v_dec, .. } = dec.execute_entry(&[arg], 50).unwrap()
        else {
            panic!("expected native Return from step_dec({input})");
        };
        assert_eq!(
            v_inc,
            RuntimeValue::Scalar(ValueBits::from_number_purified(exp_inc)),
            "inc({input})"
        );
        assert_eq!(
            v_dec,
            RuntimeValue::Scalar(ValueBits::from_number_purified(exp_dec)),
            "dec({input})"
        );
    }

    // NaN stays NaN on both inc and dec.
    let nan = RuntimeValue::Scalar(ValueBits::nan());
    for compiled in [&inc, &dec] {
        let NativeExecution::Return { value, .. } = compiled
            .execute_entry(std::slice::from_ref(&nan), 50)
            .unwrap()
        else {
            panic!("expected native Return on NaN");
        };
        assert!(
            value
                .as_scalar()
                .and_then(ValueBits::as_number)
                .is_some_and(f64::is_nan)
        );
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn checked_site_eligibility_multi_loop_osr_and_slow_resume_reentry() {
    use jsc_rs::baseline::{BaselineSiteKind, ExecError};
    use jsc_rs::bytecode::{Value, decode_at};

    let script = compile_js(
        "
        function twoLoopsAndSlowAdd(x, n) {
            let base = x + 10;
            let a = 0;
            for (let i = 0; i < n; i++) {
                a = a + i;
            }
            let b = 0;
            for (let j = 0; j < n; j++) {
                b = b + j * 2;
            }
            return base + a + b;
        }
        ",
    );
    let compiled = compile_script_function(&script, 0).expect("compile twoLoopsAndSlowAdd");
    let bytes = &script.function_block(0).unwrap().bytecode().bytes;

    // Checked site eligibility: Entry + both OSR loops + linear slow-resume targets.
    assert_eq!(compiled.site_kind(0), Some(BaselineSiteKind::FunctionEntry));
    let osr_offsets = compiled.osr_bytecode_offsets();
    assert_eq!(
        osr_offsets.len(),
        2,
        "expected 2 OSR loop hints: {osr_offsets:?}"
    );
    for &off in &osr_offsets {
        assert!(compiled.has_osr_offset(off));
        assert_eq!(compiled.site_kind(off), Some(BaselineSiteKind::OsrLoop));
    }

    // Frame layout verification rejects mismatched local/argument counts before marshaling.
    assert_eq!(
        compiled.verify_frame_layout(compiled.locals() + 1, 16),
        Err(ExecError::FrameSizeMismatch {
            expected_locals: compiled.locals(),
            actual_locals: compiled.locals() + 1,
        })
    );
    assert!(matches!(
        compiled.verify_frame_layout(compiled.locals(), 0),
        Err(ExecError::ArgumentsTooShort { .. })
    ));

    // Trigger a SlowExit on `x + 10` with a string argument, then resume at `slow_resume_offset`
    // without replaying `x + 10`.
    let str_arg = RuntimeValue::String(std::sync::Arc::from(
        "5".encode_utf16().collect::<Vec<u16>>(),
    ));
    let args = [str_arg, i32_val(4)];
    let mut locals = vec![RuntimeValue::Scalar(ValueBits::UNDEFINED); compiled.locals()];
    let NativeExecution::SlowExit {
        pc: slow_pc,
        reason,
        remaining_budget,
    } = compiled
        .execute_entry_with_locals(&mut locals, &args, 500)
        .unwrap()
    else {
        panic!("expected SlowExit on string + 10");
    };
    assert_eq!(reason, SlowExitReason::LhsNotInt32);
    let resume_pc = compiled
        .slow_resume_offset(slow_pc)
        .expect("op_add must expose a checked slow-resume offset");
    assert_eq!(
        compiled.site_kind(resume_pc),
        Some(BaselineSiteKind::SlowResume)
    );
    assert_eq!(
        compiled
            .execute_slow_resume_with_locals(slow_pc, &mut locals, &args, remaining_budget)
            .unwrap_err(),
        ExecError::MissingSlowResumeEntry(slow_pc)
    );

    // Materialize the interpreted result of `x + 10` (`100`, proving `x + 10` is NOT replayed)
    // into `op_add`'s dst local and resume natively through both loops.
    let inst = decode_at(bytes, slow_pc).unwrap();
    assert_eq!(inst.opcode().name, "op_add");
    let Value::Register(dst) = inst.operands().next().unwrap().value else {
        panic!("expected dst register");
    };
    locals[(!dst) as usize] = i32_val(100);
    let NativeExecution::Return { value, .. } = compiled
        .execute_slow_resume_with_locals(resume_pc, &mut locals, &args, remaining_budget - 1)
        .unwrap()
    else {
        panic!("expected Return after slow-exit resume");
    };
    // 100 + (0+1+2+3=6) + (0+2+4+6=12) = 118
    assert_eq!(value, i32_val(118));
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn compiled_block_records_checked_call_site_offsets_and_eligibility() {
    use jsc_rs::baseline::BaselineSiteKind;

    let script = compile_js(
        "
        function helper(a, b) { return a + b; }
        function caller(fn, x) {
            let p = helper(x, 1);
            let q = fn(p, 2, 3);
            return p + q;
        }
        ",
    );
    let caller = compile_script_function(&script, 1).expect("compile caller");
    let call_pcs = caller.call_site_offsets();
    assert_eq!(call_pcs.len(), 2, "expected 2 call sites: {call_pcs:?}");
    assert_eq!(caller.call_resume_offsets().len(), 2);
    for &pc in &call_pcs {
        assert_eq!(caller.site_kind(pc), Some(BaselineSiteKind::CallHandoff));
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn compiled_block_lowers_construct_varargs_and_vm_helpers_with_resumes() {
    use jsc_rs::baseline::{BaselineSiteKind, CallSiteKind};

    let script = compile_js(
        "
        function Point(x, y, ...rest) {
            this.x = x;
            this.y = y;
            this.nt = new.target;
            if (x < 0) return { x: -x, y: y };
            return rest.length;
        }
        function makeFixed(C, x, y) {
            return new C(x, y);
        }
        function callSpread(fn, arr) {
            return fn(...arr);
        }
        function makeSpread(C, arr) {
            return new C(...arr);
        }
        ",
    );

    let ctor = compile_script_function(&script, 0).expect("compile Point constructor");
    assert!(
        !ctor.slow_resume_offsets().is_empty(),
        "expected VmHelper slow-resume entries for op_create_rest / op_new_object"
    );

    let fixed = compile_script_function(&script, 1).expect("compile makeFixed");
    let fixed_kinds: Vec<_> = fixed
        .call_site_offsets()
        .into_iter()
        .map(|pc| {
            assert_eq!(fixed.site_kind(pc), Some(BaselineSiteKind::CallHandoff));
            fixed.call_site_kind(pc).unwrap()
        })
        .collect();
    assert!(
        fixed_kinds.contains(&CallSiteKind::Construct),
        "expected CallSiteKind::Construct in makeFixed: {fixed_kinds:?}"
    );

    let spread_call = compile_script_function(&script, 2).expect("compile callSpread");
    let spread_call_kinds: Vec<_> = spread_call
        .call_site_offsets()
        .into_iter()
        .filter_map(|pc| spread_call.call_site_kind(pc))
        .collect();
    assert!(
        spread_call_kinds.contains(&CallSiteKind::CallVarargs),
        "expected CallSiteKind::CallVarargs in callSpread: {spread_call_kinds:?}"
    );

    let spread_ctor = compile_script_function(&script, 3).expect("compile makeSpread");
    let spread_ctor_kinds: Vec<_> = spread_ctor
        .call_site_offsets()
        .into_iter()
        .filter_map(|pc| spread_ctor.call_site_kind(pc))
        .collect();
    assert!(
        spread_ctor_kinds.contains(&CallSiteKind::ConstructVarargs),
        "expected CallSiteKind::ConstructVarargs in makeSpread: {spread_ctor_kinds:?}"
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn math_numeric_sse_encodings_match_gnu_as() {
    let mut enc = X86_64Encoder::new();
    let mut asm = String::new();

    for (src, dst) in [
        (Xmm::Xmm1, Xmm::Xmm0),
        (Xmm::Xmm9, Xmm::Xmm2),
        (Xmm::Xmm1, Xmm::Xmm10),
    ] {
        enc.sqrtsd_rr(src, dst);
        asm.push_str(&format!("sqrtsd {}, {}\n", dst.name(), src.name()));
        enc.andpd_rr(src, dst);
        asm.push_str(&format!("andpd {}, {}\n", dst.name(), src.name()));
        enc.orpd_rr(src, dst);
        asm.push_str(&format!("orpd {}, {}\n", dst.name(), src.name()));
        enc.movsd_rr(src, dst);
        asm.push_str(&format!("movsd {}, {}\n", dst.name(), src.name()));
        enc.cvtsd2ss_rr(src, dst);
        asm.push_str(&format!("cvtsd2ss {}, {}\n", dst.name(), src.name()));
        enc.cvtss2sd_rr(src, dst);
        asm.push_str(&format!("cvtss2sd {}, {}\n", dst.name(), src.name()));
        for mode in [0x09_u8, 0x0a, 0x0b] {
            enc.roundsd_rri(src, dst, mode);
            asm.push_str(&format!("roundsd {}, {}, {mode}\n", dst.name(), src.name()));
        }
    }
    for (src, dst) in [
        (Gpr::Rsi, Xmm::Xmm0),
        (Gpr::R10, Xmm::Xmm3),
        (Gpr::Rax, Xmm::Xmm11),
    ] {
        enc.cvtsi2sd_rr64(src, dst);
        asm.push_str(&format!("cvtsi2sd {}, {}\n", dst.name(), src.name()));
    }
    for (src, dst) in [(Xmm::Xmm0, Gpr::Rax), (Xmm::Xmm9, Gpr::R11)] {
        enc.cvttsd2si_rr64(src, dst);
        asm.push_str(&format!("cvttsd2si {}, {}\n", dst.name(), src.name()));
    }
    for ((src, src32), (dst, dst32)) in [
        ((Gpr::Rax, "eax"), (Gpr::Rax, "eax")),
        ((Gpr::Rdx, "edx"), (Gpr::Rsi, "esi")),
        ((Gpr::R10, "r10d"), (Gpr::R11, "r11d")),
    ] {
        enc.bsrl_rr(src, dst);
        asm.push_str(&format!("bsr {dst32}, {src32}\n"));
        enc.cmovcc32_rr(Condition::Less, src, dst);
        asm.push_str(&format!("cmovl {dst32}, {src32}\n"));
        enc.cmovcc32_rr(Condition::Greater, src, dst);
        asm.push_str(&format!("cmovg {dst32}, {src32}\n"));
    }
    for dst in [Gpr::Rax, Gpr::R11] {
        enc.shrq_i8r(1, dst);
        asm.push_str(&format!("shr {}, 1\n", dst.name()));
        enc.shrq_i8r(32, dst);
        asm.push_str(&format!("shr {}, 32\n", dst.name()));
    }

    let expected = assemble_x86_64_intel(&asm);
    assert_eq!(enc.bytes(), expected.as_slice());
    verify_objdump_decodes_all(enc.bytes());
}
