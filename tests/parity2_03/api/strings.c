// SPDX-License-Identifier: BSD-3-Clause
// Every JSString function: construction, ownership, length, characters,
// UTF-8 conversion and comparison, with NULL and malformed input.
#include "api.h"
#include <JavaScriptCore/JSStringRefPrivate.h>

static void units(const char *label, JSStringRef s) {
    size_t n = JSStringGetLength(s);
    const JSChar *p = JSStringGetCharactersPtr(s);
    printf("%s: length=%zu max=%zu units=", label, n, JSStringGetMaximumUTF8CStringSize(s));
    for (size_t i = 0; i < n && i < 16; i++)
        printf("%04x,", p[i]);
    printf(" stable=%d", p == JSStringGetCharactersPtr(s));
    char out[64];
    memset(out, '#', sizeof out);
    size_t written = JSStringGetUTF8CString(s, out, sizeof out);
    printf(" utf8=%zu:", written);
    for (size_t i = 0; i < written; i++)
        printf("%02x", (unsigned char)out[i]);
    printf(" after=%c\n", out[written]);
    // Truncation must stop between characters and always terminate.
    for (size_t size = 1; size <= 9; size++) {
        memset(out, '#', sizeof out);
        written = JSStringGetUTF8CString(s, out, size);
        printf("%s size %zu: %zu ", label, size, written);
        for (size_t i = 0; i < written; i++)
            printf("%02x", (unsigned char)out[i]);
        printf(" untouched=%d\n", out[size] == '#');
    }
}

int main(void) {
    static const struct { const char *label, *bytes; } utf8_cases[] = {
        {"ascii", "plain"},
        {"empty", ""},
        {"latin", "caf\xc3\xa9"},
        {"bmp", "\xe2\x82\xac x"},
        {"astral", "a\xf0\x9f\x98\x80z"},
        {"lone-continuation", "a\x80z"},
        {"truncated", "a\xc3"},
        {"overlong", "\xc0\xaf"},
        {"encoded-surrogate", "\xed\xa0\x80"},
        {"too-large", "\xf4\x90\x80\x80"},
        {"ff", "\xff"},
    };
    for (size_t i = 0; i < sizeof utf8_cases / sizeof *utf8_cases; i++) {
        JSStringRef s = JSStringCreateWithUTF8CString(utf8_cases[i].bytes);
        units(utf8_cases[i].label, s);
        JSStringRelease(s);
    }
    JSStringRef none = JSStringCreateWithUTF8CString(NULL);
    printf("from NULL: %d length=%zu\n", none != NULL, JSStringGetLength(none));

    static const JSChar lone[] = {'a', 0xd800, 'b', 0xdc00, 0, 'c'};
    JSStringRef s = JSStringCreateWithCharacters(lone, 6);
    units("lone-surrogates", s);
    static const JSChar high[] = {0xd800};
    JSStringRef tail = JSStringCreateWithCharacters(high, 1);
    units("high-at-end", tail);
    static const JSChar eight[] = {'n', 0xe9, 0, 'o'};
    JSStringRef narrow = JSStringCreateWithCharacters(eight, 4);
    units("narrow", narrow);
    JSStringRef empty = JSStringCreateWithCharacters(NULL, 0);
    units("empty-units", empty);

    // The copying constructor owns its characters.
    JSChar source[] = {'c', 'o', 'p', 'y'};
    JSStringRef copied = JSStringCreateWithCharacters(source, 4);
    source[0] = 'X';
    printf("copy keeps: %d pointer-is-source=%d\n", JSStringIsEqualToUTF8CString(copied, "copy"),
        JSStringGetCharactersPtr(copied) == source);
    // The private constructor borrows them.
    static JSChar borrowed[] = {'l', 'e', 'n', 'd', 0x20ac};
    JSStringRef lent = JSStringCreateWithCharactersNoCopy(borrowed, 5);
    printf("no-copy: pointer-is-source=%d length=%zu\n", JSStringGetCharactersPtr(lent) == borrowed,
        JSStringGetLength(lent));
    borrowed[0] = 'b';
    printf("no-copy sees write: %d\n", JSStringGetCharactersPtr(lent)[0] == 'b');
    units("no-copy", lent);
    open_context();
    global("lent", JSValueMakeString(G, lent));
    ev("lent + ' ' + lent.length");
    close_context();
    JSStringRef lent_none = JSStringCreateWithCharactersNoCopy(borrowed, 0);
    printf("no-copy empty: %d length=%zu\n", lent_none != NULL, JSStringGetLength(lent_none));

    printf("NULL: length=%zu chars=%d utf8=%zu\n", JSStringGetLength(NULL),
        JSStringGetCharactersPtr(NULL) != NULL, JSStringGetUTF8CString(NULL, (char[4]){0}, 4));
    printf("NULL buffer: %zu %zu\n", JSStringGetUTF8CString(s, NULL, 8),
        JSStringGetUTF8CString(s, (char[4]){0}, 0));

    printf("retain same=%d\n", JSStringRetain(s) == s);
    JSStringRelease(s);
    printf("still readable=%zu\n", JSStringGetLength(s));

    JSStringRef a = str("same"), b = str("same"), c = str("other"), e1 = str("");
    static const JSChar wide[] = {'s', 'a', 'm', 'e'};
    JSStringRef d = JSStringCreateWithCharacters(wide, 4);
    printf("equal: %d %d %d %d %d\n", JSStringIsEqual(a, b), JSStringIsEqual(a, a),
        JSStringIsEqual(a, c), JSStringIsEqual(a, d), JSStringIsEqual(e1, empty));
    printf("equal NULL: %d %d %d %d\n", JSStringIsEqual(NULL, NULL), JSStringIsEqual(a, NULL),
        JSStringIsEqual(NULL, a), JSStringIsEqual(e1, NULL));
    printf("equal utf8: %d %d %d %d %d %d\n", JSStringIsEqualToUTF8CString(a, "same"),
        JSStringIsEqualToUTF8CString(a, "sam"), JSStringIsEqualToUTF8CString(a, "same "),
        JSStringIsEqualToUTF8CString(e1, ""), JSStringIsEqualToUTF8CString(e1, NULL),
        JSStringIsEqualToUTF8CString(NULL, "x"));
    printf("equal utf8 malformed: %d %d\n", JSStringIsEqualToUTF8CString(e1, "\xff"),
        JSStringIsEqualToUTF8CString(a, "\xff"));
    JSStringRelease(a);
    JSStringRelease(b);
    JSStringRelease(c);
    JSStringRelease(d);
    JSStringRelease(e1);
    JSStringRelease(s);
    JSStringRelease(tail);
    JSStringRelease(narrow);
    JSStringRelease(empty);
    JSStringRelease(copied);
    JSStringRelease(lent);
    JSStringRelease(lent_none);
    JSStringRelease(none);
    return 0;
}
