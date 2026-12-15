// SPDX-License-Identifier: BSD-3-Clause
// Every function whose reference implementation returns early for a NULL
// context. Each must do the same here and leave the exception slot alone.
#include "api.h"
#include <JavaScriptCore/JSContextRefPrivate.h>
#include <JavaScriptCore/JSBasePrivate.h>

extern void JSSynchronousGarbageCollectForDebugging(JSContextRef);

#define SHOW(call) do { long long r = (long long)(call); printf(#call " -> %lld %s\n", r, \
    X == MARK ? "-" : X ? "set" : "cleared"); X = MARK; } while (0)
#define RUN(call) do { call; printf(#call " %s\n", X == MARK ? "-" : "set"); X = MARK; } while (0)

int main(void) {
    open_context();
    JSStringRef s = str("x");
    JSObjectRef o = JSObjectMake(G, NULL, NULL);
    JSValueRef v = number(G, 1);
    JSClassDefinition d = kJSClassDefinitionEmpty;
    JSClassRef C = JSClassCreate(&d);

    SHOW(JSValueGetType(NULL, v));
    SHOW(JSValueIsUndefined(NULL, v));
    SHOW(JSValueIsNull(NULL, v));
    SHOW(JSValueIsNull(NULL, NULL));
    SHOW(JSValueIsBoolean(NULL, v));
    SHOW(JSValueIsNumber(NULL, v));
    SHOW(JSValueIsString(NULL, v));
    SHOW(JSValueIsObject(NULL, o));
    SHOW(JSValueIsSymbol(NULL, v));
    SHOW(JSValueIsBigInt(NULL, v));
    SHOW(JSValueIsArray(NULL, o));
    SHOW(JSValueIsDate(NULL, o));
    SHOW(JSValueIsObjectOfClass(NULL, o, C));
    SHOW(JSValueIsEqual(NULL, v, v, &X));
    SHOW(JSValueIsStrictEqual(NULL, v, v));
    SHOW(JSValueIsInstanceOfConstructor(NULL, v, o, &X));
    SHOW(JSValueCompare(NULL, v, v, &X));
    SHOW(JSValueCompareDouble(NULL, v, 1, &X));
    SHOW(JSValueCompareInt64(NULL, v, 1, &X));
    SHOW(JSValueCompareUInt64(NULL, v, 1, &X));
    SHOW(JSValueMakeUndefined(NULL) != NULL);
    SHOW(JSValueMakeNull(NULL) != NULL);
    SHOW(JSValueMakeBoolean(NULL, true) != NULL);
    SHOW(JSValueMakeNumber(NULL, 1) != NULL);
    SHOW(JSValueMakeString(NULL, s) != NULL);
    SHOW(JSValueMakeSymbol(NULL, s) != NULL);
    SHOW(JSBigIntCreateWithDouble(NULL, 1, &X) != NULL);
    SHOW(JSBigIntCreateWithInt64(NULL, 1, &X) != NULL);
    SHOW(JSBigIntCreateWithUInt64(NULL, 1, &X) != NULL);
    SHOW(JSBigIntCreateWithString(NULL, s, &X) != NULL);
    SHOW(JSValueMakeFromJSONString(NULL, s) != NULL);
    SHOW(JSValueCreateJSONString(NULL, v, 0, &X) != NULL);
    SHOW(JSValueToBoolean(NULL, v));
    SHOW(isnan(JSValueToNumber(NULL, v, &X)));
    SHOW(JSValueToInt32(NULL, v, &X));
    SHOW(JSValueToUInt32(NULL, v, &X));
    SHOW(JSValueToInt64(NULL, v, &X));
    SHOW(JSValueToUInt64(NULL, v, &X));
    SHOW(JSValueToStringCopy(NULL, v, &X) != NULL);
    SHOW(JSValueToObject(NULL, v, &X) != NULL);
    RUN(JSValueProtect(NULL, o));
    SHOW(JSObjectMake(NULL, NULL, NULL) != NULL);
    SHOW(JSObjectMake(NULL, C, NULL) != NULL);
    SHOW(JSObjectMakeFunctionWithCallback(NULL, s, NULL) != NULL);
    SHOW(JSObjectMakeConstructor(NULL, C, NULL) != NULL);
    SHOW(JSObjectMakeFunction(NULL, s, 0, NULL, s, NULL, 1, &X) != NULL);
    SHOW(JSObjectMakeArray(NULL, 0, NULL, &X) != NULL);
    SHOW(JSObjectMakeDate(NULL, 0, NULL, &X) != NULL);
    SHOW(JSObjectMakeError(NULL, 0, NULL, &X) != NULL);
    SHOW(JSObjectMakeRegExp(NULL, 0, NULL, &X) != NULL);
    SHOW(JSObjectMakeDeferredPromise(NULL, NULL, NULL, &X) != NULL);
    SHOW(JSObjectGetPrototype(NULL, o) != NULL);
    RUN(JSObjectSetPrototype(NULL, o, v));
    SHOW(JSObjectHasProperty(NULL, o, s));
    SHOW(JSObjectGetProperty(NULL, o, s, &X) != NULL);
    RUN(JSObjectSetProperty(NULL, o, s, v, 0, &X));
    SHOW(JSObjectHasPropertyForKey(NULL, o, v, &X));
    SHOW(JSObjectGetPropertyForKey(NULL, o, v, &X) != NULL);
    RUN(JSObjectSetPropertyForKey(NULL, o, v, v, 0, &X));
    SHOW(JSObjectDeletePropertyForKey(NULL, o, v, &X));
    SHOW(JSObjectGetPropertyAtIndex(NULL, o, 0, &X) != NULL);
    RUN(JSObjectSetPropertyAtIndex(NULL, o, 0, v, &X));
    SHOW(JSObjectDeleteProperty(NULL, o, s, &X));
    SHOW(JSObjectCopyPropertyNames(NULL, o) != NULL);
    SHOW(JSContextGetGlobalObject(NULL) != NULL);
    SHOW(JSContextGetGroup(NULL) != NULL);
    SHOW(JSContextGetGlobalContext(NULL) != NULL);
    SHOW(JSGlobalContextCopyName(NULL) != NULL);
    RUN(JSGlobalContextSetName(NULL, s));
    SHOW(JSGlobalContextIsInspectable(NULL));
    RUN(JSGlobalContextSetInspectable(NULL, true));
    SHOW(JSGlobalContextGetRemoteInspectionEnabled(NULL));
    RUN(JSGlobalContextSetRemoteInspectionEnabled(NULL, true));
    SHOW(JSEvaluateScript(NULL, s, NULL, NULL, 1, &X) != NULL);
    SHOW(JSCheckScriptSyntax(NULL, s, NULL, 1, &X));
    RUN(JSGarbageCollect(NULL));

    JSClassRelease(C);
    JSStringRelease(s);
    close_context();
    return 0;
}
