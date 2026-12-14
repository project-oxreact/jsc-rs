// SPDX-License-Identifier: BSD-3-Clause
// JSObjectMakeFunction and the constructor API. Built separately against the
// pinned library and the Rust C ABI; the two outputs must be identical.
#include <JavaScriptCore/JavaScript.h>
#include <assert.h>
#include <stdio.h>

static JSGlobalContextRef ctx, peer;

static JSStringRef str(const char *text)
{
    return text ? JSStringCreateWithUTF8CString(text) : NULL;
}

static void print_value(JSContextRef c, JSValueRef value)
{
    if (!value) {
        printf("<null>");
        return;
    }
    char buffer[512];
    JSStringRef s = JSValueToStringCopy(c, value, NULL);
    assert(s);
    JSStringGetUTF8CString(s, buffer, sizeof buffer);
    JSStringRelease(s);
    printf("%s", buffer);
}

static void row(const char *label, JSValueRef value)
{
    printf("%s=", label);
    print_value(ctx, value);
    printf("\n");
}

static void flag(const char *label, int value)
{
    printf("%s=%d\n", label, value);
}

static JSValueRef get(JSObjectRef object, const char *key)
{
    JSStringRef name = str(key);
    JSValueRef exception = NULL;
    JSValueRef value = JSObjectGetProperty(ctx, object, name, &exception);
    JSStringRelease(name);
    assert(!exception);
    return value;
}

static void set(JSObjectRef object, const char *key, JSValueRef value)
{
    JSStringRef name = str(key);
    JSValueRef exception = NULL;
    JSObjectSetProperty(ctx, object, name, value, 0, &exception);
    JSStringRelease(name);
    assert(!exception);
}

static JSValueRef eval(const char *source)
{
    JSStringRef script = str(source);
    JSValueRef exception = NULL;
    JSValueRef value = JSEvaluateScript(ctx, script, NULL, NULL, 1, &exception);
    JSStringRelease(script);
    if (exception) {
        row("eval threw", exception);
    }
    return value;
}

static JSObjectRef make(const char *name, unsigned count, const char **names,
    const char *body, const char *url, int line, JSValueRef *exception)
{
    JSStringRef parameters[4];
    for (unsigned i = 0; i < count; ++i)
        parameters[i] = str(names[i]);
    JSStringRef n = str(name), b = str(body), u = str(url);
    JSObjectRef function = JSObjectMakeFunction(ctx, n, count,
        count ? parameters : NULL, b, u, line, exception);
    for (unsigned i = 0; i < count; ++i)
        JSStringRelease(parameters[i]);
    if (n)
        JSStringRelease(n);
    if (u)
        JSStringRelease(u);
    JSStringRelease(b);
    return function;
}

static JSValueRef number(double n)
{
    return JSValueMakeNumber(ctx, n);
}

static void describe(JSObjectRef function)
{
    row("source", function);
    row("name", get(function, "name"));
    row("length", get(function, "length"));
    flag("isFunction", JSObjectIsFunction(ctx, function));
    flag("isConstructor", JSObjectIsConstructor(ctx, function));
    flag("type", JSValueGetType(ctx, function));
}

static void instance(const char *label, JSValueRef value, JSObjectRef constructor)
{
    JSValueRef exception = NULL;
    int answer = JSValueIsInstanceOfConstructor(ctx, value, constructor, &exception);
    printf("instanceof %s=%d ", label, answer);
    print_value(ctx, exception);
    printf("\n");
}

static void call(const char *label, JSObjectRef function, size_t count, const JSValueRef args[])
{
    JSValueRef exception = NULL;
    JSValueRef result = JSObjectCallAsFunction(ctx, function, NULL, count, args, &exception);
    row(label, result ? result : exception);
    flag("threw", exception != NULL);
}

