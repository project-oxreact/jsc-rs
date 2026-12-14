// SPDX-License-Identifier: BSD-3-Clause
// Paired JSC C API control for app.rs. Each invocation owns one realm.
#define _POSIX_C_SOURCE 200809L
#include <JavaScriptCore/JavaScript.h>
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

static size_t arity, effects;
static uint64_t setup, host_ns, consume_ns;

static void fail(const char *message)
{
    fprintf(stderr, "%s\n", message);
    exit(1);
}

static uint64_t now_ns(void)
{
    struct timespec t;
    if (clock_gettime(CLOCK_MONOTONIC, &t))
        fail("clock_gettime failed");
    return (uint64_t)t.tv_sec * 1000000000 + t.tv_nsec;
}

static double number(JSContextRef ctx, JSValueRef value)
{
    if (!value || !JSValueIsNumber(ctx, value))
        fail("expected a number");
    return JSValueToNumber(ctx, value, NULL);
}

static JSValueRef host(JSContextRef ctx, JSObjectRef fn, JSObjectRef receiver,
    size_t argc, const JSValueRef args[], JSValueRef *exception)
{
    (void)fn;
    (void)receiver;
    (void)exception;
    if (argc != arity)
        fail("callback arity mismatch");
    uint64_t start = setup ? now_ns() : 0;
    ++effects;
    const double weights[] = { 1, 10, 100 };
    double result = 1;
    for (size_t i = 0; i < argc; ++i)
        result += weights[i] * number(ctx, args[i]);
    JSValueRef answer = JSValueMakeNumber(ctx, result);
    if (setup)
        host_ns += now_ns() - start;
    return answer;
}

static JSObjectRef prepare(JSContextRef ctx, const char *source)
{
    JSValueRef ex = NULL;
    JSStringRef key = JSStringCreateWithUTF8CString("host");
    JSObjectRef callback = JSObjectMakeFunctionWithCallback(ctx, key, host);
    JSObjectSetProperty(ctx, JSContextGetGlobalObject(ctx), key, callback,
        kJSPropertyAttributeDontEnum, &ex);
    JSStringRelease(key);
    if (ex)
        fail("installing host failed");
    JSStringRef script = JSStringCreateWithUTF8CString(source);
    uint64_t before = setup ? now_ns() : 0;
    JSValueRef value = JSEvaluateScript(ctx, script, NULL, NULL, 1, &ex);
    if (setup)
        fprintf(stderr, "driver setup_ns=%" PRIu64 " evaluate_ns=%" PRIu64 "\n",
            before - setup, now_ns() - before);
    JSStringRelease(script);
    if (ex || !value || !JSValueIsObject(ctx, value))
        fail("evaluating callback failed");
    JSObjectRef fn = JSValueToObject(ctx, value, &ex);
    if (ex || !fn || !JSObjectIsFunction(ctx, fn))
        fail("expected a function");
    JSValueProtect(ctx, fn);
    return fn;
}

int main(int argc, char **argv)
{
    if (argc != 8)
        fail("expected source, arity, calls, warmups, rounds, checksum, callbacks");
    arity = strtoul(argv[2], NULL, 10);
    size_t calls = strtoul(argv[3], NULL, 10);
    size_t warmups = strtoul(argv[4], NULL, 10);
    size_t rounds = strtoul(argv[5], NULL, 10);
    uint64_t expected = strtoull(argv[6], NULL, 10);
    size_t callbacks = strtoul(argv[7], NULL, 10);
    if (arity > 3 || !calls || !warmups || !rounds)
        fail("invalid workload");

    setup = getenv("JSCRS_BENCH_SETUP") ? now_ns() : 0;
    JSGlobalContextRef ctx = JSGlobalContextCreate(NULL);
    JSObjectRef fn = prepare(ctx, argv[1]);
    JSValueRef inputs[8][3];
    for (size_t i = 0; i < 8; ++i)
        for (size_t j = 0; j < 3; ++j)
            inputs[i][j] = JSValueMakeNumber(ctx, 1 + i + 10 * j);

    for (size_t batch = 0; batch < warmups + rounds; ++batch) {
        effects = 0;
        double sum = 0;
        uint64_t start = batch >= warmups ? now_ns() : 0;
        for (size_t i = 0; i < calls; ++i) {
            JSValueRef ex = NULL;
            JSValueRef value = JSObjectCallAsFunction(ctx, fn, NULL, arity, inputs[i % 8], &ex);
            if (ex)
                fail("retained call threw");
            uint64_t consume = setup ? now_ns() : 0;
            sum += number(ctx, value);
            if (setup)
                consume_ns += now_ns() - consume;
        }
        uint64_t elapsed = batch >= warmups ? now_ns() - start : 0;
        if (sum != (double)expected || effects != callbacks) {
            fprintf(stderr, "batch %zu: unexpected checksum %.17g or callbacks %zu\n", batch, sum, effects);
            return 1;
        }
        printf("%zu\t%" PRIu64 "\t%.0f\t%zu\n", batch, elapsed, sum, effects);
    }
    if (setup)
        fprintf(stderr, "driver host_ns=%" PRIu64 " consume_ns=%" PRIu64 "\n", host_ns, consume_ns);
    JSValueUnprotect(ctx, fn);
    JSGlobalContextRelease(ctx);
    return 0;
}
