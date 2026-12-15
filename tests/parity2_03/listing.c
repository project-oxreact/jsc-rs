// SPDX-License-Identifier: BSD-3-Clause
// The order and reach of name listings over static members, directly and
// through proxies, and after writes.
#include "probe.h"
static JSValueRef method(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t n,
    const JSValueRef a[], JSValueRef *e) { return number(c, 42); }
static JSValueRef value(JSContextRef c, JSObjectRef o, JSStringRef n, JSValueRef *e) {
    printf("  [value get]\n"); return number(c, 41); }
static void names(const char *label, JSObjectRef object) {
    JSPropertyNameArrayRef all = JSObjectCopyPropertyNames(G, object);
    printf("%s:", label);
    for (size_t i = 0; i < JSPropertyNameArrayGetCount(all); i++)
        printf(" %s", utf8(JSPropertyNameArrayGetNameAtIndex(all, i)));
    printf("\n");
    JSPropertyNameArrayRelease(all);
}
static const char *setup = "var log=[]; function fi(x) { var r = []; for (var n in x) r.push(n); return r.join() } var h = {getOwnPropertyDescriptor(t, k) { log.push('g:' + k); return Reflect.getOwnPropertyDescriptor(t, k) }};";
int main(void) {
    static JSStaticFunction own[] = {{"f1", method, 0}, {"f2", method, kJSPropertyAttributeDontEnum},
        {"f3", method, kJSPropertyAttributeReadOnly}, {"f4", method, 0}, {0, 0, 0}};
    static JSStaticValue vals[] = {{"v1", value, NULL, 0}, {"v2", value, NULL, kJSPropertyAttributeDontEnum}, {0, 0, 0, 0}};
    static const char *cases[] = {
        "Object.getOwnPropertyNames(o).join()",
        "Object.keys(o).join()", "fi(o)",
        "var p = new Proxy(o, {}); [Object.keys(p).join(), Object.keys(p).join()].join('|')",
        "var p = new Proxy(o, {}); [fi(p), fi(p), Object.keys(p).join()].join('|')",
        "o.f1; o.f2; var p = new Proxy(o, {}); [Object.keys(p).join(), fi(p), Object.keys(p).join()].join('|')",
        "var p = new Proxy(o, {}); [Object.getOwnPropertyNames(p).join(), Object.keys(p).join()].join('|')",
        "var p = new Proxy(o, {}); [Object.getOwnPropertyDescriptor(p, 'f1') && 1, Object.keys(p).join()].join('|')",
        "var p = new Proxy(o, {}); [Object.getOwnPropertyNames(p).join(), p.hasOwnProperty('f1'), Object.keys(p).join()].join('|')",
        "var p = new Proxy(o, {}); [Object.values(p).length, Object.entries(p).join(), Object.keys(Object.assign({}, p)).join(), Object.keys({...p}).join(), JSON.stringify(p), Object.keys(p).join()].join('|')",
        "var p = new Proxy(o, {}); [fi(Object.create(p)), Object.keys(p).join()].join('|')",
        "var p = new Proxy(o, h); [fi(p), log.join(), Object.keys(p).join()].join('|')",
        "var p = new Proxy(o, {ownKeys(t) { return Reflect.ownKeys(t) }}); [fi(p), Object.keys(p).join()].join('|')",
        "var p = new Proxy(new Proxy(o, {}), {}); [Object.keys(p).join(), Object.keys(p).join(), fi(p)].join('|')",
        "var p = new Proxy(o, {}); [Reflect.ownKeys(p).join(), Object.keys(p).join()].join('|')",
        "o.f2 = 5; [Object.keys(o).join(), Object.getOwnPropertyNames(o).join(), fi(o), JSON.stringify(o)].join('|')",
        "o.f1 = 5; o.f3 = 6; [Object.keys(o).join(), Object.getOwnPropertyNames(o).join(), fi(o), o.f3 === 6].join('|')",
        "o.zz = 1; o.f4; o.f2 = 5; o.f1; [Object.keys(o).join(), Object.getOwnPropertyNames(o).join(), fi(o)].join('|')",
        "o.f2 = 5; var p = new Proxy(o, {}); [fi(p), Object.keys(p).join(), Reflect.ownKeys(p).join()].join('|')",
        "var p = new Proxy(o, Object.create(null)); [Object.keys(p).join(), Object.keys(p).join()].join('|')",
        "var g = {}, p = new Proxy(o, g); var a = Object.keys(p).join(); g.other = 1; [a, Object.keys(p).join(), Object.keys(p).join()].join('|')",
        "var p = new Proxy(o, {}); var a = Object.keys(p).join(), b = Object.keys(p).join(); Object.prototype.zz = 1; [a, b, Object.keys(p).join(), Object.keys(p).join()].join('|')",
        "o.f2 = 5; var r = Object.assign({}, o); [Object.keys(r).join(), Object.keys({...o}).join(), Object.entries(o).map(e => e[0]).join(), Object.values(o).length].join('|')",
    };
    // Kind 2 holds the functions on an automatic prototype.
    for (int kind = 0; kind < 3; kind++) {
        JSClassDefinition d = kJSClassDefinitionEmpty;
        d.staticFunctions = own;
        d.staticValues = kind == 1 ? vals : NULL;
        d.attributes = kind == 2 ? 0 : kJSClassAttributeNoAutomaticPrototype;
        JSClassRef cls = JSClassCreate(&d);
        for (unsigned i = 0; i < sizeof cases / sizeof *cases; i++) {
            G = JSGlobalContextCreate(NULL);
            define("o", JSObjectMake(G, cls, NULL));
            run(setup, NULL);
            if (kind == 2)
                run("o = Object.getPrototypeOf(o)", NULL);
            printf("k%d %u: ", kind, i);
            ev(cases[i]);
            JSGlobalContextRelease(G);
        }
        static const char *writes[] = {"0", "o.f2 = 5", "o.zz = 1; o.f2 = 5",
            "o.zz = 1; o.f1; o.f2; o.f3", "o.zz = 1; Object.defineProperty(o, 'f2', {enumerable: true})",
            "Object.freeze(o)"};
        for (unsigned i = 0; i < sizeof writes / sizeof *writes; i++) {
            for (int read_first = 0; read_first < 2; read_first++) {
                G = JSGlobalContextCreate(NULL);
                JSObjectRef object = JSObjectMake(G, cls, NULL);
                if (kind == 2)
                    object = JSValueToObject(G, JSObjectGetPrototype(G, object), NULL);
                define("o", object);
                run(setup, NULL);
                if (read_first)
                    run("o.f2", NULL);
                run(writes[i], NULL);
                printf("k%d w%u r%d: ", kind, i, read_first);
                ev("[Object.keys(o).join(), Object.getOwnPropertyNames(o).join(), fi(o), "
                   "Reflect.ownKeys(o).filter(k => typeof k === 'string').join()].join('|')");
                names("copied", object);
                JSGlobalContextRelease(G);
            }
        }
        JSClassRelease(cls);
    }
    return 0;
}
