// SPDX-License-Identifier: BSD-3-Clause
// Public API only. Run one process per library, with all payloads live
// until the last group has been released. Compare pointers only locally.
#include <JavaScriptCore/JavaScript.h>
#include <assert.h>
#include <pthread.h>
#include <stddef.h>
#include <stdio.h>

_Static_assert(offsetof(JSClassDefinition, parentClass) == 16, "pinned Linux class ABI");

static JSClassRef subclass(JSClassRef parent, JSClassAttributes flags)
{
    JSClassDefinition def = kJSClassDefinitionEmpty;
    def.parentClass = parent;
    def.attributes = flags;
    JSClassRef cls = JSClassCreate(&def);
    assert(cls);
    return cls;
}

static void check_default(JSContextRef ctx, JSClassRef cls, JSObjectRef obj, void *data)
{
    assert(obj);
    JSValueProtect(ctx, obj);
    bool matches = JSValueIsObjectOfClass(ctx, obj, cls);
    bool set = JSObjectSetPrivate(obj, data);
    bool empty = !JSObjectGetPrivate(obj);
    printf("default %d %d %d\n", matches, set, empty);
    assert(!matches && !set && empty && !JSObjectSetPrivate(obj, NULL));
    JSValueUnprotect(ctx, obj);
}

struct Worker {
    pthread_mutex_t *lock;
    JSObjectRef object;
    void *data;
};

static void *write_slot(void *arg)
{
    struct Worker *worker = arg;
    // The pinned library reads and writes a plain void* without a VM lock.
    // Serialize C clients' accesses. Rust tests also race slot operations.
    for (int i = 0; i < 8; ++i) {
        assert(!pthread_mutex_lock(worker->lock));
        assert(JSObjectSetPrivate(worker->object, worker->data));
        assert(JSObjectGetPrivate(worker->object) == worker->data);
        assert(!pthread_mutex_unlock(worker->lock));
    }
    return NULL;
}

static void check_threads(JSObjectRef object, void *a, void *b)
{
    pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
    struct Worker workers[] = { { &lock, object, a }, { &lock, object, b } };
    pthread_t threads[2];
    for (int i = 0; i < 2; ++i)
        assert(!pthread_create(&threads[i], NULL, write_slot, &workers[i]));
    for (int i = 0; i < 2; ++i)
        assert(!pthread_join(threads[i], NULL));
    assert(!pthread_mutex_destroy(&lock));
    void *last = JSObjectGetPrivate(object);
    printf("threads %d\n", last == a || last == b);
    assert(last == a || last == b);
}

