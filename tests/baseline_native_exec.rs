// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use jsc_rs::baseline::x86_64::{Condition, Gpr, X86_64Encoder};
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

    // op_inc overflow on i32::MAX.
    let NativeExecution::SlowExit { pc, reason, .. } =
        inc_ov.execute_entry(&[i32_val(i32::MAX)], 10_000).unwrap()
    else {
        panic!("expected inc overflow");
    };
    assert_eq!(reason, SlowExitReason::Int32Overflow);
    assert_eq!(
        decode_at(&script.function_block(1).unwrap().bytecode().bytes, pc)
            .unwrap()
            .opcode()
            .name,
        "op_inc"
    );

    // Null and undefined are handled natively as falsy in `if (c)` (`op_jfalse`), while
    // doubles (`-0.0`, `1.5`) and strings (`"ok"`) take `NonInt32OrBooleanCondition` slow exits.
    for falsy in [
        RuntimeValue::Scalar(ValueBits::NULL),
        RuntimeValue::Scalar(ValueBits::UNDEFINED),
    ] {
        let NativeExecution::Return { value, .. } =
            cond_test.execute_entry(&[falsy], 10_000).unwrap()
        else {
            panic!("expected native falsy return for null/undefined in op_jfalse");
        };
        assert_eq!(value, i32_val(2));
    }

    for val in [
        neg_zero,
        str_val("ok"),
        RuntimeValue::Scalar(ValueBits::from_number_purified(1.5)),
    ] {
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
        let interp_err = script.execute_value(budget).unwrap_err();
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

    // Refusals: exception handlers, eval sites, async/constructor kinds, unsupported opcodes, out-of-range.
    let with_try = compile_js("function f(x) { try { return x + 1; } catch (e) { return 0; } }");
    assert_eq!(
        compile_script_function(&with_try, 0).unwrap_err(),
        CompileError::Refused(RefusalReason::HasExceptionHandlers)
    );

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
    assert!(matches!(
        compile_script_function(&with_prop, 0),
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
        let expected = compile_js(&call_src).execute_value(100_000).unwrap();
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
    assert!(matches!(
        strict_pair
            .execute_entry(&[str_val("a"), str_val("a")], 10_000)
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
