// SPDX-License-Identifier: BSD-3-Clause
// Custom global classes: JSGlobalContextCreate with a class.
#include "probe.h"
#include <JavaScriptCore/JSObjectRefPrivate.h>

static JSObjectRef seen_global;
static int logging;
static char log_text[2048];
static void note(const char *what, const char *name) {
    if (!logging)
        return;
    size_t used = strlen(log_text);
    snprintf(log_text + used, sizeof log_text - used, " %s:%s", what, name);
}
static int same_global(JSContextRef c, JSObjectRef o) { return o == JSContextGetGlobalObject(c); }

static void initialize(JSContextRef c, JSObjectRef o) {
    printf("initialize global=%d private=%d\n", same_global(c, o), JSObjectGetPrivate(o) != NULL);
}
static void initialize_base(JSContextRef c, JSObjectRef o) {
    printf("initialize base global=%d\n", same_global(c, o));
}
static void finalize(JSObjectRef o) {
    printf("finalize global=%d private=%d\n", o == seen_global, JSObjectGetPrivate(o) != NULL);
}
static void finalize_base(JSObjectRef o) { printf("finalize base global=%d\n", o == seen_global); }

static double answer = 42;
static JSValueRef get_answer(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    note("sget", utf8(n));
    return number(c, answer);
}
static bool set_answer(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef v, JSValueRef *e) {
    note("sset", utf8(n));
    answer = JSValueToNumber(c, v, e);
    return true;
}
static JSValueRef get_fixed(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    return string(c, "fixed");
}
static JSValueRef method(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t argc,
                         const JSValueRef argv[], JSValueRef *e) {
    note("call", "host");
    printf("call host this_is_global=%d argc=%zu\n", self == JSContextGetGlobalObject(c), argc);
    return number(c, (double)argc);
}

static bool has(JSContextRef c, JSObjectRef o, JSStringRef n) {
    note("has", utf8(n));
    return is(n, "claimed");
}
static JSValueRef get(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    note("get", utf8(n));
    if (is(n, "claimed"))
        return string(c, "from-get");
    if (is(n, "dynamic"))
        return number(c, 7);
    if (is(n, "explodes"))
        *e = string(c, "get-threw");
    return NULL;
}
static double stored;
static bool set(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef v, JSValueRef *e) {
    note("set", utf8(n));
    if (is(n, "captured")) {
        stored = JSValueToNumber(c, v, NULL);
        return true;
    }
    if (is(n, "refuses"))
        *e = string(c, "set-threw");
    return false;
}
static bool del(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    note("delete", utf8(n));
    return is(n, "claimed");
}
static void names(JSContextRef c, JSObjectRef o, JSPropertyNameAccumulatorRef a) {
    JSStringRef s = str("listed");
    JSPropertyNameAccumulatorAddName(a, s);
    JSStringRelease(s);
}
static JSValueRef base_get(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    note("bget", utf8(n));
    return is(n, "inherited") ? string(c, "from-base") : NULL;
}

static const JSStaticValue values[] = {
    {"answer", get_answer, set_answer, kJSPropertyAttributeDontDelete},
    {"fixed", get_fixed, NULL, kJSPropertyAttributeReadOnly},
    {"hidden", get_fixed, NULL, kJSPropertyAttributeDontEnum},
    {0, 0, 0, 0}};
static const JSStaticFunction functions[] = {
    {"host", method, kJSPropertyAttributeNone},
    {"sealed", method, kJSPropertyAttributeReadOnly | kJSPropertyAttributeDontDelete},
    {0, 0, 0}};
static const JSStaticFunction base_functions[] = {{"shared", method, kJSPropertyAttributeDontEnum},
                                                  {0, 0, 0}};

static void release(void) {
    seen_global = JSContextGetGlobalObject(G);
    JSGlobalContextRelease(G);
}

