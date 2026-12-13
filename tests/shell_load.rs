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
            (_, "lex", _) => "let x=40; const [y]=[1]; class Box{} function step(){++x}",
            (_, "conflict", _) => "var untouched=3; let x",
            (_, "entry-conflict", _) => "let outer",
            (_, "var-conflict", _) => "var y",
            (_, "abrupt", _) => "let seen=1; throw 7; let later",
            (_, "throw", _) => "throw marker",
            (_, "bad", _) => "let broken = ;",
            (_, "repeat", _) => "var n=(n||0)+1; n",
            (_, "loop", _) => "for(let i=0;i<1000;i++){}",
            (_, "nest", _) => "load('nest')",
            (_, "quarter", _) => return Some(("bytes".into(), " ".repeat(256 * 1024))),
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
fn unused_loader_preserves_static_global_access() {
    let source = "function add(x){return x+1} var n=0;for(let i=0;i<100;i++) n=add(n);n";
    let units = source.encode_utf16().collect::<Vec<_>>();
    let direct = compiler::compile(&units).unwrap();
    let file = compiler::compile_with_loader(&units, Rc::new(Resources)).unwrap();
    assert_eq!(direct.bytecode().bytes, file.bytecode().bytes);
    assert_eq!(file.execute_value(10_000).unwrap().to_number(), 100.);
}

#[test]
fn standalone_files_resolve_sloppy_global_assignments() {
    for (source, expected) in [
        ("function read(){return x} x=42;print(read())", "42\n"),
        ("function put(){x=7}put();print(x)", "7\n"),
        ("function f(x){x=2;return x}x=1;print(f(),x)", "2 1\n"),
        (
            "'use strict';try{x=42}catch(e){print(e.name)}",
            "ReferenceError\n",
        ),
        (
            "try{x=JSON.parse('!')}catch(e){}print(typeof x)",
            "undefined\n",
        ),
    ] {
        assert_eq!(execute(source, 100_000).unwrap(), expected, "{source}");
    }
}

