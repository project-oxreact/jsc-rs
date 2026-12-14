// SPDX-License-Identifier: BSD-3-Clause
// Every JSClassDefinition field, seen from C and from scripts. Run against
// each library; the outputs must be equal.
#include <JavaScriptCore/JavaScript.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static JSGlobalContextRef G;

static JSStringRef S(const char *s) { return JSStringCreateWithUTF8CString(s); }
static const char *text(JSStringRef s) {
    static char ring[8][512];
    static int next;
    char *out = ring[next++ & 7];
    out[0] = 0;
    JSStringGetUTF8CString(s, out, 512);
    return out;
}
static const char *str(JSContextRef c, JSValueRef v) {
    static char ring[8][1024];
    static int next;
    char *out = ring[next++ & 7];
    if (!v) return "[null]";
    JSValueRef e = NULL;
    JSStringRef s = JSValueToStringCopy(c, v, &e);
    if (!s) return e ? "[threw]" : "[nostr]";
    JSStringGetUTF8CString(s, out, 1024);
    JSStringRelease(s);
    return out;
}
static JSValueRef num(JSContextRef c, double n) { return JSValueMakeNumber(c, n); }
static JSValueRef sval(JSContextRef c, const char *s) {
    JSStringRef t = S(s);
    JSValueRef v = JSValueMakeString(c, t);
    JSStringRelease(t);
    return v;
}
static void ev(const char *src) {
    JSStringRef s = S(src);
    JSValueRef e = NULL, v = JSEvaluateScript(G, s, NULL, NULL, 1, &e);
    JSStringRelease(s);
    if (e) printf("%s => threw %s\n", src, str(G, e));
    else printf("%s => %s\n", src, str(G, v));
}
static void global(const char *name, JSValueRef v) {
    JSStringRef k = S(name);
    JSObjectSetProperty(G, JSContextGetGlobalObject(G), k, v, 0, NULL);
    JSStringRelease(k);
}
static void cget(const char *label, JSObjectRef o, const char *key) {
    JSStringRef k = S(key);
    JSValueRef e = NULL, v = JSObjectGetProperty(G, o, k, &e);
    printf("C get %s.%s => %s%s", label, key, e ? "threw " : "", str(G, e ? e : v));
    bool has = JSObjectHasProperty(G, o, k);
    printf(" has=%d\n", has);
    JSStringRelease(k);
}
static void cset(const char *label, JSObjectRef o, const char *key, double n) {
    JSStringRef k = S(key);
    JSValueRef e = NULL;
    JSObjectSetProperty(G, o, k, num(G, n), 0, &e);
    printf("C set %s.%s=%g%s%s\n", label, key, n, e ? " threw " : "", e ? str(G, e) : "");
    JSStringRelease(k);
}
static void cdel(const char *label, JSObjectRef o, const char *key) {
    JSStringRef k = S(key);
    JSValueRef e = NULL;
    bool ok = JSObjectDeleteProperty(G, o, k, &e);
    printf("C delete %s.%s => %d%s%s\n", label, key, ok, e ? " threw " : "", e ? str(G, e) : "");
    JSStringRelease(k);
}
static int by_name(const void *a, const void *b) {
    return strcmp(*(const char *const *)a, *(const char *const *)b);
}
static void cnames(const char *label, JSObjectRef o) {
    JSPropertyNameArrayRef a = JSObjectCopyPropertyNames(G, o);
    printf("C names %s:", label);
    char names[64][64];
    const char *sorted[64];
    size_t count = JSPropertyNameArrayGetCount(a);
    for (size_t i = 0; i < count && i < 64; i++) {
        JSStringGetUTF8CString(JSPropertyNameArrayGetNameAtIndex(a, i), names[i], 64);
        sorted[i] = names[i];
    }
    qsort(sorted, count, sizeof sorted[0], by_name);
    for (size_t i = 0; i < count; i++) printf(" %s", sorted[i]);
    printf("\n");
    JSPropertyNameArrayRelease(a);
}
static void throwing(JSContextRef c, const char *message, JSValueRef *exception) {
    *exception = sval(c, message);
}

