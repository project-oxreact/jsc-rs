// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    compiler::{self, ScriptLoader},
    interpreter::Error,
};
use std::rc::Rc;

struct Loader;
impl ScriptLoader for Loader {
    fn load(&self, _: &str, request: &str, _: bool, limit: usize) -> Option<(String, String)> {
        let source = match request {
            "conflict" => "let x = 42",
            "late" => "const parseInt = 17",
            _ => return None,
        };
        (source.len() <= limit).then(|| (request.into(), source.into()))
    }
}

fn script(source: &str) -> compiler::Script {
    compiler::compile_with_loader(&source.encode_utf16().collect::<Vec<_>>(), Rc::new(Loader))
        .unwrap()
}

#[test]
fn global_descriptor_and_nearer_environments_remain_live() {
    let source = r#"
        var x = 1, parseInt, events = '';
        function mutate() { this.x += 3; return 2; }
        x += mutate();
        print(x, this.x, delete this.x);
        with ({x:20}) { x += 2; print(x); }
        { let x = 8; print(x); }
        print(x);
        eval('x = 7');
        print(x);
        Object.defineProperty(this, 'x', {writable:false});
        x = 30;
        print(x);
        Object.defineProperty(this,'parseInt',{configurable:true,
            get(){events+='g';return 10},set(v){events+='s'+v}});
        parseInt += 2;
        print(events, delete this.parseInt, typeof parseInt);
        try { print(parseInt); } catch(e) { print(e.name); }
    "#;
    let mut trace = Vec::new();
    script(source)
        .execute_value_with_output(100_000, |args| {
            trace.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap();
    assert_eq!(
        trace,
        [
            "3 3 false",
            "22",
            "8",
            "3",
            "7",
            "7",
            "gs12 true undefined",
            "ReferenceError"
        ]
    );
}

#[test]
fn later_lexicals_distinguish_permanent_and_configurable_globals() {
    let source = r#"
        var x = 1, parseInt, trace = "";
        try { load("conflict") } catch (e) { trace += e.name }
        delete this.parseInt;
        load("late");
        try { parseInt = 4 } catch (e) { trace += e.name }
        [x, parseInt, typeof this.parseInt, trace].join()
    "#;
    assert_eq!(
        script(source).execute_value(100_000).unwrap().to_string(),
        "1,17,undefined,SyntaxErrorTypeError"
    );
}

#[test]
fn fresh_globals_pay_for_live_property_operations_and_exhaust_small_budgets() {
    let program = script("function F(){this.x=1} var x=0; for(var i=0;i<100;i++){x=i} x");
    assert!(matches!(
        program.execute_value(100),
        Err(Error::BudgetExceeded(_))
    ));
    assert_eq!(program.execute_value(6_000).unwrap().to_number(), 99.);
}
