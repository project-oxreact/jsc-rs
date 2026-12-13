// SPDX-License-Identifier: BSD-3-Clause
// Link separately against each library. Evaluations in one context share a
// global environment; distinct contexts never do, even within a group.
#include <JavaScriptCore/JavaScript.h>
#include <assert.h>
#include <stdio.h>
#include <string.h>

static void text(JSContextRef ctx, JSValueRef value, char *out, size_t size)
{
    JSStringRef copy = JSValueToStringCopy(ctx, value, NULL);
    assert(copy);
    JSStringGetUTF8CString(copy, out, size);
    JSStringRelease(copy);
}

// Print the completion: its string form, or the name of a thrown error.
static int run(JSContextRef ctx, const char *source)
{
    JSStringRef script = JSStringCreateWithUTF8CString(source);
    JSValueRef ex = NULL;
    JSValueRef value = JSEvaluateScript(ctx, script, NULL, NULL, 1, &ex);
    JSStringRelease(script);
    assert(value ? !ex : ex != NULL);
    char out[128];
    if (value) {
        text(ctx, value, out, sizeof out);
        printf("%-52s ok %s\n", source, out);
        return 1;
    }
    if (JSValueIsObject(ctx, ex)) {
        JSStringRef name = JSStringCreateWithUTF8CString("name");
        JSValueRef label = JSObjectGetProperty(ctx, (JSObjectRef)ex, name, NULL);
        JSStringRelease(name);
        text(ctx, label, out, sizeof out);
        printf("%-52s throw %s\n", source, out);
    } else {
        text(ctx, ex, out, sizeof out);
        printf("%-52s throw value %s\n", source, out);
    }
    return 0;
}

static void persistence(JSGlobalContextRef ctx)
{
    assert(run(ctx, "var x = 5; String(x)"));
    assert(run(ctx, "String(x + 1)"));
    assert(run(ctx, "let y = 10; String(y)"));
    assert(run(ctx, "const k = 'c'; k"));
    assert(run(ctx, "function f() { return String(x) + y } f()"));
    assert(run(ctx, "y = 7; x = 9; f()"));
    assert(run(ctx, "String(globalThis.x)"));
    assert(run(ctx, "typeof globalThis.y + typeof globalThis.k"));
    assert(run(ctx, "class Counter { static n = 4 } String(Counter.n)"));
    assert(run(ctx, "var total = 0; for (var i = 0; i < 5; i++) total += i; String(total)"));
    assert(run(ctx, "String(total + i)"));
    assert(run(ctx, "var o = {a: [1, 2]}; o.a.push(3); String(o.a)"));
    assert(run(ctx, "String(o.a.length)"));
}

static void redeclaration(JSGlobalContextRef ctx)
{
    assert(run(ctx, "let y2 = 1; String(y2)"));
    assert(!run(ctx, "let y2 = 2"));
    assert(!run(ctx, "var y2 = 3; y2"));
    assert(run(ctx, "String(y2)"));
    assert(run(ctx, "var v2 = 1; var v2 = 2; String(v2)"));
    assert(!run(ctx, "let v2 = 0"));
    assert(run(ctx, "const k2 = 1; String(k2)"));
    assert(!run(ctx, "k2 = 2"));
    assert(run(ctx, "String(k2)"));
    assert(!run(ctx, "let t2 = t2 + 1"));
    assert(!run(ctx, "t2"));
    assert(!run(ctx, "let t2 = 5"));
}

static void exceptions(JSGlobalContextRef ctx)
{
    assert(run(ctx, "var seen = 'a'; seen"));
    assert(!run(ctx, "seen = 'b'; throw 'plain'"));
    assert(run(ctx, "seen"));
    assert(!run(ctx, "seen = 'c'; undefinedName"));
    assert(run(ctx, "seen"));
    assert(!run(ctx, "seen = 'd'; null.property"));
    assert(run(ctx, "seen"));
    assert(run(ctx, "var order = ''; Promise.resolve().then(() => { order += 'j' }); order += 's'; order"));
    assert(run(ctx, "order"));
}

int main(void)
{
    JSContextGroupRef group = JSContextGroupCreate();
    JSGlobalContextRef a = JSGlobalContextCreateInGroup(group, NULL);
    JSGlobalContextRef b = JSGlobalContextCreateInGroup(group, NULL);
    JSGlobalContextRef elsewhere = JSGlobalContextCreate(NULL);
    assert(a && b && elsewhere);

    puts("context a");
    persistence(a);
    redeclaration(a);
    exceptions(a);

    puts("context b, same group");
    assert(run(b, "typeof x + typeof y + typeof f + typeof Counter + typeof order"));
    assert(run(b, "var x = 'b'; let y = 'b'; x + y"));
    assert(run(a, "String(x) + y"));
    puts("context in another group");
    assert(run(elsewhere, "typeof x + typeof y + typeof o"));

    puts("release and recreate");
    JSGlobalContextRelease(a);
    JSGlobalContextRef again = JSGlobalContextCreateInGroup(group, NULL);
    assert(run(again, "typeof x + typeof y + typeof total"));
    assert(run(b, "x + y"));
    JSGlobalContextRelease(again);
    JSGlobalContextRelease(b);
    JSGlobalContextRelease(elsewhere);
    JSContextGroupRelease(group);
    return 0;
}
