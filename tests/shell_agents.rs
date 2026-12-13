// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler;
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        "let a=$.agent;print($===$262,a===$262.agent,typeof a.start,a.start.name,a.start.length,a.sleep.length,a.getReport.length,a.leaving.length);print(a.getReport()===null,a.report(13),a.report(\"x\"));let s=a.getReport();print(typeof s,s,a.getReport(),a.getReport());let t=a.monotonicNow();print(a.sleep(1),a.monotonicNow()>=t,a.leaving())",
        "true true function start 1 1 0 0\ntrue undefined undefined\nstring 13 x null\nundefined true undefined",
    ),
    (
        "let log=\"\";let a=$262.agent;let report=a.report;report({toString(){log+=\"r\";return \"ok\"}});a.sleep({valueOf(){log+=\"s\";return 0}});print(log,a.getReport());try{report(Symbol())}catch(e){print(e.name)}try{a.start({toString(){throw 23}})}catch(e){print(e)}",
        "rs ok\nTypeError\n23",
    ),
    (
        "let secret=42;Array.prototype.secret=7;let a=$.agent;let src=\"let a=$262.agent;gc();a.report([typeof secret,typeof [].secret,$===$262].join());a.report(2);a.leaving()\";a.start(src);for(let k=0;k<2;k++){let r=null;for(let i=0;i<250&&r===null;i++){r=a.getReport();if(r===null)a.sleep(1)}print(r)}print(secret,[].secret)",
        "undefined,undefined,true\n2\n42 7",
    ),
    (
        "let a=$.agent;let order=\"\";a.start({toString(){order+=\"s\";return \"$.agent.report('ready')\"}},{toString(){order+=\"p\";return \"virtual\"}});let r=null;for(let i=0;i<250&&r===null;i++){r=a.getReport();if(r===null)a.sleep(1)}print(order,r)",
        "sp ready",
    ),
];

fn script(source: &str) -> compiler::Script {
    compiler::compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn output(source: &str) -> String {
    let mut lines = vec![];
    script(source)
        .execute_value_with_output(2_000_000, |args| {
            assert!(lines.len() < 32);
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap_or_else(|e| panic!("{source}\n{lines:?} {e:?}"));
    lines.join("\n")
}

#[test]
fn shell_agents() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and timeout"]
fn native_shell_agents() {
    for &(source, expected) in CASES {
        compare(source, expected);
    }
}

fn compare(source: &str, expected: &str) {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let result = Command::new("timeout")
        .arg("20s")
        .arg(&native)
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(
        result.status.success() && result.stderr.is_empty(),
        "{source}\n{result:?}"
    );
    assert_eq!(output(source), expected, "{source}");
    assert_eq!(
        expected,
        String::from_utf8(result.stdout)
            .unwrap()
            .trim_end_matches('\n'),
        "{source}"
    );
}

#[test]
fn worker_capabilities_and_session_isolation() {
    let source = r#"let a=$.agent;a.start("$.agent.report([typeof load,typeof readFile,typeof fetch].join())");
        let r=null;for(let i=0;i<250&&r===null;i++){r=a.getReport();if(r===null)a.sleep(1)}print(r)"#;
    assert_eq!(output(source), "undefined,undefined,undefined");
    let code = script("let a=$.agent;let first=a.getReport();a.report('stale');first");
    for _ in 0..2 {
        assert!(
            code.execute_value(10000)
                .unwrap()
                .as_scalar()
                .unwrap()
                .is_null()
        );
    }
}

#[test]
fn bounded_failures() {
    use jsc_rs::interpreter::Error;
    for (source, expected) in [
        ("$.agent.start('throw 7')", "uncaught agent exception"),
        ("$.agent.start('let x =')", "agent compilation failed"),
        ("$.agent.sleep(1001)", "agent sleep limit"),
        (
            "for(let i=0;i<65;i++)$.agent.report(i)",
            "agent report limit",
        ),
    ] {
        assert!(
            matches!(script(source).execute_value(100_000),
            Err(Error::Unsupported { opcode, .. }) if opcode == expected),
            "{source}"
        );
    }
    for source in [
        "$.agent.report('x'.repeat(1025))",
        "$.agent.start(' '.repeat(16385))",
    ] {
        assert!(
            matches!(
                script(source).execute_value(100_000),
                Err(Error::StringLimit)
            ),
            "{source}"
        );
    }
    assert!(matches!(
        script("$.agent.start('$.agent.sleep(1000)');for(let i=0;i<50;i++)$.agent.sleep(0)")
            .execute_value(400),
        Err(Error::BudgetExceeded(_))
    ));
}
