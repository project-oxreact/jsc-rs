// SPDX-License-Identifier: BSD-3-Clause
//! The compiled tier against the interpreter, for the instructions it hands
//! back to the dispatcher and those it lowers: the same call at every fuel
//! value must give the same values or error, leave the same fuel, memory and
//! global, and record a trap at the same instruction.

use super::*;

thread_local! {
    /// The threshold that instances of the engine made on this thread get.
    pub(crate) static HOT_THRESHOLD: std::cell::Cell<Option<u32>> =
        const { std::cell::Cell::new(None) };
}

fn uleb(mut n: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = (n & 0x7f) as u8;
        n >>= 7;
        out.push(if n == 0 { byte } else { byte | 0x80 });
        if n == 0 {
            return out;
        }
    }
}

fn sleb(mut n: i64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = (n & 0x7f) as u8;
        n >>= 7;
        let done = (n == 0 && byte & 0x40 == 0) || (n == -1 && byte & 0x40 != 0);
        out.push(if done { byte } else { byte | 0x80 });
        if done {
            return out;
        }
    }
}

fn c32(n: i32) -> Vec<u8> {
    [vec![0x41], sleb(n.into())].concat()
}
fn c64(n: i64) -> Vec<u8> {
    [vec![0x42], sleb(n)].concat()
}
fn get(i: u8) -> Vec<u8> {
    vec![0x20, i]
}
fn set(i: u8) -> Vec<u8> {
    vec![0x21, i]
}

fn vector(items: &[Vec<u8>]) -> Vec<u8> {
    [uleb(items.len() as u64), items.concat()].concat()
}
fn section(id: u8, items: &[Vec<u8>]) -> Vec<u8> {
    if items.is_empty() {
        return Vec::new();
    }
    let body = vector(items);
    [vec![id], uleb(body.len() as u64), body].concat()
}

const I32: u8 = 0x7f;
const I64: u8 = 0x7e;
const V128: u8 = 0x7b;

fn signature(params: &[u8], results: &[u8]) -> Vec<u8> {
    let list = |types: &[u8]| [uleb(types.len() as u64), types.to_vec()].concat();
    [vec![0x60], list(params), list(results)].concat()
}

pub(crate) struct Function {
    ty: u8,
    /// Encoded local declarations, `count type…` each.
    locals: Vec<Vec<u8>>,
    code: Vec<u8>,
}

/// Function 0 is `run(n, k) -> i32`; type 0 is its type.
pub(crate) struct Program {
    pub name: &'static str,
    types: Vec<Vec<u8>>,
    pub functions: Vec<Function>,
    tags: Vec<u8>,
    /// Its GC or exception instructions need the engine to perform them: the
    /// comparison runs through JavaScript only.
    engine_only: bool,
}

impl Program {
    pub(crate) fn bytes(&self) -> Vec<u8> {
        let types = [vec![signature(&[I32, I32], &[I32])], self.types.clone()].concat();
        let functions: Vec<_> = self.functions.iter().map(|f| vec![f.ty]).collect();
        let bodies: Vec<_> = self
            .functions
            .iter()
            .map(|f| {
                let body = [vector(&f.locals), f.code.clone(), vec![0x0b]].concat();
                [uleb(body.len() as u64), body].concat()
            })
            .collect();
        let tags: Vec<_> = self.tags.iter().map(|&ty| vec![0, ty]).collect();
        // Global 0 is the running total; global 1 is a spare vector.
        let vector_global = [vec![V128, 1, 0xfd, 0x0c], vec![0; 16], vec![0x0b]].concat();
        let global = vec![vec![I32, 1, 0x41, 0, 0x0b], vector_global];
        let exports = vec![
            vec![3, b'r', b'u', b'n', 0, 0],
            vec![1, b'm', 2, 0],
            vec![1, b'g', 3, 0],
        ];
        [
            vec![0, b'a', b's', b'm', 1, 0, 0, 0],
            section(1, &types),
            section(3, &functions),
            section(5, &[vec![1, 1, 2]]),
            section(13, &tags),
            section(6, &global),
            section(7, &exports),
            section(10, &bodies),
        ]
        .concat()
    }
}

