// SPDX-License-Identifier: BSD-3-Clause
//! A name that no script declares is looked up when it runs. A helper that
//! only a path never taken mentions (a harness function in an agent's source
//! that the agent never calls) used to stop the whole script from compiling.

use std::process::Command;

const PROGRAMS: &[(&str, &str, &str)] = &[
    (
        "names",
        include_str!("parity2_09_free_names/names.js"),
        include_str!("parity2_09_free_names/names.golden"),
    ),
    (
        // An operand of delete that is no reference, and a call of import().
        "operands",
        include_str!("parity2_09_free_names/operands.js"),
        include_str!("parity2_09_free_names/operands.golden"),
    ),
    (
        "bare",
        include_str!("parity2_09_free_names/bare.js"),
        include_str!("parity2_09_free_names/bare.golden"),
    ),
];

fn run(shell: &std::path::Path, label: &str, name: &str, program: &str) -> String {
    let file = std::env::temp_dir().join(format!(
        "jsc_rs_free_names_{}_{label}_{name}.js",
        std::process::id()
    ));
    std::fs::write(&file, program).expect("write the program");
    let output = Command::new(shell).arg(&file).output().expect("run");
    std::fs::remove_file(&file).expect("remove the program");
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn free_names_are_looked_up_when_used() {
    for (name, program, golden) in PROGRAMS {
        let shell = env!("CARGO_BIN_EXE_jsc").as_ref();
        assert_eq!(run(shell, "port", name, program), *golden, "{name}");
    }
}

/// The agents of Test262 hold only their own source: the helpers of the
/// harness are not there, and the tests that poison a conversion name one.
#[test]
fn an_agent_may_mention_a_helper_it_never_calls() {
    let program = "\
$262.agent.start(`\n\
  const poisoned = { valueOf() { throw new HarnessError('not reached'); } };\n\
  $262.agent.receiveBroadcast(function (sab) {\n\
    var status = 'caught';\n\
    try { Atomics.wait(new Int32Array(sab), Symbol('1'), poisoned, poisoned); } catch (e) { status = e.name; }\n\
    $262.agent.report(status);\n\
    $262.agent.leaving();\n\
  });\n\
`);\n\
$262.agent.broadcast(new SharedArrayBuffer(16));\n\
var r; while ((r = $262.agent.getReport()) === null) $262.agent.sleep(2);\n\
print(r);\n";
    let file = std::env::temp_dir().join(format!("jsc_rs_free_agent_{}.js", std::process::id()));
    std::fs::write(&file, program).expect("write the program");
    let output = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .arg(&file)
        .output()
        .expect("run");
    std::fs::remove_file(&file).expect("remove the program");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "TypeError\n");
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn native_prints_the_golden() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    for (name, program, golden) in PROGRAMS {
        assert_eq!(
            run(native.as_ref(), "native", name, program),
            *golden,
            "{name}"
        );
    }
}

#[test]
fn long_method_chains_preserve_receivers_and_argument_order() {
    let mut js = String::from(
        "let n=0; const o={f(i){ if(this !== o || n++ !== i) throw i; return this }}; print(o",
    );
    for i in 0..250 {
        js.push_str(&format!(".f({i})"));
    }
    js.push_str("===o,n);");
    assert_eq!(
        run(env!("CARGO_BIN_EXE_jsc").as_ref(), "port", "chain", &js),
        "true 250\n"
    );
}