// ---- static members, initialize and finalize ----
static void base_init(JSContextRef c, JSObjectRef o) {
    printf("  base initialize data=%s\n", (char *)JSObjectGetPrivate(o));
}
static void derived_init(JSContextRef c, JSObjectRef o) { printf("  derived initialize\n"); }
static void base_finalize(JSObjectRef o) {
    const char *d = JSObjectGetPrivate(o);
    if (d) printf("  base finalize %s\n", d);
}
static void derived_finalize(JSObjectRef o) {
    const char *d = JSObjectGetPrivate(o);
    if (d) printf("  derived finalize %s\n", d);
}
static double stored = 5;
// Enumeration visits static members in the reference's hash table order, so
// the getters stay silent while it runs.
static bool muted;
static JSValueRef get_stored(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    if (!muted) printf("  get %s data=%s\n", text(n), (char *)JSObjectGetPrivate(o));
    return num(c, stored);
}
static bool set_stored(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef v, JSValueRef *e) {
    printf("  set %s\n", text(n));
    stored = JSValueToNumber(c, v, NULL);
    return true;
}
static bool set_refuse(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef v, JSValueRef *e) {
    printf("  refuse %s\n", text(n));
    return false;
}
static bool set_throw(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef v, JSValueRef *e) {
    throwing(c, "setter threw", e);
    return false;
}
static JSValueRef get_throw(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    if (muted) return num(c, 0);
    throwing(c, "getter threw", e);
    return NULL;
}
static JSValueRef get_nothing(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    if (!muted) printf("  get nothing\n");
    return NULL;
}
static JSValueRef method(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t argc,
                         const JSValueRef argv[], JSValueRef *e) {
    const char *data = JSObjectGetPrivate(self);
    double sum = 0;
    for (size_t i = 0; i < argc; i++) sum += JSValueToNumber(c, argv[i], NULL);
    printf("  method self=%s argc=%zu\n", data ? data : "-", argc);
    return num(c, sum);
}
static JSValueRef fail(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t argc,
                       const JSValueRef argv[], JSValueRef *e) {
    throwing(c, "method threw", e);
    return NULL;
}
static const JSStaticValue base_values[] = {
    {"stored", get_stored, set_stored, kJSPropertyAttributeNone},
    {"fixed", get_stored, set_stored, kJSPropertyAttributeReadOnly},
    {"hidden", get_stored, NULL, kJSPropertyAttributeDontEnum},
    {"pinned", get_stored, set_refuse, kJSPropertyAttributeDontDelete},
    {"angry", get_throw, set_throw, kJSPropertyAttributeNone},
    {"silent", get_nothing, NULL, kJSPropertyAttributeNone},
    {0, 0, 0, 0}};
static const JSStaticFunction base_functions[] = {
    {"sum", method, kJSPropertyAttributeNone},
    {"sealed", method, kJSPropertyAttributeReadOnly | kJSPropertyAttributeDontDelete},
    {"quiet", method, kJSPropertyAttributeDontEnum},
    {"fail", fail, kJSPropertyAttributeNone},
    {0, 0, 0}};

static JSObjectRef statics(void) {
    JSClassDefinition b = kJSClassDefinitionEmpty;
    b.className = "Base";
    b.staticValues = base_values;
    b.staticFunctions = base_functions;
    b.initialize = base_init;
    b.finalize = base_finalize;
    JSClassRef base = JSClassCreate(&b);
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.className = "Derived";
    d.parentClass = base;
    d.initialize = derived_init;
    d.finalize = derived_finalize;
    JSClassRef derived = JSClassCreate(&d);
    printf("make derived\n");
    JSObjectRef o = JSObjectMake(G, derived, "one");
    printf("isObjectOfClass %d %d\n", JSValueIsObjectOfClass(G, o, derived),
           JSValueIsObjectOfClass(G, o, base));
    JSClassRelease(derived);
    JSClassRelease(base);
    return o;
}