static void statics(JSClassAttributes attributes) {
    printf("== static members, class attributes %u\n", attributes);
    JSClassDefinition base = kJSClassDefinitionEmpty;
    base.className = "Base";
    base.staticFunctions = base_functions;
    base.initialize = initialize_base;
    base.finalize = finalize_base;
    JSClassRef base_class = JSClassCreate(&base);
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.className = "Window";
    d.attributes = attributes;
    d.parentClass = base_class;
    d.staticValues = values;
    d.staticFunctions = functions;
    d.initialize = initialize;
    d.finalize = finalize;
    JSClassRef cls = JSClassCreate(&d);
    answer = 42;
    G = JSGlobalContextCreate(cls);
    flag("created", G != NULL);
    if (!G)
        return;
    JSObjectRef global = JSContextGetGlobalObject(G);
    flag("isObjectOfClass", JSValueIsObjectOfClass(G, global, cls));
    flag("isObjectOfClass base", JSValueIsObjectOfClass(G, global, base_class));
    flag("private initially set", JSObjectGetPrivate(global) != NULL);
    static int data;
    flag("set private", JSObjectSetPrivate(global, &data));
    flag("get private", JSObjectGetPrivate(global) == &data);
    const char *sources[] = {
        "answer", "this.answer", "globalThis.answer", "typeof fixed", "fixed", "hidden",
        "answer = 5; answer", "fixed = 9; fixed",
        "(function () { 'use strict'; try { fixed = 1; return 'no error'; } catch (e) { return e.name + ': ' + e.message; } })()",
        "delete globalThis.answer", "answer", "delete globalThis.fixed", "typeof fixed",
        "host(1, 2)", "this.host(1)", "var h = host; h()", "typeof sealed", "sealed = 3; typeof sealed",
        "delete globalThis.sealed", "typeof shared", "Object.prototype.hasOwnProperty.call(this, 'shared')",
        "Object.prototype.toString.call(this)", "String(this)", "this.toString()", "typeof this",
        "this instanceof Object", "this === globalThis",
        "var p = Object.getPrototypeOf(this); Object.prototype.toString.call(p)",
        "var q = Object.getPrototypeOf(Object.getPrototypeOf(this)); q === null ? 'null' : Object.prototype.toString.call(q)",
        "Object.keys(this).filter(k => /^(answer|fixed|hidden|host|sealed|shared|h|p|q)$/.test(k)).join()",
        "var seen = []; for (var k in this) if (/^(answer|fixed|hidden|host|sealed|shared)$/.test(k)) seen.push(k); seen.join()",
        "Object.getOwnPropertyNames(this).filter(k => /^(answer|fixed|hidden|host|sealed|shared)$/.test(k)).sort().join()",
        "JSON.stringify(Object.getOwnPropertyDescriptor(this, 'answer'))",
        "JSON.stringify(Object.getOwnPropertyDescriptor(this, 'fixed'))",
        "var d = Object.getOwnPropertyDescriptor(this, 'host'); d ? [typeof d.value, d.writable, d.enumerable, d.configurable].join() : 'none'",
        "var d2 = Object.getOwnPropertyDescriptor(this, 'sealed'); d2 ? [typeof d2.value, d2.writable, d2.enumerable, d2.configurable].join() : 'none'",
        "var ds = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(this), 'shared'); ds ? [typeof ds.value, ds.writable, ds.enumerable, ds.configurable].join() : 'none'",
        "'answer' in this", "this.hasOwnProperty('answer')",
    };
    for (size_t i = 0; i < sizeof sources / sizeof *sources; i++)
        ev(sources[i]);
    release();
    JSClassRelease(cls);
    JSClassRelease(base_class);
}

static void declarations(void) {
    puts("== declarations over static members");
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.className = "Window";
    d.staticValues = values;
    d.staticFunctions = functions;
    JSClassRef cls = JSClassCreate(&d);
    answer = 42;
    G = JSGlobalContextCreate(cls);
    if (!G) {
        puts("not created");
        return;
    }
    ev_error("let fixed = 1; fixed");
    ev("fixed");
    ev("function sealed() { return 'script'; } sealed()");
    ev("sealed()");
    ev("function host() { return 'script'; } host()");
    ev("var created = 1; this.created");
    ev("delete this.created");
    ev("implicit = 2; this.implicit");
    ev("delete this.implicit");
    ev("typeof implicit");
    release();
    JSClassRelease(cls);
}

