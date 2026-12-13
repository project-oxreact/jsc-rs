// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{Script, compile};
use jsc_rs::values::ValueBits as Word;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

#[test]
fn large_dense_concat_preserves_length_and_edges() {
    let code = script(
        r"
        function make(n) {
            const a = [];
            for (let i = 0; i < n; i++) a.push(i | 0);
            return a;
        }
        noInline(make);
        const a = make(60000);
        const b = make(60000);
        let ok = true;
        for (let i = 0; i < 20; i++) {
            const r = a.concat(b);
            if (r.length !== 120000 || r[0] !== 0 || r[59999] !== 59999 ||
                r[60000] !== 0 || r[119999] !== 59999)
                ok = false;
        }
        ok
        ",
    );
    assert_eq!(code.execute(10_000_000), Ok(Word::TRUE));
}

#[test]
fn concat_preserves_holes_scalars_and_nested_array_lengths() {
    let code = script(
        r"
        const a = [];
        a.length = 3;
        a[1] = 2;
        const r = a.concat([3,,4], 9, [5]);
        r.length === 8 &&
            !(0 in r) && r[1] === 2 && !(2 in r) &&
            r[3] === 3 && !(4 in r) && r[5] === 4 &&
            r[6] === 9 && r[7] === 5
        ",
    );
    assert_eq!(code.execute(10_000), Ok(Word::TRUE));
}

#[test]
fn concat_of_a_large_sparse_array_keeps_holes_and_length() {
    let code = script(
        r"
        const a = [];
        a.length = 1000000;
        a[999999] = 7;
        const r = a.concat([8]);
        r.length === 1000001 && r[999999] === 7 && r[1000000] === 8 &&
            !(0 in r) && !(500000 in r)
        ",
    );
    assert_eq!(code.execute(10_000), Ok(Word::TRUE));
}

#[test]
fn concat_reads_is_concat_spreadable_through_a_callable_proxy_getter() {
    let code = script(
        r"
        let log = [];
        let getter = new Proxy(function () { log.push('target'); return true; }, {
            apply(target) { log.push('apply'); return target(); }
        });
        Object.prototype.__defineGetter__(Symbol.isConcatSpreadable, getter);
        const a = new Array(3);
        const r = a.concat(a, new Array(2));
        delete Object.prototype[Symbol.isConcatSpreadable];
        log.join(',') === 'apply,target,apply,target,apply,target' && r.length === 8
        ",
    );
    assert_eq!(code.execute(10_000), Ok(Word::TRUE));
}

#[test]
fn a_proxy_getter_exception_is_not_bypassed() {
    let code = script(
        r"
        let log = [];
        let getter = new Proxy(function () { return true; }, {
            apply() { log.push('apply'); throw new RangeError('trap'); }
        });
        Object.prototype.__defineGetter__(Symbol.isConcatSpreadable, getter);
        const a = new Array(3);
        let read = false, concat = false;
        try { a[Symbol.isConcatSpreadable]; }
        catch (e) { read = e.name === 'RangeError' && e.message === 'trap'; }
        try { a.concat(a); }
        catch (e) { concat = e.name === 'RangeError' && e.message === 'trap'; }
        delete Object.prototype[Symbol.isConcatSpreadable];
        read && concat && log.join(',') === 'apply,apply'
        ",
    );
    assert_eq!(code.execute(10_000), Ok(Word::TRUE));
}