static void static_tests(void) {
    JSObjectRef o = statics();
    global("o", o);
    cget("o", o, "stored");
    cset("o", o, "stored", 7);
    cget("o", o, "stored");
    cset("o", o, "fixed", 1);
    cget("o", o, "angry");
    cset("o", o, "angry", 1);
    cget("o", o, "silent");
    cget("o", o, "missing");
    cget("o", o, "sum");
    cdel("o", o, "stored");
    cdel("o", o, "pinned");
    cnames("o", o);
    ev("typeof o");
    ev("String(o)");
    ev("Object.prototype.toString.call(o)");
    ev("o.stored");
    ev("o.stored = 9; o.stored");
    ev("o.fixed = 1; o.fixed");
    ev("'use strict'; o.fixed = 1");
    ev("o.angry");
    ev("o.angry = 1");
    ev("o.silent");
    ev("o.sum(1, 2, 3)");
    ev("o.quiet()");
    ev("try { o.fail() } catch (x) { x }");
    ev("typeof o.sum");
    ev("o.sum.name + ' ' + o.sum.length");
    ev("o.sum === o.sum");
    ev("String(o.sum)");
    muted = true;
    ev("Object.keys(o).sort().join()");
    ev("var seen = []; for (var k in o) seen.push(k); seen.sort().join()");
    muted = false;
    ev("'stored' in o");
    ev("'sum' in o");
    ev("o.hasOwnProperty('stored')");
    ev("o.hasOwnProperty('sum')");
    ev("delete o.pinned");
    ev("delete o.stored");
    ev("o.stored");
    ev("o.sealed = 1; typeof o.sealed");
    ev("o.sum = 4; o.sum");
    muted = true;
    ev("o.plain = 2; o.plain + Object.keys(o).sort().join()");
    muted = false;
    cget("o", o, "plain");
    cget("o", o, "sum");
    ev("Object.getPrototypeOf(o) === Object.prototype");
    ev("Object.prototype.toString.call(Object.getPrototypeOf(o))");
    ev("Object.prototype.toString.call(Object.getPrototypeOf(Object.getPrototypeOf(o)))");
    ev("Object.getPrototypeOf(Object.getPrototypeOf(Object.getPrototypeOf(o))) === Object.prototype");
    ev("o instanceof Object");
}