/// `run` counting `n` (local 0) down to 1. Each turn adds what `body` pushes
/// into local 2, which is stored at address 0 and in the global, so a later
/// trap leaves them behind. Local 3 is a spare i32; `locals` start at 4.
fn counted(name: &'static str, locals: &[Vec<u8>], body: Vec<u8>) -> Program {
    let code = [
        vec![0x03, 0x40],
        body,
        get(2),
        vec![0x6a],
        set(2),
        c32(0),
        get(2),
        vec![0x36, 2, 0],
        get(2),
        vec![0x24, 0],
        get(0),
        c32(1),
        vec![0x6b, 0x22, 0, 0x0d, 0, 0x0b],
        get(2),
    ]
    .concat();
    Program {
        name,
        types: Vec::new(),
        functions: vec![Function {
            ty: 0,
            locals: [vec![vec![2, I32]], locals.to_vec()].concat(),
            code,
        }],
        tags: Vec::new(),
        engine_only: false,
    }
}

/// `n - k`: zero on the turn that the program is asked to fail.
fn distance() -> Vec<u8> {
    [get(0), get(1), vec![0x6b]].concat()
}

fn scalar_division() -> Program {
    counted(
        "i32 division",
        &[],
        [
            c32(1000),
            distance(),
            vec![0x6d],
            c32(77),
            distance(),
            vec![0x70, 0x6a],
        ]
        .concat(),
    )
}

fn wide_division() -> Program {
    // For k < 0 the failing turn divides MIN by -1.
    let failing = [get(0), get(1), vec![0x6a, 0x45]].concat();
    let dividend = [
        c64(i64::MIN),
        get(0),
        vec![0xac],
        failing.clone(),
        vec![0x1b],
    ]
    .concat();
    let divisor = [c64(-1), distance(), vec![0xac], failing, vec![0x1b]].concat();
    counted(
        "i64 division and remainder",
        &[],
        [
            dividend.clone(),
            divisor.clone(),
            vec![0x7f, 0xa7],
            dividend,
            divisor,
            vec![0x81, 0xa7, 0x6a],
        ]
        .concat(),
    )
}

fn floats_and_bits() -> Program {
    let f64c = |bits: u64| [vec![0x44], bits.to_le_bytes().to_vec()].concat();
    let f32c = |bits: u32| [vec![0x43], bits.to_le_bytes().to_vec()].concat();
    // Operands that change with the turn: NaNs with payloads of both signs,
    // both zeros, and ordinary values around zero.
    let pick64 = |shift: i32| {
        let which = [get(0), c32(shift), vec![0x6a], c32(5), vec![0x70]].concat();
        [
            f64c(0x7ff4_0000_0000_0001),
            f64c(0xfff8_0000_0000_0007),
            which.clone(),
            c32(0),
            vec![0x46, 0x1b],
            f64c(0x8000_0000_0000_0000),
            which.clone(),
            c32(1),
            vec![0x47, 0x1b],
            f64c(0),
            which.clone(),
            c32(2),
            vec![0x47, 0x1b],
            distance(),
            vec![0xb7],
            which,
            c32(3),
            vec![0x47, 0x1b],
        ]
        .concat()
    };
    let pick32 = |shift: i32| {
        [
            pick64(shift),
            vec![0xb6],
            f32c(0x7fa0_0003),
            get(0),
            c32(shift),
            vec![0x6a],
            c32(7),
            vec![0x70, 0x1b],
        ]
        .concat()
    };
    // Mixes one i32 into local 3. The branch out of an empty block is never
    // taken; it ends the compiled block, because the native emitter refuses
    // one of more than 512 values.
    let mix = |value: Vec<u8>| {
        let split = [vec![0x02, 0x40], get(0), vec![0x45, 0x0d, 0, 0x0b]].concat();
        let mixed = [get(3), c32(31), vec![0x6c], value, vec![0x73], set(3)].concat();
        [mixed, split].concat()
    };
    let mut body = Vec::new();
    for op in 0x61..=0x66u8 {
        body.extend(mix([pick64(0), pick64(1), vec![op]].concat()));
    }
    for op in 0x5b..=0x60u8 {
        body.extend(mix([pick32(2), pick32(3), vec![op]].concat()));
    }
    for op in [0xa4, 0xa5] {
        for pair in [(0, 1), (1, 0), (2, 3), (4, 4)] {
            let value = [pick64(pair.0), pick64(pair.1), vec![op]].concat();
            // Both halves of the result's bits.
            body.extend(mix([value.clone(), vec![0xbd, 0xa7]].concat()));
            body.extend(mix([value, vec![0xbd], c64(32), vec![0x88, 0xa7]].concat()));
        }
    }
    for op in [0x96, 0x97] {
        for pair in [(0, 1), (1, 0), (2, 3), (4, 4)] {
            body.extend(mix(
                [pick32(pair.0), pick32(pair.1), vec![op, 0xbc]].concat()
            ));
        }
    }
    let word = [distance(), c32(0x0101_0300), vec![0x6c]].concat();
    for op in [0x67, 0x68, 0x69] {
        body.extend(mix([word.clone(), vec![op]].concat()));
    }
    for op in [0x79, 0x7a, 0x7b] {
        let wide = [word.clone(), vec![0xac], c64(0x1_0000_0001), vec![0x7e]].concat();
        body.extend(mix([wide, vec![op, 0xa7]].concat()));
    }
    // The failing turn traps after all of the above.
    body.extend([c32(100), distance(), vec![0x6d]].concat());
    body.extend([get(3), vec![0x6a]].concat());
    counted("float comparisons, min, max and bit counts", &[], body)
}