static void functions(void)
{
    const char *ab[] = { "a", "b" };
    JSValueRef args[] = { number(3), number(4) };
    JSValueRef exception = NULL;

    JSObjectRef add = make("add", 2, ab, "return a + b", NULL, 1, &exception);
    assert(add && !exception);
    describe(add);
    call("add", add, 2, args);
    JSStringRef z = str("add");
    flag("global binding", JSObjectHasProperty(ctx, JSContextGetGlobalObject(ctx), z));
    JSStringRelease(z);

    JSObjectRef anonymous = make(NULL, 2, ab, "return a * b", NULL, 1, NULL);
    describe(anonymous);
    call("anonymous", anonymous, 2, args);

    const char *rest[] = { "a = 1", "...r" };
    JSObjectRef tail = make("tail", 2, rest, "return r.length", NULL, 1, NULL);
    describe(tail);
    call("tail", tail, 2, args);

    JSObjectRef throwing = make("fail", 0, NULL, "throw 7", NULL, 1, NULL);
    describe(throwing);
    call("fail", throwing, 0, NULL);
    exception = NULL;
    flag("construct null", !JSObjectCallAsConstructor(ctx, throwing, 0, NULL, &exception));
    row("construct threw", exception);
    flag("construct null without slot", !JSObjectCallAsConstructor(ctx, throwing, 0, NULL, NULL));

    // A body which names its own function has no binding for that name.
    JSObjectRef self = make("self", 0, NULL, "return typeof self", NULL, 1, NULL);
    row("self name", get(self, "name"));
    call("self", self, 0, NULL);
    eval("var shadowed = 'outer'");
    JSObjectRef shadowed = make("shadowed", 0, NULL, "return shadowed", NULL, 1, NULL);
    row("shadowed name", get(shadowed, "name"));
    call("shadowed", shadowed, 0, NULL);
    JSObjectRef indirect = make("outer", 0, NULL, "return eval('typeof ' + 'out' + 'er')", NULL, 1, NULL);
    call("outer", indirect, 0, NULL);

    JSObjectRef point = make("Point", 2, ab, "this.a = a; this.b = b", NULL, 1, NULL);
    exception = NULL;
    JSObjectRef p = JSObjectCallAsConstructor(ctx, point, 2, args, &exception);
    assert(p && !exception);
    row("p.a", get(p, "a"));
    row("p.b", get(p, "b"));
    instance("point", p, point);
    instance("number", number(1), point);
    instance("plain", JSObjectMake(ctx, NULL, NULL), point);
    instance("other", p, add);
    flag("peer construct", JSObjectCallAsConstructor(peer, point, 2, args, NULL) != NULL);

    // Errors and dates leave their realm as copies and keep their chains.
    JSObjectRef type_error = (JSObjectRef)eval("TypeError");
    JSObjectRef error = (JSObjectRef)eval("Error");
    JSObjectRef date = (JSObjectRef)eval("Date");
    flag("TypeError constructor", JSObjectIsConstructor(ctx, type_error));
    JSValueRef thrown = eval("new TypeError('x')");
    instance("TypeError", thrown, type_error);
    instance("Error", thrown, error);
    instance("Date", thrown, date);
    flag("arrow constructor", JSObjectIsConstructor(ctx, (JSObjectRef)eval("(() => 1)")));
    exception = NULL;
    flag("arrow null", !JSObjectCallAsConstructor(ctx, (JSObjectRef)eval("(() => 1)"), 0, NULL, &exception));
    flag("arrow exception", exception != NULL);
    flag("class constructor", JSObjectIsConstructor(ctx, (JSObjectRef)eval("(class K {})")));

    // Visible to scripts under the name the host chooses.
    set(JSContextGetGlobalObject(ctx), "sum", add);
    row("script call", eval("sum(5, 6) + ' ' + sum.name + ' ' + sum.length"));
    row("script source", eval("String(sum)"));
    row("script construct", eval("new sum(1, 2) instanceof sum"));
    flag("same value", JSValueIsStrictEqual(ctx, add, eval("sum")));

    JSValueProtect(ctx, point);
    JSGarbageCollect(ctx);
    p = JSObjectCallAsConstructor(ctx, point, 2, args, NULL);
    row("after collect", get(p, "a"));
    JSValueUnprotect(ctx, point);
}

static void syntax(const char *label, const char *name, unsigned count,
    const char **names, const char *body, const char *url, int line)
{
    JSValueRef exception = NULL;
    JSObjectRef function = make(name, count, names, body, url, line, &exception);
    flag(label, function == NULL && exception != NULL);
    JSObjectRef error = (JSObjectRef)exception;
    row("error name", get(error, "name"));
    row("error line", get(error, "line"));
    row("error url", get(error, "sourceURL"));
    flag("no slot null", make(name, count, names, body, url, line, NULL) == NULL);
}