int main(void)
{
    unsigned char bytes[] = { 1, 2, 3 };
    void *first = &bytes[1];
    void *second = &bytes[2];
    JSContextGroupRef group = JSContextGroupCreate();
    JSGlobalContextRef ctx = JSGlobalContextCreateInGroup(group, NULL);
    JSGlobalContextRef peer = JSGlobalContextCreateInGroup(group, NULL);
    JSGlobalContextRef other = JSGlobalContextCreate(NULL);
    assert(group && ctx && peer && other);

    JSClassRef base = subclass(NULL, 0);
    JSClassRef child = subclass(base, 0);
    JSClassRef unrelated = subclass(NULL, 0);
    JSClassRef manual = subclass(child, kJSClassAttributeNoAutomaticPrototype);
    JSClassRef held = JSClassRetain(child);
    assert(held == child);
    JSClassRelease(child);
    JSObjectRef obj = JSObjectMake(ctx, held, first);
    assert(obj);
    JSValueProtect(ctx, obj);
    JSObjectRef sibling = JSObjectMake(ctx, held, NULL);
    assert(sibling);
    JSValueProtect(ctx, sibling);
    printf("initial %d %d\n", JSObjectGetPrivate(obj) == first, !JSObjectGetPrivate(sibling));
    assert(JSObjectGetPrivate(obj) == first && !JSObjectGetPrivate(sibling));
    assert(JSObjectSetPrivate(obj, second) && JSObjectGetPrivate(obj) == second);
    assert(JSObjectSetPrivate(obj, NULL) && !JSObjectGetPrivate(obj));
    assert(JSObjectSetPrivate(obj, first) && !JSObjectGetPrivate(sibling));
    printf("classes %d %d %d\n", JSValueIsObjectOfClass(ctx, obj, held),
        JSValueIsObjectOfClass(peer, obj, base), JSValueIsObjectOfClass(ctx, obj, unrelated));
    assert(JSValueIsObjectOfClass(ctx, obj, held) && JSValueIsObjectOfClass(peer, obj, base));
    assert(!JSValueIsObjectOfClass(ctx, obj, unrelated));
    assert(!JSValueIsObjectOfClass(ctx, JSValueMakeNull(ctx), held));
    assert(!JSValueIsObjectOfClass(ctx, JSValueMakeNumber(ctx, 13), held));

    JSObjectRef proto = JSValueToObject(ctx, JSObjectGetPrototype(ctx, obj), NULL);
    assert(proto && JSObjectGetPrototype(ctx, sibling) == proto);
    JSObjectRef parent = JSObjectMake(ctx, base, NULL);
    assert(parent && JSObjectGetPrototype(ctx, parent) == JSObjectGetPrototype(ctx, proto));
    void *internal = JSObjectGetPrivate(proto);
    printf("prototype %d %d %d\n", !!internal, JSValueIsObjectOfClass(ctx, proto, held),
        JSValueIsObjectOfClass(ctx, proto, base));
    assert(internal && !JSValueIsObjectOfClass(ctx, proto, held));
    assert(!JSValueIsObjectOfClass(ctx, proto, base));
    assert(JSObjectSetPrivate(proto, second) && JSObjectGetPrivate(proto) == second);
    assert(JSObjectSetPrivate(proto, internal));
    JSObjectRef leaf = JSObjectMake(ctx, manual, NULL);
    assert(leaf && JSValueIsObjectOfClass(ctx, leaf, manual));
    assert(JSValueIsObjectOfClass(ctx, leaf, held) && JSValueIsObjectOfClass(ctx, leaf, base));
    assert(JSObjectSetPrivate(leaf, first) && JSObjectGetPrivate(leaf) == first);
    JSObjectRef ordinary = JSObjectMake(ctx, NULL, first);
    assert(ordinary);
    JSObjectSetPrototype(ctx, ordinary, obj);
    check_default(ctx, held, ordinary, first);
    check_default(ctx, held, JSObjectMakeArray(ctx, 0, NULL, NULL), first);
    check_default(ctx, held, JSValueToObject(ctx, JSValueMakeBoolean(ctx, true), NULL), first);
    JSObjectSetPrototype(ctx, obj, JSValueMakeNull(ctx));
    assert(JSValueIsObjectOfClass(peer, obj, held) && JSValueIsObjectOfClass(peer, obj, base));
    assert(JSObjectGetPrivate(obj) == first);

    JSObjectRef foreign = JSObjectMake(other, held, second);
    assert(foreign);
    JSValueProtect(other, foreign);
    assert(JSValueIsObjectOfClass(other, foreign, held));
#ifdef RUST_SUBSET
    // Cross-VM value use and invalid tokens are never sent to native JSC.
    assert(!JSValueIsObjectOfClass(ctx, foreign, held));
    assert(!JSValueIsObjectOfClass(other, obj, held));
    assert(!JSValueIsObjectOfClass(NULL, obj, held));
    assert(!JSValueIsObjectOfClass(ctx, obj, NULL));
#endif
    JSValueUnprotect(ctx, sibling);
    JSClassRelease(manual);
    JSClassRelease(unrelated);
    JSClassRelease(base);
    JSGlobalContextRelease(ctx);
    assert(JSValueIsObjectOfClass(peer, obj, held));
    check_threads(obj, first, second);
    assert(JSObjectSetPrivate(obj, first));
    JSGlobalContextRelease(peer);
    // The explicit group reference and protection keep obj live.
    assert(JSObjectGetPrivate(obj) == first);
    peer = JSGlobalContextCreateInGroup(group, NULL);
    assert(peer && JSValueIsObjectOfClass(peer, obj, held));
    JSClassRelease(held);
    assert(JSObjectSetPrivate(obj, second));
    printf("lifetime %d %d\n", JSObjectGetPrivate(obj) == second,
        JSObjectGetPrivate(foreign) == second);
    JSValueUnprotect(peer, obj);
    JSGlobalContextRelease(peer);
    JSContextGroupRelease(group);
    assert(JSObjectGetPrivate(foreign) == second);
    JSValueUnprotect(other, foreign);
    JSGlobalContextRelease(other);
    assert(bytes[0] == 1 && bytes[1] == 2 && bytes[2] == 3);
    return ferror(stdout) ? 1 : 0;
}
