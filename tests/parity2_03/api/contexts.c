// SPDX-License-Identifier: BSD-3-Clause
// Context groups, global contexts, names, inspectability, script evaluation,
// syntax checks, precompiled scripts and garbage collection.
#include "api.h"
#include <JavaScriptCore/JSContextRefPrivate.h>
#include <JavaScriptCore/JSObjectRefPrivate.h>
#include <JavaScriptCore/JSScriptRefPrivate.h>

static const char *sources[] = {
    "1 + 1", "", ";", "var declared = 2", "let lexical = 3; lexical", "this === globalThis",
    "typeof this", "({a: 1})", "if (true) { 'block' }", "for (;;) break", "function f() {} f",
    "throw 'thrown'", "throw new TypeError('typed')", "\n\n  missing", "1 +", "'unterminated",
    "return 1", "await 1", "import x from 'y'", "import('y'); 1", "'use strict'; this",
    "\n\nlet a; let a", "/(/", "new.target", "super.x", "#!/usr/bin/env js\n1", "<!-- html\n2",
    "\xef\xbb\xbf 3", "obj = {__proto__: 1, __proto__: 2}", "null.x",
    "\n  Symbol() + ''", "(function r() { r() })()",
};

static void error(const char *label, JSValueRef e) {
    if (!e || !JSValueIsObject(G, e)) {
        printf("%s: %s\n", label, describe(e));
        return;
    }
    global("e", e);
    printf("%s: %s\n", label, text(eval("[String(e), e.line, e.column, e.sourceURL,"
        " String(e.stack).split('\\n').slice(0, 3).join(';')].join(' | ')")));
}

