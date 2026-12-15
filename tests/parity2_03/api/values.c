// SPDX-License-Identifier: BSD-3-Clause
// Every JSValue predicate, constructor, conversion, comparison and JSON
// function over one table of values, including NULL and throwing input.
#include "api.h"

static const char *samples[] = {
    "undefined", "null", "true", "false", "0", "-0", "1.5", "NaN", "Infinity", "-1",
    "2**32 + 5", "2**63", "-(2**64)", "1e300", "''", "'0x10'", "' 12 '", "'12n'", "'abc'",
    "Symbol('s')", "Symbol.iterator", "10n", "-(2n**70n)", "2n**64n + 3n", "({})", "[]", "[1, 2]",
    "(function f() {})", "(() => 1)", "(class C {})", "new Proxy([], {})", "new Proxy({}, {})",
    "new Date(0)", "new Date(NaN)", "Object.create(Date.prototype)", "/x/g", "new Error('e')",
    "new Number(5)", "new String('ab')", "new Boolean(false)", "Object(10n)", "Object(Symbol('w'))",
    "({valueOf() { return 7 }})", "({toString() { return '8' }})", "({valueOf() { throw 'V' }})",
    "({toString() { throw new RangeError('T') }, valueOf() { return {} }})",
    "({[Symbol.toPrimitive](hint) { return hint }})", "new Uint8Array(2)", "new ArrayBuffer(3)",
    "new DataView(new ArrayBuffer(2))", "globalThis", "new (class A extends Array {})",
    "Promise.resolve(1)", "new Map()", "Object.create(null)",
};
#define COUNT (sizeof samples / sizeof *samples)

static void one(const char *label, JSValueRef v) {
    printf("%s: type=%s", label, kind_name(JSValueGetType(G, v)));
    printf(" is=%d%d%d%d%d%d%d%d%d%d", JSValueIsUndefined(G, v), JSValueIsNull(G, v),
        JSValueIsBoolean(G, v), JSValueIsNumber(G, v), JSValueIsString(G, v), JSValueIsSymbol(G, v),
        JSValueIsBigInt(G, v), JSValueIsObject(G, v), JSValueIsArray(G, v), JSValueIsDate(G, v));
    printf(" typed=%d\n", (int)JSValueGetTypedArrayType(G, v, &X));
    X = MARK;
    printf("%s: bool=%d", label, JSValueToBoolean(G, v));
    double n = JSValueToNumber(G, v, &X);
    printf(" number=%.17g/%d %s", n, signbit(n) != 0, slot());
    printf(" i32=%d", JSValueToInt32(G, v, &X));
    printf(" %s", slot());
    printf(" u32=%u", JSValueToUInt32(G, v, &X));
    printf(" %s", slot());
    printf(" i64=%lld", (long long)JSValueToInt64(G, v, &X));
    printf(" %s", slot());
    printf(" u64=%llu", (unsigned long long)JSValueToUInt64(G, v, &X));
    printf(" %s\n", slot());
    JSStringRef s = JSValueToStringCopy(G, v, &X);
    printf("%s: string=%s", label, s ? utf8(s) : "NULL");
    printf(" %s", slot());
    if (s)
        JSStringRelease(s);
    JSObjectRef o = JSValueToObject(G, v, &X);
    printf(" object=%d", o != NULL);
    printf(" %s", slot());
    if (o) {
        printf(" same=%d", o == v);
        global("boxed", o);
        printf(" tag=%s", text(eval("Object.prototype.toString.call(boxed)")));
    }
    printf("\n%s: to-null-slot %.17g %d %d %d %d", label, JSValueToNumber(G, v, NULL),
        JSValueToInt32(G, v, NULL), JSValueToObject(G, v, NULL) != NULL,
        JSValueToInt64(G, v, NULL) != 0, JSValueToUInt32(G, v, NULL) != 0);
    s = JSValueToStringCopy(G, v, NULL);
    printf(" %d %d\n", s != NULL, JSValueToUInt64(G, v, NULL) != 0);
    if (s)
        JSStringRelease(s);
    printf("%s: double", label);
    double doubles[] = {0, 1.5, -1, NAN, INFINITY, 18446744073709551616.0};
    for (int i = 0; i < 6; i++) {
        printf(" %d", (int)JSValueCompareDouble(G, v, doubles[i], &X));
        printf("%s", slot());
    }
    printf("\n%s: int64", label);
    int64_t longs[] = {0, 7, -1, INT64_MIN, INT64_MAX};
    for (int i = 0; i < 5; i++) {
        printf(" %d", (int)JSValueCompareInt64(G, v, longs[i], &X));
        printf("%s", slot());
    }
    printf("\n%s: uint64", label);
    uint64_t unsigneds[] = {0, 3, 10, (uint64_t)INT64_MAX + 1, UINT64_MAX};
    for (int i = 0; i < 5; i++) {
        printf(" %d", (int)JSValueCompareUInt64(G, v, unsigneds[i], &X));
        printf("%s", slot());
    }
    printf(" null-slot %d %d %d\n", (int)JSValueCompareDouble(G, v, 1, NULL),
        (int)JSValueCompareInt64(G, v, 1, NULL), (int)JSValueCompareUInt64(G, v, 1, NULL));
    JSStringRef json = JSValueCreateJSONString(G, v, 0, &X);
    printf("%s: json=%s", label, json ? utf8(json) : "NULL");
    printf(" %s", slot());
    if (json)
        JSStringRelease(json);
    printf(" strict=%d", JSValueIsStrictEqual(G, v, v));
    printf(" loose=%d", JSValueIsEqual(G, v, v, &X));
    printf(" %s", slot());
    printf(" nan-self=%d\n", (int)JSValueCompare(G, v, v, NULL));
}

