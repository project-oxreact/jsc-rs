// SPDX-License-Identifier: BSD-3-Clause
// `new` and `instanceof` on C constructors, with their exceptions.
#include "probe.h"

static JSClassRef cls, sub_class, ctor_class, has_class;
static JSObjectRef last_constructor;

static JSObjectRef construct(JSContextRef c, JSObjectRef constructor, size_t argc,
                             const JSValueRef argv[], JSValueRef *e) {
    last_constructor = constructor;
    printf("  construct argc=%zu\n", argc);
    if (argc && JSValueIsString(c, argv[0])) {
        JSStringRef s = JSValueToStringCopy(c, argv[0], NULL);
        int how = is(s, "throw") ? 1 : is(s, "null") ? 2 : is(s, "both") ? 3 : is(s, "plain") ? 4 : 0;
        JSStringRelease(s);
        if (how == 1) {
            *e = string(c, "constructor-threw");
            return NULL;
        }
        if (how == 2)
            return NULL;
        if (how == 3) {
            *e = string(c, "threw-with-result");
            return JSObjectMake(c, NULL, NULL);
        }
        if (how == 4)
            return JSObjectMake(c, NULL, NULL);
    }
    return JSObjectMake(c, cls, NULL);
}
static JSValueRef call(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t argc,
                       const JSValueRef argv[], JSValueRef *e) {
    return string(c, "called");
}
static bool has_instance(JSContextRef c, JSObjectRef constructor, JSValueRef value,
                         JSValueRef *e) {
    printf("  hasInstance %s\n", JSValueIsNumber(c, value)   ? "number"
                                 : JSValueIsString(c, value) ? "string"
                                                             : "other");
    if (JSValueIsString(c, value)) {
        *e = string(c, "hasInstance-threw");
        return true;
    }
    return JSValueIsNumber(c, value);
}

static void inspect(const char *name, JSObjectRef value) {
    printf("%s: function=%d constructor=%d\n", name, JSObjectIsFunction(G, value),
           JSObjectIsConstructor(G, value));
}

static void from_c(const char *name, JSObjectRef constructor) {
    static const char *const hows[] = {"", "throw", "null", "both", "plain"};
    for (size_t i = 0; i < 5; i++) {
        JSValueRef e = NULL, argument = string(G, hows[i]);
        JSObjectRef made = JSObjectCallAsConstructor(G, constructor, i ? 1 : 0, &argument, &e);
        printf("C new %s(%s): result=%d class=%d", name, hows[i], made != NULL,
               made && JSValueIsObjectOfClass(G, made, cls));
        printf(" exception=%s\n", e ? text(e) : "none");
        if (made) {
            JSValueRef failed = NULL;
            int yes = JSValueIsInstanceOfConstructor(G, made, constructor, &failed);
            printf("C instanceof %s: %d %s\n", name, yes, failed ? text(failed) : "");
        }
    }
    JSValueRef e = NULL;
    int yes = JSValueIsInstanceOfConstructor(G, number(G, 1), constructor, &e);
    printf("C 1 instanceof %s: %d %s\n", name, yes, e ? text(e) : "");
}

// A callback which returns NULL with no exception crashes the reference under
// a script `new`, so only the C entry asks for it.
static void scripts(void) {
    static const char *const sources[] = {
        "typeof C",
        "var made = new C(); Object.prototype.toString.call(made)",
        "made instanceof C",
        "C.prototype === Object.getPrototypeOf(made)",
        "typeof C.prototype",
        "Object.getOwnPropertyNames(C).sort().join()",
        "var x = Object.getOwnPropertyDescriptor(C, 'prototype'); x ? [typeof x.value, x.writable, x.enumerable, x.configurable].join() : 'none'",
        "C()",
        "C.call(null)",
        "new C('throw')",
        "try { new C('throw') } catch (e) { typeof e + ' ' + e }",
        "new C('both')",
        "Object.prototype.toString.call(new C('plain'))",
        "new C('plain') instanceof C",
        "1 instanceof C",
        "({}) instanceof C",
        "Reflect.construct(C, []) instanceof C",
        "Object.getPrototypeOf(Reflect.construct(C, [], function N() {})) === C.prototype",
        "class S extends C { extra() { return 'extra'; } } var s = new S(); [s instanceof S, s instanceof C, typeof s.extra].join()",
        "var B = C.bind(null); new B() instanceof C",
        "made instanceof B",
        "var P = new Proxy(C, {}); new P() instanceof P",
        "Object.defineProperty(C, Symbol.hasInstance, {value: function () { return 'yes'; }, configurable: true}); 1 instanceof C",
        "delete C[Symbol.hasInstance]; 1 instanceof C",
        "C.prototype = null; made instanceof C",
    };
    for (size_t i = 0; i < sizeof sources / sizeof *sources; i++)
        ev(sources[i]);
}

