// SPDX-License-Identifier: BSD-3-Clause
// Class chains: prototypes, descriptors, static values and static functions.
#include "probe.h"

static JSValueRef value(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    return string(c, utf8(n));
}
static double written;
static bool setter(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef v, JSValueRef *e) {
    written = JSValueToNumber(c, v, e);
    printf("  set %s=%g\n", utf8(n), written);
    return true;
}
static bool decline(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef v, JSValueRef *e) {
    printf("  decline %s\n", utf8(n));
    return false;
}
static JSValueRef f_base(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t argc,
                         const JSValueRef argv[], JSValueRef *e) {
    return string(c, "base");
}
static JSValueRef f_derived(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t argc,
                            const JSValueRef argv[], JSValueRef *e) {
    return string(c, "derived");
}

static const JSStaticValue base_values[] = {
    {"both", value, setter, 0},
    {"baseOnly", value, setter, 0},
    {"baseSealed", value, NULL, kJSPropertyAttributeReadOnly | kJSPropertyAttributeDontDelete},
    {0, 0, 0, 0}};
static const JSStaticValue derived_values[] = {
    {"both", value, decline, 0},
    {"ro", value, setter, kJSPropertyAttributeReadOnly},
    {"noenum", value, setter, kJSPropertyAttributeDontEnum},
    {"nodelete", value, setter, kJSPropertyAttributeDontDelete},
    {"getless", NULL, setter, 0},
    {"setless", value, NULL, 0},
    {0, 0, 0, 0}};
static const JSStaticFunction base_functions[] = {
    {"shadowed", f_base, 0},
    {"inheritedFn", f_base, 0},
    {0, 0, 0}};
static const JSStaticFunction derived_functions[] = {
    {"shadowed", f_derived, 0},
    {"plain", f_derived, 0},
    {"locked", f_derived, kJSPropertyAttributeReadOnly},
    {"quiet", f_derived, kJSPropertyAttributeDontEnum},
    {"stays", f_derived, kJSPropertyAttributeDontDelete},
    {"all", f_derived,
     kJSPropertyAttributeReadOnly | kJSPropertyAttributeDontEnum | kJSPropertyAttributeDontDelete},
    {"unread", f_derived, kJSPropertyAttributeReadOnly},
    {0, 0, 0}};

static JSClassRef base_class, derived_class;

static void setup(JSClassAttributes base_attributes, JSClassAttributes derived_attributes) {
    JSClassDefinition b = kJSClassDefinitionEmpty;
    b.className = "Base";
    b.attributes = base_attributes;
    b.staticValues = base_values;
    b.staticFunctions = base_functions;
    base_class = JSClassCreate(&b);
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.className = "Derived";
    d.attributes = derived_attributes;
    d.parentClass = base_class;
    d.staticValues = derived_values;
    d.staticFunctions = derived_functions;
    derived_class = JSClassCreate(&d);
    G = JSGlobalContextCreate(NULL);
    define("o", JSObjectMake(G, derived_class, NULL));
    define("b", JSObjectMake(G, base_class, NULL));
    define("o2", JSObjectMake(G, derived_class, NULL));
    ev("var P = Object.getPrototypeOf(o); var Q = P && Object.getPrototypeOf(P); 'ok'");
    ev("function d(t, k) { var x = Object.getOwnPropertyDescriptor(t, k); return x ? [typeof x.value, x.writable, x.enumerable, x.configurable].join() : 'none'; } 'ok'");
    ev("function names(t) { return Object.getOwnPropertyNames(t).sort().join(); } 'ok'");
    ev("function all(t) { var r = []; for (var k in t) r.push(k); return r.sort().join(); } 'ok'");
}

static void teardown(void) {
    JSGlobalContextRelease(G);
    JSClassRelease(derived_class);
    JSClassRelease(base_class);
}

