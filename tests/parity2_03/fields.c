// SPDX-License-Identifier: BSD-3-Clause
// Every field of JSClassDefinition, through typed callbacks on a two class
// chain. Each callback logs its class and operation, so the order in which the
// chain is asked is compared as well as the answers. The output must equal the
// reference's.
#include <JavaScriptCore/JavaScript.h>
#include <stdio.h>
#include <string.h>

static JSGlobalContextRef G;
static const char *throwing = ""; // the operation whose callbacks throw
static char seen[2048];

static JSStringRef str(const char *s) { return JSStringCreateWithUTF8CString(s); }
static void utf8(JSStringRef s, char *out, size_t size) {
    JSStringGetUTF8CString(s, out, size);
    for (char *p = out; *p; p++)
        if (*p == '\n') *p = '|';
}
static void text(JSValueRef v, char *out, size_t size) {
    JSStringRef s = v ? JSValueToStringCopy(G, v, NULL) : NULL;
    snprintf(out, size, "[nostr]");
    if (s) {
        utf8(s, out, size);
        JSStringRelease(s);
    }
}
static void note(const char *who, const char *what, JSStringRef name) {
    char key[64] = "";
    if (name) utf8(name, key, sizeof key);
    // The harness reads and writes globals by name, never through the class.
    size_t used = strlen(seen);
    snprintf(seen + used, sizeof seen - used, " %s.%s%s%s", who, what, name ? ":" : "", key);
}
static JSValueRef string(JSContextRef c, const char *s) {
    JSStringRef v = str(s);
    JSValueRef result = JSValueMakeString(c, v);
    JSStringRelease(v);
    return result;
}
static int raised(JSContextRef c, const char *who, const char *what, JSValueRef *e) {
    if (strcmp(throwing, what)) return 0;
    char message[64];
    snprintf(message, sizeof message, "%s %s threw", who, what);
    JSValueRef argument = string(c, message);
    *e = JSObjectMakeError(c, 1, &argument, NULL);
    return 1;
}
static int is(JSStringRef name, const char *s) { return JSStringIsEqualToUTF8CString(name, s); }

// A class answers names which start with its letter.
static int mine(JSStringRef name, char letter) {
    return JSStringGetLength(name) > 1 && JSStringGetCharactersPtr(name)[0] == (JSChar)letter &&
           JSStringGetCharactersPtr(name)[1] == '_';
}