int main(void) {
    open_context();
    for (size_t i = 0; i < COUNT; i++) {
        JSValueRef v = eval(samples[i]);
        JSValueProtect(G, v);
        one(samples[i], v);
        JSValueUnprotect(G, v);
    }
    one("NULL value", NULL);

    // Pairs: every comparison of two values.
    static const char *pairs[][2] = {
        {"1", "2"}, {"2", "1"}, {"1", "1"}, {"'a'", "'b'"}, {"'10'", "'9'"}, {"'10'", "9"},
        {"null", "0"}, {"null", "undefined"}, {"NaN", "NaN"}, {"0", "-0"}, {"1n", "1"},
        {"1n", "'1'"}, {"2n", "'a'"}, {"2n**64n", "2**64"}, {"'x'", "new String('x')"},
        {"({valueOf() { return 3 }})", "3"}, {"({valueOf() { throw 'L' }})", "1"},
        {"1", "({valueOf() { throw 'R' }})"}, {"Symbol.iterator", "1"}, {"1", "Symbol.iterator"},
        {"({})", "({})"}, {"[1]", "1"}, {"true", "1"}, {"undefined", "0"}, {"'b'", "'a\\u{10000}'"},
        {"({valueOf() { return 1 }})", "({valueOf() { return 2 }})"},
    };
    for (size_t i = 0; i < sizeof pairs / sizeof *pairs; i++) {
        JSValueRef a = eval(pairs[i][0]), b = eval(pairs[i][1]);
        printf("pair %s ? %s: compare=%d", pairs[i][0], pairs[i][1], (int)JSValueCompare(G, a, b, &X));
        printf(" %s", slot());
        printf(" equal=%d", JSValueIsEqual(G, a, b, &X));
        printf(" %s", slot());
        printf(" strict=%d null-slot %d %d\n", JSValueIsStrictEqual(G, a, b),
            (int)JSValueCompare(G, a, b, NULL), JSValueIsEqual(G, a, b, NULL));
    }
    printf("NULL pairs: %d %d %d %d %d %d\n", JSValueIsStrictEqual(G, NULL, NULL),
        JSValueIsStrictEqual(G, NULL, eval("null")), JSValueIsStrictEqual(G, NULL, eval("0")),
        JSValueIsEqual(G, NULL, eval("undefined"), NULL), (int)JSValueCompare(G, NULL, eval("0"), NULL),
        (int)JSValueCompare(G, eval("1"), NULL, NULL));

    // Constructors.
    printf("undefined: %s\n", describe(JSValueMakeUndefined(G)));
    printf("null: %s\n", describe(JSValueMakeNull(G)));
    printf("booleans: %s %s\n", describe(JSValueMakeBoolean(G, true)), describe(JSValueMakeBoolean(G, false)));
    double numbers[] = {0, -0.0, 1.5, -1e300, INFINITY, -INFINITY, NAN, -NAN, 5e-324, 9007199254740993.0};
    for (int i = 0; i < 10; i++) {
        JSValueRef v = JSValueMakeNumber(G, numbers[i]);
        global("made", v);
        printf("number %d: %s %s\n", i, describe(v),
            text(eval("[Object.is(made, -0), Number.isNaN(made), 1 / made].join()")));
    }
    JSStringRef word = str("word");
    printf("string: %s %s\n", describe(JSValueMakeString(G, word)), describe(JSValueMakeString(G, NULL)));
    JSValueRef s1 = JSValueMakeSymbol(G, word), s2 = JSValueMakeSymbol(G, word);
    JSValueRef s3 = JSValueMakeSymbol(G, NULL);
    global("s1", s1);
    global("s2", s2);
    global("s3", s3);
    ev("[typeof s1, String(s1), s1.description, s1 === s2, String(s3), s3.description].join()");
    printf("symbols: %d %d\n", JSValueIsSymbol(G, s1), JSValueIsStrictEqual(G, s1, s2));
    JSStringRelease(word);

    // BigInt constructors.
    double reals[] = {0, -0.0, 1, -1, 1.5, NAN, INFINITY, 9007199254740992.0, 1e300, -9223372036854775808.0};
    for (int i = 0; i < 10; i++) {
        JSValueRef v = JSBigIntCreateWithDouble(G, reals[i], &X);
        printf("bigint double %d: %s", i, describe(v));
        printf(" %s %d\n", slot(), JSBigIntCreateWithDouble(G, reals[i], NULL) != NULL);
    }
    int64_t signeds[] = {0, -1, INT64_MIN, INT64_MAX};
    for (int i = 0; i < 4; i++) {
        printf("bigint int64 %d: %s", i, describe(JSBigIntCreateWithInt64(G, signeds[i], &X)));
        printf(" %s\n", slot());
    }
    uint64_t big[] = {0, 1, (uint64_t)INT64_MAX + 1, UINT64_MAX};
    for (int i = 0; i < 4; i++) {
        printf("bigint uint64 %d: %s", i, describe(JSBigIntCreateWithUInt64(G, big[i], &X)));
        printf(" %s\n", slot());
    }
    static const char *texts[] = {"123", "-5", "+5", " 7 ", "0x1F", "0X1f", "0b11", "0o17", "1e3",
        "1.0", "", "  ", "abc", "12n", "-0x1", "0x", "00012", "123456789012345678901234567890",
        "-0", "\n42\t", "1_000"};
    for (size_t i = 0; i < sizeof texts / sizeof *texts; i++) {
        JSStringRef t = str(texts[i]);
        JSValueRef v = JSBigIntCreateWithString(G, t, &X);
        printf("bigint string %zu: %s", i, describe(v));
        printf(" %s %d\n", slot(), JSBigIntCreateWithString(G, t, NULL) != NULL);
        JSStringRelease(t);
    }

    // JSON in.
    static const char *inputs[] = {"{\"a\":1,\"a\":2}", "[1,", "true", "\"\\u0000x\"", " 1 ", "1;",
        "NaN", "{'a':1}", "{\"__proto__\":1}", "\xef\xbb\xbf" "1", "123456789012345678", "-0",
        "[[1],{\"b\":[null,false]}]", "", "undefined", "(1)", "{\"a\":1,}", "01", "\"\\ud800\"",
        "\"\xe2\x82\xac\"", "{\"\xe2\x82\xac\":2}", "1.5e400"};
    for (size_t i = 0; i < sizeof inputs / sizeof *inputs; i++) {
        JSStringRef t = str(inputs[i]);
        JSValueRef v = JSValueMakeFromJSONString(G, t);
        if (v) {
            global("parsed", v);
            printf("json in %zu: %s %s\n", i, kind_name(JSValueGetType(G, v)),
                text(eval("[JSON.stringify(parsed), Object.is(parsed, -0),"
                          " parsed !== null && typeof parsed === 'object' ? Object.keys(parsed).join() + ':' + (Object.getPrototypeOf(parsed) === Object.prototype) : ''].join(' ')")));
        } else
            printf("json in %zu: NULL\n", i);
        JSStringRelease(t);
    }
    // JSON out.
    static const char *outputs[] = {"({a: [1, {b: 2}], c: 'd'})", "({toJSON() { return 'j' }})",
        "(function () { var o = {}; o.self = o; return o })()", "({get a() { throw 'G' }})",
        "({a: 1n})", "({a: undefined, b: Symbol(), c() {}})", "[undefined, function () {}]",
        "'\\ud800'", "({a: {toJSON() { throw new TypeError('J') }}})", "new Proxy([1], {})"};
    unsigned indents[] = {0, 1, 2, 10, 11, 100, 0xffffffffu};
    for (size_t i = 0; i < sizeof outputs / sizeof *outputs; i++) {
        JSValueRef v = eval(outputs[i]);
        for (int k = 0; k < 7; k++) {
            JSStringRef json = JSValueCreateJSONString(G, v, indents[k], &X);
            char out[256] = "NULL";
            if (json) {
                JSStringGetUTF8CString(json, out, sizeof out);
                JSStringRelease(json);
            }
            for (char *c = out; *c; c++)
                if (*c == '\n')
                    *c = '|';
            printf("json out %zu indent %u: %s", i, indents[k], out);
            printf(" %s\n", slot());
        }
        JSStringRef json = JSValueCreateJSONString(G, v, 0, NULL);
        printf("json out %zu null-slot: %d\n", i, json != NULL);
        if (json)
            JSStringRelease(json);
    }

    // instanceof.
    static const char *constructors[] = {"Array", "Object", "Function", "(function () {})",
        "(() => 1)", "(class K {})", "Array.bind(null)", "({})", "[]",
        "({[Symbol.hasInstance]() { return true }})",
        "Object.defineProperty(function () {}, Symbol.hasInstance, {value: v => v === 1})",
        "Object.defineProperty(function () {}, Symbol.hasInstance, {value: () => { throw 'H' }})",
        "new Proxy(Array, {})", "new Proxy(function () {}, {get() { throw 'P' }})", "Math.max",
        "Symbol", "Number", "(async function () {})", "(function* () {})", "({m() {}}).m"};
    static const char *instances[] = {"[]", "({})", "1", "(function () {})"};
    for (size_t i = 0; i < sizeof constructors / sizeof *constructors; i++) {
        JSObjectRef c = object(constructors[i]);
        for (int k = 0; k < 4; k++) {
            JSValueRef v = eval(instances[k]);
            int got = JSValueIsInstanceOfConstructor(G, v, c, &X);
            printf("%s instanceof %s: %d %s", instances[k], constructors[i], got, slot());
            printf(" %d\n", JSValueIsInstanceOfConstructor(G, v, c, NULL));
        }
    }

    // Objects of a C class.
    JSClassDefinition base = kJSClassDefinitionEmpty;
    base.className = "Base";
    JSClassRef Base = JSClassCreate(&base);
    JSClassDefinition derived = kJSClassDefinitionEmpty;
    derived.className = "Derived";
    derived.parentClass = Base;
    JSClassRef Derived = JSClassCreate(&derived);
    JSObjectRef b = JSObjectMake(G, Base, NULL), d = JSObjectMake(G, Derived, NULL);
    global("b", b);
    global("d", d);
    JSValueRef candidates[] = {b, d, eval("Object.getPrototypeOf(b)"), JSObjectMake(G, NULL, NULL),
        eval("Object.create(b)"), eval("new Proxy(d, {})"), eval("globalThis"), eval("1"),
        eval("null"), NULL};
    for (int i = 0; i < 10; i++)
        printf("of class %d: %d %d %d\n", i, JSValueIsObjectOfClass(G, candidates[i], Base),
            JSValueIsObjectOfClass(G, candidates[i], Derived),
            JSValueIsObjectOfClass(G, candidates[i], NULL));
    JSGlobalContextRef typed = JSGlobalContextCreate(Derived);
    printf("global of class: %d %d\n",
        JSValueIsObjectOfClass(typed, JSContextGetGlobalObject(typed), Base),
        JSValueIsObjectOfClass(typed, JSContextGetGlobalObject(typed), Derived));
    JSGlobalContextRelease(typed);
    JSClassRelease(Derived);
    JSClassRelease(Base);

    // Protection keeps a value usable across collections.
    JSValueRef kept = eval("({tag: 'kept'})"), primitive = eval("'held'");
    JSValueProtect(G, kept);
    JSValueProtect(G, kept);
    JSValueProtect(G, primitive);
    JSValueProtect(G, NULL);
    for (int i = 0; i < 3; i++) {
        eval("for (var i = 0; i < 2000; i++) ({pad: [i]}); 1");
        JSGarbageCollect(G);
    }
    global("kept", kept);
    global("held", primitive);
    ev("kept.tag + held");
    JSValueUnprotect(G, kept);
    JSValueUnprotect(G, kept);
    JSValueUnprotect(G, kept);
    JSValueUnprotect(G, primitive);
    JSValueUnprotect(G, NULL);
    JSValueUnprotect(G, eval("({never: 1})"));
    JSGarbageCollect(G);
    ev("kept.tag");
    close_context();
    return 0;
}
