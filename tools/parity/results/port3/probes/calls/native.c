#define _POSIX_C_SOURCE 200809L
#include <JavaScriptCore/JavaScript.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
static long long now(void){
    struct timespec t;
    if(clock_gettime(CLOCK_MONOTONIC,&t))abort();
    return t.tv_sec*1000000000LL+t.tv_nsec;
}
static JSValueRef invoke(JSContextRef c, JSObjectRef fn, JSValueRef *args,int arity){
    JSValueRef e=NULL;
    JSValueRef r=JSObjectCallAsFunction(c,fn,NULL,arity,args,&e);
    if(!r||e){fprintf(stderr,"failed call\n");exit(2);}
    return r;
}
int main(int argc,char **argv){
    if(argc!=5)return 1;
    int arity=atoi(argv[2]), calls=atoi(argv[3]), rounds=atoi(argv[4]); if(arity<0||arity>3)return 1;
    JSGlobalContextRef c=JSGlobalContextCreate(NULL);
    JSStringRef s=JSStringCreateWithUTF8CString(argv[1]);
    JSValueRef e=NULL,v=JSEvaluateScript(c,s,NULL,NULL,1,&e);
    if(!v||e||!JSValueIsObject(c,v))return 2;
    JSStringRelease(s);JSValueProtect(c,v);
    JSObjectRef fn=JSValueToObject(c,v,NULL);
    JSValueRef args[8];
    for(int j=0;j<8;j++)args[j]=JSValueMakeNumber(c,j+1);
    for(int batch=-3;batch<rounds;batch++){
        double sum=0;
        long long start=now();
        for(int i=0;i<calls;i++){
            JSValueRef value=invoke(c,fn,args,arity);
            if(!JSValueIsNumber(c,value))return 3;
            sum+=JSValueToNumber(c,value,NULL);
        }
        long long delta=now()-start;
        printf("%d\t%lld\t%.17g\n",batch,delta,sum);
    }
    JSValueUnprotect(c,v);JSGlobalContextRelease(c);
}