#[test]
fn a_bounded_recursive_proxy_getter_terminates() {
    let code = script(
        r"
        let count = 0;
        const a = new Array(10);
        function step(value) {
            if (count++ > 20) return;
            try { Object.prototype.__defineGetter__(Symbol.isConcatSpreadable, value); }
            catch (e) {}
            a[Symbol.iterator] = a;
            try { a.concat(a, new Array(10)); } catch (e) {}
        }
        for (let i = 0; i < 2; i++) step(new Proxy(step, []));
        count > 20 && count < 100
        ",
    );
    assert_eq!(code.execute(10_000_000), Ok(Word::TRUE));
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn native_concat_dense_and_sparse_edges() {
    use std::process::Command;

    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = std::path::PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");

    let source = r#"
        function make(n) {
            const a = [];
            for (let i = 0; i < n; i++) a.push(i | 0);
            return a;
        }
        const a = make(60000), b = make(30000);
        const r = a.concat(b);
        print(r.length, r[0], r[59999], r[60000], r[89999]);
        const h = [];
        h.length = 3;
        h[1] = 2;
        const q = h.concat([3,,4], 9, [5]);
        print(q.length, 0 in q, q[1], 2 in q, q[3], 4 in q, q[5], q[6], q[7]);
        const s = [];
        s.length = 1000000;
        s[999999] = 7;
        const t = s.concat([8]);
        print(t.length, t[999999], t[1000000], 0 in t, 500000 in t);
        const proto = Object.create(Object.getPrototypeOf([0]));
        proto[1] = 'p1';
        proto[3] = 'p3';
        const ia = [0,,2,,4];
        Object.setPrototypeOf(ia, proto);
        const ic = ia.concat([5]);
        const is = ia.slice(1, 4);
        print(ic.length, ic[0], ic[1], ic[2], ic[3], ic[4], ic[5]);
        print(is.length, is[0], is[1], is[2], ia.includes('p1'),
              ia.indexOf('p3'), ia.lastIndexOf('p1'), ia.includes(undefined));
        print(ia.join('-'), ia.at(1));
        const pp = Object.create(Object.getPrototypeOf([0]));
        pp[2] = 'q';
        const pa = [0, 1];
        pa.length = 3;
        Object.setPrototypeOf(pa, pp);
        print(pa.pop(), pa.length);
        function inherited() {
            const proto = Object.create(Object.getPrototypeOf([0]));
            proto[1] = 'p';
            const a = [0,,2];
            Object.setPrototypeOf(a, proto);
            return a;
        }
        const sh = inherited();
        const first = sh.shift();
        const un = inherited();
        const n = un.unshift('x');
        const rv = inherited();
        rv.reverse();
        print(first, sh.length, sh[0], sh[1], n, un[0], un[1], un[2], un[3],
              rv.length, rv[0], rv[1], rv[2]);
    "#;

    let run = |binary: &std::ffi::OsStr, native: bool| {
        let mut command = Command::new("timeout");
        command.arg("30s").arg(binary);
        if native {
            command.env("LD_LIBRARY_PATH", &lib);
        }
        command
            .arg("-e")
            .arg(source)
            .output()
            .expect("run array concat shell")
    };
    let expected = run(&native, true);
    let actual = run(env!("CARGO_BIN_EXE_jsc").as_ref(), false);
    assert!(
        expected.status.success() && expected.stderr.is_empty(),
        "native: {:?} {}",
        expected.status,
        String::from_utf8_lossy(&expected.stderr)
    );
    assert!(
        actual.status.success() && actual.stderr.is_empty(),
        "rust: {:?} {}",
        actual.status,
        String::from_utf8_lossy(&actual.stderr)
    );
    assert_eq!(
        String::from_utf8(actual.stdout).unwrap(),
        String::from_utf8(expected.stdout).unwrap()
    );
}

#[test]
fn inherited_indexed_properties_are_visible_to_array_methods() {
    let code = script(
        r"
        const proto = Object.create(Object.getPrototypeOf([0]));
        proto[1] = 'p1';
        proto[3] = 'p3';
        const a = [0,,2,,4];
        Object.setPrototypeOf(a, proto);
        const c = a.concat([5]);
        const s = a.slice(1, 4);
        c.length === 6 && c[0] === 0 && c[1] === 'p1' && c[2] === 2 &&
            c[3] === 'p3' && c[4] === 4 && c[5] === 5 &&
            s.length === 3 && s[0] === 'p1' && s[1] === 2 && s[2] === 'p3' &&
            a.includes('p1') && a.indexOf('p3') === 3 &&
            a.lastIndexOf('p1') === 1 && !a.includes(undefined) &&
            a.join('-') === '0-p1-2-p3-4' && a.at(1) === 'p1'
        ",
    );
    assert_eq!(code.execute(10_000), Ok(Word::TRUE));
}

#[test]
fn inherited_elements_participate_in_shift_unshift_and_reverse() {
    let code = script(
        r"
        function inherited() {
            const proto = Object.create(Object.getPrototypeOf([0]));
            proto[1] = 'p';
            const a = [0,,2];
            Object.setPrototypeOf(a, proto);
            return a;
        }
        const shifted = inherited();
        const first = shifted.shift();
        const unshifted = inherited();
        const length = unshifted.unshift('x');
        const reversed = inherited();
        reversed.reverse();
        first === 0 && shifted.length === 2 && shifted[0] === 'p' && shifted[1] === 2 &&
            length === 4 && unshifted[0] === 'x' && unshifted[1] === 0 &&
            unshifted[2] === 'p' && unshifted[3] === 2 &&
            reversed.length === 3 && reversed[0] === 2 && reversed[1] === 'p' &&
            reversed[2] === 0 &&
            (function () {
                const proto = Object.create(Object.getPrototypeOf([0]));
                proto[2] = 'q';
                const a = [0, 1];
                a.length = 3;
                Object.setPrototypeOf(a, proto);
                return a.pop() === 'q' && a.length === 2;
            })()
        ",
    );
    assert_eq!(code.execute(10_000), Ok(Word::TRUE));
}

#[test]
fn sparse_prototype_chains_and_own_shadowing_work() {
    let code = script(
        r"
        const root = Object.create(Object.getPrototypeOf([0]));
        root[4] = 'r4';
        const mid = Object.create(root);
        mid[2] = 'm2';
        const a = [0];
        a.length = 5;
        let b = a.concat([]);
        Object.setPrototypeOf(a, mid);
        b = a.concat([]);
        const shadowed = [0,,9];
        Object.setPrototypeOf(shadowed, mid);
        const c = shadowed.concat([]);
        b.length === 5 && b[0] === 0 && b[2] === 'm2' && b[4] === 'r4' &&
            !(1 in b) && !(3 in b) &&
            c.length === 3 && c[2] === 9
        ",
    );
    assert_eq!(code.execute(10_000), Ok(Word::TRUE));
}