int main(void) {
    open_context();
    JSStringRef url = str("file:///dir/context.js"), odd = str("not a url"), empty = str("");
    JSStringRef urls[] = {url, NULL, odd, empty};
    int lines[] = {1, 0, -3, 40};
    JSObjectRef receiver = object("({marker: 'receiver'})");
    for (size_t i = 0; i < sizeof sources / sizeof *sources; i++) {
        JSStringRef source = str(sources[i]);
        for (int k = 0; k < 2; k++) {
            JSValueRef value = JSEvaluateScript(G, source, NULL, urls[(i + k) % 4], lines[(i + k) % 4], &X);
            printf("evaluate %zu.%d: %s\n", i, k, describe(value));
            if (X != MARK) {
                JSValueRef e = X;
                X = MARK;
                error("exception", e);
            } else
                printf("exception: -\n");
            int ok = JSCheckScriptSyntax(G, source, urls[(i + k) % 4], lines[(i + k) % 4], &X);
            printf("syntax %zu.%d: %d\n", i, k, ok);
            if (X != MARK) {
                JSValueRef e = X;
                X = MARK;
                error("exception", e);
            } else
                printf("exception: -\n");
        }
        printf("null-slot %d %d\n", JSEvaluateScript(G, source, NULL, NULL, 1, NULL) != NULL,
            JSCheckScriptSyntax(G, source, NULL, 1, NULL));
        JSStringRelease(source);
    }
    // A syntax check runs nothing.
    JSStringRef effect = str("globalThis.ran = true");
    printf("checked: %d\n", JSCheckScriptSyntax(G, effect, NULL, 1, NULL));
    JSStringRelease(effect);
    ev("typeof ran");
    JSStringRef self = str("this.marker");
    printf("this object: %s\n", describe(JSEvaluateScript(G, self, receiver, NULL, 1, NULL)));
    JSStringRelease(self);

    // Groups and contexts.
    JSContextGroupRef group = JSContextGroupCreate();
    printf("group retain same=%d\n", JSContextGroupRetain(group) == group);
    JSContextGroupRelease(group);
    JSGlobalContextRef a = JSGlobalContextCreateInGroup(group, NULL);
    JSGlobalContextRef b = JSGlobalContextCreateInGroup(group, NULL);
    JSGlobalContextRef alone = JSGlobalContextCreateInGroup(NULL, NULL);
    printf("groups: %d %d %d %d\n", JSContextGetGroup(a) == group, JSContextGetGroup(b) == group,
        JSContextGetGroup(alone) == group, JSContextGetGroup(G) == group);
    printf("global context: %d %d\n", JSContextGetGlobalContext(a) == a, a == b);
    printf("global objects: %d %d\n", JSContextGetGlobalObject(a) == JSContextGetGlobalObject(a),
        JSContextGetGlobalObject(a) == JSContextGetGlobalObject(b));
    // The group outlives the client's reference while its contexts live.
    JSContextGroupRelease(group);
    JSStringRef make = str("var shared = {from: 'a'}; shared");
    JSValueRef shared = JSEvaluateScript(a, make, NULL, NULL, 1, NULL);
    JSStringRelease(make);
    JSStringRef key = str("shared");
    JSObjectSetProperty(b, JSContextGetGlobalObject(b), key, shared, 0, NULL);
    JSStringRelease(key);
    JSStringRef read = str("[shared.from, shared instanceof Object, typeof missing]");
    printf("across: %s\n", text_in(b, JSEvaluateScript(b, read, NULL, NULL, 1, NULL)));
    JSStringRelease(read);
    printf("retain context same=%d\n", JSGlobalContextRetain(a) == a);
    JSGlobalContextRelease(a);
    JSStringRef alive = str("shared.from");
    printf("still alive: %s\n", text_in(a, JSEvaluateScript(a, alive, NULL, NULL, 1, NULL)));
    JSStringRelease(alive);

    // Precompiled scripts share a group and are not bound to one context.
    static const char ascii[] = "globalThis.count = (globalThis.count || 0) + 1; [count, this].join()";
    static const char latin[] = "'caf\xc3\xa9'";
    JSStringRef message = NULL;
    int line = -7;
    JSContextGroupRef shared_group = JSContextGetGroup(a);
    JSScriptRef immortal = JSScriptCreateReferencingImmortalASCIIText(shared_group, url, 5, ascii,
        sizeof ascii - 1, &message, &line);
    printf("immortal: %d message=%d line=%d\n", immortal != NULL, message != NULL, line);
    JSScriptRef refused = JSScriptCreateReferencingImmortalASCIIText(shared_group, url, 5, latin,
        sizeof latin - 1, &message, &line);
    printf("non-ascii: %d message=%d line=%d\n", refused != NULL, message != NULL, line);
    JSScriptRef partial = JSScriptCreateReferencingImmortalASCIIText(shared_group, NULL, 1,
        "1 + 2 (", 5, NULL, NULL);
    printf("partial length: %d %s\n", partial != NULL,
        partial ? text_in(a, JSScriptEvaluate(a, partial, NULL, NULL)) : "-");
    if (partial)
        JSScriptRelease(partial);
    static const char *bad[] = {"1 +", "\n\n)", "let q; let q", "return 1", "'use strict'; with (1) {}"};
    for (int i = 0; i < 5; i++) {
        for (int k = 0; k < 2; k++) {
            message = NULL;
            line = -7;
            JSStringRef source = str(bad[i]);
            JSScriptRef failed = k
                ? JSScriptCreateFromString(shared_group, url, 30, source, &message, &line)
                : JSScriptCreateReferencingImmortalASCIIText(shared_group, url, 30, bad[i],
                      strlen(bad[i]), &message, &line);
            printf("bad %d.%d: %d line=%d message=%s\n", i, k, failed != NULL, line,
                message ? utf8(message) : "NULL");
            if (message)
                JSStringRelease(message);
            printf("bad no outputs: %d\n",
                JSScriptCreateFromString(shared_group, NULL, 1, source, NULL, NULL) != NULL);
            JSStringRelease(source);
        }
    }
    static const char *programs[] = {"this === globalThis", "typeof this", "this",
        "'use strict'; this", "\n\nthrow new Error('from script')", "var v = (this.v || 0) + 1; v",
        "", ";", "let z = 1; z", "'\xc3\xa9\xe2\x82\xac'", "new Error().stack"};
    JSObjectRef this_object = (JSObjectRef)JSEvaluateScript(a, str("({toString() { return 'mine' }})"),
        NULL, NULL, 1, NULL);
    JSValueRef this_values[] = {NULL, this_object, number(a, 4), JSValueMakeNull(a)};
    for (size_t i = 0; i < sizeof programs / sizeof *programs; i++) {
        JSStringRef source = str(programs[i]);
        JSScriptRef script = JSScriptCreateFromString(shared_group, i % 2 ? url : NULL, (int)i - 2,
            source, NULL, NULL);
        JSStringRelease(source);
        printf("script %zu: %d\n", i, script != NULL);
        if (!script)
            continue;
        for (int k = 0; k < 4; k++) {
            JSValueRef e = NULL;
            JSValueRef value = JSScriptEvaluate(k == 3 ? b : a, script, this_values[k], &e);
            printf("run %zu.%d: %s\n", i, k,
                value ? text_in(a, value) : "NULL");
            if (e) {
                JSStringRef name = str("e");
                JSObjectSetProperty(a, JSContextGetGlobalObject(a), name, e, 0, NULL);
                JSStringRelease(name);
                JSStringRef look = str("[String(e), e.line, e.sourceURL].join(' | ')");
                printf("threw %s\n", text_in(a, JSEvaluateScript(a, look, NULL, NULL, 1, NULL)));
                JSStringRelease(look);
            }
        }
        JSScriptRetain(script);
        JSScriptRelease(script);
        printf("after release: %d\n", JSScriptEvaluate(a, script, NULL, NULL) != NULL);
        JSScriptRelease(script);
    }
    JSStringRef counted = str("count");
    printf("immortal runs: %s\n", text_in(a, JSScriptEvaluate(a, immortal, NULL, NULL)));
    printf("immortal runs: %s\n", text_in(a, JSScriptEvaluate(a, immortal, this_object, NULL)));
    printf("immortal runs: %s\n", text_in(b, JSScriptEvaluate(b, immortal, NULL, NULL)));
    JSStringRelease(counted);
    JSScriptRelease(immortal);

    // Names and inspectability.
    printf("name: %d\n", JSGlobalContextCopyName(a) == NULL);
    const char *given[] = {"a name", "", "\xe2\x82\xac"};
    for (int i = 0; i < 3; i++) {
        JSStringRef name = str(given[i]);
        JSGlobalContextSetName(a, name);
        JSStringRelease(name);
        JSStringRef copy = JSGlobalContextCopyName(a);
        printf("name: %s other=%d\n", copy ? utf8(copy) : "NULL", JSGlobalContextCopyName(b) == NULL);
        if (copy)
            JSStringRelease(copy);
    }
    JSGlobalContextSetName(a, NULL);
    printf("name cleared: %d\n", JSGlobalContextCopyName(a) == NULL);
    printf("inspectable default: %d %d\n", JSGlobalContextIsInspectable(a),
        JSGlobalContextGetRemoteInspectionEnabled(a));
    for (int i = 0; i < 4; i++) {
        if (i < 2)
            JSGlobalContextSetInspectable(a, i == 0);
        else
            JSGlobalContextSetRemoteInspectionEnabled(a, i == 2);
        printf("inspectable %d: %d %d other=%d\n", i, JSGlobalContextIsInspectable(a),
            JSGlobalContextGetRemoteInspectionEnabled(a), JSGlobalContextIsInspectable(b));
    }

    // Collection, with and without a context, keeps what is reachable.
    JSGarbageCollect(NULL);
    JSStringRef build = str("var keep = []; for (var i = 0; i < 3000; i++) keep.push({i}); keep.length");
    printf("built %s\n", text_in(a, JSEvaluateScript(a, build, NULL, NULL, 1, NULL)));
    JSStringRelease(build);
    JSGarbageCollect(a);
    JSGarbageCollect(a);
    JSStringRef check = str("keep.reduce((s, o) => s + o.i, 0)");
    printf("kept %s\n", text_in(a, JSEvaluateScript(a, check, NULL, NULL, 1, NULL)));
    JSStringRelease(check);

    // Releasing in any order.
    JSGlobalContextRelease(a);
    printf("b lives: %d\n", JSContextGetGlobalObject(b) != NULL);
    JSGlobalContextRelease(b);
    JSGlobalContextRelease(alone);
    for (int i = 0; i < 20; i++) {
        JSGlobalContextRef c = JSGlobalContextCreate(NULL);
        JSGlobalContextRelease(c);
    }
    JSStringRelease(url);
    JSStringRelease(odd);
    JSStringRelease(empty);
    close_context();
    return 0;
}