fn simd() -> Program {
    let lanes: Vec<u8> = (1..=16).collect();
    let body = [
        get(0),
        vec![0xfd, 0x11],
        [vec![0xfd, 0x0c], lanes].concat(),
        vec![0xfd, 0xae, 0x01],
        set(4),
        c32(16),
        get(4),
        vec![0xfd, 0x0b, 4, 0],
        // The failing turn loads past the end of the page.
        c32(65528),
        c32(16),
        distance(),
        vec![0x45, 0x1b],
        // select keeps the first when the distance is zero.
        vec![0xfd, 0x00, 4, 0],
        vec![0xfd, 0x1b, 2],
    ]
    .concat();
    counted("v128 local, load and store", &[vec![1, V128]], body)
}

fn vector_calls() -> Program {
    let body = [
        get(0),
        vec![0xfd, 0x11],
        get(1),
        vec![0xfd, 0x11],
        vec![0x10, 1],
        vec![0xfd, 0x1b, 0],
        get(0),
        vec![0xfd, 0x11, 0x24, 1, 0x23, 1, 0xfd, 0x1b, 3],
        vec![0x6a],
        c32(9),
        distance(),
        vec![0x6d, 0x6a],
    ]
    .concat();
    let mut program = counted("v128 parameters, results and global", &[], body);
    program.types = vec![signature(&[V128, V128], &[V128])];
    program.functions.push(Function {
        ty: 1,
        locals: Vec::new(),
        code: [get(0), get(1), vec![0xfd, 0xce, 0x01]].concat(),
    });
    program
}

fn atomics() -> Program {
    // Address 33 on the failing turn: an unaligned atomic access traps.
    let address = [c32(33), c32(32), distance(), vec![0x45, 0x1b]].concat();
    let body = [
        address,
        get(0),
        vec![0xfe, 0x1e, 2, 0],
        c32(40),
        c64(0),
        get(0),
        vec![0xac],
        vec![0xfe, 0x49, 3, 0, 0xa7, 0x6a],
        vec![0xfe, 0x03, 0x00],
        c32(40),
        vec![0xfe, 0x10, 2, 0, 0x6a],
    ]
    .concat();
    counted("atomics", &[], body)
}

fn wide_arithmetic() -> Program {
    let body = [
        get(0),
        vec![0xac],
        c64(-1),
        c64(-7),
        get(1),
        vec![0xac],
        vec![0xfc, 0x13],
        // (low, high) of the sum, multiplied into 128 bits.
        vec![0xfc, 0x15],
        vec![0x7c, 0xa7],
        c32(5),
        distance(),
        vec![0x6d, 0x6a],
    ]
    .concat();
    counted("wide arithmetic", &[], body)
}