#[test]
fn indirect_loader_calls_can_introduce_global_bindings() {
    for source in [
        "let alias=load;alias('lex');print(x+y)",
        "function current(){return this}current()['lo'+'ad']('lex');print(x+y)",
        "globalThis['lo'+'ad']('lex');print(x+y)",
        "eval(\"load('lex')\");print(x+y)",
    ] {
        assert_eq!(execute(source, 100_000).unwrap(), "41\n", "{source}");
    }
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
        execute("for(let i=0;i<9;i++)load('quarter')", 4_000_000),
        Err(Error::Unsupported {
            opcode: "shell load limit",
            ..
        })
    ));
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

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod files {
    use std::{
        fs,
        io::Write,
        path::PathBuf,
        process::{Command, Stdio},
    };
    const CLI: &str = env!("CARGO_BIN_EXE_jsc");
    struct Files(PathBuf);
    impl Files {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("jsc-load-{}-{name}", std::process::id()));
            fs::create_dir(&dir).unwrap();
            let files = Self(dir);
            fs::create_dir_all(files.0.join("root/sub")).unwrap();
            files
        }
        fn put(&self, name: &str, body: &str) {
            fs::write(self.0.join("root").join(name), body).unwrap()
        }
        fn run(&self, exe: &str) -> String {
            let output = Command::new(exe)
                .arg(self.0.join("root/main.js"))
                .current_dir(&self.0)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            String::from_utf8(output.stdout).unwrap()
        }
    }
    impl Drop for Files {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap()
        }
    }
    fn nested(name: &str) -> Files {
        let files = Files::new(name);
        files.put(
            "main.js",
            r#"
            const mode='caller relative';
            print(load("./sub/a.js",mode));
            print(f(),eval("load('same.js',mode)"));
            let g=createGlobalObject();
            print(g.load('./sub/b.js',mode),g.value,typeof value);
            fullGC();print(f());
            Promise.resolve().then(f).then(x=>print(x));
        "#,
        );
        files.put(
            "sub/a.js",
            r#"
            function f(){return eval("load('same.js',mode)")}
            load('../same.js',mode)
        "#,
        );
        files.put("sub/b.js", "'use strict';var value=7; this.value");
        files.put("sub/same.js", "'child'");
        files.put("same.js", "'parent'");
        files
    }
    #[test]
    fn nested_origins() {
        assert_eq!(
            nested("nested").run(CLI),
            "parent\nchild parent\n7 7 undefined\nchild\nchild\n"
        );
    }
    #[test]
    #[ignore = "requires NATIVE_JSC pointing to the bounded pinned shell"]
    fn differential() {
        let files = nested("native");
        let native = std::env::var("NATIVE_JSC").unwrap();
        assert_eq!(files.run(CLI), files.run(&native));
        let errors = diagnostics("native-errors");
        assert_eq!(errors.run(CLI), errors.run(&native));
    }
    #[test]
    #[ignore = "requires WEBKIT_SOURCE and the bounded NATIVE_JSC shell"]
    fn pinned_harnesses() {
        let files = Files::new("harnesses");
        let native = std::env::var("NATIVE_JSC").unwrap();
        let source = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").unwrap())
            .join("JSTests/stress/resources");
        let resources = files.0.join("root/resources");
        fs::create_dir(&resources).unwrap();
        for name in [
            "typedarray-test-helper-functions.js",
            "standalone-pre.js",
            "v8-mjsunit.js",
            "v8-typedarray-helpers.js",
        ] {
            fs::copy(source.join(name), resources.join(name)).unwrap();
        }
        files.put(
            "main.js",
            r#"
            load("./resources/typedarray-test-helper-functions.js","caller relative");
            shouldBeTrue("testPrototypeFunction('slice','(1, 2)',[1,2,3],[2])");
            print(typedArrays.length,typeof shouldBeTrue);
            load("./resources/v8-mjsunit.js","caller relative");
            load("./resources/v8-typedarray-helpers.js","caller relative");
            fullGC(); assertEquals(3,1+2); print(typeof assertEquals);
            assertEquals(new Uint16Array([1,2]),new Uint16Array([1,2]));
            print(ctors.length, dataViewAccessorsAndSizes.length,typeof globalThis.ctors);
            let d=new DataView(new ArrayBuffer(2));
            let [get,set]=dataViewAccessorsAndSizes[0];
            set.call(d,0,42);print(get.call(d,0));
        "#,
        );
        let expected = files.run(&native);
        assert_eq!(expected, "10 function\nfunction\n15 10 undefined\n42\n");
        assert_eq!(files.run(CLI), expected);
    }

    fn diagnostics(name: &str) -> Files {
        let files = Files::new(name);
        files.put("main.js",r#"
            const mode="caller relative";
            const alias=load.bind(null);
            print(alias("sub/hash.js",mode),Reflect.apply(load,{},["latin.js",mode]));
            try{load('sub/parse.js',mode)}catch(e){print(e.name,e.line,e.sourceURL.endsWith('sub/parse.js'))}
            try{load('sub/fail.js',mode)}catch(e){print(e.name,e.line,e.sourceURL.endsWith('sub/fail.js'))}
            try{load('https://example.invalid/a',mode)}catch(e){print(e.name)}
            try{load(Symbol(),mode)}catch(e){print(e.name)}
            try{new load('sub/hash.js',mode)}catch(e){print(e.name)}
        "#);
        files.put("sub/hash.js", "#!/bin/jsc\n'😀'.length");
        fs::write(files.0.join("root/latin.js"), b"'\xe9'.charCodeAt(0)").unwrap();
        files.put("sub/parse.js", "\n\nlet broken=;");
        files.put("sub/fail.js", "\nthrow new TypeError('test')");
        files
    }
    #[test]
    fn resource_diagnostics() {
        assert_eq!(
            diagnostics("errors").run(CLI),
            "2 233\nSyntaxError 3 true\nTypeError 2 true\nURIError\nTypeError\nTypeError\n"
        );
    }
    #[test]
    fn restricted_directory() {
        use std::os::unix::fs::symlink;
        let files = Files::new("negative");
        files.put("../secret.js", "print('escape')");
        files.put("target.js", "print(typeof globalThis.load)");
        symlink("target.js", files.0.join("root/main.js")).unwrap();
        assert_eq!(files.run(CLI), "undefined\n");
        fs::remove_file(files.0.join("root/main.js")).unwrap();
        files.put("outside.js", "print('cwd')");
        files.put("big.js", &" ".repeat(256 * 1024 + 1));
        symlink("../secret.js", files.0.join("root/link.js")).unwrap();
        symlink("..", files.0.join("root/link")).unwrap();
        files.put("main.js",r#"
            let n=0;
            for(let name of ['../secret.js','sub/../../secret.js','link.js','link/secret.js','/etc/passwd','file:///etc/passwd','%2e%2e/secret.js','sub','big.js','missing.js']){
                try{load(name,'caller relative')}catch(e){if(e.message==='Could not open file.') n++}
            }
            try{load('outside.js')}catch(e){n++}
            print(n);
        "#);
        assert_eq!(files.run(CLI), "11\n");
    }
    #[test]
    fn no_ambient_capability() {
        let files = Files::new("boundaries");
        let source = "print(typeof globalThis.load); try{load(1)}catch(e){print(e.name)}";
        files.put("main.js", source);
        for args in [vec!["-e", source], vec!["-"], vec!["-m", "root/main.js"]] {
            let mut child = Command::new(CLI)
                .args(&args)
                .current_dir(&files.0)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            if args[0] == "-" {
                child
                    .stdin
                    .take()
                    .unwrap()
                    .write_all(source.as_bytes())
                    .unwrap()
            }
            let output = child.wait_with_output().unwrap();
            assert!(output.status.success(), "{output:?}");
            assert_eq!(output.stdout, b"undefined\nReferenceError\n");
        }
    }
}

#[test]
fn lexical_bindings_are_live_and_private() {
    assert_eq!(
        execute(
            r#"
let outer=1;
function read(){return x+y}
load("lex"); fullGC(); step();
print(read(),this.x,typeof Box,eval("x"),delete x);
try{y=2}catch(e){print(e instanceof TypeError)}
for(const name of ['conflict','entry-conflict','var-conflict']){
    try{load(name)}catch(e){print(e instanceof SyntaxError)}
}
print(typeof untouched);
try{load('abrupt')}catch(e){print(e,seen)}
try{print(typeof later)}catch(e){print(e instanceof ReferenceError)}
let g=createGlobalObject();g.load("lex");g.step();print(g.eval('x'),g.x);
"#,
            1_000_000
        )
        .unwrap(),
        "42 undefined function 41 false\ntrue\ntrue\ntrue\ntrue\nundefined\n7 1\ntrue\n41 undefined\n"
    );
}
