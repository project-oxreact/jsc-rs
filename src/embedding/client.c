// SPDX-License-Identifier: BSD-3-Clause
// Build a separate executable for each library against the same public headers.
#include <JavaScriptCore/JavaScript.h>
#include <assert.h>
#include <inttypes.h>
#include <math.h>
#include <stdio.h>
#include <string.h>

_Static_assert(sizeof(JSType) == 4 && sizeof(JSValueRef) == 8, "Linux x86-64");

static void describe(JSContextRef ctx, JSValueRef value, JSValueRef sentinel)
{
    JSValueRef exception = sentinel;
    double n = JSValueToNumber(ctx, value, &exception);
    assert(exception == sentinel);
    if (JSValueIsString(ctx, value)) {
        JSStringRef text = JSValueToStringCopy(ctx, value, &exception);
        assert(text && exception == sentinel);
        const JSChar *units = JSStringGetCharactersPtr(text);
        printf("utf16=");
        for (size_t i = 0; i < JSStringGetLength(text); ++i)
            printf("%04x", (unsigned)units[i]);
        putchar(' ');
        JSStringRelease(text);
    }
    printf("%u %d ", (unsigned)JSValueGetType(ctx, value), JSValueToBoolean(ctx, value));
    if (isnan(n))
        puts("nan");
    else {
        uint64_t bits;
        memcpy(&bits, &n, sizeof bits);
        printf("%016" PRIx64 "\n", bits);
    }
}

static void compare(JSContextRef ctx, JSValueRef sentinel, JSStringRef script)
{
    JSStringRef url = JSStringCreateWithUTF8CString("test.js");
    JSValueRef exception = sentinel;
    bool valid = JSCheckScriptSyntax(ctx, script, url, -7, &exception);
    assert(valid ? exception == sentinel : exception && exception != sentinel);
    printf("syntax=%d ", valid);
    if (!valid)
        assert(JSValueGetType(ctx, exception) == kJSTypeObject);

    exception = sentinel;
    JSValueRef value = JSEvaluateScript(ctx, script, NULL, url, 42, &exception);
    assert(value ? exception == sentinel : exception && exception != sentinel);
    JSValueRef completion = value ? value : exception;
    JSValueProtect(ctx, completion);
    JSStringRelease(url);
    JSStringRelease(script);
    printf("result=%d ", value != NULL);
    describe(ctx, completion, sentinel);
    JSValueUnprotect(ctx, completion);
}

static void check_string_lifetime(bool throws)
{
    JSGlobalContextRef ctx = JSGlobalContextCreate(NULL);
    JSStringRef script = JSStringCreateWithUTF8CString(throws
        ? "throw '\\ud800' + '\\0x\\udfff'" : "'\\ud800' + '\\0x\\udfff'");
    JSValueRef ex = NULL;
    JSValueRef result = JSEvaluateScript(ctx, script, NULL, NULL, 1, &ex);
    assert(throws ? (!result && ex) : (result && !ex));
    JSValueRef value = throws ? ex : result;
    JSValueProtect(ctx, value);
    if (throws)
        assert(!JSEvaluateScript(ctx, script, NULL, NULL, 1, NULL));
    JSStringRelease(script);

    JSGlobalContextRef held = JSGlobalContextRetain(ctx);
    JSGlobalContextRelease(ctx);
    JSStringRef next = JSStringCreateWithUTF8CString("'other'");
    assert(JSEvaluateScript(held, next, NULL, NULL, 1, &ex));
    assert(ex == (throws ? value : NULL));
    JSStringRelease(next);

    assert(JSValueIsString(held, value));
    JSStringRef copy = JSValueToStringCopy(held, value, NULL);
    assert(copy && JSValueIsStrictEqual(held, value, JSValueMakeString(held, copy)));
    JSValueUnprotect(held, value);
    JSGlobalContextRelease(held);
    const JSChar expected[] = { 0xd800, 0, 'x', 0xdfff };
    assert(JSStringGetLength(copy) == 4);
    assert(!memcmp(JSStringGetCharactersPtr(copy), expected, sizeof expected));
    JSStringRelease(copy);
}

static void check_rejected(JSContextRef ctx, const char *text)
{
    JSStringRef source = JSStringCreateWithUTF8CString(text);
    JSValueRef exception = NULL;
    assert(JSCheckScriptSyntax(ctx, source, NULL, 1, &exception) && !exception);
#ifdef RUST_SUBSET
    assert(!JSEvaluateScript(ctx, source, NULL, NULL, 1, &exception));
    assert(exception && JSValueGetType(ctx, exception) == kJSTypeObject);
    assert(!JSEvaluateScript(ctx, source, NULL, NULL, 1, NULL));
#endif
    JSStringRelease(source);
}

void compare_values(JSGlobalContextRef ctx);
void compare_json(void);
void compare_objects(void);
void compare_mutation(void);
void compare_names(void);
void compare_prototypes(void);
void compare_groups(void);
void compare_dates(void);
void compare_regexps(void);

