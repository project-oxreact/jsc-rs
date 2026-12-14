// SPDX-License-Identifier: BSD-3-Clause
// Compile separately against the pinned C API and the Rust cdylib.
#include <JavaScriptCore/JavaScript.h>
#include <assert.h>
#include <stdio.h>

static JSValueRef run(JSContextRef c, const char *source)
{
    JSStringRef code = JSStringCreateWithUTF8CString(source);
    JSValueRef ex = NULL;
    JSValueRef v = JSEvaluateScript(c, code, NULL, NULL, 1, &ex);
    JSStringRelease(code);
    assert(v && !ex);
    return v;
}

static void put(JSContextRef c, const char *name, JSValueRef value)
{
    JSStringRef k = JSStringCreateWithUTF8CString(name);
    JSValueRef ex = NULL;
    JSObjectSetProperty(c, JSContextGetGlobalObject(c), k, value, 0, &ex);
    JSStringRelease(k);
    assert(!ex);
}

static JSValueRef call(JSContextRef c, JSObjectRef obj, const char *method, JSValueRef arg)
{
    JSStringRef k = JSStringCreateWithUTF8CString(method);
    JSValueRef ex = NULL;
    JSValueRef value = JSObjectGetProperty(c, obj, k, &ex);
    JSStringRelease(k);
    assert(value && !ex);
    JSObjectRef f = JSValueToObject(c, value, &ex);
    assert(f && !ex && JSObjectIsFunction(c, f));
    JSValueRef result = JSObjectCallAsFunction(c, f, obj, !!arg, arg ? &arg : NULL, &ex);
    assert(result && !ex);
    return result;
}

static void equal(JSContextRef c, JSValueRef object, const char *expression)
{
    JSValueRef ex = NULL;
    JSValueRef expected = run(c, expression);
    assert(JSValueIsEqual(c, object, expected, &ex) && !ex);
    assert(JSValueCompare(c, expected, object, &ex) == kJSRelationConditionEqual && !ex);
}

// The C constructor always creates a fresh RegExp. Observe IsRegExp,
// getter order and exception identity independently of new RegExp in JS.
static void regexp_controls(JSContextRef c)
{
    JSValueRef ex = NULL;
    JSValueRef pattern = run(c, "var raw=/a/g; raw[Symbol.match]=false; raw");
    JSObjectRef copy = JSObjectMakeRegExp(c, 1, &pattern, &ex);
    assert(copy && copy != pattern && !ex);
    equal(c, copy, "'/a/g'");
    JSValueRef flags = run(c, "'i'");
    JSValueRef tag = run(c, "var marker={}; marker");
    const char *failures[] = {
        "({[Symbol.match]:true,get constructor(){throw marker}})",
        "({[Symbol.match]:'yes',get source(){throw marker},get flags(){throw 0}})",
        "({[Symbol.match]:[],source:'x',get flags(){throw marker}})"
    };
    for (size_t i = 0; i < sizeof failures / sizeof *failures; i++) {
        JSValueRef bad = run(c, failures[i]);
        ex = NULL;
        assert(!JSObjectMakeRegExp(c, 1, &bad, &ex) && ex == tag);
    }
    ex = NULL;
    JSValueRef override[] = {
        run(c, "({[Symbol.match]:Symbol(),get constructor(){throw 0},source:'src',get flags(){throw 0}})"), flags };
    copy = JSObjectMakeRegExp(c, 2, override, &ex);
    assert(copy && !ex);
    equal(c, copy, "'/src/i'");
    pattern = run(c, "({[Symbol.match]:86,constructor:RegExp,source:'x',flags:'g'})");
    copy = JSObjectMakeRegExp(c, 1, &pattern, &ex);
    assert(copy && copy != pattern && !ex);
    assert(JSObjectGetPrototype(c, copy) == run(c, "RegExp.prototype"));
    equal(c, copy, "'/x/g'");
    puts("regexp-like fresh=1 getter-throws=3 override=i");
}

static void numeric_write(JSContextRef c)
{
    JSObjectRef view = JSValueToObject(c, run(c,
        "var buf=new ArrayBuffer(4,{maxByteLength:8}),v=new Uint8Array(buf,1,2);v[0]=123;v"), NULL);
    JSValueRef date = run(c, "var conversions=0;d.valueOf=()=>{conversions++;buf.resize(2);return 77};d");
    JSValueRef ex = NULL;
    JSObjectSetPropertyAtIndex(c, view, 0, date, &ex);
    assert(!ex && JSObjectGetTypedArrayLength(c, view, NULL) == 0);
    run(c, "buf.resize(4)");
    assert(JSValueToBoolean(c, run(c, "v[0]===123 && conversions===1")));
    puts("numeric write conversions=1 out-of-bounds preserved=123");
}

static unsigned calls;
static JSValueRef nested(JSContextRef c, JSObjectRef f, JSObjectRef receiver,
    size_t count, const JSValueRef args[], JSValueRef *exception)
{
    (void)f;
    (void)receiver;
    (void)args;
    assert(!count);
    ++calls;
    JSGarbageCollect(c);
    JSStringRef code = JSStringCreateWithUTF8CString("throw reason");
    assert(!JSEvaluateScript(c, code, NULL, NULL, 1, exception));
    JSStringRelease(code);
    assert(*exception == run(c, "reason"));
    return JSValueMakeUndefined(c);
}