fn structs() -> Program {
    // Type 1: (struct i32 i64 f32 f64 i8), all mutable. Local 4 holds one.
    let fields = [
        vec![0x5f, 5],
        vec![I32, 1, I64, 1, 0x7d, 1, 0x7c, 1, 0x78, 1],
    ]
    .concat();
    let held = get(4);
    let store =
        |field: u8, value: Vec<u8>| [held.clone(), value, vec![0xfb, 0x05, 1, field]].concat();
    let load = |op: u8, field: u8| [held.clone(), vec![0xfb, op, 1, field]].concat();
    let body = [
        vec![0xfb, 0x01, 1],
        set(4),
        store(0, get(0)),
        store(1, [get(0), vec![0xac], c64(-3), vec![0x7e]].concat()),
        store(2, [get(0), vec![0xb2]].concat()),
        store(3, [get(0), vec![0xb7]].concat()),
        store(4, c32(-1)),
        // The failing turn reads through null.
        distance(),
        vec![0x45, 0x04, 0x40, 0xd0, 1],
        set(4),
        vec![0x0b],
        load(0x02, 0),
        load(0x02, 1),
        vec![0xa7, 0x6a],
        load(0x02, 2),
        vec![0xbc, 0x6a],
        load(0x02, 3),
        vec![0xbd, 0xa7, 0x6a],
        load(0x03, 4),
        vec![0x6a],
        load(0x04, 4),
        vec![0x6a],
    ]
    .concat();
    let mut program = counted("struct fields of every width", &[vec![1, 0x63, 1]], body);
    program.types = vec![fields];
    program.engine_only = true;
    program
}

fn arrays() -> Program {
    // Type 1: (array (mut i64)). Local 4 holds one of four elements.
    let held = get(4);
    let body = [
        get(0),
        vec![0xac],
        c32(4),
        vec![0xfb, 0x06, 1],
        set(4),
        held.clone(),
        c32(2),
        c64(1 << 40),
        vec![0xfb, 0x0e, 1],
        held.clone(),
        c32(0),
        c64(5),
        c32(2),
        vec![0xfb, 0x10, 1],
        held.clone(),
        c32(3),
        held.clone(),
        c32(0),
        c32(1),
        vec![0xfb, 0x11, 1, 1],
        // Index 9 on the failing turn.
        held.clone(),
        c32(9),
        c32(3),
        distance(),
        vec![0x45, 0x1b],
        vec![0xfb, 0x0b, 1, 0xa7],
        held,
        vec![0xfb, 0x0f, 0x6a],
    ]
    .concat();
    let mut program = counted("array elements, fill and copy", &[vec![1, 0x63, 1]], body);
    program.types = vec![vec![0x5e, I64, 1]];
    program.engine_only = true;
    program
}

fn references() -> Program {
    // Local 4: anyref holding an i31, or null on the failing turn.
    let held = get(4);
    let body = [
        get(0),
        vec![0xfb, 0x1c],
        set(4),
        distance(),
        vec![0x45, 0x04, 0x40, 0xd0, 0x6e],
        set(4),
        vec![0x0b],
        // ref.test: is it an i31?
        held.clone(),
        vec![0xfb, 0x14, 0x6c],
        // br_on_null and br_on_non_null, each with a kept operand.
        vec![0x02, I32],
        c32(10),
        held.clone(),
        vec![0xd5, 0, 0x1a],
        c32(1),
        vec![0x6a, 0x0b, 0x6a],
        vec![0x02, 0x64, 0x6e],
        held.clone(),
        vec![0xd6, 0],
        c32(3),
        vec![0xfb, 0x1c, 0x0b],
        vec![0xfb, 0x14, 0x6c, 0x6a],
        // br_on_cast and br_on_cast_fail from anyref to i31ref.
        vec![0x02, 0x6c],
        held.clone(),
        vec![0xfb, 0x18, 0x01, 0, 0x6e, 0x6c],
        vec![0x1a],
        c32(8),
        vec![0xfb, 0x1c, 0x0b, 0xfb, 0x1d, 0x6a],
        vec![0x02, 0x6e],
        held.clone(),
        vec![0xfb, 0x19, 0x01, 0, 0x6e, 0x6c],
        vec![0x0b],
        vec![0xfb, 0x14, 0x6c, 0x6a],
        held.clone(),
        vec![0xfb, 0x16, 0x6d],
        held.clone(),
        vec![0xfb, 0x16, 0x6d],
        vec![0xd3, 0x6a],
        // The failing turn casts null to a non-null i31.
        held,
        vec![0xfb, 0x16, 0x6c, 0xd4, 0xfb, 0x1d, 0x6a],
    ]
    .concat();
    let mut program = counted("casts and reference branches", &[vec![1, 0x6e]], body);
    program.engine_only = true;
    program
}