#define CALLBACKS(P, L)                                                                            \
    static void P##_initialize(JSContextRef c, JSObjectRef o) {                                    \
        note(#P, "initialize", NULL);                                                              \
    }                                                                                              \
    static void P##_finalize(JSObjectRef o) {}                                                     \
    static bool P##_has(JSContextRef c, JSObjectRef o, JSStringRef n) {                            \
        note(#P, "has", n);                                                                        \
        return mine(n, L) && !is(n, #P "_hidden");                                                 \
    }                                                                                              \
    static JSValueRef P##_get(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {       \
        note(#P, "get", n);                                                                        \
        if (!mine(n, L)) return NULL;                                                              \
        if (raised(c, #P, "get", e)) return NULL;                                                  \
        return string(c, #P " got");                                                               \
    }                                                                                              \
    static bool P##_set(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef v,                \
                        JSValueRef *e) {                                                           \
        note(#P, "set", n);                                                                        \
        if (!mine(n, L)) return false;                                                             \
        if (raised(c, #P, "set", e)) return false;                                                 \
        return true;                                                                               \
    }                                                                                              \
    static bool P##_delete(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {          \
        note(#P, "delete", n);                                                                     \
        if (!mine(n, L)) return false;                                                             \
        if (raised(c, #P, "delete", e)) return false;                                              \
        return true;                                                                               \
    }                                                                                              \
    static void P##_names(JSContextRef c, JSObjectRef o, JSPropertyNameAccumulatorRef list) {      \
        note(#P, "names", NULL);                                                                   \
        JSStringRef n = str(#P "_listed");                                                         \
        JSPropertyNameAccumulatorAddName(list, n);                                                 \
        JSStringRelease(n);                                                                        \
    }                                                                                              \
    static JSValueRef P##_call(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t argc,       \
                               const JSValueRef argv[], JSValueRef *e) {                           \
        note(#P, "call", NULL);                                                                    \
        if (raised(c, #P, "call", e)) return NULL;                                                 \
        return JSValueMakeNumber(c, (double)argc);                                                 \
    }                                                                                              \
    static JSObjectRef P##_construct(JSContextRef c, JSObjectRef f, size_t argc,                   \
                                     const JSValueRef argv[], JSValueRef *e) {                     \
        note(#P, "construct", NULL);                                                               \
        if (raised(c, #P, "construct", e)) return NULL;                                            \
        JSObjectRef made = JSObjectMake(c, NULL, NULL);                                            \
        JSStringRef n = str("argc");                                                               \
        JSObjectSetProperty(c, made, n, JSValueMakeNumber(c, (double)argc), 0, NULL);              \
        JSStringRelease(n);                                                                        \
        return made;                                                                               \
    }                                                                                              \
    static bool P##_instance(JSContextRef c, JSObjectRef f, JSValueRef v, JSValueRef *e) {         \
        note(#P, "hasInstance", NULL);                                                             \
        if (raised(c, #P, "hasInstance", e)) return false;                                         \
        return JSValueIsNumber(c, v);                                                              \
    }                                                                                              \
    static JSValueRef P##_convert(JSContextRef c, JSObjectRef o, JSType type, JSValueRef *e) {     \
        note(#P, type == kJSTypeNumber ? "toNumber" : "toString", NULL);                           \
        if (raised(c, #P, "convert", e)) return NULL;                                              \
        if (type == kJSTypeNumber) return JSValueMakeNumber(c, L);                                 \
        return string(c, #P " string");                                                            \
    }

CALLBACKS(base, 'b')
CALLBACKS(derived, 'd')

static JSValueRef value_get(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    note("value", "get", n);
    if (raised(c, "value", "get", e)) return NULL;
    return is(n, "nothing") ? NULL : string(c, "static value");
}
static bool value_set(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef v, JSValueRef *e) {
    note("value", "set", n);
    if (raised(c, "value", "set", e)) return false;
    return !is(n, "passed");
}
static JSValueRef method(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t argc,
                         const JSValueRef argv[], JSValueRef *e) {
    note("method", "call", NULL);
    if (raised(c, "method", "call", e)) return NULL;
    return JSValueMakeNumber(c, (double)argc);
}

static const JSStaticValue values[] = {
    {"plain", value_get, value_set, kJSPropertyAttributeNone},
    {"readonly", value_get, value_set, kJSPropertyAttributeReadOnly},
    {"unlisted", value_get, value_set, kJSPropertyAttributeDontEnum},
    {"kept", value_get, value_set, kJSPropertyAttributeDontDelete},
    {"passed", value_get, value_set, kJSPropertyAttributeNone},
    {"getonly", value_get, NULL, kJSPropertyAttributeNone},
    {"setonly", NULL, value_set, kJSPropertyAttributeNone},
    {"nothing", value_get, NULL, kJSPropertyAttributeDontEnum},
    {0, 0, 0, 0}};
static const JSStaticFunction functions[] = {
    {"ordinary", method, kJSPropertyAttributeNone},
    {"frozen", method, kJSPropertyAttributeReadOnly},
    {"quiet", method, kJSPropertyAttributeDontEnum},
    {"stuck", method, kJSPropertyAttributeDontDelete},
    {0, 0, 0}};

static void define(const char *name, JSValueRef v) {
    JSStringRef k = str(name);
    JSObjectSetProperty(G, JSContextGetGlobalObject(G), k, v, 0, NULL);
    JSStringRelease(k);
}
static void ev(const char *src) {
    JSStringRef s = str(src);
    JSValueRef e = NULL;
    seen[0] = 0;
    JSValueRef v = JSEvaluateScript(G, s, NULL, NULL, 1, &e);
    JSStringRelease(s);
    char out[512], asked[2048];
    memcpy(asked, seen, sizeof asked);
    text(e ? e : v, out, sizeof out);
    printf("  %s => %s%s |%s\n", src, e ? "threw " : "", out, asked);
}
static void each(const char *const *sources, size_t n) {
    for (size_t i = 0; i < n; i++) ev(sources[i]);
}
#define EACH(a) each(a, sizeof a / sizeof *a)

static JSClassDefinition typed(int derived) {
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.version = 0;
    d.className = derived ? "Derived" : "Base";
    d.initialize = derived ? derived_initialize : base_initialize;
    d.finalize = derived ? derived_finalize : base_finalize;
    return d;
}

static void properties(void) {
    JSClassDefinition b = typed(0), d = typed(1);
    b.hasProperty = NULL;
    b.getProperty = base_get;
    b.setProperty = base_set;
    b.deleteProperty = base_delete;
    b.getPropertyNames = base_names;
    (void)base_has; // The base answers existence through getProperty.
    JSClassRef base = JSClassCreate(&b);
    d.parentClass = base;
    d.hasProperty = derived_has;
    d.getProperty = derived_get;
    d.setProperty = derived_set;
    d.deleteProperty = derived_delete;
    d.getPropertyNames = derived_names;
    JSClassRef derived = JSClassCreate(&d);
    printf("== property callbacks\n");
    seen[0] = 0;
    define("o", JSObjectMake(G, derived, NULL));
    printf("  made |%s\n", seen);
    const char *const cases[] = {
        "o.d_one",           "o.b_one",         "o.d_hidden",        "o.other",
        "'d_one' in o",      "'b_one' in o",    "'other' in o",      "o.d_one = 1",
        "o.b_one = 2",       "o.other = 3",     "o.other",           "delete o.d_one",
        "delete o.b_one",    "delete o.other",  "o.other",           "Object.keys(o).join()",
        "var s = []; for (var k in o) s.push(k); s.join()",
        "o.hasOwnProperty('b_one')",
        "Object.getOwnPropertyDescriptor(o, 'b_two').value",
    };
    EACH(cases);
    const char *operations[] = {"get", "set", "delete"};
    const char *const uses[][4] = {
        {"o.d_x", "o.b_x", "'d_x' in o", "o.d_x + 1"},
        {"o.d_x = 1", "o.b_x = 1", "'use strict'; o.b_x = 2", "o.b_x += 1"},
        {"delete o.d_x", "delete o.b_x", "Reflect.deleteProperty(o, 'b_x')", "delete o['d_x']"},
    };
    for (int i = 0; i < 3; i++) {
        throwing = operations[i];
        printf("== %s throws\n", operations[i]);
        each(uses[i], 4);
        throwing = "";
    }
}

static void statics(void) {
    JSClassDefinition b = typed(0), d = typed(1);
    b.staticValues = values;
    b.staticFunctions = functions;
    JSClassRef base = JSClassCreate(&b);
    d.parentClass = base;
    JSClassRef derived = JSClassCreate(&d);
    printf("== static values and functions\n");
    define("o", JSObjectMake(G, derived, NULL));
    const char *const names[] = {"plain", "readonly", "unlisted", "kept",   "passed", "getonly",
                                 "setonly", "nothing", "ordinary", "frozen", "quiet",  "stuck"};
    const char *const forms[] = {
        "typeof o.%s", "o.hasOwnProperty('%s')", "'%s' in o",
        "o.%s = 'new'", "typeof o.%s + ' ' + String(o.%s).slice(0, 12)", "delete o.%s",
    };
    for (size_t i = 0; i < sizeof names / sizeof *names; i++) {
        for (size_t f = 0; f < sizeof forms / sizeof *forms; f++) {
            char src[160];
            snprintf(src, sizeof src, forms[f], names[i], names[i]);
            ev(src);
        }
    }
    const char *const listing[] = {
        // Static values are listed in the order of a hash table.
        "Object.keys(o).sort().join()",
        "var p = Object.getPrototypeOf(o); Object.getOwnPropertyNames(p).sort().join()",
        "Object.keys(p).sort().join()",
        "o.ordinary(1, 2, 3)",
        "Object.getPrototypeOf(Object.getPrototypeOf(o)) === Object.prototype",
        "String(o) + ' ' + String(p)",
    };
    EACH(listing);
    define("o", JSObjectMake(G, derived, NULL));
    throwing = "get";
    printf("== static get throws\n");
    ev("o.plain");
    ev("'plain' in o");
    throwing = "set";
    printf("== static set throws\n");
    ev("o.plain = 1");
    throwing = "call";
    printf("== static function throws\n");
    ev("o.ordinary()");
    throwing = "";
}

static void calls(void) {
    JSClassDefinition b = typed(0), d = typed(1);
    b.callAsFunction = base_call;
    b.callAsConstructor = base_construct;
    b.hasInstance = base_instance;
    b.convertToType = base_convert;
    JSClassRef base = JSClassCreate(&b);
    d.parentClass = base;
    JSClassRef inherited = JSClassCreate(&d);
    d.callAsFunction = derived_call;
    d.callAsConstructor = derived_construct;
    d.hasInstance = derived_instance;
    d.convertToType = derived_convert;
    JSClassRef overriding = JSClassCreate(&d);
    const char *const cases[] = {
        "typeof o",   "o(1, 2)",    "new o(1).argc", "1 instanceof o", "'' instanceof o",
        "`${o}`",     "+o",         "o + 1",         "String(o)",      "Number(o)",
        "o == 100",   "Object.prototype.toString.call(o)",
    };
    printf("== inherited calls\n");
    define("o", JSObjectMake(G, inherited, NULL));
    EACH(cases);
    printf("== overriding calls\n");
    define("o", JSObjectMake(G, overriding, NULL));
    EACH(cases);
    const char *operations[] = {"call", "construct", "hasInstance", "convert"};
    const char *const uses[][2] = {
        {"o()", "o.call(null, 1)"},
        {"new o()", "Reflect.construct(o, [])"},
        {"1 instanceof o", "({}) instanceof o"},
        {"`${o}`", "o * 2"},
    };
    for (int i = 0; i < 4; i++) {
        throwing = operations[i];
        printf("== %s throws\n", operations[i]);
        each(uses[i], 2);
        throwing = "";
    }
}

static void data(void) {
    printf("== private data, names and lifetime of the definition\n");
    char name[] = "Copied";
    int first = 1, second = 2;
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.className = name;
    d.attributes = kJSClassAttributeNoAutomaticPrototype;
    d.staticFunctions = functions;
    JSClassRef cls = JSClassCreate(&d);
    printf("  retained=%d\n", JSClassRetain(cls) == cls);
    JSClassRelease(cls);
    name[0] = 'X';
    JSObjectRef o = JSObjectMake(G, cls, &first);
    printf("  private=%d\n", JSObjectGetPrivate(o) == &first);
    printf("  replaced=%d", JSObjectSetPrivate(o, &second));
    printf(" now=%d\n", JSObjectGetPrivate(o) == &second);
    printf("  cleared=%d", JSObjectSetPrivate(o, NULL));
    printf(" now=%d\n", JSObjectGetPrivate(o) == NULL);
    JSObjectRef plain = JSObjectMake(G, NULL, &first);
    printf("  plain private=%d", JSObjectGetPrivate(plain) == NULL);
    printf(" set=%d\n", JSObjectSetPrivate(plain, &first));
    printf("  of class=%d other=%d\n", JSValueIsObjectOfClass(G, o, cls),
           JSValueIsObjectOfClass(G, plain, cls));
    define("o", o);
    ev("String(o)");
    ev("Object.getOwnPropertyNames(o).sort().join()");
    ev("Object.getPrototypeOf(o) === Object.prototype");
    d = kJSClassDefinitionEmpty;
    cls = JSClassCreate(&d);
    define("o", JSObjectMake(G, cls, NULL));
    ev("String(o)");
    ev("Object.getPrototypeOf(o) === Object.prototype");
    ev("typeof o + ' ' + (o instanceof Object)");
    d.className = "";
    define("o", JSObjectMake(G, JSClassCreate(&d), NULL));
    ev("String(o)");
    d.className = "é 名";
    define("o", JSObjectMake(G, JSClassCreate(&d), NULL));
    ev("String(o) + ' ' + o[Symbol.toStringTag]");
}

int main(void) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    G = JSGlobalContextCreate(NULL);
    properties();
    statics();
    calls();
    data();
    JSGlobalContextRelease(G);
    printf("done\n");
    return 0;
}
