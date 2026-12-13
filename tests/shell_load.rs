// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    compiler::{self, ScriptLoader},
    interpreter::Error,
};
use std::rc::Rc;

struct Resources;
impl ScriptLoader for Resources {
    fn load(
        &self,
        caller: &str,
        request: &str,
        relative: bool,
        limit: usize,
    ) -> Option<(String, String)> {
        let text = match (caller, request, relative) {
            ("entry", "child", true) => {
                r#""use strict"; var result=outer+1; function again(){return eval("load('leaf','caller relative')")} this.result"#
            }
            ("child", "leaf", true) => "++result",
            (_, "other", _) => "var owned=this; function next(){return owned}; owned",
            (_, "throw", _) => "throw marker",
            (_, "bad", _) => "let broken = ;",
            (_, "repeat", _) => "var n=(n||0)+1; n",
            (_, "loop", _) => "for(let i=0;i<1000;i++){}",
            (_, "nest", _) => "load('nest')",
            (_, "tooBig", _) => return Some(("big".into(), " ".repeat(limit + 1))),
            (_, "jobs", _) => "Promise.resolve().then(()=>{print('later');}); print('now')",
            _ => return None,
        };
        Some((request.into(), text.into()))
    }
}
fn execute(text: &str, budget: usize) -> Result<String, Error> {
    let mut script =
        compiler::compile_with_loader(&text.encode_utf16().collect::<Vec<_>>(), Rc::new(Resources))
            .unwrap();
    script.set_source_url("entry");
    let mut out = String::new();
    script.execute_value_with_output(budget, |args| {
        out += &args
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(" ");
        out.push('\n');
    })?;
    Ok(out)
}
#[test]
fn global_code_and_defining_origin() {
    assert_eq!(
        execute(
            r#"
        let outer=39;
        function call(outer){return load({toString(){return "child"}},"caller relative")}
        print(load.name, load.length,call(0), result);
        fullGC();
        print(again(),result,Object.getOwnPropertyDescriptor(this,'result').configurable);
        print(load('repeat'), load('repeat'));
        "#,
            1_000_000
        )
        .unwrap(),
        "load 1 40 40\n41 41 false\n1 2\n"
    );
}

#[test]
fn foreign_function_realm_and_abrupt_completions() {
    assert_eq!(
        execute(
            r#"
        let g=createGlobalObject(), l=g.load;
        print(l.call(this,'other')===g,g.next()===g,typeof owned);
        let marker={};
        try{load('throw')}catch(e){print(e===marker)}
        try{load('bad')}catch(e){print(e instanceof SyntaxError)}
        try{load('missing')}catch(e){print(e.message)}
        try{load({toString(){throw marker}})}catch(e){print(e===marker)}
        load('jobs'); print('after');
    "#,
            1_000_000
        )
        .unwrap(),
        "true true undefined\ntrue\ntrue\nCould not open file.\ntrue\nnow\nafter\nlater\n"
    );
}

#[test]
fn shared_limits() {
    assert!(matches!(
        execute("load('loop')", 2_000),
        Err(Error::BudgetExceeded(_))
    ));
    for script in [
        "load('nest')",
        "load('tooBig')",
        "for(let i=0;i<129;i++) load('repeat')",
    ] {
        assert!(matches!(
            execute(script, 1_000_000),
            Err(Error::Unsupported {
                opcode: "shell load limit",
                ..
            })
        ));
    }
}