int main(void)
{
    JSGlobalContextRef c = JSGlobalContextCreate(NULL);
    JSValueRef ex = NULL;
    JSValueRef zero = JSValueMakeNumber(c, 0);
    JSObjectRef d = JSObjectMakeDate(c, 1, &zero, &ex);
    assert(d && !ex);
    JSValueProtect(c, d);
    assert(JSValueToNumber(c, call(c, d, "setTime", JSValueMakeNumber(c, 123)), NULL) == 123);
    put(c, "d", d);
    JSValueRef date = run(c, "d.setTime(86400000); d");
    assert(date == d && JSValueToNumber(c, call(c, d, "getTime", NULL), NULL) == 86400000);
    const char *friday = "'Fri Jan 02 1970 00:00:00 GMT+0000 (Coordinated Universal Time)'";
    equal(c, date, friday);
    equal(c, call(c, d, "toString", NULL), friday);
    run(c, "d.valueOf=()=>3; d.toString=()=>'key'; 0");
    JSObjectRef copy = JSObjectMakeDate(c, 1, &date, &ex);
    assert(copy && copy != d && !ex && JSValueToNumber(c, copy, NULL) == 86400000);
    JSObjectRef map = JSObjectMake(c, NULL, NULL);
    JSObjectSetPropertyForKey(c, map, d, copy, 0, &ex);
    assert(!ex && JSObjectGetPropertyForKey(c, map, run(c, "'key'"), &ex) == copy);
    JSValueRef parts[] = {run(c, "({valueOf(){return 2000}})"), zero, d};
    JSObjectRef partsDate = JSObjectMakeDate(c, 3, parts, &ex);
    assert(partsDate && !ex && JSValueToNumber(c, partsDate, NULL) == 946857600000.);
    puts("date methods slot key components");
    numeric_write(c);
    regexp_controls(c);

    JSValueRef input = run(c, "'x'");
    JSObjectRef r = JSObjectMakeRegExp(c, 1, &input, &ex);
    assert(r && !ex);
    JSValueProtect(c, r);
    assert(JSValueToBoolean(c, call(c, r, "test", input)));
    put(c, "r", r);
    JSValueRef regex = run(c, "r.compile('changed','gi'); r.lastIndex=9; r");
    assert(regex == r);
    equal(c, r, "'/changed/gi'");
    JSObjectRef clone = JSObjectMakeRegExp(c, 1, &regex, &ex);
    assert(clone && clone != r && !ex);
    put(c, "clone", clone);
    assert(JSValueToBoolean(c, run(c, "clone.lastIndex===0 && clone.source==='changed' && clone.flags==='gi'")));
    JSValueRef pattern = run(c, "var log=''; ({get [Symbol.match](){log+='m';return true},"
        "get constructor(){log+='c'},get source(){log+='s';return 'z'},get flags(){log+='f';return 'i'}})");
    JSObjectRef from = JSObjectMakeRegExp(c, 1, &pattern, &ex);
    assert(from && !ex);
    equal(c, from, "'/z/i'");
    assert(JSValueToBoolean(c, run(c, "log==='mcsf'")));
    run(c, "delete RegExp.prototype.global; 0");
    equal(c, r, "'/changed/i'");
    puts("regexp compile copy getters=mcsf deleted-flag");

    JSValueRef args[] = {
        run(c, "log=''; ({toString(){log+='s';return 'before'}})"),
        run(c, "var reason=new Uint8Array([42]); ({get cause(){log+='c';return reason}})") };
    JSObjectRef error = JSObjectMakeError(c, 2, args, &ex);
    assert(error && !ex);
    JSValueProtect(c, error);
    equal(c, call(c, error, "toString", NULL), "'Error: before'");
    put(c, "e", error);
    assert(JSValueToBoolean(c, run(c, "log==='sc' && e.cause===reason")));
    run(c, "Error.prototype.name='Live'; e.message='after'; 0");
    equal(c, error, "'Live: after'");
    run(c, "log=''; e.valueOf=()=>{log+='e';return '10'}; r.valueOf=()=>{log+='r';return '2'}; 0");
    assert(JSValueCompare(c, error, r, &ex) == kJSRelationConditionLessThan && !ex);
    assert(JSValueToBoolean(c, run(c, "log==='erre'")));
    puts("error cause getters=sc prototype relation=erre");

    put(c, "nested", JSObjectMakeFunctionWithCallback(c, NULL, nested));
    JSValueRef reason = run(c, "reason");
    args[1] = run(c, "({get cause(){return nested()}})");
    assert(!JSObjectMakeError(c, 2, args, &ex) && ex == reason);
    ex = NULL;
    JSValueRef bad = run(c, "({[Symbol.toPrimitive](){return nested()}})");
    assert(!JSObjectMakeDate(c, 1, &bad, &ex) && ex == reason);
    ex = NULL;
    bad = run(c, "({get [Symbol.match](){return nested()}})");
    assert(!JSObjectMakeRegExp(c, 1, &bad, &ex) && ex == reason);
    ex = NULL;
    run(c, "e.valueOf=nested; 0");
    assert(!JSValueIsEqual(c, error, zero, &ex) && ex == reason);
    ex = NULL;
    run(c, "Object.defineProperty(e,'message',{set(){nested()}}); d.toJSON=()=>nested(); 0");
    JSStringRef message = JSStringCreateWithUTF8CString("message");
    JSObjectSetProperty(c, error, message, zero, 0, &ex);
    JSStringRelease(message);
    assert(ex == reason);
    ex = NULL;
    assert(!JSValueCreateJSONString(c, d, 0, &ex) && ex == reason);
    assert(calls == 6 && JSValueToNumber(c, run(c, "reason[0]"), NULL) == 42);
    printf("nested throws=%u identity=1\n", calls);
    JSValueUnprotect(c, error);
    JSValueUnprotect(c, r);
    JSValueUnprotect(c, d);
    JSGlobalContextRelease(c);
}
