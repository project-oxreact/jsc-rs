// SPDX-License-Identifier: BSD-3-Clause
// Shared printing helpers for the paired C clients. Each client prints one
// line per observation and is compared line by line with the reference.
#include <JavaScriptCore/JavaScript.h>
#include <stdio.h>
#include <string.h>

static JSGlobalContextRef G;

static inline JSStringRef str(const char *text) { return JSStringCreateWithUTF8CString(text); }

// Text of a value in `ctx`. Newlines become '|' to keep one observation per line.
static inline const char *text_in(JSContextRef ctx, JSValueRef value) {
    static char ring[8][512];
    static int next;
    char *out = ring[next++ & 7];
    strcpy(out, "[null]");
    if (!value)
        return out;
    JSValueRef failed = NULL;
    JSStringRef s = JSValueToStringCopy(ctx, value, &failed);
    if (!s) {
        strcpy(out, "[nostr]");
        return out;
    }
    JSStringGetUTF8CString(s, out, sizeof ring[0]);
    JSStringRelease(s);
    for (char *c = out; *c; c++)
        if (*c == '\n')
            *c = '|';
    return out;
}
static inline const char *text(JSValueRef value) { return text_in(G, value); }

static inline JSValueRef get_in(JSContextRef ctx, JSObjectRef object, const char *name, JSValueRef *e) {
    JSStringRef key = str(name);
    JSValueRef value = JSObjectGetProperty(ctx, object, key, e);
    JSStringRelease(key);
    return value;
}

// Evaluate and return the value, or NULL with the exception in `*e`.
static inline JSValueRef run(const char *source, JSValueRef *e) {
    JSStringRef s = str(source), url = str("probe.js");
    JSValueRef value = JSEvaluateScript(G, s, NULL, url, 1, e);
    JSStringRelease(url);
    JSStringRelease(s);
    return value;
}

static inline void ev(const char *source) {
    JSValueRef e = NULL, value = run(source, &e);
    printf("%s => %s%s\n", source, e ? "threw " : "", text(e ? e : value));
}

// As ev, with the position and stack of a thrown error object.
static inline void ev_error(const char *source) {
    JSValueRef e = NULL, value = run(source, &e);
    if (!e || !JSValueIsObject(G, e)) {
        printf("%s => %s%s\n", source, e ? "threw " : "", text(e ? e : value));
        return;
    }
    JSObjectRef error = JSValueToObject(G, e, NULL);
    printf("%s => threw %s line=%s column=%s url=%s stack=%s\n", source, text(e),
           text(get_in(G, error, "line", NULL)), text(get_in(G, error, "column", NULL)),
           text(get_in(G, error, "sourceURL", NULL)), text(get_in(G, error, "stack", NULL)));
}

static inline void define(const char *name, JSValueRef value) {
    JSStringRef key = str(name);
    JSObjectSetProperty(G, JSContextGetGlobalObject(G), key, value, 0, NULL);
    JSStringRelease(key);
}

static inline void show(const char *label, JSValueRef value, JSValueRef exception) {
    printf("%s = %s%s\n", label, exception ? "threw " : "", text(exception ? exception : value));
}
static inline void flag(const char *label, int value) { printf("%s = %d\n", label, value); }

static inline JSValueRef number(JSContextRef c, double n) { return JSValueMakeNumber(c, n); }
static inline JSValueRef string(JSContextRef c, const char *text) {
    JSStringRef s = str(text);
    JSValueRef value = JSValueMakeString(c, s);
    JSStringRelease(s);
    return value;
}
static inline int is(JSStringRef name, const char *text) { return JSStringIsEqualToUTF8CString(name, text); }
static inline const char *utf8(JSStringRef name) {
    static char out[128];
    JSStringGetUTF8CString(name, out, sizeof out);
    return out;
}