static void syntax_errors(void)
{
    const char *number_parameter[] = { "1" };
    const char *split[] = { "/*", "*/){" };
    syntax("token", NULL, 0, NULL, "return )", NULL, 1);
    syntax("close and reopen", NULL, 0, NULL, "}) ; (function(){", "file:///x.js", 1);
    syntax("statement", NULL, 0, NULL, "\n\n var x = ;", NULL, 10);
    syntax("parameter", NULL, 1, number_parameter, "", NULL, -5);
    syntax("split comment", NULL, 2, split, "return 1", NULL, 1);
    syntax("name", "a b", 0, NULL, "", NULL, 1);
    syntax("reserved", "if", 0, NULL, "", NULL, 1);
    syntax("empty name", "", 0, NULL, "", NULL, 1);
    syntax("injected", "f(a) {} function g", 0, NULL, "return 1", NULL, 1);
}

static int mode;
static JSObjectRef made, constructing;

static JSObjectRef construct(JSContextRef c, JSObjectRef constructor, size_t count,
    const JSValueRef args[], JSValueRef *exception)
{
    printf("callback own context=%d count=%zu same=%d\n", c == ctx, count, constructor == constructing);
    assert(exception && !*exception);
    if (count)
        flag("first is null", JSValueIsNull(c, args[0]));
    if (mode == 1) {
        *exception = JSValueMakeNumber(c, 7);
        return NULL;
    }
    if (mode == 2)
        return NULL;
    if (mode == 3) {
        *exception = JSValueMakeNumber(c, 8);
        return JSObjectMake(c, NULL, NULL);
    }
    made = JSObjectMake(c, NULL, NULL);
    JSStringRef key = str("last");
    JSObjectSetProperty(c, made, key, count ? args[count - 1] : JSValueMakeUndefined(c), 0, NULL);
    JSStringRelease(key);
    return made;
}

static JSValueRef plain_callback(JSContextRef c, JSObjectRef f, JSObjectRef self,
    size_t count, const JSValueRef args[], JSValueRef *exception)
{
    (void)f, (void)self, (void)count, (void)args, (void)exception;
    return JSValueMakeUndefined(c);
}

static void construct_case(const char *label, JSContextRef c, JSObjectRef constructor,
    size_t count, const JSValueRef args[])
{
    JSValueRef exception = NULL;
    constructing = constructor;
    made = NULL;
    JSObjectRef result = JSObjectCallAsConstructor(c, constructor, count, args, &exception);
    printf("%s null=%d identity=%d exception=", label, result == NULL, result && result == made);
    print_value(ctx, exception);
    printf("\n");
}