// ---- dynamic property callbacks ----
static double bag_x = 1;
static int bag_deleted;
static bool bag_has(JSContextRef c, JSObjectRef o, JSStringRef n) {
    return !strcmp(text(n), "virtual");
}
static JSValueRef bag_get(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    const char *k = text(n);
    if (!strcmp(k, "virtual")) return sval(c, "virtual!");
    if (!strcmp(k, "x")) return num(c, bag_x);
    if (!strcmp(k, "explode")) throwing(c, "get exploded", e);
    if (!strcmp(k, "7")) return sval(c, "seven");
    return NULL;
}
static bool bag_set(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef v, JSValueRef *e) {
    const char *k = text(n);
    if (!strcmp(k, "x")) {
        bag_x = JSValueToNumber(c, v, NULL);
        printf("  bag set x=%g\n", bag_x);
        return true;
    }
    if (!strcmp(k, "explode")) throwing(c, "set exploded", e);
    return false;
}
static bool bag_delete(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    const char *k = text(n);
    if (!strcmp(k, "x")) {
        bag_deleted++;
        printf("  bag delete x\n");
        return true;
    }
    if (!strcmp(k, "explode")) throwing(c, "delete exploded", e);
    return false;
}
static void bag_names(JSContextRef c, JSObjectRef o, JSPropertyNameAccumulatorRef names) {
    const char *list[] = {"x", "virtual"};
    for (int i = 0; i < 2; i++) {
        JSStringRef k = S(list[i]);
        JSPropertyNameAccumulatorAddName(names, k);
        JSStringRelease(k);
    }
}
static void dynamic_tests(void) {
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.className = "Bag";
    d.hasProperty = bag_has;
    d.getProperty = bag_get;
    d.setProperty = bag_set;
    d.deleteProperty = bag_delete;
    d.getPropertyNames = bag_names;
    JSClassRef cls = JSClassCreate(&d);
    JSObjectRef bag = JSObjectMake(G, cls, NULL);
    JSClassRelease(cls);
    global("bag", bag);
    cget("bag", bag, "x");
    cget("bag", bag, "virtual");
    cget("bag", bag, "absent");
    cget("bag", bag, "explode");
    cset("bag", bag, "x", 3);
    cset("bag", bag, "explode", 3);
    cset("bag", bag, "other", 4);
    cget("bag", bag, "other");
    cdel("bag", bag, "x");
    cdel("bag", bag, "explode");
    cdel("bag", bag, "other");
    cnames("bag", bag);
    ev("bag.x");
    ev("bag.x = 11; bag.x");
    ev("bag.virtual");
    ev("bag.absent");
    ev("bag[7]");
    ev("bag.explode");
    ev("bag.explode = 1");
    ev("delete bag.explode");
    ev("delete bag.x");
    ev("'virtual' in bag");
    ev("'x' in bag");
    ev("'absent' in bag");
    ev("bag.own = 1; bag.own");
    cget("bag", bag, "own");
    ev("Object.keys(bag).join()");
    ev("var seen = []; for (var k in bag) seen.push(k); seen.join()");
    ev("JSON.stringify(bag)");
    ev("bag.hasOwnProperty('x')");
    ev("delete bag.own; bag.own");
    ev("String(bag)");
    ev("Object.create(bag).x");
}

// ---- call, construct, hasInstance and convertToType ----
static JSValueRef on_call(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t argc,
                          const JSValueRef argv[], JSValueRef *e) {
    printf("  call argc=%zu data=%s\n", argc, (char *)JSObjectGetPrivate(f));
    if (argc && JSValueIsString(c, argv[0])) throwing(c, "call threw", e);
    return num(c, (double)argc);
}
static JSClassRef widget;
static JSObjectRef on_construct(JSContextRef c, JSObjectRef f, size_t argc, const JSValueRef argv[],
                                JSValueRef *e) {
    printf("  construct argc=%zu\n", argc);
    if (argc && JSValueIsString(c, argv[0])) {
        throwing(c, "construct threw", e);
        return NULL;
    }
    JSObjectRef made = JSObjectMake(c, NULL, NULL);
    JSStringRef k = S("size");
    JSObjectSetProperty(c, made, k, num(c, argc ? JSValueToNumber(c, argv[0], NULL) : 0), 0, NULL);
    JSStringRelease(k);
    return made;
}
static bool on_instance(JSContextRef c, JSObjectRef self, JSValueRef v, JSValueRef *e) {
    printf("  hasInstance\n");
    if (JSValueIsNull(c, v)) throwing(c, "instance threw", e);
    return JSValueIsNumber(c, v);
}
static JSValueRef on_convert(JSContextRef c, JSObjectRef o, JSType hint, JSValueRef *e) {
    printf("  convert hint=%d\n", (int)hint);
    return hint == kJSTypeString ? sval(c, "as string") : num(c, 40);
}
static void callable_tests(void) {
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.className = "Widget";
    d.callAsFunction = on_call;
    d.callAsConstructor = on_construct;
    d.hasInstance = on_instance;
    widget = JSClassCreate(&d);
    JSObjectRef w = JSObjectMake(G, widget, "w");
    global("w", w);
    printf("isFunction=%d isConstructor=%d\n", JSObjectIsFunction(G, w), JSObjectIsConstructor(G, w));
    JSValueRef args[] = {num(G, 1), num(G, 2)}, e = NULL;
    printf("C call => %s\n", str(G, JSObjectCallAsFunction(G, w, NULL, 2, args, &e)));
    JSObjectRef made = JSObjectCallAsConstructor(G, w, 1, args, &e);
    cget("made", made, "size");
    printf("C instanceof => %d %d\n", JSValueIsInstanceOfConstructor(G, num(G, 1), w, &e),
           JSValueIsInstanceOfConstructor(G, sval(G, "a"), w, &e));
    ev("typeof w");
    ev("w(1, 2, 3)");
    ev("w('boom')");
    ev("new w(5).size");
    ev("new w('boom')");
    ev("5 instanceof w");
    ev("'s' instanceof w");
    ev("null instanceof w");
    ev("w.call(null, 1)");

    JSClassDefinition v = kJSClassDefinitionEmpty;
    v.className = "Amount";
    v.convertToType = on_convert;
    JSClassRef amount = JSClassCreate(&v);
    JSObjectRef a = JSObjectMake(G, amount, NULL);
    JSClassRelease(amount);
    global("a", a);
    printf("C ToString => %s\n", str(G, a));
    printf("C ToNumber => %g\n", JSValueToNumber(G, a, NULL));
    ev("a + 2");
    ev("`${a}`");
    ev("a * 2");
}

