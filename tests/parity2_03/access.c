// SPDX-License-Identifier: BSD-3-Clause
// C-side access to typed arrays and errors, for the owner of the live typed
// views. Every section names the operation it exercises. The output must equal
// the reference's.
#include <JavaScriptCore/JavaScript.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static JSGlobalContextRef G;

static JSStringRef str(const char *s) { return JSStringCreateWithUTF8CString(s); }
static void text(JSValueRef v, char *out, size_t size) {
    JSStringRef s = v ? JSValueToStringCopy(G, v, NULL) : NULL;
    snprintf(out, size, "[nostr]");
    if (s) {
        JSStringGetUTF8CString(s, out, size);
        JSStringRelease(s);
    }
    for (char *p = out; *p; p++)
        if (*p == '\n') *p = '|';
}
static JSValueRef eval(const char *src, const char *url, int line, JSValueRef *e) {
    JSStringRef s = str(src), u = url ? str(url) : NULL;
    JSValueRef v = JSEvaluateScript(G, s, NULL, u, line, e);
    JSStringRelease(s);
    if (u) JSStringRelease(u);
    return v;
}
static JSObjectRef object(const char *src) {
    JSValueRef e = NULL, v = eval(src, "setup.js", 1, &e);
    if (e || !v || !JSValueIsObject(G, v)) {
        printf("setup failed: %s\n", src);
        exit(1);
    }
    return JSValueToObject(G, v, NULL);
}
static void define(const char *name, JSValueRef v) {
    JSStringRef k = str(name);
    JSObjectSetProperty(G, JSContextGetGlobalObject(G), k, v, 0, NULL);
    JSStringRelease(k);
}
static void js(const char *src) {
    JSValueRef e = NULL, v = eval(src, "check.js", 1, &e);
    char out[256];
    text(e ? e : v, out, sizeof out);
    printf("  %s => %s%s\n", src, e ? "threw " : "", out);
}
static void thrown(const char *label, JSValueRef e) {
    char out[256];
    text(e, out, sizeof out);
    printf("  %s threw=%d %s\n", label, e != NULL, e ? out : "");
}

// ---- typed arrays ----
static void layout(const char *label, JSObjectRef view) {
    JSValueRef e = NULL;
    JSTypedArrayType type = JSValueGetTypedArrayType(G, view, &e);
    printf("  %s type=%d", label, (int)type);
    if (type != kJSTypedArrayTypeNone && type != kJSTypedArrayTypeArrayBuffer) {
        size_t length = JSObjectGetTypedArrayLength(G, view, &e);
        size_t bytes = JSObjectGetTypedArrayByteLength(G, view, &e);
        size_t offset = JSObjectGetTypedArrayByteOffset(G, view, &e);
        printf(" length=%zu byteLength=%zu byteOffset=%zu", length, bytes, offset);
    }
    printf(" threw=%d\n", e != NULL);
}
static void bytes(const char *label, const unsigned char *p, size_t n) {
    printf("  %s bytes=", label);
    if (!p) {
        printf("NULL\n");
        return;
    }
    for (size_t i = 0; i < n; i++) printf("%02x", p[i]);
    putchar('\n');
}
static const char *kinds[] = {"Int8Array",     "Int16Array",    "Int32Array",  "Uint8Array",
                              "Uint8ClampedArray", "Uint16Array", "Uint32Array", "Float32Array",
                              "Float64Array",  "ArrayBuffer",   "DataView",    "BigInt64Array",
                              "BigUint64Array"};

static void types(void) {
    printf("== JSValueGetTypedArrayType and lengths\n");
    for (unsigned i = 0; i < sizeof kinds / sizeof *kinds; i++) {
        char src[96];
        if (!strcmp(kinds[i], "DataView"))
            snprintf(src, sizeof src, "new DataView(new ArrayBuffer(8))");
        else if (!strcmp(kinds[i], "ArrayBuffer"))
            snprintf(src, sizeof src, "new ArrayBuffer(8)");
        else
            snprintf(src, sizeof src, "new %s(3)", kinds[i]);
        layout(kinds[i], object(src));
    }
    layout("array", object("[1]"));
    layout("plain", object("({})"));
    JSValueRef e = NULL;
    printf("  number type=%d\n", (int)JSValueGetTypedArrayType(G, JSValueMakeNumber(G, 1), &e));
}

static int released;
static void release(void *data, void *context) {
    released++;
    free(data);
}

