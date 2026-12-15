// SPDX-License-Identifier: BSD-3-Clause
// Every constructor of functions and built-in objects, and both ways to call.
#include "api.h"

static JSValueRef callback(JSContextRef ctx, JSObjectRef function, JSObjectRef this_object,
    size_t n, const JSValueRef args[], JSValueRef *exception) {
    printf("callback n=%zu this-global=%d", n, this_object == JSContextGetGlobalObject(ctx));
    for (size_t i = 0; i < n; i++)
        printf(" %s", text_in(ctx, args[i]));
    printf("\n");
    if (n && JSValueIsString(ctx, args[0])) {
        JSStringRef s = JSValueToStringCopy(ctx, args[0], NULL);
        int fail = is(s, "throw"), none = is(s, "none"), both = is(s, "both");
        JSStringRelease(s);
        if (none)
            return NULL;
        if (fail || both) {
            *exception = string(ctx, "from callback");
            return fail ? NULL : number(ctx, 1);
        }
    }
    return number(ctx, (double)n);
}
static JSObjectRef construct(JSContextRef ctx, JSObjectRef constructor, size_t n,
    const JSValueRef args[], JSValueRef *exception) {
    printf("construct n=%zu\n", n);
    if (n > 1) {
        *exception = string(ctx, "from constructor");
        return NULL;
    }
    if (n && JSValueIsNull(ctx, args[0]))
        return NULL;
    JSObjectRef made = JSObjectMake(ctx, NULL, NULL);
    JSStringRef key = str("built");
    JSObjectSetProperty(ctx, made, key, number(ctx, (double)n), 0, NULL);
    JSStringRelease(key);
    return made;
}

static void arguments_of(const char *source, JSValueRef *out, size_t *n) {
    char text_of[256];
    snprintf(text_of, sizeof text_of, "[%s]", source);
    JSObjectRef array = object(text_of);
    *n = (size_t)JSValueToNumber(G, get_in(G, array, "length", NULL), NULL);
    for (size_t i = 0; i < *n; i++)
        out[i] = JSObjectGetPropertyAtIndex(G, array, (unsigned)i, NULL);
}

static void made(const char *label, JSObjectRef o) {
    printf("%s: %d %s", label, o != NULL, slot());
    if (o) {
        global("made", o);
        /* The current time differs between two runs: name it instead. */
        printf(" %s", text(eval("[Object.prototype.toString.call(made),"
                                " made instanceof Date && Math.abs(made - Date.now()) < 6e4 ? 'current' : String(made),"
                                " Object.keys(made).join(),"
                                " made instanceof Date ? made.getTime() > 1e12 ? 'now' : made.getTime() : '',"
                                " made instanceof RegExp ? made.source + '/' + made.flags : '',"
                                " made instanceof Error ? [made.message, made.cause, typeof made.stack].join(':') : '',"
                                " Array.isArray(made) ? made.length + ':' + JSON.stringify(made) : ''].join(' | ')")));
    }
    printf("\n");
}

static const char *lists[] = {"", "0", "3", "1, 2", "'a'", "'2020-01-02T03:04:05Z'", "2020, 0, 2",
    "undefined", "null", "'x', 'g'", "'(', ''", "'a', 'zz'", "/r/i", "'m', {cause: 'why'}",
    "'m', {get cause() { throw 'C' }}", "({toString() { throw 'S' }})",
    "({valueOf() { throw 'V' }})", "Symbol.iterator", "1n", "NaN", "new Date(5)", "'', 'gimsuyd'",
    "undefined, {cause: undefined}", "({[Symbol.match]: true, source: 's', flags: 'i'})"};

