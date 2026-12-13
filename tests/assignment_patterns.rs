// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::parser;
use std::{env, path::PathBuf, process::Command};

const VALID: &[&str] = &[
    "[a,,(o.x), ...[b,...c]]=xs",
    "({a=1, [key()]: [o[i]]=xs, ...o.rest}=src)",
    "({__proto__:a,__proto__:b}=src)",
    "({x:((o).x)=1}=src)",
    "[...(x)]=xs",
    "[...{length:x}]=xs",
    "for ({x=1} of xs);for ([x] in obj);",
    "async function f(){for await ([o[await k()]] of xs);}",
    "function* g(){[o[yield]]=xs}",
    "({a=0}={})=>a",
    "({x: [a] = []});[...a,];({...o,});",
    "[a] = [b] = xs",
    "'use strict'; ({eval:o.eval,arguments:x}=src)",
];
const INVALID: &[&str] = &[
    "([x])=xs",
    "({x})=src",
    "([([x])]=xs)",
    "[(x=1)]=xs",
    "({x:(y=1)}=src)",
    "({x=1})",
    "({a:{x=1}})",
    "({x=({y=2})}=src)",
    "({x=1}.x=src)",
    "({__proto__:a,__proto__:b})",
    "[x]+=xs",
    "++[x]",
    "({x}++)",
    "[x+=1]=xs",
    "[x?.y]=xs",
    "[f()]=xs",
    "[...a,]=xs",
    "[...a,,]=xs",
    "[...x=1]=xs",
    "({...x,}=src)",
    "({...x,y}=src)",
    "({...[x]}=src)",
    "({...{x}}=src)",
    "({m(){}}=src)",
    "({get x(){}}=src)",
    "for (([a]) of xs);",
    "for ([a]=xs of ys);",
    "for ({x=1};;);",
    "'use strict';[eval]=xs",
    "'use strict';({arguments=1}=o)",
    "'use strict';for ({a:[(eval)]} in o);",
    "'use strict';({...arguments}=x)",
];

#[test]
fn cover_grammar_and_early_errors() {
    for (inputs, valid) in [(VALID, true), (INVALID, false)] {
        for source in inputs {
            let result = parser::parse(&source.encode_utf16().collect::<Vec<_>>());
            assert_eq!(result.is_ok(), valid, "{source}: {:?}", result.err());
        }
    }
    for source in ["[eval]=xs", "({x=1})"] {
        assert!(parser::parse_module(&source.encode_utf16().collect::<Vec<_>>()).is_err());
    }
}

fn native(source: &str) -> String {
    let shell = env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the bounded JSC wrapper");
    let release = PathBuf::from(env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE"));
    let result = Command::new(shell)
        .env("LD_LIBRARY_PATH", release.join("lib"))
        .args(["-e", source])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

#[test]
#[ignore = "requires bounded NATIVE_JSC and WEBKIT_RELEASE"]
fn native_syntax() {
    for (inputs, valid) in [(VALID, true), (INVALID, false)] {
        for source in inputs {
            let probe =
                format!("try{{checkScriptSyntax({source:?});print(true)}}catch(e){{print(false)}}");
            assert_eq!(native(&probe), valid.to_string(), "{source}");
        }
    }
}