// A script reads a name it declared from the variable, and `this.name` from
// the class. Writes still reach the class.
static void variables(void) {
    puts("== variables over class members");
    static const JSStaticValue members[] = {
        {"answer", get_answer, set_answer, 0}, {"fixed", get_fixed, NULL, 0}, {0, 0, 0, 0}};
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.className = "Window";
    d.staticValues = members;
    d.hasProperty = has;
    d.getProperty = get;
    JSClassRef cls = JSClassCreate(&d);
    answer = 42;
    G = JSGlobalContextCreate(cls);
    if (!G) {
        puts("not created");
        return;
    }
    const char *sources[] = {
        "var answer = 7; answer + ' ' + this.answer + ' ' + globalThis.answer",
        "answer = 8; answer + ' ' + this.answer",
        "this.answer = 10; answer + ' ' + this.answer",
        "(function () { return answer; })()",
        "typeof answer",
        "var fixed; String(fixed) + ' ' + this.fixed",
        "var claimed = 1; claimed + ' ' + this.claimed",
        "function reader() { return claimed; } reader() + ' ' + typeof reader",
        "JSON.stringify(Object.getOwnPropertyDescriptor(this, 'answer'))",
        "this.hasOwnProperty('answer') + ' ' + delete this.answer",
        "let lexical = 1; lexical",
    };
    for (size_t i = 0; i < sizeof sources / sizeof *sources; i++)
        ev(sources[i]);
    release();
    JSClassRelease(cls);
}

static void callbacks(void) {
    puts("== property callbacks");
    JSClassDefinition base = kJSClassDefinitionEmpty;
    base.getProperty = base_get;
    JSClassRef base_class = JSClassCreate(&base);
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.className = "Proxyish";
    d.parentClass = base_class;
    d.hasProperty = has;
    d.getProperty = get;
    d.setProperty = set;
    d.deleteProperty = del;
    d.getPropertyNames = names;
    JSClassRef cls = JSClassCreate(&d);
    G = JSGlobalContextCreate(cls);
    if (!G) {
        puts("not created");
        return;
    }
    const char *sources[] = {
        "claimed",
        "dynamic",
        "this.dynamic",
        "inherited",
        "typeof missing",
        "missing",
        "explodes",
        "this.explodes",
        "captured = 8; typeof captured",
        "this.captured = 9; 'ok'",
        "refuses = 1",
        "plain = 3; plain",
        "var declared = 4; declared",
        "delete this.claimed",
        "delete this.plain",
        "'claimed' in this",
        "'dynamic' in this",
        "Object.keys(this).filter(k => /^(listed|plain|declared|claimed|dynamic)$/.test(k)).join()",
        "Object.prototype.hasOwnProperty.call(this, 'dynamic')",
        "(function () { return dynamic; })()",
        "(() => inherited)()",
        "eval('dynamic')",
    };
    logging = 1;
    for (size_t i = 0; i < sizeof sources / sizeof *sources; i++) {
        ev(sources[i]);
        // The order of lookups depends on the engine's own caches, so only
        // whether each callback ran is compared.
        log_text[0] = 0;
    }
    logging = 0;
    flag("captured value", (int)stored);
    JSObjectRef global = JSContextGetGlobalObject(G);
    JSValueRef e = NULL;
    show("C get dynamic", get_in(G, global, "dynamic", &e), e);
    e = NULL;
    show("C get inherited", get_in(G, global, "inherited", &e), e);
    e = NULL;
    get_in(G, global, "explodes", &e);
    show("C get explodes", NULL, e);
    JSStringRef key = str("dynamic");
    flag("C has dynamic", JSObjectHasProperty(G, global, key));
    JSStringRelease(key);
    release();
    JSClassRelease(cls);
    JSClassRelease(base_class);
}

static JSValueRef convert(JSContextRef c, JSObjectRef o, JSType type, JSValueRef *e) {
    return type == kJSTypeString ? string(c, "the-global") : number(c, 5);
}
static JSValueRef call(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t argc,
                       const JSValueRef argv[], JSValueRef *e) {
    return string(c, "called");
}

static void conversions(void) {
    puts("== conversion and instances of a global class");
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.className = "Window";
    d.convertToType = convert;
    d.callAsFunction = call;
    JSClassRef cls = JSClassCreate(&d);
    G = JSGlobalContextCreate(cls);
    if (!G) {
        puts("not created");
        return;
    }
    ev("String(this)");
    ev("this + 1");
    ev("`${this}`");
    ev("typeof this");
    define("other", JSObjectMake(G, cls, NULL));
    ev("String(other)");
    ev("other()");
    ev("Object.getPrototypeOf(other) === Object.getPrototypeOf(this)");
    release();
    JSClassRelease(cls);
}