static void constructors(void)
{
    JSObjectRef object_prototype = (JSObjectRef)JSObjectGetPrototype(ctx, JSObjectMake(ctx, NULL, NULL));
    JSObjectRef k = JSObjectMakeConstructor(ctx, NULL, construct);
    flag("isConstructor", JSObjectIsConstructor(ctx, k));
    flag("isFunction", JSObjectIsFunction(ctx, k));
    flag("type", JSValueGetType(ctx, k));
    flag("parent is Object.prototype", JSValueIsStrictEqual(ctx, JSObjectGetPrototype(ctx, k), object_prototype));
    flag("prototype is Object.prototype", JSValueIsStrictEqual(ctx, get(k, "prototype"), object_prototype));
    JSStringRef prototype = str("prototype");
    flag("delete prototype", JSObjectDeleteProperty(ctx, k, prototype, NULL));
    JSStringRelease(prototype);
    set(k, "prototype", number(1));
    flag("prototype still object", JSValueIsObject(ctx, get(k, "prototype")));

    JSValueRef args[] = { NULL, number(2) };
    construct_case("normal", ctx, k, 2, args);
    row("last", get(made, "last"));
    mode = 1;
    construct_case("throw", ctx, k, 0, NULL);
    flag("throw without slot null", !JSObjectCallAsConstructor(ctx, k, 0, NULL, NULL));
    mode = 2;
    construct_case("null return", ctx, k, 0, NULL);
    mode = 3;
    construct_case("both", ctx, k, 0, NULL);
    mode = 0;
    construct_case("peer", peer, k, 0, NULL);

    JSObjectRef bare = JSObjectMakeConstructor(ctx, NULL, NULL);
    flag("bare isConstructor", JSObjectIsConstructor(ctx, bare));
    construct_case("bare", ctx, bare, 0, NULL);

    JSClassDefinition definition = kJSClassDefinitionEmpty;
    JSClassRef cls = JSClassCreate(&definition);
    JSObjectRef typed = JSObjectMakeConstructor(ctx, cls, construct);
    JSObjectRef empty = JSObjectMakeConstructor(ctx, cls, NULL);
    JSClassRelease(cls);
    JSValueRef class_prototype = get(typed, "prototype");
    flag("class prototype shared", JSValueIsStrictEqual(ctx, class_prototype, get(empty, "prototype")));
    flag("class prototype distinct", !JSValueIsStrictEqual(ctx, class_prototype, object_prototype));
    JSObjectRef result = JSObjectCallAsConstructor(ctx, empty, 0, NULL, NULL);
    flag("class instance", result != NULL && JSValueIsObjectOfClass(ctx, result, cls));
    flag("class instance parent", JSValueIsStrictEqual(ctx, JSObjectGetPrototype(ctx, result), class_prototype));
    instance("class instance", result, typed);

    JSObjectRef callback = JSObjectMakeFunctionWithCallback(ctx, NULL, plain_callback);
    JSObjectRef x = JSObjectMake(ctx, NULL, NULL);
    flag("callback isConstructor", JSObjectIsConstructor(ctx, callback));
    construct_case("callback", ctx, callback, 0, NULL);
    construct_case("plain object", ctx, x, 0, NULL);

    instance("unlinked", x, k);
    JSObjectRef y = JSObjectMake(ctx, NULL, NULL);
    JSObjectRef narrow = JSObjectMakeConstructor(ctx, NULL, construct);
    instance("Object prototype", x, narrow);
    instance("linked class", x, typed);
    JSObjectSetPrototype(ctx, x, class_prototype);
    instance("linked class", x, typed);
    JSObjectSetPrototype(ctx, y, x);
    instance("grandchild", y, typed);
    instance("number", number(1), typed);
    instance("null", JSValueMakeNull(ctx), typed);
    instance("prototype itself", class_prototype, typed);
    instance("not a constructor", y, x);
    instance("number not a constructor", number(1), x);
    instance("callback without prototype", y, callback);
    instance("number callback", number(1), callback);
    instance("peer object", JSObjectMake(peer, NULL, NULL), narrow);
}

// Everything here runs while a script waits for this callback.
static JSValueRef host(JSContextRef c, JSObjectRef f, JSObjectRef self,
    size_t count, const JSValueRef args[], JSValueRef *exception)
{
    (void)c, (void)f, (void)self;
    assert(count == 1);
    JSObjectRef factory = (JSObjectRef)args[0];
    const char *names[] = { "value" };
    JSObjectRef box = make("Box", 1, names, "this.value = value", NULL, 1, NULL);
    JSValueProtect(ctx, box);
    JSGarbageCollect(ctx);
    JSValueRef seven = number(7);
    JSObjectRef boxed = JSObjectCallAsConstructor(ctx, box, 1, &seven, NULL);
    assert(boxed);
    flag("nested instance", JSValueIsInstanceOfConstructor(ctx, boxed, box, NULL));
    row("nested value", get(boxed, "value"));
    row("outer constructor", get(JSObjectCallAsConstructor(ctx, factory, 1, &seven, NULL), "v"));
    JSValueUnprotect(ctx, box);
    // Re-throw the exact object a nested compiled function threw.
    JSObjectRef thrower = make("thrower", 0, NULL, "throw marker", NULL, 1, NULL);
    JSValueRef nested = NULL;
    assert(!JSObjectCallAsFunction(ctx, thrower, NULL, 0, NULL, &nested) && nested);
    *exception = nested;
    return NULL;
}

static void reentry(void)
{
    JSStringRef name = str("host");
    set(JSContextGetGlobalObject(ctx), "host", JSObjectMakeFunctionWithCallback(ctx, name, host));
    JSStringRelease(name);
    row("reentry", eval("var marker = {}; function F(v) { this.v = v + 1 }\n"
        "try { host(F) } catch (e) { 'identity ' + (e === marker) }"));
    row("after reentry", eval("1 + 1"));
}

int main(void)
{
    ctx = JSGlobalContextCreate(NULL);
    peer = JSGlobalContextCreateInGroup(JSContextGetGroup(ctx), NULL);
    functions();
    syntax_errors();
    constructors();
    reentry();
    JSGlobalContextRelease(peer);
    JSGlobalContextRelease(ctx);
    return 0;
}