/// Function 1 returns its argument, or throws tag 0 with it when it is a
/// multiple of three.
fn thrower() -> Function {
    Function {
        ty: 1,
        locals: Vec::new(),
        code: [
            get(0),
            c32(3),
            vec![0x70, 0x45, 0x04, 0x40],
            get(0),
            vec![0x08, 0, 0x0b],
            get(0),
        ]
        .concat(),
    }
}

fn throwing(mut program: Program) -> Program {
    program.types = vec![signature(&[I32], &[I32]), signature(&[I32], &[])];
    program.tags = vec![2];
    program.engine_only = true;
    program.functions.push(thrower());
    program
}

fn exceptions() -> Program {
    let body = [
        // catch with the tag's value.
        vec![0x02, I32, 0x1f, I32, 1, 0x00, 0, 0],
        get(0),
        vec![0x10, 1, 0x0b, 0x0b],
        // catch_all_ref, then rethrow to an outer catch_ref.
        vec![0x02, I32, 0x1f, I32, 1, 0x00, 0, 0],
        vec![0x02, 0x69, 0x1f, I32, 1, 0x03, 0],
        get(0),
        vec![0x10, 1, 0x0b, 0x0c, 1, 0x0b, 0x0a, 0x0b, 0x0b],
        vec![0x6a],
        // Uncaught on the failing turn.
        distance(),
        vec![0x45, 0x04, 0x40],
        get(0),
        vec![0x08, 0, 0x0b],
    ]
    .concat();
    throwing(counted("throw, try_table and throw_ref", &[], body))
}

fn legacy_exceptions() -> Program {
    let body = [
        // try … catch 0 … end
        vec![0x06, I32],
        get(0),
        vec![0x10, 1, 0x07, 0],
        c32(100),
        vec![0x6a, 0x0b],
        // try { try { call } catch_all { rethrow } } catch 0 { } end
        vec![0x06, I32, 0x06, I32],
        get(0),
        vec![0x10, 1, 0x19, 0x09, 0, 0x0b, 0x07, 0, 0x0b],
        vec![0x6a],
        // delegate to the enclosing handler.
        vec![0x06, I32, 0x06, I32],
        get(0),
        vec![0x10, 1, 0x18, 0, 0x07, 0, 0x0b],
        vec![0x6a],
        distance(),
        vec![0x45, 0x04, 0x40],
        get(0),
        vec![0x08, 0, 0x0b],
    ]
    .concat();
    throwing(counted("legacy try, rethrow and delegate", &[], body))
}

fn many_slots() -> Program {
    // Forty locals and a callee of twenty parameters.
    let mut body = Vec::new();
    for local in 4..44u8 {
        body.extend([get(local), get(0), vec![0x6a], set(local)].concat());
    }
    for local in 24..44u8 {
        body.extend(get(local));
    }
    body.extend([0x10, 1]);
    for local in 4..24u8 {
        body.extend([get(local), vec![0x6a]].concat());
    }
    body.extend([c32(3), distance(), vec![0x6d, 0x6a]].concat());
    let mut program = counted("forty locals and twenty parameters", &[vec![40, I32]], body);
    program.types = vec![signature(&[I32; 20], &[I32])];
    let mut sum = get(0);
    for local in 1..20u8 {
        sum.extend([get(local), c32(3), vec![0x6c, 0x6a]].concat());
    }
    program.functions.push(Function {
        ty: 1,
        locals: Vec::new(),
        code: sum,
    });
    program
}

