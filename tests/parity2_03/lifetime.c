// SPDX-License-Identifier: BSD-3-Clause
// Protection, and initialize and finalize order. The reference collects when
// it likes, so only what a release of the whole group decides is printed
// about finalization, sorted where heap order would otherwise show.
#include "probe.h"

static int count_base, count_derived, logging;

static void initialize_base(JSContextRef c, JSObjectRef o) {
    if (logging)
        printf("initialize base %s\n", (const char *)JSObjectGetPrivate(o));
}
static void initialize_derived(JSContextRef c, JSObjectRef o) {
    if (logging)
        printf("initialize derived %s\n", (const char *)JSObjectGetPrivate(o));
}
// One letter per callback, in the slot of the object's name, keeps the order
// within an object apart from the order between objects.
static char order[8][4];
static void record(JSObjectRef o, char what) {
    const char *name = JSObjectGetPrivate(o);
    if (!name)
        return;
    size_t slot = (size_t)(name[0] - 'a');
    size_t used = strlen(order[slot]);
    if (used + 1 < sizeof order[slot])
        order[slot][used] = what;
}
static void finalize_base(JSObjectRef o) {
    count_base++;
    record(o, 'B');
}
static void finalize_derived(JSObjectRef o) {
    count_derived++;
    record(o, 'D');
}
static void report(const char *when) {
    printf("%s: base=%d derived=%d order=", when, count_base, count_derived);
    for (size_t i = 0; i < 8; i++)
        printf("%s%s", i ? "," : "", order[i]);
    puts("");
}
static void reset(void) {
    count_base = count_derived = 0;
    memset(order, 0, sizeof order);
}

int main(void) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    JSClassDefinition base = kJSClassDefinitionEmpty;
    base.className = "Base";
    base.initialize = initialize_base;
    base.finalize = finalize_base;
    JSClassRef base_class = JSClassCreate(&base);
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.className = "Derived";
    d.parentClass = base_class;
    d.initialize = initialize_derived;
    d.finalize = finalize_derived;
    JSClassRef derived = JSClassCreate(&d);
    static char *const names[] = {"a", "b", "c", "d"};

    puts("== one context");
    G = JSGlobalContextCreate(NULL);
    logging = 1;
    JSObjectRef held = JSObjectMake(G, derived, names[0]);
    logging = 0;
    JSValueProtect(G, held);
    JSValueProtect(G, held);
    define("kept", JSObjectMake(G, derived, names[1]));
    JSObjectRef counted = JSObjectMake(G, derived, names[2]);
    JSValueProtect(G, counted);
    for (int i = 0; i < 3; i++)
        JSGarbageCollect(G);
    ev("String(kept)");
    flag("protected keeps class", JSValueIsObjectOfClass(G, held, derived));
    flag("protected keeps data", JSObjectGetPrivate(held) == names[0]);
    printf("protected not finalized=%d\n", order[0][0] == 0 && order[2][0] == 0);
    printf("script-held not finalized=%d\n", order[1][0] == 0);
    JSValueUnprotect(G, held);
    JSGarbageCollect(G);
    flag("still protected once", JSObjectGetPrivate(held) == names[0]);
    define("back", held);
    ev("back instanceof Object");
    // Protection of values which are not cells.
    JSValueRef n = JSValueMakeNumber(G, 5), u = JSValueMakeUndefined(G), s = string(G, "text");
    JSValueProtect(G, n);
    JSValueProtect(G, u);
    JSValueProtect(G, s);
    JSValueProtect(G, NULL);
    JSGarbageCollect(G);
    show("protected number", n, NULL);
    show("protected string", s, NULL);
    JSValueUnprotect(G, n);
    JSValueUnprotect(G, u);
    JSValueUnprotect(G, s);
    JSValueUnprotect(G, NULL);
    // Protected objects are finalized when the group goes.
    reset();
    JSGlobalContextRelease(G);
    report("released");

    puts("== retain and release");
    reset();
    G = JSGlobalContextCreate(NULL);
    define("kept", JSObjectMake(G, derived, names[0]));
    JSGlobalContextRetain(G);
    JSGlobalContextRelease(G);
    report("one of two references released");
    ev("String(kept)");
    JSGlobalContextRelease(G);
    report("released");

    puts("== group");
    reset();
    JSContextGroupRef group = JSContextGroupCreate();
    JSGlobalContextRef a = JSGlobalContextCreateInGroup(group, NULL);
    JSGlobalContextRef b = JSGlobalContextCreateInGroup(group, NULL);
    G = a;
    JSObjectRef first = JSObjectMake(a, derived, names[0]);
    JSValueProtect(a, first);
    define("kept", JSObjectMake(a, derived, names[1]));
    G = b;
    define("kept", JSObjectMake(b, derived, names[2]));
    JSGlobalContextRelease(a);
    flag("protected survives its context", JSObjectGetPrivate(first) == names[0]);
    flag("class survives its context", JSValueIsObjectOfClass(b, first, base_class));
    JSValueUnprotect(b, first);
    JSGlobalContextRelease(b);
    JSContextGroupRelease(group);
    report("group released");

    puts("== class released before its instances");
    reset();
    JSClassDefinition once = kJSClassDefinitionEmpty;
    once.finalize = finalize_derived;
    once.parentClass = base_class;
    JSClassRef temporary = JSClassCreate(&once);
    G = JSGlobalContextCreate(NULL);
    define("kept", JSObjectMake(G, temporary, names[3]));
    JSClassRelease(temporary);
    JSClassRelease(derived);
    JSClassRelease(base_class);
    JSGarbageCollect(G);
    ev("String(kept)");
    JSGlobalContextRelease(G);
    report("released");
    return 0;
}
