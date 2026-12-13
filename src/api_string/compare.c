// SPDX-License-Identifier: BSD-3-Clause
// Compile once per library. Never pass handles between implementations.
#include <JavaScriptCore/JavaScript.h>
#include <JavaScriptCore/JSScriptRefPrivate.h>
#include <JavaScriptCore/JSStringRefPrivate.h>
#include <assert.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

_Static_assert(sizeof(JSChar) == 2 && sizeof(size_t) == 8, "Linux x86-64 ABI");

static void inspect(JSStringRef s)
{
    assert(s);
    const JSChar *p = JSStringGetCharactersPtr(s);
    JSStringRef held = JSStringRetain(s);
    assert(held == s);
    JSStringRelease(s);
    size_t n = JSStringGetLength(held);
    assert(p == JSStringGetCharactersPtr(held));
    assert(!n || p);
    JSStringRef copy = JSStringCreateWithCharacters(p, n);
    assert(JSStringIsEqual(held, copy));
    assert(!JSStringIsEqual(NULL, held));
    assert(!JSStringGetUTF8CString(held, NULL, 0));
    JSStringRelease(copy);

    size_t max = JSStringGetMaximumUTF8CStringSize(held);
    printf("%zu %zu %d %d %d ", n, max, p != NULL,
        JSStringIsEqualToUTF8CString(held, ""), JSStringIsEqualToUTF8CString(held, "\xff"));
    for (size_t i = 0; i < n; ++i)
        printf("%04x", (unsigned)p[i]);

    unsigned char bytes[512];
    assert(max + 3 <= sizeof bytes);
    for (size_t size = 0; size <= max + 1; ++size) {
        if (max > 32 && size > 6 && size + 3 < max && size != max / 2)
            continue;
        memset(bytes, 0xa5, sizeof bytes);
        char *buffer = (char *)&bytes[1];
        size_t written = JSStringGetUTF8CString(held, buffer, size);
        assert(written <= size);
        assert(!size || (written && buffer[written - 1] == 0));
        assert(bytes[0] == 0xa5 && bytes[size + 1] == 0xa5);
        printf(" %zu:", written);
        for (size_t i = 0; i < written; ++i)
            printf("%02x", bytes[i + 1]);
        if (written)
            printf("=%d", JSStringIsEqualToUTF8CString(held, buffer));
    }
    putchar('\n');
    assert(JSStringGetCharactersPtr(held) == p);
    JSStringRelease(held);
}

// The caller keeps the entire range immutable and alive through inspect's
// final release. No read relies on a terminator or extends past the range.
static void inspect_borrowed(const JSChar *data, size_t length)
{
    JSStringRef view = JSStringCreateWithCharactersNoCopy(data, length);
    assert(view && JSStringGetLength(view) == length);
    const JSChar *p = JSStringGetCharactersPtr(view);
    assert(p && (!length || p == data));
    JSStringRef held = JSStringRetain(view);
    assert(held == view);
    JSStringRelease(view);
    assert(JSStringGetCharactersPtr(held) == p);

    JSStringRef copy = JSStringCreateWithCharacters(p, length);
    assert(copy && JSStringIsEqual(copy, held) && JSStringIsEqual(held, copy));
    if (length)
        assert(JSStringGetCharactersPtr(copy) != data);
    else
        assert(JSStringIsEqualToUTF8CString(held, ""));
    JSStringRelease(copy);
    inspect(held);
}

struct reader {
    JSStringRef string;
    const JSChar *data;
};

static void *read_borrowed(void *argument)
{
    const struct reader *reader = argument;
    JSStringRef held = JSStringRetain(reader->string);
    assert(held == reader->string);
    JSStringRelease(reader->string);
    assert(JSStringGetCharactersPtr(held) == reader->data);
    assert(JSStringIsEqualToUTF8CString(held, "a\xce\xbb"));
    char bytes[4];
    assert(JSStringGetUTF8CString(held, bytes, sizeof bytes) == sizeof bytes);
    assert(!memcmp(bytes, "a\xce\xbb", sizeof bytes));
    JSStringRelease(held);
    return NULL;
}

