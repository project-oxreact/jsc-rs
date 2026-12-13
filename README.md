# jsc-rs

**jsc-rs is a Rust port of JavaScriptCore, the JavaScript and WebAssembly
engine in WebKit.** The goal is a standalone Rust engine with JavaScriptCore's
language behavior, execution tiers, embedding interfaces, tooling and
performance. The project targets Linux x86-64 first, followed by macOS
ARM64 and Windows x86-64.

**Current status — experimental.** The Rust shell compiles and interprets a
subset of JavaScript. You can run it without installing WebKit or linking a
native JavaScript engine. On Linux x86-64 the shell and library can run
some hot numeric functions and loops through the experimental
[Baseline JIT](#execution-tiers). The library exposes individual engine
components and a partial C API. Full compatibility and performance parity
remain open. Do not use this build for untrusted scripts.

[Run a script](#run-a-script) · [Project scope](#project-scope) ·
[Embedding](#embedding) · [Verification](#verification) · [Licensing](#licensing)

## Run a script

Install [rustup](https://rustup.rs/). The repository pins Rust 1.98.1 in
[rust-toolchain.toml](rust-toolchain.toml). The default build has no external
crate dependencies.

```sh
cargo build --release
target/release/jsc -e '
  function sum(scores) {
    let total = 0;
    for (let score of scores) total += score;
    return total;
  }
  let player = {scores: [2, 3]};
  player.scores.push(7);
  print(player.scores.join("+"), sum(player.scores));
'
# 2+3+7 12
```

Pass a UTF-8 filename, use `-` for standard input, or supply a script with
`-e`. Use `-d` to inspect the bytecode on stderr and `--print-result` to
print the completion value on stdout.

```sh
printf '%s\n' 'let n = 6; n * 7' | target/release/jsc -d --print-result -
# 42
```

On Linux x86-64, running a script file lets that script [load another
script](tests/shell_load.rs) with `load("./helper.js", "caller relative")`.
The shell resolves the name from the calling script and accepts regular
files within the entry script's directory tree. It rejects symlinks in
resource paths. Loaded scripts share the execution budget. Inline source,
standard input, modules and scripts with a module map have no such file
access. Library callers can
supply their own [script loader](src/compiler.rs).

Use `-m` or `--module-file=FILE` to run an ECMAScript module. Supply each
dependency with `--module-source ID=FILE`. The entry ID is the filename
without its directory, or `main.js` for inline source and standard input.
Both static and dynamic imports resolve against this in-memory map.
Ordinary scripts can also use [dynamic import](tests/script_import.rs)
with the same map. The shell never opens a file in response to an import.

```sh
target/release/jsc -m -e 'print(await Promise.resolve(42))'
target/release/jsc --module-source answer.js=tests/shell_modules/answer.js \
  --module-file=tests/shell_modules/entry.js
# dependency
# 42 42 entry.js

target/release/jsc --module-source answer.js=tests/shell_modules/answer.js \
  -e 'import("./answer.js").then(ns => print(ns.value))'
# dependency
# 42
```

The shell exits after the runnable jobs finish. A rejected entry module
reports its exception. A pending entry with no runnable jobs produces no
completion value.

The shell schedules [`setTimeout` callbacks](tests/shell_timers.rs) on a
virtual clock. It drains microtasks before running the next timer and
uses insertion order for timers with the same deadline. Delays do not
cause the process to sleep. Calling [`quit()`](tests/shell_quit.rs) stops
the script, flushes its output and skips remaining jobs and timers.

The shell compiles the entire script before execution. Its default budget is
10 million instructions per script. Change it with `--max-instructions N`.
Loop branches count toward the budget. Compiler-generated profiling hints do
not. The budget does not bound the memory or time spent inside individual
builtins. The shell's `gc()` and `fullGC()` hooks run a full tracing collection.
[`edenGC()`](tests/shell.rs) reclaims only objects allocated since the last
collection. The [collector](src/heap.rs) scans older objects for references
to younger ones and promotes surviving young objects. All three hooks return
the number of live bytes tracked by the heap.

## Project scope

The reference is [WebKit at 6468bf53e0a3](https://github.com/WebKit/WebKit/tree/6468bf53e0a3a1fb364fc0bd894b35dbc50af01b/Source/JavaScriptCore).
The planned port spans source input through machine code and includes
the services that embedders use to run, inspect and profile programs.
WebKit's rendering engine, DOM implementation and browser UI remain host
concerns. JavaScriptCore's interfaces to those hosts are in scope.

### What runs today

A script travels through the [lexer](src/lexer.rs), [parser](src/parser.rs)
and [compiler](src/compiler.rs). The [emitter](src/emitter.rs) encodes
instructions using the pinned [bytecode schema](src/bytecode/schema.rs).
The [interpreter](src/interpreter.rs) executes them with a register frame
for each call. It roots live objects in a tracing heap.

The shell handles numbers, BigInt arithmetic and fixed-width conversions,
booleans, null, undefined, symbols, UTF-16 strings, templates, object literals
with methods, getters and setters, and dense or sparse arrays. It supports
branches, `switch`, loops, recursion, destructuring in declarations and
parameters, default and rest parameters, mapped and strict `arguments`,
`throw` and `try`/`catch`/`finally`. Optional chaining skips property lookups
and calls after a nullish value. Spread works in array and object literals and
in calls to script functions, methods and constructors. Object spread,
`Object.values` and `Object.entries` invoke script getters in enumeration
order and observe changes to later properties.

[Tagged templates](tests/tagged_templates.rs) pass substitutions to the
tag without converting them to strings. Each template site reuses a frozen
array of cooked strings with a frozen `raw` array. A tag called through
a property, including a `super` property, receives the original receiver.
[`String.raw`](tests/string_raw_vm.rs) reads the raw segments and converts
each substitution in order.

[`using` and `await using`](tests/resources.rs) dispose of resources in
reverse order when execution leaves their scope, including on a labelled
break, a return or an exception. Asynchronous cleanup can suspend execution.
If cleanup throws while handling another exception, `SuppressedError` keeps
both errors. Scripts can also register cleanup callbacks on a
`DisposableStack` or `AsyncDisposableStack`.

Functions can be declared inside blocks, passed to array methods such as
`map`, `flatMap`, `filter` and `reduce`, or returned as closures. Script
functions support `call` and `apply`. A closure can retain the `let` binding
of a particular loop iteration. Captured frames and saved bindings count
against the register limit. Arrow functions inherit `this` from their
enclosing scope. [Non-strict functions](tests/sloppy_receivers.rs) box
primitive receivers in the callee's realm. Strict functions receive the
original value.

Ordinary functions can act as constructors. `new` creates an object using
the function's current `prototype` and exposes the constructor through
`new.target`. Returning an object replaces the new instance. Returning a
primitive keeps it. `instanceof` honors a custom
[`Symbol.hasInstance` hook](tests/instanceof_hook.rs) and otherwise checks
the prototype chain.
[`Function.prototype.bind`](tests/bound_functions.rs) saves a receiver and
leading arguments. Construction through a bound function uses the new
instance as the receiver. Some native constructors still reject a
different new target.

[`Function.prototype.toString`](tests/function_to_string.rs) returns the
original source of script functions, including comments and whitespace.
It also handles classes, functions created by `eval` and the `Function`
constructor, and the native-code representation of bound functions.

Class declarations and expressions support explicit and default constructors,
instance and static methods, accessors, public fields and inheritance between
script classes. Static fields and initialization blocks run in source order.
Computed field names are evaluated once per class. Instance initializers run
on each construction, after `super()` in derived classes. Methods can read,
write and call inherited members through `super`. Calling a class without
`new` throws a `TypeError`. `Reflect.construct` accepts script constructors
and an optional new target. Instance and static private data fields support
reads, writes and brand checks with `#field in object`. Each evaluation of
a class creates distinct private names. Private methods and accessors
check the receiver before running. Classes can also extend
[`Number`, `Boolean` and `String`](tests/boxed_subclasses.rs),
[`Promise`](tests/promises.rs), [`Array`](tests/array_subclasses.rs),
[`Map` and `Set`](tests/collection_subclasses.rs),
[typed arrays](tests/typed_subclasses.rs), [`Date`](tests/date_vm.rs)
and [`Error`](tests/error_subclasses.rs).
An array subclass can override `Symbol.species` to choose the constructor
that `slice`, `map`, `filter`, `splice` and `concat` use for their results.
Other native bases remain limited.

Constructing an error captures a bounded script stack. Each realm has its
own `Error.stackTraceLimit` and `Error.captureStackTrace`. The interpreter
[records source locations](tests/vm_exceptions.rs) for exceptions raised
by property access and calls. It can recover suspended callers across
`await` and Promise combinators. Some native frames are still missing.
[`Date`](tests/date_vm/intrinsics.rs) supports UTC operations, parsing,
subclasses and custom conversion hooks. Local time zones require
`system-icu`.

Direct [`eval`](tests/eval.rs) can read and update the caller's bindings,
create closures and introduce non-strict `var` and function declarations.
Inside a [class](tests/class_eval.rs), direct evaluation can use private
names in scope and initialize a derived receiver through `super()`.
Strict declarations stay local to the evaluation. Indirect `eval` and
the [dynamic function constructors](tests/dynamic_constructors.rs)
resolve names in global scope. These constructors can create ordinary,
async, generator and async generator functions. Dynamically compiled
code shares the script's execution budget. Source length and
scope depth are bounded. The compiler checks global declarations against
the current property descriptors before installing them.

In non-strict code, [`with`](tests/with.rs) resolves names against an
object, respecting inherited properties and `Symbol.unscopables`.
A closure created inside the statement can keep using that object after
the statement ends.

In the shell, [`createGlobalObject()`](tests/realms.rs) creates a realm
with its own global bindings and built-in prototypes. Calling `other.eval`
on the returned object runs code in that realm. Functions retain their
original realm when called from another one. The realms share an execution
budget, a job queue and a symbol registry. Some built-ins are still missing
from the new global object.

[Synchronous generators](tests/generators.rs) suspend at `yield` and delegate
with `yield*`. The interpreter keeps local bindings and pending `finally`
blocks alive between calls to `next`, `throw` and `return`. Scripts can
consume generators with `for...of`, spread and destructuring.
[Async generators](tests/async_generators.rs) queue requests and return a
promise for each result. They can delegate to synchronous and asynchronous
iterators. A [`for await...of` loop](tests/for_await.rs) awaits each step
and closes the iterator on early exit.
[`Array.fromAsync`](tests/async_iteration/from.rs) consumes async iterables,
sync iterables and array-like objects. It awaits each mapping result
before requesting the next element.

The Rust [module API](src/modules.rs) links a graph of named source strings
in memory. Call `jsc_rs::modules::link(entry, &sources)`, then `compile()`
on the graph and `execute_value(budget)` on the resulting script. The result
is the entry module's namespace. [Module tests](tests/modules.rs) cover
live imports, reexports, cycles and access before initialization.
Dependencies share one instruction budget and job queue. The caller
provides the sources. For graphs with [top-level `await`](tests/async_modules.rs)
or a top-level `for await...of` loop, call `compile_async()` and then
`execute(budget)`. A fulfilled evaluation returns the namespace. A rejected
evaluation carries the exception. If the job queue drains before the graph
settles, the result is `Pending`. The host cannot yet resume a pending graph.

With `compile_async()`, [dynamic import](tests/dynamic_import.rs) resolves
relative to the requesting module. A pair of concurrent imports receives
separate promises for the same live namespace. The loader uses only the
provided source map. It never reads a file or fetches a URL.
`import.meta.url` and `import.meta.filename` start with the normalized
virtual module ID. For ordinary scripts, pass the virtual entry ID and
source map to [`embedding::compile_with_modules`](src/embedding.rs).
A script without a module loader gets a rejected promise from `import()`.

[Async functions and arrows](tests/async_execution.rs) can suspend at
`await`. The interpreter keeps the local bindings alive until a promise
reaction resumes the function. A rejection can enter a surrounding
`catch` or `finally` block. The [promise tests](tests/promises.rs) cover
construction, thenables, `resolve`, `reject`, `then`, `catch`, `finally`,
`Promise.try` and `Promise.withResolvers`. Scripts can combine promises with
`all`, `allSettled`, `any` and `race`. When all inputs reject, `any` collects
the reasons in input order in an `AggregateError`. Microtasks share the
script's instruction budget. Borrowed Promise methods can use a script
constructor. Chained promises honor `Symbol.species` overrides.

[Proxies](tests/proxy.rs) support scripted traps for property reads and
writes, descriptors, membership, deletion, key enumeration, prototypes
and extensibility. Callable targets support `apply` and constructible
targets support `construct`. The interpreter checks target invariants
after a trap returns. `Proxy.revocable` provides a function that
disconnects the proxy. An outer proxy can forward
[descriptor queries](tests/proxy_nested_descriptor.rs),
[key enumeration](tests/proxy_nested_keys.rs), [calls](tests/proxy_nested_call.rs)
and [construction](tests/proxy_nested_construct.rs) to an inner proxy. Some
nested traps still lack the checks needed to validate their results.

Scripts can use selected `Math`, `Number`, `String`, `Array`, `Object` and
`Reflect` operations, inspect property descriptors and change prototype
links. Symbol keys retain their identity through property access and
collection lookup. Scripts can wrap numbers, booleans, strings, BigInts and symbols
as objects and recover their primitive values with `valueOf()`. Boxed strings
expose their UTF-16 code units as indexed properties. Scripts can read
well-known symbols, use `Symbol.toStringTag` and inspect built-in iterator
methods. [Custom iterators](tests/script_iterators.rs) can supply values to
`for...of`, `Array.from`, the Map and Set constructors, and the grouping
methods. `Object.fromEntries` builds objects from iterable key-value pairs,
including symbol keys. Maps and Sets distinguish BigInt keys from numbers.
[Destructuring assignments](tests/assignment_patterns.rs) support nested
patterns, default values, rest elements and assignments to object properties.
`Object.groupBy` and `Map.groupBy` group iterable values by callback result.
Arrays, numeric typed arrays, Maps and Sets have live
iterators that work with `for...of` and `Array.from`, including its mapping
callback. Maps and Sets support `forEach`. A Map can fill a missing entry
with `getOrInsert` or compute it lazily with a direct call to
`getOrInsertComputed`. [WeakMap and WeakSet](tests/weak_collections.rs)
accept objects and non-registered symbols. A weak entry keeps a map value
alive only while its key is reachable through another path.
Creating a [`WeakRef`](tests/weak_refs.rs) or successfully calling
`deref()` keeps its target alive until the microtask checkpoint.
A `FinalizationRegistry` holds the cleanup callback and associated values
while allowing targets to be collected. Ready cleanup callbacks run after
queued microtasks and before the next shell timer.

The Set methods [`union`](tests/set_union_setlike.rs),
[`intersection`](tests/set_intersection_setlike.rs),
[`difference`](tests/set_difference_setlike.rs),
[`symmetricDifference`](tests/set_symmetric_difference_setlike.rs),
[`isSubsetOf`](tests/set_subset_setlike.rs),
[`isSupersetOf`](tests/set_superset_setlike.rs) and
[`isDisjointFrom`](tests/set_disjoint_setlike.rs) accept set-like
objects with `size`, `has` and `keys`. Scripts can borrow
[Array sorting methods](tests/array_sort_builtin.rs) for array-like
objects. `sort` writes back to the receiver and `toSorted` returns a copy.
[`forEach`, `find`, `findIndex`, `findLast` and `findLastIndex`](tests/array_iteration_builtin.rs),
[`map` and `filter`](tests/array_transform_builtin.rs)
and [`some`, `every`, `reduce` and `reduceRight`](tests/array_reduction_builtin.rs)
can also be passed around as functions or borrowed by other objects.

[`JSON.parse`](tests/json_callbacks.rs) supports reviver callbacks. For an
unchanged primitive, the callback can inspect its original source text
through `context.source`. [`JSON.stringify`](tests/json_builtins.rs)
calls getters, `toJSON` methods and replacer functions in traversal order.
[`JSON.rawJSON` and `JSON.isRawJSON`](tests/json_callbacks.rs) let a script
preserve validated primitive JSON text, including integers that cannot
round-trip through a JavaScript `Number`.

Scripts can access `ArrayBuffer` storage through typed arrays and
[`DataView` subclasses](tests/dataview_subclass.rs). A buffer transfer detaches the
original buffer and its views. Scripts can pass
[`DataView` methods](tests/dataview_vm.rs) as functions and use `call`
with a compatible receiver. [`SharedArrayBuffer`](tests/shared_buffers.rs)
supports fixed and growable storage. Length-tracking views see
growth through the same backing storage. Integer views support nonblocking
`Atomics` operations, including loads, stores, arithmetic and compare-exchange.
The [shell worker API](tests/shell_agents.rs) exposes `$.agent` and
`$262.agent`. Each worker runs with separate globals and a separate job
queue. A broadcast can send a shared buffer, a scalar or a short string.
Workers see writes and buffer growth through their own local views. The
shell limits each execution to four live workers and sixteen starts.
Blocking waits, asynchronous waits and general structured cloning remain
unsupported.

`Uint8Array` supports `fromHex`, `toHex`
and `setFromHex`. It can encode bytes with [`toBase64`](tests/uint8_base64.rs)
and decode strings with [`fromBase64`](tests/uint8_from_base64.rs).
[`setFromBase64`](tests/uint8_set_from_base64.rs) decodes into an existing
view and reports the number of input characters read and bytes written.
Typed arrays support `set`, [`fill`](tests/typed_fill_observable.rs),
[`copyWithin`](tests/typed_copy_within_observable.rs), `slice` and `subarray`.
Numeric and BigInt typed arrays also
support `at`, `includes`, `indexOf`, `lastIndexOf` and `reverse`.
[`toReversed` and `with`](tests/typed_copying.rs) return a new typed array.
[`with`](tests/typed_with_observable.rs) runs conversion hooks on both the
index and the replacement value.
[`sort` and `toSorted`](tests/typed_sorting.rs) support the default numeric
order and [custom comparison functions](tests/typed_comparators.rs).
Their [callback methods](tests/typed_bigint_callbacks.rs) include `forEach`,
`map`, `filter`, [both reductions](tests/typed_bigint_folds.rs), `every`,
`some` and all four `find` variants.
Scripts can sum an iterable of numbers with `Math.sumPrecise`.
UTC date operations work in the default build. Local time and
`String.prototype.normalize` require the `system-icu` feature.

Scripts can escape literal pattern text with `RegExp.escape` and inspect
`source`, `flags` and individual flag getters on `RegExp.prototype`.
[`RegExp.prototype.toString`](tests/regexp_to_string.rs) reads `source` and
then `flags`, including getters on a custom receiver.
Regular expressions support a subset of patterns in `test`, `exec`, `match`,
`search`, `split`, `replace` and `replaceAll`. String `matchAll` returns a
lazy iterator for global regular expressions and primitive patterns.
String methods can call custom `Symbol.match`,
[`Symbol.matchAll`](tests/upstream_string_symbol_matchall.rs), `Symbol.search`,
`Symbol.split` and [`Symbol.replace`](tests/upstream_string_symbol_replace.rs)
methods.
The `d` flag exposes capture ranges in `match.indices`. Named captures are available
through `match.groups`, named backreferences and `$<name>` replacement
strings. Patterns can use positive and negative lookbehind and scoped
modifiers such as `(?i:word)`. Legacy properties such as `RegExp.$1`
reflect the last successful match in the current realm. Unicode mode
handles code points while reporting UTF-16 offsets.
Unicode mode supports binary properties, general categories, scripts and
script extensions. Examples include `\p{ASCII}`, `\p{Letter}`, `\P{gc=Nd}`
and `\p{Script=Greek}`. Unicode Sets mode (`v`) accepts a single flat
class of simple literals and ranges, plus a limited set of patterns
such as `(?:)` and `.*`. Nested sets and set operators remain unsupported.
Large strings can share storage through
[ropes](src/rope.rs).

The [WebAssembly interpreter](src/wasm_exec.rs) is available through the
Rust library. Modules can import [host functions](src/wasm_exec/host.rs),
numeric globals and linear memory. The interpreter can run start functions
and call exports with typed arguments. It supports numeric operations,
control flow, function and external reference tables, and one linear
memory.

The [JavaScript interface](src/interpreter/object/wasm.rs) supports
`WebAssembly.validate`, `new WebAssembly.Module` and
`new WebAssembly.Instance`. [`WebAssembly.compile` and
`WebAssembly.instantiate`](tests/wasm_async_vm.rs) return promises. The
interpreter runs deferred work after draining the microtask queue.
[Detached or out-of-bounds inputs](tests/wasm_buffer_source_vm.rs)
cause a `TypeError` in synchronous calls and a rejection in asynchronous calls.
Scripts can call numeric exports, including
`i64` functions that take and return BigInts. Scripts can construct,
import, export and grow a `WebAssembly.Memory`. Its buffer shares bytes
with the running module. Growing ordinary memory detaches its old fixed
buffer. For [shared memory](tests/shared_buffers.rs), existing fixed buffers
keep their original size and growable buffers track the new size. The
[`buffer` getter and `grow` method](tests/wasm_memory_prototype_vm.rs)
belong to the memory prototype in each realm. A `WebAssembly.Global`
can expose mutable state shared between a script and an instance.
Its [prototype](tests/wasm_global_prototype_vm.rs) supplies the `value`
accessors and `valueOf` method.
Scripts can construct and grow a `WebAssembly.Table`, read its `length`
and use `get` and `set` on its elements. Scripts can borrow the
[table prototype methods](tests/wasm_table_prototype_vm.rs) across realms.
Imported and exported `externref`
tables preserve JavaScript object identity across the module boundary.
[Exported functions](tests/wasm_function_vm.rs) inherit from
`Function.prototype` and keep their identity across table reads and calls.
A module can [import an exported function](tests/wasm_function_import_vm.rs)
from another instance. Calls across instances share an execution budget.
A [table owned by one instance](tests/wasm_table_foreign_vm.rs) can hold
an exported function from another instance and call it indirectly.
`WebAssembly.Module.imports`, `.exports` and `.customSections` expose module
metadata and custom section contents. The interpreter still lacks 64-bit
memory and imports of ordinary JavaScript functions.

The parser accepts more syntax than the compiler can execute. General
closures, classes, coercion, prototype dispatch and iterator protocols
are incomplete. Some inputs fail during compilation, others at runtime.
A library module can pass its own tests before scripts can use it.

### Execution tiers

The interpreter records arithmetic operand and result types separately
for each bytecode site. A [warmup counter](src/tiering.rs) records the first
entry, loop or return that reaches the Baseline threshold in each block.
The Rust [Baseline API](src/baseline.rs) can use these observations to plan
integer addition and subtraction in a script or a nested function.
Large blocks require more calls before reaching that threshold. Loops can
still reach it earlier. The plan identifies type checks, overflow
handling and where execution would resume after a
slow path. See the [function examples](tests/baseline_functions.rs).

[`Script::baseline_candidates()`](src/compiler/hot_blocks.rs) selects
blocks that crossed their threshold. At supported loop entries it can
identify which locals must survive a transfer out of the interpreter.

On Linux x86-64, build with `cargo build --release --features baseline-jit`
and call `jsc_rs::baseline::execute_script_with_baseline(&script, budget)`
to opt into native execution. The [Baseline runtime](src/baseline/runtime.rs)
returns the result and statistics for compilation, native entries and exits.
The [shell](tests/shell_baseline.rs) accepts `--baseline-jit` in this build.
Add `--baseline-jit-stats` to print tier activity on stderr. The shell
defaults to the interpreter when the flag is absent.

```sh
cargo build --release --features baseline-jit
target/release/jsc --baseline-jit --baseline-jit-stats -e '
  function add(n) { return n + 1; }
  let x = 0;
  for (let i = 0; i < 1000; ++i) x = add(x);
  print(x);
'
# 1000
```

A positive `entries` counter shows that execution entered compiled code.
The `osr` counter records transfers from the interpreter into a compiled
loop. Dynamically compiled code from `eval`, `Function`, `load` and dynamic
imports still runs in the interpreter. Eligible functions from the static
script or module can enter Baseline when called from that code.

The [compiler](src/baseline/function.rs) supports integer and double
addition, subtraction, multiplication, division and negation. Numeric
overflow can promote a 32-bit integer result to a double in compiled code.
[Native tests](tests/baseline_native_exec.rs) check signed zero, infinities
and NaN representation. Other supported operations include integer
remainder, bitwise operations, shifts, nullish checks and logical negation.
Comparisons and conditional branches can mix integers and doubles.
Compiled code can start at function entry or a hot loop. At a supported
call site, it hands the interpreter the current locals, call position and
remaining budget. On a normal return, an eligible caller can
[resume compiled code](tests/baseline_tier_e2e.rs) at the next instruction.
For captured bindings, the runtime checks that the enclosing activation
and slot are still valid before reusing a cached lookup. The interpreter
handles other scope accesses and checks for uninitialized bindings.
At supported property reads and writes, the runtime checks a
[per-site cache](tests/baseline_tier_e2e.rs) against the current shapes
of the object and its prototypes. A miss routes the operation through
the interpreter. Compiled code can resume after a successful operation.
An exception discards the pending continuation.
If a guard fails, the interpreter resumes at the affected bytecode with
the remaining instruction budget. Dynamically compiled functions, async
functions, generators and blocks with exception handlers stay in the interpreter.
The [executable memory layer](src/baseline/platform.rs) changes pages
from writable to executable before calling the generated code.

The [DFG](src/dfg.rs) discovers basic blocks and control-flow edges in
bytecode, finds natural loops, computes dominance frontiers for phi
placement and identifies the definitions reaching each phi input.
Its [straight-line graphs](tests/dfg_graph.rs) predict result types for
arithmetic, including [exponentiation](tests/dfg_pow.rs), bitwise
operations, shifts and logical negation.
[B3](src/b3.rs) builds scalar SSA values and folds integer and floating-point
constants. [Basic blocks](tests/b3_blocks.rs) record which values they
own and validate terminator placement. Checked integer operations retain
an exit for overflow.
A [conditional check](tests/b3_check.rs) can be removed when its predicate
is known to be zero. An unknown predicate keeps the exit in the graph.
[Air](src/air.rs) computes temporary liveness, builds an interference
graph, assigns registers and allocates stack slots for spilled values.
It assigns scratch registers for spills and reloads and orders parallel
copies between registers and stack slots. Its
[Linux x86-64 call planner](src/air/ccall.rs) places scalar arguments
in registers and stack slots according to the System V ABI. Emitting
the call itself is still pending.

### What the complete port includes

| Area | Current implementation | Remaining scope |
| --- | --- | --- |
| Language and bytecode | Tokenization, syntax trees, bytecode emission, decoding, liveness analysis and in-memory module linking and evaluation | Full ECMAScript grammar and semantics, scope analysis, lazy compilation, import attributes and code caches |
| VM and runtime | Call frames, exceptions, tagged values, property descriptors, shared prototypes, generators, promise combinators, microtasks and async suspension | Full call and construction semantics, realms, host callbacks, builtins, iterator protocols and module loading |
| Memory management | Handles, roots, tracing, weak references, finalization callbacks and object storage | Production allocation, write barriers, generational and concurrent collection and external storage lifetimes |
| Standard library | Rust components for BigInt, JSON, collections, dates, typed buffers, array methods and jobs | Complete script integration, shared WebAssembly memory across workers, atomic waits, internationalization, locale and time-zone behavior |
| JavaScript execution | Rust interpreter, inline caches, arithmetic profiles, opt-in Linux x86-64 Baseline execution and DFG analysis | Low-level interpreter parity, full profiling, broader Baseline coverage, DFG and FTL optimization, on-stack replacement and deoptimization across tiers |
| Machine code | Linux x86-64 executable memory, B3 constant folding and Air register coloring | B3 and Air lowering, register allocation, assemblers, relocation, other platforms, disassembly and DOMJIT integration |
| Regular expressions | Pattern parsing, Yarr matching, literal execution and replacement components | Full Unicode and capture semantics, string method integration and regular expression JIT |
| WebAssembly | Decoding, validation, interpretation, promise-based compilation and instantiation, and calls from JavaScript | Full import support, multithreading, advanced reference types, full JavaScript interoperation, IPInt interpretation and the BBQ and OMG compiler tiers |
| Embedding and tools | Rust library, `jsc` shell, Linux shared library and a C API subset | Public ABI and platform bindings, shell options and full worker support, debugger, inspector protocol, profiling, diagnostics, generators and offline tools |

The target is to run the complete engine without a native JavaScriptCore
fallback. Each platform needs its own layout, calling convention, code
generation and embedding checks. The current bytecode and value layout
measurements apply to the pinned Linux x86-64 JSCOnly configuration.

## Embedding

A release build produces `target/release/jsc`, `libjsc_rs.rlib` and
`libjsc_rs.so` in the release directory on Linux.

### Rust

Pass UTF-16 source to [`compile`](src/compiler.rs), then supply an instruction
budget for each execution. The result preserves JavaScript value types.

```rust
use jsc_rs::compiler::compile;

fn main() {
    let source: Vec<u16> = "6 * 7".encode_utf16().collect();
    let script = compile(&source).expect("compile script");
    let result = script.execute_value(1_000).expect("execute script");
    assert_eq!(result.to_string(), "42");
}
```

Run `cargo doc --no-deps` for the public APIs and their limits. On Linux,
`cargo build --release --features system-icu` enables local time zones and
Unicode normalization through the system ICU library.

### C

Compile against the pinned JavaScriptCore headers and link with
`-Ltarget/release -ljsc_rs`. The Linux x86-64 subset includes string
handles, contexts, syntax checking, script evaluation, BigInt conversions,
value comparisons, object, array, Date and RegExp creation, property reads
and writes, enumeration, prototype links and JSON parsing and serialization.
The `ForKey` functions accept primitive keys, including C-created symbols.

Callback-free C classes support parent chains, class checks, private properties
and caller-owned data pointers. `JSContextGetGlobalObject` provides a stable
C-side global object per context. `JSObjectGetGlobalContext` borrows the
context that created an object, even when another context uses it. Keep the
object and group alive while using this borrowed context. Script evaluations
have independent global bindings and do not see edits to the C-side global.

A C client can create a function with `JSObjectMakeFunctionWithCallback`
and invoke it with `JSObjectCallAsFunction`. Script evaluation cannot call
these functions yet. See the [callback client](src/embedding/functions.c)
for reentrant calls and shared context groups.

C clients can also [wrap caller-owned buffers](src/embedding/external.c)
without copying. Keep the storage valid until the deallocator runs, or
through final group teardown if no deallocator was provided.

Private APIs include reusable scripts and no-copy strings. A script can run
repeatedly in its original context group. For
`JSStringCreateWithCharactersNoCopy`, keep the UTF-16 buffer fixed, readable
and immutable through the final release and all outstanding reads.

The C API takes snapshots of plain objects, arrays, dates, regular
expressions, errors, fixed-size ArrayBuffers and supported typed arrays
returned by scripts. Error snapshots inherit names from context-owned
prototypes. Views into the same buffer continue to share their bytes.
See the [typed array client](src/embedding/typed.c) for an example.
Resizable buffers, Float16 views and DataViews cannot yet cross this boundary.

Contexts in the same group can share handles to those snapshots and see each
other's changes. Each context has its own optional name. The remote inspector
is disabled in the reference Linux build, so requests to enable inspection
have no effect here. Keep a context alive while using it and use each handle
only with its original group and library. See the [C
client](src/embedding/client.c) and [embedding limits](src/embedding.rs)
before integrating an application.

## Verification

Run the local checks from the repository root.

```sh
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
RUSTDOCFLAGS=-Dwarnings cargo doc --no-deps
```

### Compare with native JavaScriptCore

The differential tests use a separate native build as the reference.
Check out the pinned WebKit revision with `JSTests/stress` and the JSCOnly
build inputs. Install the WebKit build dependencies, Clang, CMake, Ninja,
system ICU and GNU `timeout`. Set the two directories below to your local
checkout and build paths.

```sh
export WEBKIT_SOURCE=/absolute/path/to/WebKit
export WEBKIT_RELEASE=/absolute/path/to/jsc-build
export NATIVE_JSC="$WEBKIT_RELEASE/bin/jsc"
CC=clang CXX=clang++ cmake -S "$WEBKIT_SOURCE" -B "$WEBKIT_RELEASE" -G Ninja \
  -DPORT=JSCOnly -DCMAKE_BUILD_TYPE=Release -DENABLE_UNIFIED_BUILDS=OFF \
  -DCMAKE_EXPORT_COMPILE_COMMANDS=ON -DENABLE_TOOLS=ON
ninja -C "$WEBKIT_RELEASE" jsc
timeout 600 cargo test --workspace --all-features --release -- --include-ignored
```

These tests compare selected results, exceptions and shell output, run
individual upstream stress scripts, and build C clients against both
libraries. Regenerate and recheck the bytecode schema when changing the
reference configuration.

### How the project will establish parity

- Run Test262, WebKit's JavaScriptCore and WebAssembly suites, embedding
  clients and inspector tests on each target. Compare observable results,
  errors, side effects and callback order with the same native revision.
- Exercise each interpreter and compiler tier. Verify which paths ran,
  including forced exits, cache invalidation and collection under pressure.
- Check ABI layouts and exported symbols, use sanitizers where supported,
  and verify that the standalone build runs with native JSC unavailable.
- Compare cold and warm startup, throughput, latency, peak memory,
  collection pauses, compilation time and generated code size on matching
  hardware and workloads.

A successful parse, a compiled script and a passing execution measure
different things. None alone establishes engine compatibility.

## Licensing

Original project code is licensed under [BSD 3-Clause](LICENSE). Apple and
other WebKit contributions retain their original licenses and copyright
notices. See [NOTICE](NOTICE), the source headers, module notices,
[COPYING.LIB](COPYING.LIB) and [LICENSE-ICU](LICENSE-ICU).
