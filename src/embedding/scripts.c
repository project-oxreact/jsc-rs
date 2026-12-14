// SPDX-License-Identifier: BSD-3-Clause
// Link separately to each library. Only static storage backs the immortal API.
#include <JavaScriptCore/JavaScript.h>
#include <JavaScriptCore/JSScriptRefPrivate.h>
#include <assert.h>
#include <stdio.h>
#include <string.h>

static void syntax(JSContextGroupRef group)
{
    static const struct { const char *text; int start; } cases[] = {
        { "let x = ;", -4 }, { "1 +", 0 }, { "return 3", 12 },
        { "var a = 1;\r\n\nconst y = ;", 20 }, { "throw\n42", 2 },
        { "var = 2", 3 }, { "function () {}", 1 }, { "const x;", 1 },
        { "if (true) {\n", 9 }, { "let a;\nlet a;", 5 }, { "x := 1;", 1 },
        { "'unfinished", 7 }, { "/*", 1 }, { "break;", 1 }, { "continue;", 1 },
        { "a b", 1 }, { "1 2", 1 }, { "throw;", 2 },
        { "function f( { )", 17 }, { "var x = @", 17 }, { "1 = 2", 17 },
    };
    JSStringRef url = JSStringCreateWithUTF8CString("https://example.test/example.js");
    for (size_t i = 0; i < sizeof cases / sizeof *cases; ++i) {
        const char *text = cases[i].text;
        JSStringRef source = JSStringCreateWithUTF8CString(text);
        JSStringRef first = url, second = url;
        int a = -9, b = -9;
        assert(!JSScriptCreateFromString(group, url, cases[i].start, source, &first, &a));
        JSStringRelease(source);
        assert(!JSScriptCreateReferencingImmortalASCIIText(group, NULL, cases[i].start,
            text, strlen(text), &second, &b));
        assert(first && second && first != url && second != url && a > 0 && a == b);
        assert(JSStringIsEqual(first, second));
        JSStringRelease(second);
        char buffer[192];
        size_t count = JSStringGetUTF8CString(first, buffer, sizeof buffer);
        assert(count && count < sizeof buffer);
        printf("parse %zu %d %s\n", i, a, buffer);
        JSStringRelease(first);
    }

    JSStringRef wide = JSStringCreateWithUTF8CString("'\xce\xbb';\xe2\x80\xa8)");
    int line = -1;
    assert(!JSScriptCreateFromString(group, NULL, 7, wide, NULL, &line));
    assert(line == 8);
    assert(!JSScriptCreateFromString(group, NULL, 7, wide, NULL, NULL));
    JSStringRelease(wide);

    static const char non_ascii[] = "'\xc3\xa9'";
    JSStringRef message = url;
    assert(!JSScriptCreateReferencingImmortalASCIIText(group, url, 1, non_ascii,
        sizeof non_ascii - 1, &message, &line));
    assert(message == url && line == 8);
    JSStringRelease(url);
    printf("non-ascii %d\n", line);
}

static JSValueRef run(JSContextRef ctx, JSScriptRef script, JSValueRef receiver)
{
    JSValueRef sentinel = JSValueMakeBoolean(ctx, true);
    JSValueRef ex = sentinel;
    JSValueRef value = JSScriptEvaluate(ctx, script, receiver, &ex);
    assert(value && ex == sentinel);
    return value;
}

