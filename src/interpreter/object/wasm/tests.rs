// SPDX-License-Identifier: BSD-3-Clause
//! What the Rust side of the instances of a script keeps alive, which a script
//! cannot see.

use std::cell::Cell;

use crate::compiler::compile;

thread_local! {
    /// The `InstanceData`s alive on this thread.
    pub(super) static LIVE_INSTANCES: Cell<usize> = const { Cell::new(0) };
}

/// An owner whose table can hold the functions of other instances, and a
/// provider and a caller back into the owner, as a script would build them.
const MODULES: &str = r#"
function leb(n){var o=[];do{var b=n&127;n>>>=7;if(n)b|=128;o.push(b)}while(n);return o}
function nm(s){var o=[];for(var i=0;i<s.length;i++)o.push(s.charCodeAt(i));return leb(o.length).concat(o)}
function sec(id,b){return [id].concat(leb(b.length),b)}
function vec(items){var o=leb(items.length);items.forEach(function(x){o=o.concat(x)});return o}
function mod(){var o=[0,97,115,109,1,0,0,0];for(var i=0;i<arguments.length;i++)o=o.concat(arguments[i]);return new Uint8Array(o)}
function body(code){var b=[0].concat(code,[0x0b]);return leb(b.length).concat(b)}
var TY=sec(1,vec([[0x60,1,0x7f,1,0x7f],[0x60,2,0x7f,0x7f,1,0x7f]]));
// owner: double(x), call1(i, x) through its table of 4 (memory of 8 pages so it is not small)
var OWNER=mod(TY,sec(3,vec([[0],[1]])),sec(4,vec([[0x70,0,4]])),sec(5,vec([[0,8]])),
  sec(7,vec([nm('double').concat([0,0]),nm('call1').concat([0,1]),nm('tab').concat([1,0])])),
  sec(10,vec([body([0x20,0,0x41,2,0x6c]),body([0x20,1,0x20,0,0x11,0,0])])));
// caller: imports env.back, exports g(x) = back(x) + 1
var CALLER=mod(TY,sec(2,vec([nm('env').concat(nm('back'),[0,0])])),sec(3,vec([[0]])),
  sec(7,vec([nm('g').concat([0,1])])),sec(10,vec([body([0x20,0,0x10,0,0x41,1,0x6a])])));
function pair(){
  var o=new WebAssembly.Instance(new WebAssembly.Module(OWNER)).exports;
  var c=new WebAssembly.Instance(new WebAssembly.Module(CALLER),{env:{back:o.double}}).exports;
  o.tab.set(1,c.g);
  return o.call1(1,2);
}
"#;

fn run(body: &str) -> String {
    let source = format!("{MODULES}{body}");
    let mut out = Vec::new();
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap()
        .execute_value_with_output(100_000_000, |args| {
            out.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap();
    out.join("\n")
}

/// Instances that hold each other, an owner through a function of the other in
/// its table and the other through an import of the owner, are one cycle of
/// native references. None of them is alive once the script is over.
#[test]
fn instances_that_hold_each_other_through_tables_are_freed() {
    let before = LIVE_INSTANCES.with(Cell::get);
    let printed = run("var n = 0; for (var i = 0; i < 6; i++) n += pair(); print(n)");
    assert_eq!(printed, "30");
    assert_eq!(LIVE_INSTANCES.with(Cell::get), before);
}

/// And while the script runs, once nothing refers to them and a collection
/// happens, which is where the reservations of instances are given back.
#[test]
fn such_instances_are_freed_when_the_script_lets_go_of_them() {
    let before = LIVE_INSTANCES.with(Cell::get);
    let printed = run(
        "for (var i = 0; i < 6; i++) pair();
         for (var i = 0; i < 20; i++) new WebAssembly.Table({ element: 'externref', initial: 1000000 });
         print('done')",
    );
    assert_eq!(printed, "done");
    assert_eq!(LIVE_INSTANCES.with(Cell::get), before);
}

/// The same pair made by promises, the owner from bytes and the caller from a
/// module that is linked to the owner's function in the call: the instances
/// are as freed as when they are made at once.
#[test]
fn instances_made_by_promises_are_freed() {
    let before = LIVE_INSTANCES.with(Cell::get);
    let printed = run(
        "function pairAsync() {
           return WebAssembly.instantiate(OWNER).then(function (r) {
             var o = r.instance.exports;
             return WebAssembly.instantiate(new WebAssembly.Module(CALLER), { env: { back: o.double } }).then(function (c) {
               o.tab.set(1, c.exports.g);
               return o.call1(1, 2);
             });
           });
         }
         var n = 0, p = Promise.resolve();
         for (var i = 0; i < 6; i++) p = p.then(pairAsync).then(function (v) { n += v });
         p.then(function () { print(n) })",
    );
    assert_eq!(printed, "30");
    assert_eq!(LIVE_INSTANCES.with(Cell::get), before);
}
