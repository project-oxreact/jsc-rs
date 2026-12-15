// SPDX-License-Identifier: BSD-3-Clause
// Run as a separate client. No handles are dereferenced after their last release.
#include "probe.h"
#include <assert.h>
#include <stdlib.h>

static JSValueRef execute(JSGlobalContextRef ctx, const char *program) {
    JSStringRef source = str(program);
    JSValueRef exception = NULL;
    JSValueRef result = JSEvaluateScript(ctx, source, NULL, NULL, 1, &exception);
    JSStringRelease(source);
    assert(result && !exception);
    return result;
}

static void check_peer(void) {
    JSContextGroupRef group = JSContextGroupCreate();
    JSGlobalContextRef owner = JSGlobalContextCreateInGroup(group, NULL);
    JSGlobalContextRef user = JSGlobalContextCreateInGroup(group, NULL);
    JSContextGroupRelease(group);
    JSObjectRef global = JSContextGetGlobalObject(user);
    JSStringRef peer = str("peer");
    JSValueRef value = execute(owner, "({n:3, read(){return this.n}, child:{x:7}})");
    JSValueProtect(owner, value);
    JSObjectSetProperty(user, global, peer, value, 0, NULL);
    JSValueUnprotect(owner, value);
    JSGarbageCollect(user);
    JSGarbageCollect(owner);
    assert(execute(user, "peer") == value);
    printf("peer %s\n", text_in(user, execute(user,
        "peer.n=9; [peer.read(),peer.child.x,peer instanceof Object].join()")));
    JSStringRef n = str("n");
    printf("write %s\n", text_in(owner, JSObjectGetProperty(owner, (JSObjectRef)value, n, NULL)));
    JSStringRelease(n);
    JSGlobalContextRelease(owner);
    JSGarbageCollect(user);
    printf("released %s\n", text_in(user, execute(user, "peer.read()")));
    execute(user, "peer=null");
    assert(JSValueIsNull(user, JSObjectGetProperty(user, global, peer, NULL)));
    JSStringRelease(peer);
    JSGlobalContextRelease(user);
}

static void check_string(void) {
    const size_t count = 100000;
    JSChar *units = calloc(count, sizeof *units);
    assert(units);
    units[count-1] = 0xd800;
    JSStringRef s = JSStringCreateWithCharacters(units, count);
    free(units);
    JSGlobalContextRef ctx = JSGlobalContextCreate(NULL);
    JSValueRef v = JSValueMakeString(ctx, s);
    JSStringRelease(s);
    JSObjectRef box = JSValueToObject(ctx, v, NULL);
    assert(box);
    JSValueProtect(ctx, box);
    JSGarbageCollect(ctx);
    JSPropertyNameArrayRef names = JSObjectCopyPropertyNames(ctx, box);
    assert(names && JSPropertyNameArrayGetCount(names) == count);
    JSStringRef last = JSStringRetain(JSPropertyNameArrayGetNameAtIndex(names, count - 1));
    JSPropertyNameArrayRelease(names);
    JSValueRef unit = JSObjectGetProperty(ctx, box, last, NULL);
    JSStringRelease(last);
    JSStringRef text = JSValueToStringCopy(ctx, unit, NULL);
    assert(text && JSStringGetLength(text) == 1);
    printf("last %04x\n", JSStringGetCharactersPtr(text)[0]);
    JSStringRelease(text);
    assert(JSValueIsUndefined(ctx, JSObjectGetPropertyAtIndex(ctx, box, count, NULL)));
    JSValueUnprotect(ctx, box);
    JSGlobalContextRelease(ctx);
}

int main(void) {
    check_peer();
    check_string();
    return 0;
}