// ---- constructors made from C ----
static void constructor_tests(void) {
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.className = "Point";
    d.staticFunctions = base_functions;
    JSClassRef point = JSClassCreate(&d);
    JSObjectRef plain = JSObjectMakeConstructor(G, point, NULL);
    global("Point", plain);
    global("Widget", JSObjectMakeConstructor(G, widget, on_construct));
    ev("typeof Point");
    ev("var p = new Point(); p instanceof Point");
    ev("p.sum(2, 2)");
    ev("String(p)");
    ev("Object.getPrototypeOf(p) === Point.prototype");
    ev("new Widget(8).size");
    ev("new Widget('boom')");
    ev("new Widget() instanceof Widget");
    JSObjectRef direct = JSObjectMake(G, point, "p");
    global("q", direct);
    ev("q instanceof Point");
    printf("C instanceof point => %d\n", JSValueIsInstanceOfConstructor(G, direct, plain, NULL));
    JSClassRelease(point);
}

// ---- a custom global class ----
static void global_init(JSContextRef c, JSObjectRef o) { printf("  global initialize\n"); }
static void global_finalize(JSObjectRef o) { printf("  global finalize\n"); }
static void global_tests(void) {
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.className = "Host";
    d.staticValues = base_values;
    d.staticFunctions = base_functions;
    d.initialize = global_init;
    d.finalize = global_finalize;
    JSClassRef cls = JSClassCreate(&d);
    JSGlobalContextRef saved = G;
    G = JSGlobalContextCreate(cls);
    JSClassRelease(cls);
    JSObjectRef self = JSContextGetGlobalObject(G);
    bool stored_data = JSObjectSetPrivate(self, "root");
    printf("global private %d %s\n", stored_data, (char *)JSObjectGetPrivate(self));
    ev("sum(4, 5)");
    ev("typeof sum");
    ev("stored = 3; stored");
    ev("this.stored + quiet(1)");
    ev("String(this)");
    ev("try { fail() } catch (x) { x }");
    ev("var mine = 1; mine + this.sum(mine)");
    cget("global", self, "stored");
    cget("global", self, "sum");
    JSGlobalContextRelease(G);
    G = saved;
}

int main(void) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    G = JSGlobalContextCreate(NULL);
    static_tests();
    dynamic_tests();
    callable_tests();
    constructor_tests();
    global_tests();
    printf("release\n");
    JSClassRelease(widget);
    JSGlobalContextRelease(G);
    printf("done\n");
    return 0;
}