static void c_access(void) {
    puts("== C operations on a global object with a class");
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.className = "Window";
    d.staticValues = values;
    d.staticFunctions = functions;
    d.getProperty = get;
    d.setProperty = set;
    d.finalize = finalize;
    JSClassRef cls = JSClassCreate(&d);
    answer = 42;
    G = JSGlobalContextCreate(cls);
    if (!G) {
        puts("not created");
        return;
    }
    JSObjectRef global = JSContextGetGlobalObject(G);
    JSValueRef e = NULL;
    show("get answer", get_in(G, global, "answer", &e), e);
    show("get dynamic", get_in(G, global, "dynamic", &e), e);
    show("get host is a function", JSValueMakeBoolean(G, JSObjectIsFunction(G, (JSObjectRef)get_in(G, global, "host", &e))), e);
    JSStringRef name = str("captured");
    JSObjectSetProperty(G, global, name, number(G, 12), kJSPropertyAttributeNone, &e);
    JSStringRelease(name);
    flag("captured by the class", (int)stored);
    name = str("made");
    JSObjectSetProperty(G, global, name, number(G, 13), kJSPropertyAttributeNone, &e);
    flag("has made", JSObjectHasProperty(G, global, name));
    ev("made");
    JSValueProtect(G, global);
    JSGarbageCollect(G);
    ev("made + answer");
    show("made after collect", JSObjectGetProperty(G, global, name, &e), e);
    flag("delete made", JSObjectDeleteProperty(G, global, name, &e));
    flag("has made after delete", JSObjectHasProperty(G, global, name));
    JSStringRelease(name);
    JSValueUnprotect(G, global);
    ev("typeof made");
    name = str("secret");
    flag("set private property", JSObjectSetPrivateProperty(G, global, name, number(G, 5)));
    JSGarbageCollect(G);
    show("get private property", JSObjectGetPrivateProperty(G, global, name), NULL);
    flag("delete private property", JSObjectDeletePrivateProperty(G, global, name));
    JSStringRelease(name);
    show("to string", global, NULL);
    JSValueRef prototype = JSObjectGetPrototype(G, global);
    flag("prototype is an object", JSValueIsObject(G, prototype));
    flag("is strict equal to this", JSValueIsStrictEqual(G, global, JSEvaluateScript(G, str("this"), NULL, NULL, 1, NULL)));
    JSStringRef script = str("this.answer + (this === globalThis)");
    show("evaluate with this", JSEvaluateScript(G, script, global, NULL, 1, &e), e);
    JSStringRelease(script);
    define("instance", JSObjectMake(G, cls, NULL));
    ev("instance.answer + ' ' + (instance !== this) + ' ' + (Object.getPrototypeOf(instance) === Object.getPrototypeOf(this))");
    release();
    puts("released");
    JSClassRelease(cls);
}

static void groups(void) {
    puts("== two globals in one group");
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.className = "Shared";
    d.staticValues = values;
    d.staticFunctions = functions;
    JSClassRef cls = JSClassCreate(&d);
    answer = 1;
    JSContextGroupRef group = JSContextGroupCreate();
    JSGlobalContextRef a = JSGlobalContextCreateInGroup(group, cls);
    JSGlobalContextRef b = JSGlobalContextCreateInGroup(group, cls);
    JSGlobalContextRef plain = JSGlobalContextCreateInGroup(group, NULL);
    flag("created", a != NULL && b != NULL && plain != NULL);
    if (a && b && plain) {
        flag("distinct globals", JSContextGetGlobalObject(a) != JSContextGetGlobalObject(b));
        G = a;
        ev("answer = 2; typeof host");
        ev("var only = 'a'; only");
        G = b;
        ev("answer");
        ev("typeof only");
        JSGlobalContextRelease(plain);
        JSGlobalContextRelease(b);
        JSGlobalContextRelease(a);
    }
    JSContextGroupRelease(group);
    JSClassRelease(cls);
}

int main(void) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    statics(kJSClassAttributeNone);
    statics(kJSClassAttributeNoAutomaticPrototype);
    declarations();
    variables();
    callbacks();
    conversions();
    c_access();
    groups();
    puts("done");
    return 0;
}
