// SPDX-License-Identifier: BSD-3-Clause
//! Run exactly the same source as the two shells. Preserve parse failures
//! independently of linking and of the first actual function activation.
use jsc_rs::{
    compiler::{self, ReparsableScript, compile},
    interpreter::RuntimeValue,
    modules, parser,
};
use std::{collections::HashMap, error::Error};
type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn line(values: &[RuntimeValue]) -> String {
    values
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(" ")
        + "\n"
}

fn early(error: parser::ParseError) {
    let span = error.span;
    eprintln!(
        "parse\t{}\t{}\t{}\t{}\t{}",
        span.start.line,
        span.start.column + 1,
        span.start.offset,
        span.end.offset,
        error.message
    );
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let goal = args.next().ok_or("missing goal")?;
    let source = std::fs::read_to_string(args.next().ok_or("missing file")?)?;
    let units: Vec<_> = source.encode_utf16().collect();
    let budget = 10_000_000;
    if goal == "module" {
        let graph = modules::link("main", &HashMap::from([("main", source.as_str())]));
        if let Err(error) = parser::parse_module(&units) {
            let Err(modules::Error::Parse { error: actual, .. }) = graph else {
                return Err("linker accepted a parse negative".into());
            };
            assert_eq!(actual, error);
            early(error);
            return Ok(());
        }
        let graph = graph.map_err(|e| format!("{e:?}"))?;
        let module = graph.compile().map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            module.layout(),
            graph.compile().map_err(|e| format!("{e:?}"))?.layout()
        );
        module
            .execute_value_with_output(budget, |values| print!("{}", line(values)))
            .map_err(|e| format!("{e:?}"))?;
        eprintln!("module\t{}", module.layout().len());
        return Ok(());
    }
    assert_eq!(goal, "script");
    let eager = compile(&units);
    let lazy = ReparsableScript::new(&units);
    if let Err(error) = parser::parse(&units) {
        for actual in [eager.err(), lazy.err()] {
            let Some(compiler::Error::Parse(actual)) = actual else {
                return Err("compile and lazy parse disagree".into());
            };
            assert_eq!(actual, error);
        }
        early(error);
        return Ok(());
    }
    let eager = eager.map_err(|e| format!("{e:?}"))?;
    let lazy = lazy.map_err(|e| format!("{e:?}"))?;
    assert!(lazy.linked_layout().is_none());
    let mut expected = String::new();
    let result = eager
        .execute_value_with_output(budget, |args| expected += &line(args))
        .map_err(|e| format!("{e:?}"))?;
    for _ in 0..2 {
        let mut out = String::new();
        let value = lazy
            .execute_value_with_output(budget, |args| out += &line(args))
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(out, expected);
        assert_eq!(value.to_string(), result.to_string());
        if let Some(layout) = lazy.linked_layout() {
            assert_eq!(layout, eager.layout());
        }
    }
    print!("{expected}");
    eprintln!(
        "script\t{}\tlinked={}",
        eager.layout().len(),
        lazy.linked_layout().is_some()
    );
    Ok(())
}