int main(void)
{
    check_string_lifetime(false);
    check_string_lifetime(true);
    JSGlobalContextRef first = JSGlobalContextCreate(NULL);
    assert(first);
    JSGlobalContextRef ctx = JSGlobalContextRetain(first);
    assert(ctx == first);
    JSStringRef source = JSStringCreateWithUTF8CString("6 * 7");
    JSValueRef saved = JSEvaluateScript(first, source, NULL, NULL, 0, NULL);
    JSStringRelease(source);
    JSGlobalContextRelease(first);
    assert(saved && JSValueToNumber(ctx, saved, NULL) == 42);

    const char *scripts[] = {
        "", ";", "undefined", "void 12", "null", "true", "false", "NaN", "0/0",
        "0", "-0", "1 / -0", "Infinity", "-Infinity", "5e-324", "1.7976931348623157e308",
        "0x10 + 0b11", "9007199254740993", "(-1 >>> 0)", "3.25 * -2", "1 < 2",
        "null == undefined", "true !== 1", "false || 7", "null ?? 12", "true ? 1 : 0",
        "function f(x) { return x * 2; } f(21)",
        "typeof print === 'undefined'", "typeof 's' === 'string'",
        "Number('4' + '2')", "function join(a,b){return a+b} join('a','b') === 'ab'",
        "''", "'string'", "'\\ud800'", "'\\udfff'",
        "'\\u{1f600}'", "'a\\0b'", "String(-0)", "typeof null",
        "'4' + 2", "function greet(s){return 'hi '+s} greet('JS')",
        "try {throw 'caught'} catch(e) {e + '!'}", "'\\ud83d' + '\\ude00'",
        "throw null", "throw undefined", "throw false", "throw true",
        "throw -0", "throw -123.5", "throw NaN", "throw Infinity",
        "throw ''", "throw '4' + '2'", "function fail(n){throw n} fail(7)",
        "try {throw 'a'} catch(e) {throw e+'\\udfff'}",
        "Math.sqrt(2)", "Math.round(-0.4)", "Math.imul(65536, 65537)",
        "{let x=3; x + ++x;}", "{let s=0;for(let i=0;i<10;i++){s+=i;} s;}",
        "if(false) 12;", "let bad = ;", "1 +", "return 1", "absentName", "print(1)",
        "/* a comment */ 9", "\xef\xbb\xbf" "4", "\xff"
    };
    for (size_t i = 0; i < sizeof scripts / sizeof *scripts; ++i)
        compare(ctx, saved, JSStringCreateWithUTF8CString(scripts[i]));

    const JSChar nul[] = { '1', 0, '+', '2' };
    const JSChar comment[] = { '/', '*', 0xd800, 0, '*', '/', '7' };
    const JSChar wide[] = { 0x3000, '2', '1', '*', '2', 0x2028 };
    compare(ctx, saved, JSStringCreateWithCharacters(nul, 4));
    compare(ctx, saved, JSStringCreateWithCharacters(comment, 7));
    compare(ctx, saved, JSStringCreateWithCharacters(wide, 6));

    // Exercise every surrogate as a raw, unpaired code unit in both
    // completion paths. The embedded NUL must not end the script or value.
    for (unsigned unit = 0xd800; unit <= 0xdfff; ++unit) {
        const JSChar text[] = { 't', 'h', 'r', 'o', 'w', ' ', '\'', unit, 0, 'x', '\'' };
        compare(ctx, saved, JSStringCreateWithCharacters(text + 6, 5));
        compare(ctx, saved, JSStringCreateWithCharacters(text, 11));
    }

    for (int i = 1; i <= 256; ++i) {
        char expression[96];
        snprintf(expression, sizeof expression, "(%d * 12345 - 765432) / %d", i, i - 128);
        compare(ctx, saved, JSStringCreateWithUTF8CString(expression));
    }
    compare_objects();
    compare_mutation();
    compare_names();
    compare_prototypes();
    compare_groups();
    compare_dates();
    compare_regexps();
    check_rejected(ctx, "1n");
    source = JSStringCreateWithUTF8CString("while(true){}");
    assert(JSCheckScriptSyntax(ctx, source, NULL, 1, NULL));
#ifdef RUST_SUBSET
    // Only the Rust subset has the instruction budget. Never execute this
    // loop in the native client.
    JSValueRef exhausted = NULL;
    assert(!JSEvaluateScript(ctx, source, NULL, NULL, 1, &exhausted));
    assert(exhausted && JSValueGetType(ctx, exhausted) == kJSTypeObject);
#endif
    JSStringRelease(source);
    source = JSStringCreateWithUTF8CString("1 +");
    assert(!JSCheckScriptSyntax(ctx, source, NULL, 1, NULL));
    assert(!JSEvaluateScript(ctx, source, NULL, NULL, 1, NULL));
    JSStringRelease(source);

#ifdef RUST_SUBSET
    // The error token survives later evaluations and the release of one
    // reference. A custom this object is rejected even for a constant.
    JSGlobalContextRef held = JSGlobalContextRetain(ctx);
    JSGlobalContextRelease(ctx);
    ctx = held;
    source = JSStringCreateWithUTF8CString("123");
    JSValueRef unsupported = NULL;
    assert(!JSEvaluateScript(ctx, source, (JSObjectRef)exhausted, NULL, 1, &unsupported));
    assert(unsupported && unsupported != exhausted);
    assert(JSValueGetType(ctx, exhausted) == kJSTypeObject);
    assert(JSValueGetType(ctx, unsupported) == kJSTypeObject);
    JSStringRelease(source);
#endif

    compare_values(ctx);
    compare_json();
    assert(JSValueGetType(ctx, saved) == kJSTypeNumber);
    assert(JSValueToBoolean(ctx, saved));
    assert(JSValueToNumber(ctx, saved, NULL) == 42);
    JSGlobalContextRelease(ctx);
    return ferror(stdout) ? 1 : 0;
}
