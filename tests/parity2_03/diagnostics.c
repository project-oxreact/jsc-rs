// SPDX-License-Identifier: BSD-3-Clause
// Source positions of errors through each C entry point that takes a URL or
// a starting line. Run against each library; the outputs must be equal.
#include <JavaScriptCore/JavaScript.h>
#include <stdio.h>
#include <stdlib.h>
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
static void fields(JSContextRef c,JSValueRef e){
    if(!e){printf("noexc\n");return;}
    show(c,"v",e);
    if(JSValueIsObject(c,e)){
        JSObjectRef o=(JSObjectRef)e;
        const char *keys[]={"line","column","sourceURL","stack"};
        for(int i=0;i<4;i++){JSStringRef k=S(keys[i]);
            printf(" ");
            show(c,keys[i],JSObjectGetProperty(c,o,k,NULL));
            printf(" has=%d",JSObjectHasProperty(c,o,k));
            JSStringRelease(k);}
        JSPropertyNameArrayRef n=JSObjectCopyPropertyNames(c,o);
        printf(" enum=%zu",JSPropertyNameArrayGetCount(n));
        JSPropertyNameArrayRelease(n);
    }
    printf("\n");
}
static void run(JSContextRef c,const char *src,const char *url,int line){
    JSStringRef s=S(src),u=url?S(url):NULL;
    JSValueRef e=NULL; JSValueRef v=JSEvaluateScript(c,s,NULL,u,line,&e);
    printf("[eval %s url=%s line=%d] ",src,url?url:"-",line);
    if(e) fields(c,e); else { show(c,"ok",v); if(v&&JSValueIsObject(c,v)){printf(" ;"); fields(c,v);} else printf("\n"); }
    e=NULL; bool ok=JSCheckScriptSyntax(c,s,u,line,&e);
    if(!ok){printf("  check ok=0 "); fields(c,e);}
    JSStringRelease(s); if(u)JSStringRelease(u);
}
#include <JavaScriptCore/JSScriptRefPrivate.h>
static JSValueRef ev(JSContextRef c,const char*src,const char*url,int line){JSStringRef s=S(src),u=url?S(url):NULL;JSValueRef e=NULL,v=JSEvaluateScript(c,s,NULL,u,line,&e);if(e){printf("threw ");fields(c,e);}return v;}
static void mk(JSContextRef c,const char*body,const char*url,int line){
    JSStringRef n=S("fn"),b=S(body),u=url?S(url):NULL,p=S("a");JSValueRef e=NULL;
    JSObjectRef f=JSObjectMakeFunction(c,n,1,&p,b,u,line,&e);
    printf("[make %s url=%s line=%d] ",body,url?url:"-",line);
    if(e){fields(c,e);return;}
    JSValueRef r=JSObjectCallAsFunction(c,f,NULL,0,NULL,&e);
    if(e)fields(c,e);else if(r&&JSValueIsObject(c,r))fields(c,r);else printf("ok\n");
}
static void sc(JSContextGroupRef g,JSContextRef c,const char*src,const char*url,int line){
    JSStringRef s=S(src),u=url?S(url):NULL,msg=NULL;int el=-1;
    JSScriptRef sr=JSScriptCreateFromString(g,u,line,s,&msg,&el);
    printf("[script %s url=%s line=%d] ",src,url?url:"-",line);
    if(!sr){printf("errline=%d\n",el);return;}
    JSValueRef e=NULL,v=JSScriptEvaluate(c,sr,NULL,&e);
    if(e)fields(c,e);else if(v&&JSValueIsObject(c,v))fields(c,v);else printf("ok\n");
}
static void evaluate(void){
    JSGlobalContextRef c=JSGlobalContextCreate(NULL);
    run(c,"throw new Error('test')","case.js",41);
    run(c,"\n\n  throw new TypeError('t')","case.js",41);
    run(c,"throw new Error('test')",NULL,41);
    run(c,"throw new Error('test')","",41);
    run(c,"throw new Error('test')","case.js",0);
    run(c,"throw new Error('test')","case.js",-5);
    run(c,"throw new Error('test')","case.js",1);
    run(c,"null.x","case.js",7);
    run(c,"\nundefinedName","case.js",7);
    run(c,"throw 5","case.js",7);
    run(c,"new Error('made')","case.js",10);
    run(c,"function f(){\n throw new Error('in f')\n}","a.js",100);
    run(c,"f()","b.js",5);
    run(c,"\nf()","b.js",5);
    run(c,"function g(){ return new Error('g') }","a.js",100);
    run(c,"g()","b.js",5);
    run(c,"var x = 1;\nvar y = ;","bad.js",41);
    run(c,"1 +","bad.js",41);
    run(c,"1 +",NULL,41);
    run(c,"eval('throw new Error(1)')","case.js",9);
    run(c,"eval('\\n\\nnew Error(1)')","case.js",9);
    run(c,"Function('throw new Error(1)')()","case.js",9);
    run(c,"Function('\\n\\n return new Error(1)')()","case.js",9);
    run(c,"throw new Error('test')\n//# sourceURL=magic.js","case.js",9);
    run(c,"new Error('test')\n//# sourceURL=magic.js",NULL,9);
    run(c,"var e2; try{ null.x }catch(e){e2=e}; e2","case.js",12);
    run(c,"(()=>{ return new Error('arrow') })()","case.js",12);
    run(c,"var p; [1].map(function cb(){ p=new Error('cb') }); p","case.js",12);
    run(c,"throw new Error('test')","dir/with space%20.js",2147483647);
    run(c,"\nthrow new Error('test')","case.js",2147483647);
    run(c,"'é'; throw new Error('u')","é\xf0\x9f\x98\x80.js",3);
    JSGlobalContextRelease(c);
}
static void entries(void){
    JSContextGroupRef g=JSContextGroupCreate();
    JSGlobalContextRef c=JSGlobalContextCreateInGroup(g,NULL);
    mk(c,"throw new Error('m')","m.js",30);
    mk(c,"\n\nreturn new Error('m')","m.js",30);
    mk(c,"return new Error('m')",NULL,30);
    mk(c,"return )","m.js",30);
    mk(c,"return 1\n+ )","m.js",0);
    sc(g,c,"throw new Error('s')","s.js",20);
    sc(g,c,"\nnew Error('s')",NULL,20);
    sc(g,c,"1 +","s.js",20);
    ev(c,"let dup = 1","d.js",3);
    ev(c,"\nlet dup = 2","d.js",3);
    ev(c,"function thrower(){throw new RangeError('deep')}","lib.js",50);
    JSStringRef k=S("thrower");JSValueRef t=JSObjectGetProperty(c,JSContextGetGlobalObject(c),k,NULL);
    JSValueRef e=NULL;JSObjectCallAsFunction(c,(JSObjectRef)t,NULL,0,NULL,&e);printf("[direct call] ");fields(c,e);
    ev(c,"[1].map(1)","n.js",81);
    ev(c,"JSON.parse('{')","n.js",82);
    ev(c,"throw new Error('a', {cause:1})","n.js",83);
    ev(c,"class A { constructor(){ throw new Error('ctor') } } new A","n.js",84);
    ev(c,"var er = new Error('r'); er.line = 1; throw er","n.js",86);
    ev(c,"async function af(){ await 0; throw new Error('async') } var got; af().catch(x=>got=x)","as.js",90);
    JSValueRef got=ev(c,"got","q.js",1);printf("[async] ");fields(c,got);
    JSGlobalContextRelease(c);
    JSContextGroupRelease(g);
}
int main(void){
    evaluate();
    entries();
    return 0;
}