static void made_in_c(void) {
    printf("== typed arrays made in C\n");
    for (int type = kJSTypedArrayTypeInt8Array; type <= kJSTypedArrayTypeBigUint64Array; type++) {
        if (type == kJSTypedArrayTypeArrayBuffer) continue;
        JSValueRef e = NULL;
        JSObjectRef view = JSObjectMakeTypedArray(G, (JSTypedArrayType)type, 2, &e);
        define("v", view);
        layout("made", view);
        js("Object.prototype.toString.call(v) + ' ' + v.length + ' ' + v.byteLength + ' ' + String(v)");
    }
    JSValueRef e = NULL;
    JSObjectRef none = JSObjectMakeTypedArray(G, kJSTypedArrayTypeNone, 2, &e);
    printf("  none=%d threw=%d\n", none != NULL, e != NULL);

    unsigned char *data = malloc(8);
    memcpy(data, "\1\2\3\4\5\6\7\10", 8);
    e = NULL;
    JSObjectRef view = JSObjectMakeTypedArrayWithBytesNoCopy(G, kJSTypedArrayTypeUint8Array, data,
                                                             8, release, NULL, &e);
    define("v", view);
    layout("no copy", view);
    js("String(v)");
    data[0] = 99;
    js("v[0]");
    js("v[1] = 42; v[1]");
    printf("  C sees %d\n", data[1]);
    printf("  same pointer=%d\n", JSObjectGetTypedArrayBytesPtr(G, view, &e) == (void *)data);
}

static void views(void) {
    printf("== views of one buffer\n");
    JSValueRef e = NULL;
    JSObjectRef buffer = object("var buffer = new ArrayBuffer(16); buffer");
    JSValueProtect(G, buffer);
    JSObjectRef whole =
        JSObjectMakeTypedArrayWithArrayBuffer(G, kJSTypedArrayTypeUint8Array, buffer, &e);
    JSObjectRef part = JSObjectMakeTypedArrayWithArrayBufferAndOffset(
        G, kJSTypedArrayTypeUint16Array, buffer, 4, 3, &e);
    thrown("make", e);
    define("whole", whole);
    define("part", part);
    layout("whole", whole);
    layout("part", part);
    js("part.buffer === buffer && whole.buffer === buffer");
    js("part[0] = 0x0201; whole.slice(4, 6).join()");
    printf("  C element=%g\n",
           JSValueToNumber(G, JSObjectGetPropertyAtIndex(G, whole, 4, &e), NULL));
    JSObjectSetPropertyAtIndex(G, whole, 5, JSValueMakeNumber(G, 7), &e);
    js("part[0]");
    unsigned char *base = JSObjectGetArrayBufferBytesPtr(G, buffer, &e);
    printf("  byteLength=%zu\n", JSObjectGetArrayBufferByteLength(G, buffer, &e));
    bytes("buffer", base, 16);
    unsigned char *inner = JSObjectGetTypedArrayBytesPtr(G, part, &e);
    printf("  part pointer is the buffer's=%d offset by %d\n", inner != NULL,
           inner && base ? (int)(inner - base) : -1);
    JSObjectRef again = JSObjectGetTypedArrayBuffer(G, part, &e);
    printf("  buffer identity=%d\n", JSValueIsStrictEqual(G, again, buffer));
    if (base) base[15] = 200;
    js("whole[15]");
    JSValueUnprotect(G, buffer);
}

static void made_in_js(void) {
    printf("== views made by a script\n");
    JSValueRef e = NULL;
    JSObjectRef view = object("var u = new Uint8Array([3, 4]); u");
    JSValueProtect(G, view);
    printf("  same=%d\n", JSValueIsStrictEqual(G, view, eval("u", NULL, 1, NULL)));
    JSObjectSetPropertyAtIndex(G, view, 0, JSValueMakeNumber(G, 77), &e);
    thrown("write", e);
    js("u[0]");
    js("u[1] = 88; u[1]");
    printf("  C reads %g\n", JSValueToNumber(G, JSObjectGetPropertyAtIndex(G, view, 1, &e), NULL));
    unsigned char *p = JSObjectGetTypedArrayBytesPtr(G, view, &e);
    bytes("pointer", p, 2);
    if (p) p[1] = 5;
    js("u.join()");
    layout("u", view);
    JSObjectRef sub = object("u.subarray(1)");
    layout("subarray", sub);
    bytes("subarray", JSObjectGetTypedArrayBytesPtr(G, sub, &e), 1);
    JSValueUnprotect(G, view);
}

static void no_copy_buffer(void) {
    printf("== ArrayBuffer over caller memory\n");
    JSValueRef e = NULL;
    unsigned char *data = calloc(4, 1);
    JSObjectRef buffer =
        JSObjectMakeArrayBufferWithBytesNoCopy(G, data, 4, release, NULL, &e);
    define("raw", buffer);
    layout("buffer", buffer);
    data[2] = 9;
    js("new Uint8Array(raw).join()");
    js("new DataView(raw).setUint8(3, 8); 0");
    bytes("caller", data, 4);
    printf("  pointer=%d length=%zu\n",
           JSObjectGetArrayBufferBytesPtr(G, buffer, &e) == (void *)data,
           JSObjectGetArrayBufferByteLength(G, buffer, &e));
}