static void chain(JSClassAttributes base_attributes, JSClassAttributes derived_attributes) {
    printf("== chain, base attributes %u, derived attributes %u\n", base_attributes,
           derived_attributes);
    setup(base_attributes, derived_attributes);
    static const char *const shape[] = {
        "Object.prototype.toString.call(o)",
        "Object.prototype.toString.call(P)",
        "Object.prototype.toString.call(Q)",
        "P === Object.prototype",
        "Q === Object.prototype",
        "Q === null",
        "Object.getPrototypeOf(b) === Q",
        "Object.getPrototypeOf(o2) === P",
        "names(o)",
        "names(P)",
        "Object.keys(o).sort().join()",
        "Object.keys(P).sort().join()",
        "all(o)",
        "o instanceof Object",
        "o.both",
        "o.baseOnly",
        "o.getless",
        "o.setless",
        "o.shadowed()",
        "o.inheritedFn && o.inheritedFn()",
        "'inheritedFn' in o",
        "'ro' in o",
        "o.hasOwnProperty('ro')",
        "o.hasOwnProperty('plain')",
        "o.hasOwnProperty('both')",
        "o.propertyIsEnumerable('setless')",
    };
    for (size_t i = 0; i < sizeof shape / sizeof *shape; i++)
        ev(shape[i]);
    static const char *const keys[] = {"both", "baseOnly", "baseSealed", "ro", "noenum",
                                       "nodelete", "getless", "setless", "shadowed",
                                       "inheritedFn", "plain", "locked", "quiet", "stays", "all"};
    for (size_t i = 0; i < sizeof keys / sizeof *keys; i++) {
        char source[256];
        snprintf(source, sizeof source, "'%s: o=' + d(o, '%s') + ' P=' + (P ? d(P, '%s') : '-')",
                 keys[i], keys[i], keys[i]);
        ev(source);
        snprintf(source, sizeof source, "'%s again: o=' + d(o, '%s') + ' P=' + (P ? d(P, '%s') : '-')",
                 keys[i], keys[i], keys[i]);
        ev(source);
    }
    teardown();
}

// One write and one deletion per attribute combination, on fresh objects, so
// that nothing has read the property first.
static void writes(JSClassAttributes derived_attributes, int read_first) {
    printf("== writes and deletions, derived attributes %u, read first %d\n", derived_attributes,
           read_first);
    static const char *const keys[] = {"both", "baseOnly", "baseSealed", "ro", "noenum",
                                       "getless", "setless", "shadowed", "inheritedFn",
                                       "plain", "locked", "quiet", "stays", "all"};
    for (size_t i = 0; i < sizeof keys / sizeof *keys; i++) {
        setup(kJSClassAttributeNone, derived_attributes);
        define("k", string(G, keys[i]));
        printf("-- %s\n", keys[i]);
        if (read_first)
            ev("typeof o[k]");
        ev("o[k] = 5; typeof o[k]");
        ev("d(o, k) + ' / ' + (P ? d(P, k) : '-')");
        ev("typeof o2[k]");
        ev("delete o[k]");
        ev("typeof o[k]");
        ev("delete o2[k]");
        ev("P ? delete P[k] : '-'");
        ev("typeof o2[k]");
        ev("'use strict'; o2[k] = 6; typeof o2[k]");
        ev("var c = Object.create(o2); c[k] = 7; typeof c[k] + ' ' + c.hasOwnProperty(k)");
        teardown();
    }
}

static void prototypes(void) {
    puts("== direct writes to a prototype, and replaced prototypes");
    setup(kJSClassAttributeNone, kJSClassAttributeNone);
    ev("P.unread = 1; typeof o.unread");
    ev("P.locked = 1; typeof o.locked");
    ev("P.plain = 1; typeof o.plain");
    ev("delete P.quiet");
    ev("typeof P.quiet");
    ev("delete P.stays");
    ev("Object.defineProperty(P, 'all', {value: 3}); typeof o.all");
    ev("Object.setPrototypeOf(o2, null); typeof o2.plain + ' ' + typeof o2.both");
    ev("Object.setPrototypeOf(o2, P); o2.shadowed()");
    ev("o2.shadowed === o.shadowed");
    ev("o.both === o2.both");
    teardown();
}

static void integrity(JSClassAttributes derived_attributes) {
    printf("== integrity levels, derived attributes %u\n", derived_attributes);
    static const char *const operations[] = {"Object.preventExtensions", "Object.seal",
                                             "Object.freeze"};
    for (size_t i = 0; i < 3; i++) {
        setup(kJSClassAttributeNone, derived_attributes);
        define("op", string(G, operations[i]));
        ev("var t = eval(op); t(o) === o");
        ev("Object.isExtensible(o) + ' ' + Object.isSealed(o) + ' ' + Object.isFrozen(o)");
        ev("o.hasOwnProperty('ro') + ' ' + o.ro + ' ' + o.both");
        ev("names(o)");
        ev("o.added = 1; o.added");
        ev("o.both = 8; o.both");
        ev("delete o.both");
        ev("d(o, 'ro')");
        teardown();
    }
}

int main(void) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    chain(kJSClassAttributeNone, kJSClassAttributeNone);
    chain(kJSClassAttributeNone, kJSClassAttributeNoAutomaticPrototype);
    chain(kJSClassAttributeNoAutomaticPrototype, kJSClassAttributeNone);
    writes(kJSClassAttributeNone, 0);
    writes(kJSClassAttributeNone, 1);
    writes(kJSClassAttributeNoAutomaticPrototype, 0);
    writes(kJSClassAttributeNoAutomaticPrototype, 1);
    prototypes();
    integrity(kJSClassAttributeNone);
    integrity(kJSClassAttributeNoAutomaticPrototype);
    puts("done");
    return 0;
}