static void reuse(JSContextGroupRef group, JSGlobalContextRef peer)
{
    static const char input[] = "({answer: 6 * 7})!";
    JSStringRef url = JSStringCreateWithUTF8CString("https://example.test/test.js");
    JSStringRef message = url;
    int line = -1;
    // Exclude the trailing '!' and terminator. The supplied length is authoritative.
    JSScriptRef script = JSScriptCreateReferencingImmortalASCIIText(group, url, 3,
        input, sizeof input - 2, &message, &line);
    assert(script && message == url && line == -1);
    JSStringRelease(url);
    JSScriptRetain(script);
    JSGlobalContextRef first = JSGlobalContextCreateInGroup(group, NULL);
    JSValueRef result = run(first, script, NULL);
    assert(JSValueIsObject(first, result));
    JSValueProtect(first, result);
    JSScriptRelease(script);
    JSGlobalContextRelease(first);
    JSValueRef next = run(peer, script, JSValueMakeUndefined(peer));
    assert(JSValueIsObject(peer, next) && !JSValueIsStrictEqual(peer, result, next));
    JSValueProtect(peer, next);
    JSValueRef third = run(peer, script, JSValueMakeNull(peer));
    assert(JSValueIsObject(peer, third) && !JSValueIsStrictEqual(peer, next, third));
    JSValueUnprotect(peer, next);
#ifdef RUST_SUBSET
    // Native JSC asserts on a VM mismatch. Only test the Rust rejection.
    JSGlobalContextRef other = JSGlobalContextCreate(NULL);
    JSValueRef ex = NULL;
    assert(!JSScriptEvaluate(other, script, NULL, &ex) && ex && JSValueIsObject(other, ex));
    JSGlobalContextRelease(other);
#endif
    JSScriptRelease(script);
    JSStringRef key = JSStringCreateWithUTF8CString("answer");
    JSObjectRef object = JSValueToObject(peer, result, NULL);
    JSValueRef answer = JSObjectGetProperty(peer, object, key, NULL);
    assert(answer && JSValueToNumber(peer, answer, NULL) == 42);
    printf("reuse %.0f\n", JSValueToNumber(peer, answer, NULL));
    JSStringRelease(key);
    JSValueUnprotect(peer, result);
}

static void utf16(JSContextGroupRef group, JSGlobalContextRef ctx)
{
    const JSChar units[] = { 39, 0x03bb, 0, 0xd800, 'x', 0xdfff, 0xd83d, 0xde00, 39 };
    JSStringRef source = JSStringCreateWithCharacters(units, sizeof units / sizeof *units);
    JSStringRef message = source;
    int line = -2;
    JSScriptRef script = JSScriptCreateFromString(group, NULL, -5, source, &message, &line);
    assert(script && message == source && line == -2);
    JSStringRelease(source);
    JSValueRef result = run(ctx, script, NULL);
    assert(JSValueIsString(ctx, result));
    JSValueProtect(ctx, result);
    assert(JSValueIsStrictEqual(ctx, result, run(ctx, script, NULL)));
    JSScriptRelease(script);
    JSStringRef copy = JSValueToStringCopy(ctx, result, NULL);
    JSValueUnprotect(ctx, result);
    assert(copy && JSStringGetLength(copy) == 7);
    const JSChar *data = JSStringGetCharactersPtr(copy);
    assert(!memcmp(data, units + 1, 7 * sizeof *data));
    printf("utf16 ");
    for (size_t i = 0; i < 7; ++i)
        printf("%04x", (unsigned)data[i]);
    putchar('\n');
    JSStringRelease(copy);
}

static void failures(JSContextGroupRef group, JSGlobalContextRef ctx)
{
    static const char input[] = "throw 'a\0b'";
    JSScriptRef script = JSScriptCreateReferencingImmortalASCIIText(group, NULL, 0,
        input, sizeof input - 1, NULL, NULL);
    assert(script);
    JSValueRef ex = JSValueMakeNumber(ctx, 5);
    assert(!JSScriptEvaluate(ctx, script, NULL, &ex) && ex && JSValueIsString(ctx, ex));
    JSValueProtect(ctx, ex);
    assert(!JSScriptEvaluate(ctx, script, NULL, NULL));
    JSScriptRelease(script);
    JSStringRef thrown = JSValueToStringCopy(ctx, ex, NULL);
    JSValueUnprotect(ctx, ex);
    const JSChar expected[] = { 'a', 0, 'b' };
    assert(thrown && JSStringGetLength(thrown) == 3);
    assert(!memcmp(JSStringGetCharactersPtr(thrown), expected, sizeof expected));
    printf("throw %zu\n", JSStringGetLength(thrown));
    JSStringRelease(thrown);

    static const char undef[] = "throw undefined";
    script = JSScriptCreateReferencingImmortalASCIIText(group, NULL, 1,
        undef, sizeof undef - 1, NULL, NULL);
    assert(script);
    ex = NULL;
    assert(!JSScriptEvaluate(ctx, script, NULL, &ex) && ex && JSValueIsUndefined(ctx, ex));
    JSScriptRelease(script);

    JSStringRef source = JSStringCreateWithUTF8CString("missingIdentifier");
    script = JSScriptCreateFromString(group, NULL, 1, source, NULL, NULL);
    JSStringRelease(source);
    assert(script);
    ex = NULL;
    assert(!JSScriptEvaluate(ctx, script, NULL, &ex) && ex && JSValueIsObject(ctx, ex));
    printf("binding %d\n", JSValueIsObject(ctx, ex));
    JSScriptRelease(script);
}