static void check_readers(void)
{
    const JSChar data[] = { 'a', 0x03bb };
    JSStringRef string = JSStringCreateWithCharactersNoCopy(data, 2);
    assert(string);
    // Each worker owns one retain. The shared descriptor and input remain
    // in this stack frame until both workers have finished their releases.
    struct reader reader = { string, data };
    pthread_t threads[2];
    for (size_t i = 0; i < 2; ++i) {
        assert(JSStringRetain(string) == string);
        assert(!pthread_create(&threads[i], NULL, read_borrowed, &reader));
    }
    JSStringRelease(string);
    for (size_t i = 0; i < 2; ++i)
        assert(!pthread_join(threads[i], NULL));
}

static void check_snapshot(JSStringRef snapshot, const JSChar *input, size_t length)
{
    assert(snapshot && JSStringGetLength(snapshot) == length);
    const JSChar *p = JSStringGetCharactersPtr(snapshot);
    assert(p && !memcmp(p, input, length * sizeof *input));
#ifdef RUST_SUBSET
    // Native isolatedCopy can share external storage. Rust snapshots own
    // their code units independently of the caller and the no-copy handle.
    assert(p != input);
#endif
}

static void check_snapshots(void)
{
    // Native derived strings can still reference input after JSStringRelease.
    // Keep it immutable for the entire process, including context teardown.
    static const JSChar input[] = { 39, 0x03bb, 39 };
    JSGlobalContextRef ctx = JSGlobalContextCreate(NULL);
    assert(ctx);
    JSStringRef view = JSStringCreateWithCharactersNoCopy(input, 3);
    assert(view && JSStringGetCharactersPtr(view) == input);
    JSValueRef value = JSValueMakeString(ctx, view);
    assert(value && JSValueIsString(ctx, value));
    JSValueProtect(ctx, value);
    JSGlobalContextSetName(ctx, view);
    JSObjectRef object = JSObjectMake(ctx, NULL, NULL);
    assert(object);
    JSValueProtect(ctx, object);
    JSValueRef ex = NULL;
    JSObjectSetProperty(ctx, object, view, value, kJSPropertyAttributeNone, &ex);
    assert(!ex);
    JSScriptRef script = JSScriptCreateFromString(JSContextGetGroup(ctx), NULL, 1, view, NULL, NULL);
    assert(script && JSStringGetCharactersPtr(view) == input);
    JSStringRelease(view);

    JSStringRef copy = JSValueToStringCopy(ctx, value, &ex);
    assert(!ex);
    JSStringRef name = JSGlobalContextCopyName(ctx);
    JSPropertyNameArrayRef keys = JSObjectCopyPropertyNames(ctx, object);
    assert(keys && JSPropertyNameArrayGetCount(keys) == 1);
    JSValueRef result = JSScriptEvaluate(ctx, script, NULL, &ex);
    assert(result && !ex);
    JSStringRef text = JSValueToStringCopy(ctx, result, &ex);
    assert(text && !ex && JSStringIsEqualToUTF8CString(text, "\xce\xbb"));
    JSStringRelease(text);
    JSScriptRelease(script);
    // JSPropertyNameArrayRelease locks a borrowed VM in native JSC.
    // Release the array before releasing its context.
    check_snapshot(JSPropertyNameArrayGetNameAtIndex(keys, 0), input, 3);
    JSPropertyNameArrayRelease(keys);
    JSValueUnprotect(ctx, object);
    JSValueUnprotect(ctx, value);
    JSGlobalContextRelease(ctx);

    check_snapshot(copy, input, 3);
    check_snapshot(name, input, 3);
    JSStringRelease(name);
    JSStringRelease(copy);
}

static void check_no_copy(void)
{
    const JSChar ascii[] = { 'a', 'b', 'c' };
    const JSChar wide[] = { 0xffff, 'a', 0, 0x03bb, 0xd83d, 0xde00, 0x20ac, 'z' };
    const JSChar lone[] = { 'a', 0xd800, 'b', 0xdfff };
    inspect_borrowed(NULL, 0);
    inspect_borrowed(ascii, 0);
    inspect_borrowed(ascii, 3);
    inspect_borrowed(wide + 1, 6);
    inspect_borrowed(lone, 4);
    inspect_borrowed(lone + 3, 1);

    JSChar *heap = malloc(sizeof wide);
    assert(heap);
    memcpy(heap, wide, sizeof wide);
    inspect_borrowed(heap, sizeof wide / sizeof *heap);
    assert(!memcmp(heap, wide, sizeof wide));
    free(heap);
    check_readers();
    check_snapshots();
}