static void detached(void) {
    printf("== detached and resized\n");
    JSValueRef e = NULL;
    JSObjectRef view = object("var moved = new Uint8Array([1, 2]); moved");
    js("moved.buffer.transfer(); moved.length");
    layout("detached", view);
    bytes("detached", JSObjectGetTypedArrayBytesPtr(G, view, &e), 0);
    thrown("pointer", e);
    JSObjectRef tracking = object(
        "var grown = new ArrayBuffer(2, { maxByteLength: 8 }); var t = new Uint8Array(grown); t");
    layout("before", tracking);
    js("grown.resize(6); t.length");
    layout("after", tracking);
}

// ---- errors ----
static void field(JSValueRef error, const char *name) {
    JSStringRef k = str(name);
    JSValueRef v = JSObjectGetProperty(G, JSValueToObject(G, error, NULL), k, NULL);
    JSStringRelease(k);
    char out[512];
    text(v, out, sizeof out);
    printf(" %s=%s", name, JSValueIsUndefined(G, v) ? "-" : out);
}
static void describe(const char *label, JSValueRef e) {
    printf("  %s:", label);
    if (!e) {
        printf(" none\n");
        return;
    }
    if (!JSValueIsObject(G, e)) {
        char out[128];
        text(e, out, sizeof out);
        printf(" primitive type=%d %s\n", (int)JSValueGetType(G, e), out);
        return;
    }
    const char *names[] = {"name", "message", "line", "column", "sourceURL", "stack"};
    for (int i = 0; i < 6; i++) field(e, names[i]);
    char out[256];
    text(e, out, sizeof out);
    JSValueRef failed = NULL;
    printf(" string=%s isError=%d\n", out,
           JSValueIsInstanceOfConstructor(G, e, object("Error"), &failed));
}

// Keep the original isolated reproducer available as "gaps" too.
static void gaps(void) {
    printf("== rejected ranges\n");
    JSObjectRef buffer = object("new ArrayBuffer(16)");
    JSValueProtect(G, buffer);
    JSValueRef e = NULL;
    JSObjectRef bad = JSObjectMakeTypedArrayWithArrayBufferAndOffset(
        G, kJSTypedArrayTypeUint32Array, buffer, 2, 1, &e);
    printf("  misaligned=%d\n", bad != NULL);
    describe("misaligned", e);
    e = NULL;
    bad = JSObjectMakeTypedArrayWithArrayBufferAndOffset(G, kJSTypedArrayTypeUint8Array, buffer, 8,
                                                         9, &e);
    printf("  too long=%d\n", bad != NULL);
    describe("too long", e);
    JSValueUnprotect(G, buffer);
    printf("== frames of built-in constructors\n");
    e = NULL;
    eval("new Uint8Array(-1)", "errors.js", 10, &e);
    describe("negative length", e);
}

static JSValueRef from_c(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t n,
                         const JSValueRef a[], JSValueRef *e) {
    JSStringRef m = str("from a callback");
    JSValueRef message = JSValueMakeString(c, m);
    JSStringRelease(m);
    *e = JSObjectMakeError(c, 1, &message, NULL);
    return NULL;
}

static void errors(void) {
    printf("== errors\n");
    const char *sources[] = {
        "throw new Error('plain')",
        "\n\nthrow new RangeError('third')",
        "null.missing",
        "undefinedName",
        "(function f() { (function g() { throw new TypeError('nested') })() })()",
        "class Mine extends Error {}; throw new Mine('custom')",
        "throw 'text'",
        "throw 5",
        "throw undefined",
        "JSON.parse('{')",
        "throw new AggregateError([new Error('a')], 'many')",
        "var e = new Error('kept', { cause: 1 }); e.line = 'mine'; throw e",
    };
    for (unsigned i = 0; i < sizeof sources / sizeof *sources; i++) {
        JSValueRef e = NULL;
        eval(sources[i], "errors.js", 10, &e);
        describe(sources[i][0] == '\n' ? "third" : sources[i], e);
    }
    JSValueRef message = JSValueMakeString(G, str("made"));
    describe("JSObjectMakeError", JSObjectMakeError(G, 1, &message, NULL));
    describe("JSObjectMakeError without arguments", JSObjectMakeError(G, 0, NULL, NULL));
    JSStringRef n = str("fromC");
    define("fromC", JSObjectMakeFunctionWithCallback(G, n, from_c));
    JSStringRelease(n);
    JSValueRef e = NULL;
    eval("(function outer() { fromC() })()", "errors.js", 30, &e);
    describe("through a callback", e);
    JSValueProtect(G, e);
    JSGarbageCollect(G);
    define("held", e);
    js("held instanceof Error && held.message");
    JSValueUnprotect(G, e);
}

int main(int argc, char **argv) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    G = JSGlobalContextCreate(NULL);
    if (argc > 1 && !strcmp(argv[1], "gaps")) {
        gaps();
        JSGlobalContextRelease(G);
        printf("done\n");
        return 0;
    }
    types();
    made_in_c();
    views();
    made_in_js();
    no_copy_buffer();
    detached();
    errors();
    gaps();
    JSGlobalContextRelease(G);
    printf("released %d\ndone\n", released);
    return 0;
}
