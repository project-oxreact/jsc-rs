// SPDX-License-Identifier: BSD-3-Clause
// The review probe: one static function replaced by a script getter, read and
// unread, with an ordinary accessor as the identity control.
#include "probe.h"
static JSValueRef method(JSContextRef c, JSObjectRef f, JSObjectRef self, size_t n, const JSValueRef a[], JSValueRef *e) {
    (void)f; (void)self; (void)n; (void)a; (void)e;
    return JSValueMakeNumber(c, 42);
}
int main(void) {
    static const JSStaticFunction functions[] = {{"answer", method, 0}, {NULL, NULL, 0}};
    JSClassDefinition d = kJSClassDefinitionEmpty;
    d.staticFunctions = functions;
    JSClassRef cls = JSClassCreate(&d);
    for (int warm=0;warm<=1;warm++) {
        G = JSGlobalContextCreate(NULL);
        define("o", JSObjectMake(G, cls, NULL));
        ev("var p=Object.getPrototypeOf(o), hits=0; var control={}; function get(){++hits;return this===p?91:11} function install(x, fn){Object.defineProperty(x,'answer',{get:fn, configurable:true})}; install(control,get); var c=Object.getOwnPropertyDescriptor(control,'answer'); [c.get===get,hits,control.answer,hits].join()");
        if (warm) ev("o.answer()");
        ev("install(p,get); hits=0; var desc=Object.getOwnPropertyDescriptor(p,'answer'); [desc.value,typeof desc.get,hits].join()");
        ev("hits=0; var r=Reflect.getOwnPropertyDescriptor(p,'answer'); [r.value,typeof r.get,hits].join()");
        ev("hits=0; [p.answer,hits,o.answer,hits].join()");
        ev("var token={}; install(p, function(){++hits;throw token}); hits=0; try { Object.getOwnPropertyDescriptor(p,'answer'); 'missed' } catch(e){[e===token,hits].join()}");
        ev("hits=0; try { p.answer; 'missed' } catch(e){[e===token,hits].join()}");
        JSGlobalContextRelease(G);
    }
    JSClassRelease(cls);
    return 0;
}
