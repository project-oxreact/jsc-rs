// SPDX-License-Identifier: BSD-3-Clause
#include <JavaScriptCore/JavaScript.h>
#include <JavaScriptCore/JSContextRefPrivate.h>
#include <assert.h>
#include <stdio.h>
#include <string.h>

static void describe_context(const char *step, JSGlobalContextRef ctx)
{
    bool inspectable = JSGlobalContextIsInspectable(ctx);
    bool legacy = JSGlobalContextGetRemoteInspectionEnabled(ctx);
    assert(!inspectable && !legacy);
    printf("context %s inspectable=%d legacy=%d name=", step, inspectable, legacy);
    JSStringRef name = JSGlobalContextCopyName(ctx);
    if (!name) {
        puts("null");
        return;
    }
    size_t length = JSStringGetLength(name);
    assert(length <= 8);
    printf("%zu/", length);
    const JSChar *units = JSStringGetCharactersPtr(name);
    for (size_t i = 0; i < length; ++i)
        printf("%04x", (unsigned)units[i]);
    putchar('\n');
    JSStringRelease(name);
}

void compare_contexts(void)
{
    JSContextGroupRef group = JSContextGroupCreate();
    JSGlobalContextRef first = JSGlobalContextCreateInGroup(group, NULL);
    JSGlobalContextRef peer = JSGlobalContextCreateInGroup(group, NULL);
    JSContextGroupRelease(group);
    JSGlobalContextRef other = JSGlobalContextCreate(NULL);
    assert(first && peer && other);
    assert(JSContextGetGroup(first) == JSContextGetGroup(peer));
    assert(JSContextGetGroup(first) != JSContextGetGroup(other));
    describe_context("initial", first);

    const JSChar raw[] = { 'A', 0, 0xd800, 'B', 0xdfff, 0xd83d, 0xde00 };
    JSStringRef input = JSStringCreateWithCharacters(raw, sizeof raw / sizeof *raw);
    JSGlobalContextSetName(first, input);
    JSStringRelease(input);
    JSGlobalContextRef held = JSGlobalContextRetain(JSContextGetGlobalContext(first));
    JSGlobalContextRelease(first);
    JSStringRef saved = JSGlobalContextCopyName(held);
    JSStringRef another = JSGlobalContextCopyName(held);
    assert(saved && another && saved != another && JSStringIsEqual(saved, another));
    JSStringRelease(another);
    JSGlobalContextSetInspectable(held, true);
    describe_context("enable-request", held);
    describe_context("peer-initial", peer);
    describe_context("other-initial", other);

    input = JSStringCreateWithUTF8CString("peer");
    JSGlobalContextSetName(peer, input);
    JSStringRelease(input);
    JSGlobalContextSetName(other, saved);
    JSGlobalContextSetRemoteInspectionEnabled(peer, true);
    describe_context("legacy-enable-request", peer);
    JSGlobalContextSetInspectable(held, false);
    input = JSStringCreateWithUTF8CString("");
    JSGlobalContextSetName(held, input);
    JSStringRelease(input);
    describe_context("empty", held);
    JSStringRef empty = JSGlobalContextCopyName(held);
    assert(empty && !JSStringGetLength(empty));
    JSGlobalContextSetName(held, NULL);
    describe_context("cleared", held);
    JSGlobalContextRelease(held);

#ifdef RUST_SUBSET
    // Rust rejects retired and wrong-kind tokens without dereferencing them.
    JSGlobalContextSetName(held, saved);
    assert(!JSGlobalContextCopyName(held));
    JSGlobalContextSetName((JSGlobalContextRef)group, saved);
    assert(!JSGlobalContextCopyName((JSGlobalContextRef)group));
    JSGlobalContextSetName(NULL, saved);
    assert(!JSGlobalContextCopyName(NULL));
#endif

    JSGlobalContextSetRemoteInspectionEnabled(peer, false);
    describe_context("peer-survives", peer);
    input = JSStringCreateWithUTF8CString("\xff");
    assert(input);
    JSGlobalContextSetName(peer, input);
    JSStringRelease(input);
    describe_context("null-string", peer);
    JSGlobalContextRelease(peer);
    describe_context("other-survives", other);
    JSGlobalContextRelease(other);

    // Each copy survives replacement, other copies being released and group teardown.
    assert(JSStringIsEqualToUTF8CString(empty, ""));
    JSStringRelease(empty);
    assert(JSStringGetLength(saved) == sizeof raw / sizeof *raw);
    assert(!memcmp(JSStringGetCharactersPtr(saved), raw, sizeof raw));
    JSStringRelease(saved);
}