fn growth() -> Program {
    let body = [
        // Grow once on the chosen turn, then read the new last word.
        distance(),
        vec![0x45, 0x04, 0x40],
        c32(1),
        vec![0x40, 0, 0x1a, 0x0b],
        vec![0x3f, 0],
        c32(65536),
        vec![0x6c],
        c32(4),
        vec![0x6b, 0x28, 2, 0],
        // Out of bounds when k is negative and names this turn.
        get(0),
        get(1),
        vec![0x6a, 0x45, 0x04, I32],
        c32(-1),
        vec![0x28, 2, 0, 0x05],
        c32(1),
        vec![0x0b, 0x6a],
    ]
    .concat();
    counted("memory growth and size", &[], body)
}

pub(crate) fn programs() -> Vec<Program> {
    vec![
        scalar_division(),
        wide_division(),
        floats_and_bits(),
        simd(),
        vector_calls(),
        atomics(),
        wide_arithmetic(),
        structs(),
        arrays(),
        references(),
        exceptions(),
        legacy_exceptions(),
        many_slots(),
        growth(),
    ]
}

#[derive(Clone, Copy, Debug)]
enum Mode {
    /// Profiled but never compiled: the reference.
    Interpreted,
    /// Compiled when first hot, entered at calls and loop backedges.
    Hot(u32),
    /// Compiled before the first call.
    Eager,
    /// Compiled before the first call, with machine code where there is some.
    #[cfg(feature = "baseline-jit")]
    Native,
}

#[derive(Debug, PartialEq)]
struct Outcome {
    result: String,
    fuel_left: u64,
    memory: Vec<u8>,
    global: String,
}

/// Traps each function has recorded, with the instruction and fuel.
type Origins = Vec<(u32, u64, String)>;

const FULL: u64 = 1_000_000;

struct Run {
    outcome: Outcome,
    origins: Origins,
    compiled: usize,
    entered: u64,
    functions: Vec<String>,
}

fn run(program: &Program, mode: Mode, n: i32, k: i32, fuel: u64) -> Run {
    let bytes = program.bytes();
    // As the embedding does it: `Instance::new` refuses vector signatures.
    let imports = Some(Imports::new());
    let signatures = crate::wasm_module::parse(&bytes)
        .map(|module| Signatures::new(&module))
        .unwrap_or_else(|e| panic!("{}: {e}", program.name));
    let mut i = Instance::prepare_with(&bytes, imports, Limits::default(), Some(signatures))
        .and_then(|prepared| prepared.finish(&bytes, 1))
        .unwrap_or_else(|e| panic!("{}: {e:?}", program.name));
    match mode {
        Mode::Interpreted => i.enable_hot_b3(u32::MAX),
        Mode::Hot(threshold) => i.enable_hot_b3(threshold),
        Mode::Eager => {
            i.enable_b3();
        }
        #[cfg(feature = "baseline-jit")]
        Mode::Native => {
            i.enable_native_b3();
        }
    }
    let args = |n, k| [Value::I32(n), Value::I32(k)];
    // Make every function hot before the call that is compared.
    for _ in 0..3 {
        i.set_fuel(FULL);
        let _ = i.call("run", &args(12, 0));
    }
    i.set_fuel(fuel);
    let result = format!("{:?}", i.call("run", &args(n, k)));
    let outcome = Outcome {
        result,
        fuel_left: i.fuel_left(),
        memory: i.memory("m").map(|m| m[..64].to_vec()).unwrap_or_default(),
        global: format!("{:?}", i.global("g")),
    };
    let functions = program.functions.len() as u32;
    let origins = (0..functions)
        .filter_map(|f| {
            let profile = i.b3_profile(f)?;
            let trap = profile.last_trap?;
            Some((f, profile.traps, format!("{trap:?}")))
        })
        .collect();
    let report = i.b3_report();
    // The rows of the functions account for every run the module counts.
    let rows = i.b3_functions();
    assert_eq!(
        (
            rows.iter().map(|f| f.native_runs).sum::<u64>(),
            rows.iter().map(|f| f.evaluator_runs).sum::<u64>(),
        ),
        (report.native_entries, report.ir_entries),
        "{} {mode:?}: {rows:?}",
        program.name
    );
    Run {
        outcome,
        origins,
        compiled: report.compiled_functions,
        entered: report.ir_entries + report.native_entries,
        functions: rows.iter().map(ToString::to_string).collect(),
    }
}