static void made_by(const char *title, JSObjectRef constructor) {
    printf("== %s\n", title);
    define("C", constructor);
    inspect("C", constructor);
    from_c("C", constructor);
    scripts();
}

static void fresh(void) {
    if (G)
        JSGlobalContextRelease(G);
    G = JSGlobalContextCreate(NULL);
}

int main(void) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.className = "Thing";
    cls = JSClassCreate(&d);

    fresh();
    made_by("JSObjectMakeConstructor with class and callback",
            JSObjectMakeConstructor(G, cls, construct));
    flag("callback got the constructor", last_constructor != NULL);
    fresh();
    made_by("JSObjectMakeConstructor with no class", JSObjectMakeConstructor(G, NULL, construct));
    fresh();
    made_by("JSObjectMakeConstructor with no callback", JSObjectMakeConstructor(G, cls, NULL));
    fresh();
    made_by("JSObjectMakeConstructor with neither", JSObjectMakeConstructor(G, NULL, NULL));

    d = kJSClassDefinitionEmpty;
    d.className = "Ctor";
    d.callAsConstructor = construct;
    ctor_class = JSClassCreate(&d);
    d = kJSClassDefinitionEmpty;
    d.className = "SubCtor";
    d.parentClass = ctor_class;
    d.callAsFunction = call;
    sub_class = JSClassCreate(&d);
    fresh();
    made_by("class with callAsConstructor", JSObjectMake(G, ctor_class, NULL));
    fresh();
    made_by("subclass which adds callAsFunction", JSObjectMake(G, sub_class, NULL));

    d = kJSClassDefinitionEmpty;
    d.className = "Tester";
    d.hasInstance = has_instance;
    has_class = JSClassCreate(&d);
    d = kJSClassDefinitionEmpty;
    d.className = "SubTester";
    d.parentClass = has_class;
    d.callAsConstructor = construct;
    JSClassRef both_class = JSClassCreate(&d);
    fresh();
    puts("== hasInstance");
    define("T", JSObjectMake(G, has_class, NULL));
    define("U", JSObjectMake(G, both_class, NULL));
    static const char *const tests[] = {
        "typeof T", "1 instanceof T", "({}) instanceof T", "'s' instanceof T",
        "try { 's' instanceof T } catch (e) { e }", "new T()", "1 instanceof U",
        "new U() instanceof U", "typeof U", "U()", "Symbol.hasInstance in T",
        "T[Symbol.hasInstance]",
    };
    for (size_t i = 0; i < sizeof tests / sizeof *tests; i++)
        ev(tests[i]);
    JSObjectRef tester = JSValueToObject(G, run("T", &(JSValueRef){NULL}), NULL);
    inspect("T", tester);
    static const char *const values[] = {"number", "object", "string"};
    for (int i = 0; i < 3; i++) {
        JSValueRef e = NULL;
        JSValueRef v = i == 0 ? number(G, 2) : i == 1 ? JSObjectMake(G, NULL, NULL) : string(G, "s");
        int yes = JSValueIsInstanceOfConstructor(G, v, tester, &e);
        printf("C %s instanceof T: %d %s\n", values[i], yes, e ? text(e) : "");
    }
    JSValueRef e = NULL;
    JSObjectRef made = JSObjectCallAsConstructor(G, tester, 0, NULL, &e);
    printf("C new T: %d %s\n", made != NULL, e ? text(e) : "");
    JSGlobalContextRelease(G);
    puts("done");
    return 0;
}
