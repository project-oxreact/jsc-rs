// SPDX-License-Identifier: BSD-3-Clause
// Compile once per library. Never pass handles between implementations.
#include <JavaScriptCore/JSStringRef.h>
#include <assert.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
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
    JSStringRelease(held);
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

int main(void)
{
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