/// The differences between two modes over every argument pair and fuel value.
fn compare(reference: &Program, other: &Program, mode: Mode) -> (usize, usize, Vec<String>) {
    let mut compared = 0;
    let mut traps = 0;
    let mut wrong = Vec::new();
    for (n, k) in [(1, 0), (7, 0), (12, 3), (12, -3), (5, 5), (9, 1)] {
        let full = run(reference, Mode::Interpreted, n, k, FULL);
        let spent = FULL - full.outcome.fuel_left;
        for fuel in (0..=spent + 1).chain([FULL]) {
            let a = run(reference, Mode::Interpreted, n, k, fuel);
            let b = run(other, mode, n, k, fuel);
            assert_eq!(a.compiled, 0, "{}: the reference compiled", reference.name);
            compared += 1;
            traps += usize::from(a.outcome.result.starts_with("Err"));
            let origins = matches!(mode, Mode::Hot(_)) && a.origins != b.origins;
            if a.outcome != b.outcome || origins {
                wrong.push(format!(
                    "{} {mode:?} n={n} k={k} fuel={fuel}: {:?} {:?} != {:?} {:?}",
                    reference.name, a.outcome, a.origins, b.outcome, b.origins
                ));
            }
        }
    }
    (compared, traps, wrong)
}

/// Compiled before the first call, and with machine code in a build that has it.
const EAGER: &[Mode] = &[
    Mode::Eager,
    #[cfg(feature = "baseline-jit")]
    Mode::Native,
];

#[test]
fn compiled_functions_agree_with_the_interpreter_at_every_fuel_value() {
    let mut wrong = Vec::new();
    let mut total = 0;
    // These programs are small and mostly dispatcher steps: compile them.
    crate::wasm::tier::ALL_HERE.set(true);
    for program in programs().into_iter().filter(|p| !p.engine_only) {
        // Positive control: every function compiles and compiled code runs.
        for &mode in [Mode::Hot(1)].iter().chain(EAGER) {
            let check = run(&program, mode, 12, 0, FULL);
            assert_eq!(
                check.compiled,
                program.functions.len(),
                "{} {mode:?}: not every function compiled: {:#?}",
                program.name,
                check.functions
            );
            // With a native backend, the emitter took every block: otherwise
            // its instruction forms are not what is being compared.
            if cfg!(all(
                feature = "baseline-jit",
                target_arch = "x86_64",
                target_os = "linux"
            )) && !matches!(mode, Mode::Eager)
            {
                assert!(
                    check.functions.iter().all(|f| f.ends_with("evaluated=-")),
                    "{} {mode:?}: blocks left to the evaluator: {:#?}",
                    program.name,
                    check.functions
                );
            }
            assert!(
                check.entered > 0,
                "{} {mode:?}: never entered",
                program.name
            );
            assert!(
                check.outcome.result.starts_with("Ok"),
                "{}: {}",
                program.name,
                check.outcome.result
            );
        }
        for &mode in [Mode::Hot(1), Mode::Hot(5)].iter().chain(EAGER) {
            let (compared, traps, differences) = compare(&program, &program, mode);
            println!(
                "{}: {mode:?} compared={compared} errors={traps} differences={}",
                program.name,
                differences.len()
            );
            total += compared;
            wrong.extend(differences.into_iter().take(3));
        }
    }
    println!("total compared={total}");
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn the_comparison_notices_one_changed_instruction() {
    crate::wasm::tier::ALL_HERE.set(true);
    let mut changed = scalar_division();
    let code = &mut changed.functions[0].code;
    let at = code.iter().rposition(|&b| b == 0x6a).unwrap();
    code[at] = 0x73; // i32.add -> i32.xor in the accumulation
    let (_, _, differences) = compare(&scalar_division(), &changed, Mode::Hot(1));
    assert!(!differences.is_empty(), "the negative control passed");
}