static void *worker(void *argument)
{
    JSStringRef s = argument;
    for (int i = 0; i < 2000; ++i) {
        JSStringRef retained = JSStringRetain(s);
        assert(retained == s);
        assert(JSStringGetLength(retained) == 3);
        assert(JSStringGetCharactersPtr(retained)[2] == 'c');
        JSStringRelease(retained);
    }
    JSStringRelease(s);
    return NULL;
}

static void check_ownership(void)
{
    char utf8[] = "abc";
    JSChar utf16[] = { 'a', 'b', 'c' };
    JSStringRef a = JSStringCreateWithUTF8CString(utf8);
    JSStringRef b = JSStringCreateWithCharacters(utf16, 3);
    utf8[0] = 'x';
    utf16[1] = 'y';
    assert(JSStringIsEqual(a, b));
    assert(!JSStringIsEqualToUTF8CString(a, utf8));
    assert(JSStringIsEqualToUTF8CString(b, "abc"));
    JSStringRef different = JSStringCreateWithCharacters(utf16, 3);
    assert(!JSStringIsEqual(b, different));
    JSStringRelease(different);
    JSStringRelease(b);

    pthread_t threads[4];
    for (int i = 0; i < 4; ++i)
        assert(!pthread_create(&threads[i], NULL, worker, JSStringRetain(a)));
    JSStringRelease(a);
    for (int i = 0; i < 4; ++i)
        assert(!pthread_join(threads[i], NULL));
}

int main(int argc, char **argv)
{
    check_no_copy();
    if (argc == 2 && !strcmp(argv[1], "--no-copy"))
        return ferror(stdout) ? 1 : 0;
    assert(argc == 1);
    check_ownership();
    assert(!JSStringGetLength(NULL) && !JSStringGetCharactersPtr(NULL));
    assert(JSStringIsEqual(NULL, NULL));
    assert(!JSStringIsEqualToUTF8CString(NULL, ""));
    char unchanged = 'x';
    assert(!JSStringGetUTF8CString(NULL, &unchanged, 1) && unchanged == 'x');
    inspect(JSStringCreateWithCharacters(NULL, 0));
    inspect(JSStringCreateWithUTF8CString(NULL));
    const char *cases[] = {
        "", "a\0b", "\xef\xbb\xbf", "a\xc3\xa9\xe2\x82\xac\xf0\x90\x80\x80z",
        "\xc0\x80", "bad\xed\xa0\x80", "\xf4\x90\x80\x80", "\xf0\x9f\x98",
        "\xf4\x8f\xbf\xbf", "\xef\xbf\xbf", "a\0\xff"
    };
    for (size_t i = 0; i < sizeof cases / sizeof *cases; ++i)
        inspect(JSStringCreateWithUTF8CString(cases[i]));

    for (uint32_t i = 0; i <= UINT16_MAX; ++i) {
        JSChar unit = (JSChar)i;
        inspect(JSStringCreateWithCharacters(&unit, 1));
        char pair[] = { (char)(i >> 8), (char)i, 0 };
        inspect(JSStringCreateWithUTF8CString(pair));
    }
    const JSChar special[] = { 0, 65, 0x80, 0x7ff, 0x800, 0xd7ff, 0xd800,
        0xdbff, 0xdc00, 0xdfff, 0xe000, 0xfeff, 0xffff };
    for (size_t i = 0; i < sizeof special / sizeof *special; ++i) {
        for (size_t j = 0; j < sizeof special / sizeof *special; ++j) {
            JSChar data[] = { 65, 0, special[i], special[j], 90 };
            inspect(JSStringCreateWithCharacters(data, 5));
        }
    }

    uint32_t seed = 17;
    for (size_t i = 0; i < 2048; ++i) {
        JSChar units[96];
        char bytes[97];
        size_t length = i % 97;
        for (size_t j = 0; j < length; ++j) {
            seed = seed * 1664525u + 1013904223u;
            units[j] = (JSChar)(seed >> 16);
            bytes[j] = (char)(seed >> 24);
        }
        bytes[length] = 0;
        inspect(JSStringCreateWithCharacters(units, length));
        inspect(JSStringCreateWithUTF8CString(bytes));
    }
    return ferror(stdout) ? 1 : 0;
}
