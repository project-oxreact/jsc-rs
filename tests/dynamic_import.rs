// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::parser::{self, ExprKind};

fn units(source: &str) -> Vec<u16> {
    source.encode_utf16().collect()
}

#[test]
fn imports_in_expression_positions() {
    let tree = parser::parse_module(&units(
        "import 'static'; import('a',); import.meta.key;
        export async function load(x){return (await import(x)).default}
        export const here=()=>import.meta;",
    ))
    .unwrap();
    assert_eq!(tree.requests, ["static"]);
    assert!(!tree.top_level_await);
    let expressions = &tree.program.expressions;
    assert_eq!(
        expressions
            .iter()
            .filter(|e| matches!(e.kind, ExprKind::ImportMeta))
            .count(),
        2
    );
    assert_eq!(
        expressions
            .iter()
            .filter(|e| matches!(e.kind, ExprKind::DynamicImport(_)))
            .count(),
        2
    );
    parser::parse(&units(
        "import('x').then(f); import((a,b)); new (import('q'))()",
    ))
    .unwrap();
    assert!(parser::parse(&units("function f(){return import.meta}")).is_err());
}

#[test]
fn invalid_import_expressions() {
    for source in [
        "import()",
        "import(,)",
        "import(...xs)",
        "new import('a')",
        "import?.('x')",
        "import('a') = 1",
        "import.meta++",
        "import.meta = 2",
        "import.other",
        "let x=import",
        "import.\\u006deta",
        "import('a',{},3)",
        "function f(){import x from 'x'}",
    ] {
        assert!(parser::parse_module(&units(source)).is_err(), "{source}");
        assert!(parser::parse(&units(source)).is_err(), "{source}");
    }
    let error = parser::parse_module(&units("import('a',{with:{type:'json'}})")).unwrap_err();
    assert!(error.message.contains("unsupported"));
}