int main(void) {
    open_context();
    JSValueRef args[8];
    size_t n;
    for (size_t i = 0; i < sizeof lists / sizeof *lists; i++) {
        printf("list %s\n", lists[i]);
        arguments_of(lists[i], args, &n);
        made("array", JSObjectMakeArray(G, n, args, &X));
        made("date", JSObjectMakeDate(G, n, args, &X));
        made("error", JSObjectMakeError(G, n, args, &X));
        made("regexp", JSObjectMakeRegExp(G, n, args, &X));
        printf(" null-slot %d %d %d %d\n", JSObjectMakeArray(G, n, args, NULL) != NULL,
            JSObjectMakeDate(G, n, args, NULL) != NULL, JSObjectMakeError(G, n, args, NULL) != NULL,
            JSObjectMakeRegExp(G, n, args, NULL) != NULL);
    }
    made("array NULL", JSObjectMakeArray(G, 0, NULL, &X));
    made("error NULL", JSObjectMakeError(G, 0, NULL, &X));
    made("regexp NULL", JSObjectMakeRegExp(G, 0, NULL, &X));
    // Changing the realm's globals does not change these constructors.
    eval("globalThis.Array = globalThis.Error = globalThis.RegExp = null; 1");
    arguments_of("1, 2", args, &n);
    made("array rebound", JSObjectMakeArray(G, n, args, &X));
    made("error rebound", JSObjectMakeError(G, n, args, &X));
    made("regexp rebound", JSObjectMakeRegExp(G, n, args, &X));
    close_context();
    open_context();

    // Deferred promises.
    for (int settle = 0; settle < 2; settle++) {
        JSObjectRef resolve = NULL, reject = NULL;
        JSObjectRef promise = JSObjectMakeDeferredPromise(G, &resolve, &reject, &X);
        printf("deferred %d %s %d %d\n", promise != NULL, slot(), JSObjectIsFunction(G, resolve),
            JSObjectIsFunction(G, reject));
        global("p", promise);
        eval("var log = []; p.then(v => log.push('ok ' + v), e => log.push('no ' + e)); 1");
        JSValueRef value = number(G, settle);
        JSObjectCallAsFunction(G, settle ? reject : resolve, NULL, 1, &value, &X);
        printf("settle %s\n", slot());
        JSObjectCallAsFunction(G, settle ? resolve : reject, NULL, 1, &value, &X);
        printf("second settle %s\n", slot());
        ev("log.join()");
    }
    JSObjectRef only = NULL;
    printf("partial %d", JSObjectMakeDeferredPromise(G, NULL, NULL, &X) != NULL);
    printf(" %s", slot());
    printf(" %d %d\n", JSObjectMakeDeferredPromise(G, &only, NULL, NULL) != NULL, only != NULL);

    // Functions from C callbacks.
    static const char *names[] = {"named", "", "two words", NULL};
    for (int i = 0; i < 4; i++) {
        JSStringRef name = names[i] ? str(names[i]) : NULL;
        JSObjectRef f = JSObjectMakeFunctionWithCallback(G, name, callback);
        if (name)
            JSStringRelease(name);
        global("f", f);
        ev("[typeof f, f.name, f.length, String(f), Object.getOwnPropertyNames(f).join(),"
           " Object.getPrototypeOf(f) === Function.prototype].join(' | ')");
        printf("function=%d constructor=%d\n", JSObjectIsFunction(G, f), JSObjectIsConstructor(G, f));
        ev("f(1, 'two')");
        ev("new f()");
        ev("f('throw')");
        ev("f('both')");
        ev("f('none')");
        ev("f.call(null) + f.apply(1, [2]) + f.bind({})()");
    }
    // Constructors from C callbacks.
    JSClassDefinition definition = kJSClassDefinitionEmpty;
    definition.className = "Made";
    JSClassRef Made = JSClassCreate(&definition);
    for (int i = 0; i < 4; i++) {
        JSObjectRef c = JSObjectMakeConstructor(G, i & 1 ? Made : NULL, i & 2 ? NULL : construct);
        global("C", c);
        ev("[typeof C, C.name, C.length, Object.getOwnPropertyNames(C).join(),"
           " Object.getPrototypeOf(C) === Object.prototype, String(C.prototype)].join(' | ')");
        printf("function=%d constructor=%d\n", JSObjectIsFunction(G, c), JSObjectIsConstructor(G, c));
        ev("JSON.stringify(new C())");
        ev("JSON.stringify(new C(1))");
        ev("new C(null)");
        ev("new C(1, 2)");
        ev("C()");
        ev("[Object.create(C.prototype) instanceof C, ({}) instanceof C].join()");
        ev("(() => { 'use strict'; C.prototype = 1; return C.prototype === 1 })()");
    }
    JSClassRelease(Made);

    // Functions from source.
    static const struct { const char *name, *params[3], *body, *url; int count, line; } sources[] = {
        {"add", {"a", "b"}, "return a + b", "u.js", 2, 1},
        {NULL, {NULL}, "return this === globalThis", NULL, 0, 7},
        {"", {NULL}, "", "u.js", 0, 0},
        {"d", {"a = 1", "...rest"}, "return [a, rest.length]", "u.js", 2, -5},
        {"p", {"{x, y}"}, "return x + y", "u.js", 1, 10},
        {"one", {"a, b", "c"}, "return a + b + c", "u.js", 2, 1},
        {"bad body", {NULL}, "return 1", "u.js", 0, 1},
        {"b", {NULL}, "return (", "http://h/p.js", 0, 3},
        {"b", {NULL}, "}); (function () {", "u.js", 0, 1},
        {"b", {"a) {"}, "return 1", "u.js", 1, 1},
        {"b", {"/*"}, "*/) {", "u.js", 1, 1},
        {"s", {"a", "a"}, "'use strict'; return 1", "u.js", 2, 1},
        {"class", {NULL}, "return 1", "u.js", 0, 1},
        {"e", {NULL}, "throw new Error('inside')", "file:///d/e.js", 0, 20},
        {"e", {NULL}, "\n\nthrow new Error('inside')", "not a url", 0, 3},
    };
    for (size_t i = 0; i < sizeof sources / sizeof *sources; i++) {
        JSStringRef name = sources[i].name ? str(sources[i].name) : NULL;
        JSStringRef url = sources[i].url ? str(sources[i].url) : NULL;
        JSStringRef body = str(sources[i].body), params[3] = {NULL};
        for (int p = 0; p < sources[i].count; p++)
            params[p] = str(sources[i].params[p]);
        JSObjectRef f = JSObjectMakeFunction(G, name, sources[i].count, params, body, url,
            sources[i].line, &X);
        printf("source %zu: %d", i, f != NULL);
        if (X != MARK && X && JSValueIsObject(G, X)) {
            global("e", X);
            X = MARK;
            printf(" threw %s\n", text(eval("[String(e), e.line, e.column, e.sourceURL].join()")));
        } else
            printf(" %s\n", slot());
        if (f) {
            global("f", f);
            ev("[f.name, f.length, String(f)].join(' | ')");
            ev_error("f(1, 2, 3)");
        }
        printf(" null-slot %d\n", JSObjectMakeFunction(G, name, sources[i].count, params, body, url,
            sources[i].line, NULL) != NULL);
        for (int p = 0; p < sources[i].count; p++)
            JSStringRelease(params[p]);
        JSStringRelease(body);
        if (url)
            JSStringRelease(url);
        if (name)
            JSStringRelease(name);
    }

    // Calling.
    static const char *callees[] = {
        "(function () { return [this === globalThis, typeof this, arguments.length].join() })",
        "(function () { 'use strict'; return [this === globalThis, typeof this, arguments.length].join() })",
        "(a => a)", "(class K {})", "(function () { throw 'thrown' })", "Math.max", "Array",
        "({}).valueOf", "Function.prototype", "(async () => 1)", "(function* () {})",
        "new Proxy(function () { return 'p' }, {})", "new Proxy(function () {}, {apply() { throw 'A' },"
        " construct() { throw 'N' }})", "({})", "[]", "Symbol", "(function () {}).bind(null)",
        "(() => {}).bind(null)", "({m() {}}).m", "Object.getOwnPropertyDescriptor({get g() { return 1 }}, 'g').get",
        "Boolean", "new Proxy(Date, {apply() { return 'date' }})",
        "new Proxy(class {}, {construct() { return 1 }})"};
    JSObjectRef receiver = object("({r: 1})");
    for (size_t i = 0; i < sizeof callees / sizeof *callees; i++) {
        JSObjectRef f = object(callees[i]);
        printf("callee %s: function=%d constructor=%d\n", callees[i], JSObjectIsFunction(G, f),
            JSObjectIsConstructor(G, f));
        arguments_of("1, 2", args, &n);
        printf("call no-this %s", describe(JSObjectCallAsFunction(G, f, NULL, n, args, &X)));
        printf(" %s\n", slot());
        printf("call this %s", describe(JSObjectCallAsFunction(G, f, receiver, 0, NULL, &X)));
        printf(" %s %d\n", slot(), JSObjectCallAsFunction(G, f, NULL, n, args, NULL) != NULL);
        JSObjectRef result = JSObjectCallAsConstructor(G, f, n, args, &X);
        printf("new %s", describe(result));
        printf(" %s %d\n", slot(), JSObjectCallAsConstructor(G, f, 0, NULL, NULL) != NULL);
    }
    printf("NULL: %d %d %d", JSObjectIsFunction(G, NULL), JSObjectIsConstructor(G, NULL),
        JSObjectCallAsFunction(G, NULL, NULL, 0, NULL, &X) != NULL);
    printf(" %s", slot());
    printf(" %d", JSObjectCallAsConstructor(G, NULL, 0, NULL, &X) != NULL);
    printf(" %s\n", slot());
    close_context();
    return 0;
}
