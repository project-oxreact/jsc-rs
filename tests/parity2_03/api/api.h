// SPDX-License-Identifier: BSD-3-Clause
// Helpers for the clients which drive each exported C signature. An exception
// slot starts as a marker, so a call which leaves it alone ("-"), clears it
// ("cleared") or sets it can be told apart.
#include "../probe.h"
#include <math.h>
#include <stdint.h>
#include <stdlib.h>

static JSValueRef MARK, X;

static inline void open_context(void) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    G = JSGlobalContextCreate(NULL);
#ifdef PARITY_RETAINED
    // Run the entire client with the original ownership relinquished.
    // The retained context must keep its group and globals alive.
    JSContextGroupRef group = JSContextGroupRetain(JSContextGetGroup(G));
    JSGlobalContextRef retained = JSGlobalContextRetain(G);
    JSGlobalContextRelease(G);
    G = retained;
    if (!G || JSContextGetGroup(G) != group)
        abort();
    JSContextGroupRelease(group);
    JSGarbageCollect(G);
#endif
    MARK = string(G, "marker");
    JSValueProtect(G, MARK);
    X = MARK;
}
static inline void close_context(void) {
#ifdef PARITY_RETAINED
    JSGarbageCollect(G);
    if (strcmp(text(MARK), "marker"))
        abort();
#endif
    JSValueUnprotect(G, MARK);
    JSGlobalContextRelease(G);
}

// The state of the exception slot after a call, which is then reset.
static inline const char *slot(void) {
    static char ring[8][600];
    static int next;
    char *out = ring[next++ & 7];
    if (X == MARK)
        strcpy(out, "-");
    else if (!X)
        strcpy(out, "cleared");
    else
        snprintf(out, sizeof ring[0], "threw %s", text(X));
    X = MARK;
    return out;
}

static inline JSValueRef eval(const char *source) {
    JSValueRef e = NULL, value = run(source, &e);
    if (e)
        printf("eval failed: %s => %s\n", source, text(e));
    return value;
}
static inline JSObjectRef object(const char *source) {
    return (JSObjectRef)eval(source);
}
static inline const char *kind_name(JSType type) {
    static const char *names[] = {"undefined", "null", "boolean", "number", "string",
        "object", "symbol", "bigint"};
    return (unsigned)type < 8 ? names[type] : "?";
}
// Type and text of a value, or "NULL".
static inline const char *describe(JSValueRef value) {
    static char ring[8][600];
    static int next;
    char *out = ring[next++ & 7];
    if (!value)
        return "NULL";
    snprintf(out, sizeof ring[0], "%s %s", kind_name(JSValueGetType(G, value)), text(value));
    return out;
}
static inline void global(const char *name, JSValueRef value) { define(name, value); }