static void persistent(JSContextGroupRef group, JSGlobalContextRef ctx)
{
    static const char input[] = "counter += 1";
    JSStringRef init = JSStringCreateWithUTF8CString("var counter = 40");
    assert(JSEvaluateScript(ctx, init, NULL, NULL, 1, NULL));
    JSStringRelease(init);
    JSScriptRef script = JSScriptCreateReferencingImmortalASCIIText(group, NULL, 1,
        input, sizeof input - 1, NULL, NULL);
    assert(script);
    assert(JSValueToNumber(ctx, run(ctx, script, NULL), NULL) == 41);
    assert(JSValueToNumber(ctx, run(ctx, script, NULL), NULL) == 42);
    JSScriptRelease(script);
    JSStringRef read = JSStringCreateWithUTF8CString("counter");
    JSValueRef answer = JSEvaluateScript(ctx, read, NULL, NULL, 1, NULL);
    assert(answer && JSValueToNumber(ctx, answer, NULL) == 42);
    JSStringRelease(read);
}

int main(void)
{
    JSContextGroupRef group = JSContextGroupCreate();
    assert(group);
    syntax(group);
    JSGlobalContextRef ctx = JSGlobalContextCreateInGroup(group, NULL);
    assert(ctx);
    reuse(group, ctx);
    persistent(group, ctx);
    static const char self[] = "'use strict'; (() => this)()";
    JSScriptRef identity = JSScriptCreateReferencingImmortalASCIIText(group, NULL, 1,
        self, sizeof self - 1, NULL, NULL);
    assert(identity);
    JSObjectRef receiver = JSObjectMake(ctx, NULL, NULL);
    JSValueProtect(ctx, receiver);
    assert(JSValueIsStrictEqual(ctx, receiver, run(ctx, identity, receiver)));
    assert(JSValueIsStrictEqual(ctx, JSContextGetGlobalObject(ctx),
        run(ctx, identity, JSValueMakeNull(ctx))));
    JSValueUnprotect(ctx, receiver);
    JSScriptRelease(identity);
    static const char unbox[] = "'use strict'; typeof this === 'object' && this.valueOf()";
    JSScriptRef boxed = JSScriptCreateReferencingImmortalASCIIText(group, NULL, 1,
        unbox, sizeof unbox - 1, NULL, NULL);
    assert(boxed);
    JSValueRef number = JSValueMakeNumber(ctx, 42);
    assert(JSValueIsStrictEqual(ctx, number, run(ctx, boxed, number)));
    JSScriptRelease(boxed);
    utf16(group, ctx);
    failures(group, ctx);
    JSScriptRef empty = JSScriptCreateReferencingImmortalASCIIText(group, NULL, 1, "", 0, NULL, NULL);
    assert(empty && JSValueIsUndefined(ctx, run(ctx, empty, NULL)));
    JSGlobalContextRelease(ctx);
    // The explicit group reference keeps the VM live between contexts.
    ctx = JSGlobalContextCreateInGroup(group, NULL);
    assert(ctx && JSValueIsUndefined(ctx, run(ctx, empty, NULL)));
    JSScriptRelease(empty);
    JSStringRef error = NULL;
    assert(!JSScriptCreateReferencingImmortalASCIIText(group, NULL, 1, "1 +", 3, &error, NULL));
    JSGlobalContextRelease(ctx);
    JSContextGroupRelease(group);
    assert(error && JSStringIsEqualToUTF8CString(error, "Unexpected end of script"));
    JSStringRelease(error);
    return ferror(stdout) ? 1 : 0;
}
