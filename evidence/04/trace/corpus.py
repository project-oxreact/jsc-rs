# SPDX-License-Identifier: BSD-3-Clause
"""Pinned harness bytes plus independent controls for the 04 language queue."""
from pathlib import Path
import os
import subprocess as sp

HERE = Path(__file__).resolve().parent
PIN = "6468bf53e0a3a1fb364fc0bd894b35dbc50af01b"


def blob(path):
    return sp.check_output(["git", "-C", os.environ["WEBKIT_SOURCE"], "show",
                            f"{PIN}:JSTests/test262/{path}"]).decode()


def scripts():
    harness = blob("harness/sta.js") + "\n" + blob("harness/assert.js") + "\n"
    backlog = (Path(os.environ["KIT"]) / "backlog.tsv").read_text()
    paths = [line.split("\t")[3] for line in backlog.splitlines() if line.startswith("04\t")]
    assert len(paths) == len(set(paths)) == 6
    paths.append("test/language/statements/class/subclass/builtin-objects/Symbol/symbol-valid-as-extends-value.js")
    for path in paths:
        yield Path(path).stem, harness + blob(path)
    for file in ["symbol", "operations", "deferred"]:
        yield file, (HERE / f"{file}.js").read_text()
    yield "spread-call", "function f(x){return x} let a=[42];print(f(...a))"
    yield "spread-new", "function F(x){this.x=x} print(new F(...[42]).x)"
    yield "instance", "function F(){} print(new F() instanceof F)"
    yield "keys", """class C{#v=1;get(){return this.#v}} let c=new C(); let n=0;
for(let i=0;i<10;i++){n+=c.get()} if(n!==10)throw n;"""
    yield "wide", "let x=0;" + "x+=1;" * 36000 + "if(x!==36000)throw x;"


def early_cases():
    for i, body in enumerate([
        "constructor(){}\nconstructor\n(){\n}",
        "constructor(a,\na\n)\n{}",
        "constructor(a,\na=1\n)\n{}",
        "constructor(){super\n}",
        "constructor(){super.\n#hello}",
        "constructor(){super?.p}",
        "get constructor(){}", "set constructor(x){}", "async constructor(){}",
        "*constructor(){}", "async *constructor(){}", "constructor=1;",
        "static prototype(){}", "static prototype=42;",
        "m(){super\n()}", "static {super()}",
    ]):
        yield f"class-error-{i}", "function hidden(){class X extends Symbol{" + body + "}}"
    yield "nested-super", "class X extends Symbol {constructor(){function nested(){super()}}}"
    yield "base-super", "class X {constructor(){super()}}"
    yield "duplicate-catch", "function hidden(){try{}catch([x,\n...x\n]){}}"
    yield "unknown-label", "function hidden(){break missing\n;}"
    yield "generator-label", r"function* hidden(){yi\u0065ld:0}"
    yield "async-label", r"async function hidden(){aw\u0061it:0}"


def dual_cases():
    yield "unused", "function hidden(){class X extends Symbol{constructor(){super()}}} print('loaded')"
    yield "nested", """function invoke(){
    class X extends Symbol { constructor(){super(1)} }
    try {new X()} catch(e){return [e.name,e.line,e.column,e.message].join('|')}
}
print(invoke()); gc(); print(invoke())"""
    yield "return", "class X extends Symbol{constructor(){return {x:42}}} print(new X().x)"
    yield "class-binding", "class X extends Symbol {m(){return super.valueOf()}} print(typeof X)"
    yield "await", "function f(){await:{break await}return 42} print(f())"
    yield "yield", r"function f(){yi\u0065ld:{break yield}return 42} print(f())"
    yield "module-export", "export class X extends Symbol{}; try{new X()}catch(e){print(e.name)}"
    yield "duplicate-export", "class X extends Symbol{}; export {X, X}"
