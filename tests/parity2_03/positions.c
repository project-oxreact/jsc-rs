// SPDX-License-Identifier: BSD-3-Clause
// URL and line metadata of evaluation and syntax checking, named classes in
// errors, and positions of errors which cross nested C callbacks. The output
// must equal the reference's. Parser message wording belongs to the parser, so
// a SyntaxError from parsing is compared by name and position only.
#include <JavaScriptCore/JavaScript.h>
#include <limits.h>
#include <stdio.h>
#include <string.h>
static JSStringRef S(const char *s){return JSStringCreateWithUTF8CString(s);}
static void show(JSContextRef c,const char *label,JSValueRef v){
    char out[2048]={0};
    if(!v){printf("%s=[null]",label);return;}
    JSValueRef e=NULL;
    JSStringRef str=JSValueToStringCopy(c,v,&e);
    if(str){JSStringGetUTF8CString(str,out,sizeof out); JSStringRelease(str);}
    for(char*p=out;*p;p++) if(*p=='\n') *p='|';
    printf("%s=%s",label,str?out:"[nostr]");
}
// Script cases which fail in eval, Function or a syntax check.
static int parsing;
static int parser_error(JSContextRef c,JSValueRef e){
    if(!parsing||!JSValueIsObject(c,e))return 0;
    JSStringRef k=S("name");
    JSValueRef v=JSObjectGetProperty(c,(JSObjectRef)e,k,NULL);
    JSStringRelease(k);
    JSStringRef t=JSValueToStringCopy(c,v,NULL);
    int result=t&&JSStringIsEqualToUTF8CString(t,"SyntaxError");
    if(t)JSStringRelease(t);
    return result;
}
static void fields(JSContextRef c,JSValueRef e){
    if(!e){printf("noexc\n");return;}
    if(parser_error(c,e)) printf("v=SyntaxError"); else show(c,"v",e);
    if(JSValueIsObject(c,e)){
        JSObjectRef o=(JSObjectRef)e;
        const char *keys[]={"line","column","sourceURL","stack"};
        for(int i=0;i<4;i++){JSStringRef k=S(keys[i]);
            printf(" ");
            if(JSObjectHasProperty(c,o,k)) show(c,keys[i],JSObjectGetProperty(c,o,k,NULL));
            else printf("%s=-",keys[i]);
            JSStringRelease(k);}
    }
    printf("\n");
}
static JSValueRef eval(JSContextRef c,const char*src,const char*url,int line,JSValueRef*e){
    JSStringRef s=S(src),u=url?S(url):NULL;
    JSValueRef v=JSEvaluateScript(c,s,NULL,u,line,e);
    JSStringRelease(s); if(u)JSStringRelease(u);
    return v;
}
static void run(JSContextRef c,const char*src,const char*url,int line){
    JSValueRef e=NULL,v=eval(c,src,url,line,&e);
    printf("[%s] ",src);
    if(e) fields(c,e); else { show(c,"ok",v); printf("\n"); }
}
static void check(JSContextRef c,const char*src,const char*url,int line){
    JSStringRef s=S(src),u=url?S(url):NULL;
    JSValueRef e=NULL; bool ok=JSCheckScriptSyntax(c,s,u,line,&e);
    printf("[check %s line=%d] ok=%d ",src,line,ok);
    if(e) fields(c,e); else printf("noexc\n");
    JSStringRelease(s); if(u)JSStringRelease(u);
}
static JSValueRef text(JSContextRef c,const char*s){JSStringRef j=S(s);JSValueRef v=JSValueMakeString(c,j);JSStringRelease(j);return v;}
static void define(JSContextRef c,const char*name,JSValueRef v){JSStringRef n=S(name);JSObjectSetProperty(c,JSContextGetGlobalObject(c),n,v,0,NULL);JSStringRelease(n);}
static void host(JSContextRef c,const char*name,JSObjectCallAsFunctionCallback cb){JSStringRef n=S(name);define(c,name,JSObjectMakeFunctionWithCallback(c,n,cb));JSStringRelease(n);}
#define CB(name) static JSValueRef name(JSContextRef c,JSObjectRef f,JSObjectRef t,size_t n,const JSValueRef a[],JSValueRef*e)
CB(inner_eval){ return eval(c,"\nthrow new Error('inner')","inner.js",500,e); }
CB(inner_syntax){ return eval(c,"var a;\nvar = 1","broken.js",600,e); }
CB(inner_check){ JSStringRef s=S("x = )"),u=S("checked.js"); JSCheckScriptSyntax(c,s,u,700,e); JSStringRelease(s); JSStringRelease(u); return JSValueMakeUndefined(c); }
CB(inner_call){ JSStringRef k=S("thrower"); JSValueRef fn=JSObjectGetProperty(c,JSContextGetGlobalObject(c),k,NULL); JSStringRelease(k); return JSObjectCallAsFunction(c,(JSObjectRef)fn,NULL,0,NULL,e); }
CB(make_error){ JSValueRef m=text(c,"made in callback"); *e=JSObjectMakeError(c,1,&m,NULL); return JSValueMakeUndefined(c); }
CB(return_error){ JSValueRef m=text(c,"returned by callback"); return JSObjectMakeError(c,1,&m,NULL); }
CB(throw_string){ *e=text(c,"plain"); return JSValueMakeUndefined(c); }
CB(throw_typed){ *e=eval(c,"new RangeError('value')","value.js",800,NULL); return NULL; }
CB(second){ return eval(c,"\n\nfirst()","second.js",900,e); }
CB(reentry){ JSValueRef x=NULL; eval(c,"throw new Error('swallowed')","gone.js",1000,&x); return eval(c,"new Error('after')","after.js",1100,e); }
static void nested(void){
    JSGlobalContextRef c=JSGlobalContextCreate(NULL);
    host(c,"first",inner_eval); host(c,"syntax",inner_syntax); host(c,"checkIt",inner_check);
    host(c,"callIt",inner_call); host(c,"makeError",make_error); host(c,"returnError",return_error);
    host(c,"throwString",throw_string); host(c,"throwTyped",throw_typed); host(c,"second",second); host(c,"reentry",reentry);
    eval(c,"function thrower(){\n  throw new TypeError('library')\n}","lib.js",40,NULL);
    const char*cases[]={"first()","second()","syntax()","checkIt()","callIt()","makeError()","returnError()",
        "throwString()","throwTyped()","reentry()",
        "\n\ntry { first() } catch (x) { x }","try { makeError() } catch (x) { x }","try { second() } catch (x) { throw x }",
        "try { first() } catch (x) { throw new Error('wrapped') }","(function outer(){ return makeError() })()",
        "[1].map(function m(){ return returnError() })[0]","eval('first()')","Function('return makeError()')()",
        "eval('var = 2')","\nFunction('var = 3')","try { eval('(') } catch (x) { x }"};
    for(unsigned i=0;i<sizeof cases/sizeof *cases;i++){
        parsing=strstr(cases[i],"var =")!=NULL||strstr(cases[i],"eval('(')")!=NULL;
        run(c,cases[i],"outer.js",10);
    }
    parsing=0;
    JSValueRef m=text(c,"outside");
    printf("[make outside] "); fields(c,JSObjectMakeError(c,1,&m,NULL));
    JSGlobalContextRelease(c);
}
static JSValueRef fail(JSContextRef c,const char*what,JSValueRef*e){
    char src[96]; snprintf(src,sizeof src,"\nthrow new Error('%s')",what);
    return eval(c,src,"callback.js",300,e);
}
static bool has_property(JSContextRef c,JSObjectRef o,JSStringRef n){return JSStringIsEqualToUTF8CString(n,"seen");}
static JSValueRef get_property(JSContextRef c,JSObjectRef o,JSStringRef n,JSValueRef*e){return JSStringIsEqualToUTF8CString(n,"seen")?fail(c,"get",e):NULL;}
static bool set_property(JSContextRef c,JSObjectRef o,JSStringRef n,JSValueRef v,JSValueRef*e){if(!JSStringIsEqualToUTF8CString(n,"seen"))return false;fail(c,"set",e);return true;}
static bool delete_property(JSContextRef c,JSObjectRef o,JSStringRef n,JSValueRef*e){if(!JSStringIsEqualToUTF8CString(n,"seen"))return false;fail(c,"delete",e);return true;}
static JSValueRef call_it(JSContextRef c,JSObjectRef f,JSObjectRef t,size_t n,const JSValueRef a[],JSValueRef*e){return fail(c,"call",e);}
static JSObjectRef construct_it(JSContextRef c,JSObjectRef f,size_t n,const JSValueRef a[],JSValueRef*e){fail(c,"construct",e);return NULL;}
static bool has_instance(JSContextRef c,JSObjectRef f,JSValueRef v,JSValueRef*e){fail(c,"instanceof",e);return false;}
static JSValueRef convert(JSContextRef c,JSObjectRef o,JSType t,JSValueRef*e){return fail(c,"convert",e);}
static JSValueRef lazy(JSContextRef c,JSObjectRef o,JSStringRef n,JSValueRef*e){
    if(JSStringIsEqualToUTF8CString(n,"made")){JSValueRef m=text(c,"made in getter");return JSObjectMakeError(c,1,&m,NULL);}
    if(JSStringIsEqualToUTF8CString(n,"thrown")){JSValueRef m=text(c,"thrown in getter");*e=JSObjectMakeError(c,1,&m,NULL);return JSValueMakeUndefined(c);}
    return NULL;
}
static void convert_in_c(JSContextRef c,const char*label,JSValueRef v){
    JSValueRef e=NULL; printf("[c %s] ",label); show(c,"string",v); printf(" number=%g\n",JSValueToNumber(c,v,&e));
}
static void proxied(void){
    JSGlobalContextRef c=JSGlobalContextCreate(NULL);
    JSClassDefinition d=kJSClassDefinitionEmpty; d.className="Lazy"; d.getProperty=lazy;
    JSClassRef k=JSClassCreate(&d);
    JSObjectRef q=JSObjectMake(c,k,NULL);
    define(c,"q",q);
    const char*cases[]={"q()","new q","q.missing()","q.made","\nq.thrown","({}) instanceof q","q instanceof Object","String(q)",
        "Object.prototype.toString.call(q)","(function read(){ return q.made })()"};
    for(unsigned i=0;i<sizeof cases/sizeof *cases;i++) run(c,cases[i],"lazy.js",70);
    convert_in_c(c,"unexposed",JSObjectMake(c,k,NULL));
    convert_in_c(c,"exposed",q);
    JSValueRef x=NULL; eval(c,"q.toString = function(){ return '42' }","set.js",1,&x);
    convert_in_c(c,"overridden",q);
    JSClassRelease(k);
    JSGlobalContextRelease(c);
}
static void named(const char*name){
    JSGlobalContextRef c=JSGlobalContextCreate(NULL);
    JSClassDefinition d=kJSClassDefinitionEmpty; d.className=name;
    JSClassRef plain=JSClassCreate(&d);
    define(c,"plain",JSObjectMake(c,plain,NULL));
    define(c,"Plain",JSObjectMakeConstructor(c,plain,NULL));
    d.hasProperty=has_property; d.getProperty=get_property; d.setProperty=set_property; d.deleteProperty=delete_property;
    d.callAsFunction=call_it; d.callAsConstructor=construct_it; d.hasInstance=has_instance; d.convertToType=convert;
    JSClassRef full=JSClassCreate(&d);
    define(c,"full",JSObjectMake(c,full,NULL));
    printf("== class %s\n",name?name:"(null)");
    const char*cases[]={"plain()","new plain","plain.missing()","plain.missing.deeper","({}) instanceof plain",
        "plain instanceof Plain","'x' in plain","new Plain","Plain()","Plain.name","typeof Plain","typeof plain",
        "Object.prototype.toString.call(plain)","String(plain)","'' + plain","plain.toString()","plain.constructor.name",
        "Object.getPrototypeOf(plain).constructor","plain[Symbol.toStringTag]","null.x","var o = plain; o.a.b",
        "full.seen","function store(){\n full.seen = 1 } store()","delete full.seen","full()","new full","({}) instanceof full","'' + full","+full",
        "try { full.seen } catch (x) { x }","(() => full())()","full.other()"};
    for(unsigned i=0;i<sizeof cases/sizeof *cases;i++) run(c,cases[i],"named.js",20);
    JSClassRelease(plain); JSClassRelease(full);
    JSGlobalContextRelease(c);
}
static void syntax(void){
    JSGlobalContextRef c=JSGlobalContextCreate(NULL);
    const char*cases[]={"var a = 'x","a\n/* open","var r = /ab","`one\ntwo","return 1","break","continue","x = ) ",
        "1 = 2","a++ = 1","'use strict'; with (a) {}","'use strict'; var eval","let a; let a","const b","({__proto__:1, __proto__:2})",
        "function f(a, a) { 'use strict' }","new.target","super()","yield 1; function* g(){ yield = 1 }","a => { await 1 }; async () => await",
        "for (let x of) ;","class A { constructor(){} constructor(){} }","if (a) else","@","#!x\n)","var \\u0061 = 1; )","0b2","1_000_","if(1){","}","a.\n\n1"};
    parsing=1;
    for(unsigned i=0;i<sizeof cases/sizeof *cases;i++) check(c,cases[i],"syntax.js",30);
    check(c,"ok = 1","syntax.js",30);
    check(c,"throw 1","syntax.js",30);
    check(c,")",NULL,1);
    check(c,"\n)","",-3);
    check(c,"\n\n)","é.js",2147483647);
    parsing=0;
    JSGlobalContextRelease(c);
}
// Each source, starting line and URL, checked and evaluated.
static void position(JSContextRef c,const char*label,JSValueRef e){
    if(!e){printf("%s ok\n",label);return;}
    const char*keys[]={"message","line","column","sourceURL","stack"};
    printf("%s",label);
    for(int i=0;i<5;i++){JSStringRef k=JSStringCreateWithUTF8CString(keys[i]);JSValueRef v=JSObjectGetProperty(c,(JSObjectRef)e,k,NULL);JSStringRelease(k);
        JSStringRef t=JSValueToStringCopy(c,v,NULL);char b[200]="?";if(t){JSStringGetUTF8CString(t,b,sizeof b);JSStringRelease(t);}
        for(char*p=b;*p;p++)if(*p=='\n')*p='|';
        printf(" %s=%s",keys[i],JSValueIsUndefined(c,v)?"-":b);}
    JSStringRef u=JSStringCreateWithUTF8CString("sourceURL");
    printf(" hasURL=%d\n",JSObjectHasProperty(c,(JSObjectRef)e,u));
    JSStringRelease(u);
}
static void matrix(void){
    JSGlobalContextRef c=JSGlobalContextCreate(NULL);
    const char*sources[]={")","\n)","\n\n)","throw new Error('r')","\nthrow new Error('r')","\n\nthrow new Error('r')","`a\nb","'a\n","/*\n\n","`${1\n}","x = (\n","\"abc","`abc\n\n","if (1) {\n"};
    int lines[]={INT_MIN,-3,0,1,30,INT_MAX-1,INT_MAX};
    const char*urls[]={NULL,"","u.js"};
    for(unsigned s=0;s<sizeof sources/sizeof *sources;s++)for(unsigned l=0;l<sizeof lines/sizeof *lines;l++)for(int u=0;u<3;u++){
        if(u<2&&(l!=4&&l!=1))continue;
        JSStringRef src=JSStringCreateWithUTF8CString(sources[s]),url=urls[u]?JSStringCreateWithUTF8CString(urls[u]):NULL;
        char label[80]; JSValueRef e=NULL;
        snprintf(label,sizeof label,"check s%u l=%d u%d",s,lines[l],u);
        JSCheckScriptSyntax(c,src,url,lines[l],&e); position(c,label,e);
        e=NULL; snprintf(label,sizeof label,"eval  s%u l=%d u%d",s,lines[l],u);
        JSEvaluateScript(c,src,NULL,url,lines[l],&e); position(c,label,e);
        JSStringRelease(src); if(url)JSStringRelease(url);
    }
    JSGlobalContextRelease(c);
}

int main(void){
    nested();
    named("Named");
    named("é ü😀");
    named("");
    named(NULL);
    proxied();
    syntax();
    matrix();
    return 0;
}
