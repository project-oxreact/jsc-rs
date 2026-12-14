// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    compiler::{self, compile},
    interpreter::Error,
};
use std::process::Command;

const CASES: &[(&str, &str)] = &[
    (
        "let p=Promise.resolve(3);
         for(let c of [Function.prototype,Promise.resolve,Proxy.revocable]){
         try{Promise.withResolvers.call(c)}catch(e){print(e.name,e.message)}
         p.constructor={[Symbol.species]:c};try{p.then()}catch(e){print(e.name,e.message)}}",
        "TypeError argument is not a constructor\nTypeError |this|.constructor[Symbol.species] is not a constructor\nTypeError argument is not a constructor\nTypeError |this|.constructor[Symbol.species] is not a constructor\nTypeError argument is not a constructor\nTypeError |this|.constructor[Symbol.species] is not a constructor",
    ),
    (
        "function save(exec){let obj={x:17};exec(v=>print(obj.x+v),v=>print('bad',v))}
         function retire(v){return ()=>v}function C(exec){save(exec);let a=new Array(1200);
         for(let i=0;i<56;i++)retire.apply(null,a);fullGC()}
         Promise.resolve.call(C,25)",
        "42",
    ),
    (
        "let p=Promise.resolve(3);let q=new Promise(r=>r(p));
         function C(exec){print('construct');exec(v=>print('resolved',v),e=>print('rejected',e))}
         p.constructor={get [Symbol.species](){print('species');return C}};
         q.then(print);print('sync');fullGC()",
        "sync\nspecies\nconstruct\nresolved undefined\n3",
    ),
    (
        "let g=Promise.withResolvers();let log=[];
         class C extends Promise{static get [Symbol.species](){log.push('species');return Promise}}
         let q=C.reject('first').finally(()=>g.promise);
         q.catch(x=>{log.push(x);print(log.join(','))});drainMicrotasks();gc();g.reject('last')",
        "species,species,last",
    ),
    (
        "class P extends Promise{}class Q extends P{}
         let p=new Q(r=>r(4)),q=p.then(x=>x+1);
         print(Object.getPrototypeOf(P)===Promise,Object.getPrototypeOf(Q.prototype)===P.prototype);
         print(p instanceof Q,p instanceof P,p instanceof Promise,Object.getPrototypeOf(p)===Q.prototype,p.constructor===Q,Q[Symbol.species]===Q);
         print(Q.resolve(p)===p,P.resolve(p)===p,q instanceof Q);q.then(print)",
        "true true\ntrue true true true true true\ntrue false true\n5",
    ),
    (
        "let Base=Promise;class P extends Base{tag=7;constructor(e){print('new',new.target===P);super(e);print(this.tag)}static get [Symbol.species](){print('base');return Promise}}
         let c=P.withResolvers();print(c.promise instanceof P);let v=c.promise.then(x=>x+1);print(v instanceof P,v instanceof Promise);c.resolve(4);v.then(print)",
        "new true\n7\ntrue\nbase\nfalse true\n5",
    ),
    (
        "class P extends Promise{constructor(e){super((r,j)=>e(x=>{print('r',x);r(x)},j))}static get [Symbol.species](){return null}}
         let x=P.try(()=>5);let y=x.finally(()=>print('clean'));print(x instanceof P,y instanceof P);y.then(print)",
        "r 5\ntrue false\nclean\n5",
    ),
    (
        "class P extends Promise{static resolve(x){print('resolve',x,this===P);return super.resolve(x)}}
         let a=P.all([3,4]);print(a instanceof P);a.then(v=>print(v.join(',')));
         let b=P.reject('bad').catch(e=>print(e));print(b instanceof P)",
        "resolve 3 true\nresolve 4 true\ntrue\ntrue\nbad\n3,4",
    ),
    (
        "class P extends Promise{}let a=P.any([P.reject(2),P.reject(5)]);
         let b=P.allSettled([P.resolve(8),P.reject(9)]),c=P.race([P.resolve(4)]);
         print(a instanceof P,b instanceof P,c instanceof P);
         a.catch(e=>print(e.errors.join(',')));b.then(v=>print(v[0].value,v[1].reason));c.then(print)",
        "true true true\n2,5\n8 9\n4",
    ),
    (
        "class P extends Promise{}let p=P.resolve(7);
         async function f(){return await p}async function* g(){yield p}
         let q=f(),r=g().next();print(q instanceof Promise,q instanceof P,r instanceof P,r instanceof Promise);
         q.then(print);r.then(v=>print(v.value,v.done));fullGC()",
        "true false false true\n7\n7 false",
    ),
    (
        "function F(){}let p=Reflect.construct(Promise,[r=>r(7)],F);
         print(p instanceof F,p instanceof Promise,Object.getPrototypeOf(p)===F.prototype);Promise.prototype.then.call(p,print);
         F.prototype=0;let q=Reflect.construct(Promise,[r=>r(8)],F);print(q instanceof Promise);q.then(print)",
        "true false true\ntrue\n7\n8",
    ),
    (
        "class P extends Promise{}try{new P(1)}catch(e){print(e.message)}
         class A extends Promise{constructor(e){super(e);throw 4}}
         try{A.resolve(2)}catch(e){print(e)}
         class Bad extends Promise{constructor(e){super(r=>r(1))}}
         try{Bad.resolve(2)}catch(e){print(e.message)}
         class B extends Promise{constructor(e){super(e);super(e)}}
         try{new B(()=>print('run'))}catch(e){print(e.name)}",
        "Promise constructor takes a function argument\n4\nexecutor did not take a resolve function\nrun\nrun\nReferenceError",
    ),
    (
        "class Q extends Promise{}class P extends Promise{static get [Symbol.species](){return Q}}
         let x=P.reject(8).finally(()=>Q.resolve(5));print(x instanceof Q,x instanceof P);x.catch(print)",
        "true false\n8",
    ),
    (
        "let d=Object.getOwnPropertyDescriptor(Promise,Symbol.species);
         print(Promise[Symbol.species]===Promise,d.get.name,d.get.length,d.enumerable,d.configurable,d.set===undefined,d.get.call(7))",
        "true get [Symbol.species] 0 false true true 7",
    ),
    (
        "let p=Promise.resolve(4);
         function C(e){print('new');e(function(x){'use strict';print('pass',this===undefined,x)},x=>print('fail',x));return {flag:9}}
         Object.defineProperty(p,'constructor',{get(){print('ctor');return {get [Symbol.species](){gc();print('species');return C}}}});
         let x=p.then(n=>n+2);print(x.flag);p.then(()=>{throw 3});print('sync');fullGC()",
        "ctor\nspecies\nnew\n9\nctor\nspecies\nnew\nsync\npass true 6\nfail 3",
    ),
    (
        "let p=Promise.reject('x');function C(e){e(x=>print('ok',x),x=>print('bad',x))}
         p.constructor={[Symbol.species]:C};print(p.catch(x=>x+'!') instanceof C);p.then();
         p.constructor={};print(p.catch(()=>0) instanceof Promise);p.constructor={[Symbol.species]:null};print(p.catch(()=>1) instanceof Promise)",
        "true\ntrue\ntrue\nok x!\nbad x",
    ),
    (
        "let p=Promise.resolve();
         for(let c of [null,3,{[Symbol.species]:false},{[Symbol.species]:()=>1},{get [Symbol.species](){throw 'species'}}]){
         p.constructor=c;try{p.then()}catch(e){print(e.message||e)}}
         p.constructor={[Symbol.species]:function(){}};try{p.then()}catch(e){print(e.message)}
         Object.defineProperty(p,'constructor',{get(){throw 'ctor'}});try{p.catch(print)}catch(e){print(e)}",
        "|this|.constructor is not an Object or undefined\n|this|.constructor is not an Object or undefined\n|this|.constructor[Symbol.species] is not a constructor\n|this|.constructor[Symbol.species] is not a constructor\nspecies\nexecutor did not take a resolve function\nctor",
    ),
    (
        "let x={get constructor(){print('constructor');return {}},get then(){print('get');return function(a,b){print(this===x,a===undefined,b===42);return 8}}};
         print(Promise.prototype.catch.call(x,42));print(Promise.prototype.finally.call(x,42));
         let y={get then(){throw 5}};try{Promise.prototype.catch.call(y)}catch(e){print(e)}",
        "get\ntrue true true\n8\nconstructor\nget\ntrue false true\n8\n5",
    ),
    (
        "let p=Promise.resolve(4);
         function C(e){print('new');e(x=>print('ok',x),x=>print('bad',x));return {then(f){print('restore',arguments.length,f.length);return f()}}}
         C.resolve=()=>print('wrong');p.constructor={get [Symbol.species](){print('species');return C}};
         let q=p.finally(()=>{print('cleanup');return 6});print(typeof q.then);gc()",
        "species\nspecies\nnew\nfunction\ncleanup\nnew\nok 6\nrestore 2 0\nok 4",
    ),
    (
        "let a,b,obj={then(r,j){a=r;b=j;return 9}};
         print(Promise.prototype.finally.call(obj,()=>{print('f');return 2}));gc();
         print(a.length,b.length);a(4).then(print);b(7).catch(print)",
        "9\n1 1\nf\nf\n4\n7",
    ),
    (
        "let p=Promise.resolve(4), count=0;
         p.constructor={get [Symbol.species](){print('job',++count);throw 6}};
         new Promise(r=>r(p)).catch(x=>print('rejected',x));
         async function run(){try{await p}catch(x){print('await',x)}}run();print('sync')",
        "sync\njob 1\njob 2\nrejected 6\nawait 6",
    ),
    (
        "function C(e){e(x=>print('ok',x),print)}
         let cap=Promise.withResolvers();function start(n){let x={n};function D(e){e(v=>print(x.n+v),print)}
         cap.promise.constructor={[Symbol.species]:D};cap.promise.then(v=>v+1);cap.promise.constructor=null}
         start(9);function retire(x){return ()=>x}let args=new Array(1200);for(let i=0;i<56;i++)retire.apply(null,args);
         fullGC();cap.resolve(3);gc()",
        "13",
    ),
    (
        "let n=0;Object.defineProperty(Promise,Symbol.species,{get(){print(++n);return null}});
         let p=Promise.resolve(9);let q=p.finally(()=>{throw 6});q.catch(print);p.then(print);print('sync')",
        "1\n2\n3\n4\nsync\n9\n6",
    ),
    (
        "function C(e){print('new');e(v=>print('ok',v.join(',')),v=>print('bad',v))}
         Object.defineProperty(C,'resolve',{get(){print('lookup');return function(x){print(this===C,x);return {then(r){r(x);r(0)}}}}});
         let src={get [Symbol.iterator](){print('iter');return function(){return [4,5].values()}}};
         print(Promise.all.call(C,src) instanceof C)",
        "new\nlookup\niter\ntrue 4\ntrue 5\nok 4,5\ntrue",
    ),
    (
        "let saved;function C(e){let x={n:8};e(v=>print('win',x.n+v),r=>print('bad',r.errors.join(',')))}
         C.resolve=x=>({then(r,j){if(x===1)saved=j;else j(3)}});
         Promise.any.call(C,[1,2]);fullGC();saved(7);saved(5);gc();
         C.resolve=x=>({then(r){r(x);r(9)}});Promise.race.call(C,[2,3])",
        "bad 7,3\nwin 10\nwin 17\nwin 11\nwin 17",
    ),
    (
        "function C(e){e(a=>print(a[0].value,a[1].reason),print)}
         C.resolve=x=>({then(r,j){if(x===2)j('no');r(x);j(5)}});
         Promise.allSettled.call(C,[1,2]);
         try{Promise.all.call(function(){},[])}catch(e){print(e.message)}",
        "1 no\nexecutor did not take a resolve function",
    ),
    (
        "function C(e){e(print,x=>print('reject',x))}
         let src={[Symbol.iterator](){let i=0;return {next(){return {value:1,done:i++>0}},return(){print('close');throw 3}}}};
         C.resolve=()=>{throw 'resolve'};Promise.any.call(C,src);
         C.resolve=()=>({get then(){throw 'read'}});Promise.race.call(C,src);
         C.resolve=()=>({then(){throw 'then'}});Promise.allSettled.call(C,src);
         Object.defineProperty(C,'resolve',{get(){throw 'lookup'}});Promise.all.call(C,src)",
        "close\nreject resolve\nclose\nreject read\nclose\nreject then\nreject lookup",
    ),
    (
        "function C(e){e(()=>{throw 'abrupt'},x=>{print('reject',x);throw 7})}
         C.resolve=x=>({then(r){r(x)}});
         try{Promise.all.call(C,[])}catch(x){print('escaped',x)}
         let src={[Symbol.iterator](){return {next(){throw 'step'},return(){print('wrong')}}}};
         try{Promise.race.call(C,src)}catch(x){print('step failed',x)}",
        "reject abrupt\nescaped 7\nreject step\nstep failed 7",
    ),
    (
        "let yes,no;function C(e){yes=x=>print('ok',Array.isArray(x)?x[0]:x);no=x=>print('bad',x instanceof AggregateError?x.name:x);e(yes,no)}
         C.resolve=x=>({then(a,b){print(a===yes,b===no);a(x);b(x)}});
         Promise.race.call(C,[1]);Promise.any.call(C,[2]);Promise.all.call(C,[3])",
        "true true\nok 1\nbad 1\ntrue false\nok 2\nbad AggregateError\nfalse true\nbad 3\nok 3",
    ),
    (
        "function C(exec){print(new.target===C,exec.length,exec.name==='');let t=this;
         exec(function(v){'use strict';print('ok',this===undefined,v);t.value=v},x=>print('bad',x))}
         print(Promise.resolve.call(C,4).value);print(Promise.reject.call(C,3) instanceof C);
         let r=Promise.withResolvers.call(C);gc();print(Object.keys(r).join(','),r.promise instanceof C);
         let f=r.resolve;f(8);print(r.promise.value)",
        "true 2 true\nok true 4\n4\ntrue 2 true\nbad 3\ntrue\ntrue 2 true\nresolve,reject,promise true\nok true 8\n8",
    ),
    (
        "class Box{constructor(e){print('new');e(x=>print('resolved',x),x=>print('rejected',x));return {id:1}}}
         let t=Promise.try;print(t.call(Box,(x,y)=>{print('run');return x+y},2,5).id);
         t.call(Box,()=>{throw 3});try{t.call({},()=>print('first'))}catch(e){print(e.message)}",
        "run\nnew\nresolved 7\n1\nnew\nrejected 3\nfirst\nargument is not a constructor",
    ),
    (
        "function A(e){e();e(print,print);try{e()}catch(x){print(x.message)}}
         function B(e){e(undefined,print);try{e()}catch(x){print(x.message)}}
         function C(e){e(print,0)}function D(e){e(print,print);throw 4}
         for(let F of [A,B,C,D,()=>1])try{Promise.resolve.call(F,1)}catch(e){print(e.message||e)}",
        "resolve function is already set\n1\nreject function is already set\nexecutor did not take a resolve function\nexecutor did not take a reject function\n4\nargument is not a constructor",
    ),
    (
        "let saved;function C(e){saved=e;e(()=>{throw 'resolve'},()=>{throw 'reject'});fullGC()}
         try{Promise.resolve.call(C,2)}catch(e){print(e)}
         try{Promise.reject.call(C,2)}catch(e){print(e)}
         try{saved(1,2)}catch(e){print(e.message)}
         let p=Promise.resolve();Object.defineProperty(p,'constructor',{get(){print('get');return C}});
         print(Promise.resolve.call(C,p)===p,Promise.try.call(C,()=>p)===p)",
        "resolve\nreject\nresolve function is already set\nget\nget\ntrue true",
    ),
    (
        "let x={};let a=Promise.resolve();a.constructor=x;print(Promise.resolve.call(x,a)===a);
         let bad=Promise.resolve();Object.defineProperty(bad,'constructor',{get(){throw 'read'}});
         function F(){print('wrong')}try{Promise.resolve.call(F,bad)}catch(e){print(e)}
         let c=Promise.withResolvers.call(function(e){let n=3;e(v=>print(n+v),print);return {n}});gc();c.resolve(4)",
        "true\nread\n7",
    ),
    (
        "let it={ [Symbol.iterator](){let i=0;return {next(){return {done:i++>0,value:1}},return(){print('closed');return {}}}}};
         Promise.resolve=()=>null;Promise.any(it).catch(e=>print(e.message));
         try{AggregateError(null)}catch(e){print(e.message)}",
        "closed\nnull is not an object (evaluating 'AggregateError(null)')\nnull is not an object (evaluating 'Promise.any(it)')",
    ),
    (
        "let m={get toString(){print('read');return function(){print('string');return {}}},valueOf(){gc();return 7}};
         let src={get [Symbol.iterator](){print('iter');return function(){return [4].values()}}};
         let e=AggregateError(src,m,{get cause(){print('cause');return 1}});
         print(e.message,typeof e.message,e.cause,e.errors[0]);
         let o={[Symbol.toPrimitive](hint){print(this===o,hint);return 'ok'}};
         print(new AggregateError([],o).message)",
        "read\nstring\ncause\niter\n7 string 1 4\ntrue string\nok",
    ),
    (
        "let src={get [Symbol.iterator](){print('unexpected')}};
         let opt={get cause(){print('unexpected')}};
         try{AggregateError(src,{toString(){throw 'message'}},opt)}catch(e){print(e)}
         try{AggregateError(src,Symbol('x'),opt)}catch(e){print(e.name,e.message)}
         try{AggregateError(src,{toString(){return {}},valueOf(){return {}}},opt)}catch(e){print(e.name,e.message)}",
        "message\nTypeError Cannot convert a symbol to a string\nTypeError No default value",
    ),
    (
        "let p=Promise.resolve;Promise.resolve=3;Promise.all([]).catch(e=>print(e.message));
         Promise.resolve=()=>3;Promise.race([1]).catch(e=>print(e.message));Promise.resolve=p;
         Promise.any({[Symbol.iterator](){return {next(){return 1}}}}).catch(e=>print(e.name,e.message));
         Promise.all(null).catch(e=>print(e.message));Promise.race(undefined).catch(e=>print(e.message))",
        "Promise resolve is not a function\nthen is not a function\nTypeError Iterator result interface is not an object.\nnull is not an object (evaluating 'Promise.all(null)')\nundefined is not an object (evaluating 'Promise.race(undefined)')",
    ),
    (
        "let gate=Promise.withResolvers();
         function make(n){let obj={x:n};return ()=>obj.x}
         function start(){Promise.all([make(8),gate.promise]).then(a=>print(a[0](),a[1]))}
         start();drainMicrotasks();
         function retire(x){return ()=>x}
         let args=new Array(1200);for(let i=0;i<56;i++)retire.apply(null,args);
         fullGC();gate.resolve(2);gc()",
        "8 2",
    ),
    (
        "let saved;Promise.resolve=x=>({then(a,b){if(x===1)saved=b;else b({n:x})}});
         Promise.any([1,2]).catch(e=>print(e.errors[0].n,e.errors[1].n));
         fullGC();saved({n:7});saved({n:8});gc()",
        "7 2",
    ),
    (
        "let orig=Promise.resolve;
         Promise.resolve=function(x){print('resolve',x);drainMicrotasks();gc();return orig.call(this,x)};
         Promise.all([1,2]).then(a=>print('done',a.join(',')));
         print('sync');drainMicrotasks();print('end')",
        "resolve 1\nresolve 2\nsync\ndone 1,2\nend",
    ),
    (
        "let p=Promise.resolve(1);
         Object.defineProperty(p,'then',{get(){print('then');return function(r){print(this===p);r(4)}}});
         Promise.all([p,{get then(){throw 'bad'}}]).catch(print);
         Promise.any([p]).then(print);print('sync')",
        "then\ntrue\nthen\ntrue\nsync\n4\nbad",
    ),
    (
        "let c=Promise.withResolvers();
         let p=Promise.race([c.promise,Promise.reject('second')]);
         c.resolve({then(r){r(3)}});p.catch(print);
         Promise.allSettled([{then(r,j){j('reject');r('late')}}, {then(){throw 6}}]).then(a=>print(a[0].reason,a[1].reason))",
        "second\nreject 6",
    ),
    (
        "let input={get [Symbol.iterator](){print('unexpected');throw 'iterator'}};
         Object.defineProperty(Promise,'resolve',{get(){throw 'lookup'}});
         Promise.all(input).catch(print);Promise.any(input).catch(print);print('sync')",
        "sync\nlookup\nlookup",
    ),
    (
        "let input={ [Symbol.iterator](){let n=0;return {next(){return {done:n++>0,value:1}},return(){print('close');return {}}}}};
         Promise.resolve=x=>({get then(){throw 5}});
         Promise.allSettled(input).catch(print);print('sync')",
        "close\nsync\n5",
    ),
    (
        "function run(n){let f=eval('x=>x+n');return Promise.all([Promise.try(f,1),Promise.resolve(n)])}
         run(5).then(x=>print(x.join(',')));gc()",
        "6,5",
    ),
    (
        "print(Promise.all.length,Promise.any.name,Promise.race.name,Promise.allSettled.length);
         Promise.all([]).then(a=>print('all',a.length));
         Promise.race([]).then(()=>print('wrong'),()=>print('wrong'));
         Promise.any([]).catch(e=>print(e instanceof AggregateError,e instanceof Error,e.name,Object.hasOwn(e,'message'),e.errors.length));
         Promise.allSettled([]).then(a=>print('settled',a.length));Promise.resolve(1).then(print);print('sync')",
        "1 any race 1\nsync\nall 0\ntrue true AggregateError false 0\nsettled 0\n1",
    ),
    (
        "let a=Promise.withResolvers(), b=Promise.withResolvers();
         Promise.all([a.promise,b.promise,3]).then(x=>print('all',x.join(',')));
         Promise.race([a.promise,b.promise]).then(x=>print('race',x));
         Promise.any([a.promise,b.promise]).then(x=>print('any',x));
         b.resolve(2);drainMicrotasks();print('release');a.resolve(1);gc()",
        "race 2\nany 2\nrelease\nall 1,2,3",
    ),
    (
        "let a=Promise.withResolvers(), b=Promise.withResolvers();
         Promise.any([a.promise,b.promise]).catch(e=>print('any',e.errors.join(','),Object.keys(e).length));
         Promise.all([a.promise,b.promise]).catch(e=>print('all',e));
         Promise.race([a.promise,b.promise]).catch(e=>print('race',e));
         b.reject('second');drainMicrotasks();print('release');a.reject('first')",
        "all second\nrace second\nrelease\nany first,second 0",
    ),
    (
        "Promise.allSettled([1,Promise.reject('bad'),{then(r,j){r(3);j(4);throw 1}}]).then(a=>print(JSON.stringify(a)));
         Promise.race([{then(r){r(1)}},2]).then(print);
         Promise.any([Promise.reject(1),Promise.resolve(4)]).then(print);
         Promise.resolve('peer').then(print);print('sync')",
        "sync\npeer\n2\n4\n[{\"status\":\"fulfilled\",\"value\":1},{\"status\":\"rejected\",\"reason\":\"bad\"},{\"status\":\"fulfilled\",\"value\":3}]",
    ),
    (
        "let src={get [Symbol.iterator](){print('open');return function(){let i=0;return {get next(){
         print('lookup');return function(){print('step',i);return {get done(){return i===2},get value(){return ++i}}}}}}}};
         let old=Promise.resolve;Object.defineProperty(Promise,'resolve',{get(){print('resolve');return function(n){
         print('item',n,this===Promise);return old.call(this,n*3)}}});
         Promise.all(src).then(a=>print(a.join(',')));print('done')",
        "resolve\nopen\nlookup\nstep 0\nitem 1 true\nstep 1\nitem 2 true\nstep 2\ndone\n3,6",
    ),
    (
        "let input={ [Symbol.iterator](){let i=0;return {next(){return {value:1,done:i++>0}},
         get return(){print('closing');return function(){print('close');throw 'secondary'}}}}};
         Promise.resolve=()=>{throw 'failed'};Promise.all(input).catch(print);print('done')",
        "closing\nclose\ndone\nfailed",
    ),
    (
        "let input={ [Symbol.iterator](){let i=0;return {next(){return {done:i++>0,get value(){throw 4}}},return(){print('bad')}}}};
         Promise.race(input).catch(print);
         Promise.allSettled({[Symbol.iterator](){return {next(){throw 'step'},return(){print('bad')}}}}).catch(print);
         Promise.any({}).catch(e=>print(e.name));print('sync')",
        "sync\n4\nstep\nTypeError",
    ),
    (
        "Promise.resolve=x=>({then(g,b){g(x);g(9);b(10)}});
         Promise.allSettled([1,2]).then(a=>print(a[0].value,a[1].value));
         Promise.all([1,2]).then(print,e=>print('reject',e));Promise.any([3,4]).then(print);print('sync')",
        "sync\n1 2\nreject 10\n3",
    ),
    (
        "let calls=[];Promise.resolve=x=>({get then(){return function(g,b){calls.push(x);g(x);if(x===2)throw 'late'}}});
         Promise.race([1,2,3]).then(print);print(calls.join(','));",
        "1,2\n1",
    ),
    (
        "let a=[1,,3];Object.defineProperty(a,'0',{get(){a.push(4);return {get then(){print('get');return resolve=>resolve(1)}}}});
         Promise.all(a).then(v=>print(v.length,v[0],v[1],v[3]));print('after');
         Promise.all('a😀').then(v=>print(v.length,v.join(',')))",
        "get\nafter\n2 a,😀\n4 1 undefined 4",
    ),
    (
        "let s=new Set([1,2]);let base=Promise.resolve;
         Promise.resolve=function(x){if(x===1)s.add(3);return base.call(this,x)};
         Promise.all(s).then(a=>print(a.join(',')));Promise.all(new Uint8Array([4,5])).then(a=>print(a.join(',')));
         Promise.all([8,9].entries()).then(a=>print(a[1].join(',')))",
        "1,2,3\n4,5\n1,9",
    ),
    (
        "async function work(x){await 0;return x*2}
         async function f(){try{let a=await Promise.all([work(2),work(3)]);print(a.join(','));
         await Promise.any([Promise.reject('a'),Promise.reject('b')])}catch(e){print(e.name,e.errors.join(','))}finally{await 0;print('finally')}}
         f().then(print);print('start')",
        "start\n4,6\nAggregateError a,b\nfinally\nundefined",
    ),
    (
        "let x={v:4};let e=new AggregateError([x,1],'many',{cause:x});
         print(typeof AggregateError,AggregateError.length,globalThis.AggregateError===AggregateError);
         print(e instanceof Error,e instanceof AggregateError,e.name,e.message,e.cause===x);
         let d=Object.getOwnPropertyDescriptor(e,'errors');
         print(e.errors[0]===x,e.errors[1],d.enumerable,d.writable,d.configurable);
         print(Object.getPrototypeOf(AggregateError)===Error,AggregateError('ab').errors.join(','))",
        "function 2 true\ntrue true AggregateError many true\ntrue 1 false true true\ntrue a,b",
    ),
    (
        "let list={get [Symbol.iterator](){print('method');return function(){let i=0;return {
         get next(){print('next');return function(){return {get done(){print('done');return i===2},get value(){gc();return ++i}}}}}}}};
         let e=AggregateError(list,'x',{get cause(){print('cause');return 7}});
         print(e.cause,e.errors.join(','));try{new AggregateError({})}catch(e){print(e.name)}",
        "cause\nmethod\nnext\ndone\ndone\ndone\n7 1,2\nTypeError",
    ),
    (
        "let a=[0,2];Object.defineProperty(a,'0',{get(){a.push(3);return 1}});
         print(new AggregateError(a).errors.join(','));
         try{new AggregateError({[Symbol.iterator](){return {next(){throw 5}}}})}catch(e){print(e)}",
        "1,2,3\n5",
    ),
    (
        "let c=Promise.withResolvers();
         print(Promise.withResolvers.length,Object.keys(c).join(','),c.promise instanceof Promise,c.resolve.length);
         c.promise.then(print,print);let resolve=c.resolve;gc();
         resolve({then(r){r(7)}});c.reject(4);resolve(8);print('sync')",
        "0 resolve,reject,promise true 1\nsync\n7",
    ),
    (
        "let p=Promise.resolve(5);
         print(Promise.try.length,Promise.try(()=>p)===p);
         Promise.try(function(a,b){'use strict';print(this===undefined);return a+b},3,4).then(print);
         Promise.try(()=>{throw 2}).catch(print);
         Promise.try(1).catch(e=>print(e.name,e.message));
         Promise.try(async ()=>await 8).then(print);print('sync')",
        "1 true\ntrue\nsync\n7\n2\nTypeError 1 is not a function\n8",
    ),
    (
        "let f=Promise.withResolvers;let t=Promise.try;
         try{f()}catch(e){print(e.message)}
         try{t(()=>1)}catch(e){print(e.message)}
         let c=Promise.withResolvers();c.reject(1);c.resolve(2);c.promise.catch(print)",
        "argument is not a constructor\n|this| is not an object\n1",
    ),
    (
        "function start(x){let f=eval('v => x+v');Promise.resolve(4).then(f).then(print)}
         start(6);gc();print('ready')",
        "ready\n10",
    ),
    (
        "let p=new Proxy({value:4},{get(t,k,r){return t[k]+3}});
         Promise.resolve(1).then(v=>p.value+v).then(print);print('first')",
        "first\n8",
    ),
    (
        "let p=Reflect.construct(Promise,[r=>r(12)]);print(p instanceof Promise);p.then(print);
         Promise.resolve('bad').then(TypeError).then(e=>print(e.name,e.message));
         Promise.resolve('a').then(RegExp).then(re=>print(re.test('ab')))",
        "true\n12\nTypeError bad\ntrue",
    ),
    (
        "let f=Promise.resolve;try{f(1)}catch(e){print(e.name,e.message)}
         Promise.resolve().then(()=>{print('a');drainMicrotasks();print('b')});
         Promise.resolve('c').then(print);print('s')",
        "TypeError |this| is not an object\ns\na\nc\nb",
    ),
    (
        "Promise.resolve({v:7}).finally(()=>({then(r){gc();r()}})).then(x=>print(x.v));
         Promise.reject(3).finally(()=>({get then(){throw 9}})).catch(print);
         Promise.resolve(2).then(function(x){'use strict';print(x,this===undefined)})",
        "2 true\n9\n7",
    ),
    (
        "print(typeof Promise,Promise===globalThis.Promise,typeof Promise.prototype.then);
         let p=new Promise((resolve,reject)=>{print('executor',typeof resolve,resolve.length);resolve(3);reject(4);throw 5});
         print(p instanceof Promise,Promise.resolve(p)===p,Object.keys(p).length);
         let q=p.then(x=>{print('first',x);return x+1});
         print(q!==p); q.then(print); p.then(x=>print('second',x));print('end')",
        "function true function\nexecutor function 1\ntrue true 0\ntrue\nend\nfirst 3\nsecond 3\n4",
    ),
    (
        "let settle;let p=new Promise(r=>{settle=r});
         p.then(x=>{print(1,x);Promise.resolve().then(()=>print(5))}).then(()=>print(6));
         p.then(x=>print(2,x));settle('ok');settle('late');
         Promise.resolve(3).then(print); p.then(()=>print(4));print(0)",
        "0\n1 ok\n2 ok\n3\n4\n5\n6",
    ),
    (
        "let t={get then(){print('get');return function(a,b){print('then',this===t);a({then(r){r(12)}});b(3);throw 6}}};
         Promise.resolve(t).then(print,print);
         Promise.resolve({get then(){throw 'getter'}}).catch(print);
         Promise.resolve({then(){throw 'call'}}).catch(print);
         print('sync')",
        "get\nsync\nthen true\ngetter\ncall\n12",
    ),
    (
        "Promise.reject(7).then(3).catch(x=>{print('catch',x);throw x+1}).then(null,print);
         new Promise(()=>{throw 'executor'}).catch(x=>print(x));
         Promise.resolve(10).then(x=>Promise.resolve(x+2)).then(print);
         Promise.resolve(4).then(x=>{throw new Error('boom')}).catch(e=>print(e.name,e.message))",
        "executor\ncatch 7\nError boom\n8\n12",
    ),
    (
        "let resolve; let p=new Promise(r=>{resolve=r});
         p.catch(e=>print(e.name,e.message));resolve(p);
         let q=Promise.resolve(1).then(()=>q);q.catch(e=>print(e.name,e.message));
         for(let f of [()=>Promise(()=>{}),()=>new Promise(2),()=>Promise.prototype.then.call({})])
           try{f()}catch(e){print(e.name,e.message)}",
        "TypeError Cannot call a constructor Promise without |new|\nTypeError Promise constructor takes a function argument\nTypeError |this| is not a Promise\nTypeError Cannot resolve a promise with itself\nTypeError Cannot resolve a promise with itself",
    ),
    (
        "Promise.resolve(1).finally(()=>{print('cleanup');return 100}).then(print);
         Promise.reject('x').finally(()=>Promise.resolve(2)).catch(print);
         Promise.resolve(1).finally(()=>{throw 'failed'}).catch(print)",
        "cleanup\n1\nfailed\nx",
    ),
    (
        "function schedule(n){let p=Promise.resolve({n});p.then(o=>{gc();print(o.n+n)})}
         schedule(20);fullGC();print('before');drainMicrotasks();print('after');
         let r;function keep(){return new Promise(resolve=>{r=resolve})}
         keep().then(x=>print(x.v));fullGC();r({v:42});gc()",
        "before\n40\nafter\n42",
    ),
    (
        "let a,b;let p=new Promise((r,j)=>{a=r;b=j});
         p.then(print,print);a({then(r){print('inner');r(5)}});b(9);a(10);
         Promise.resolve().then(()=>print('tick'))",
        "inner\ntick\n5",
    ),
];

fn script(source: &str) -> compiler::Script {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"))
}

fn output(source: &str) -> String {
    let mut lines = vec![];
    script(source)
        .execute_value_with_output(200_000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    lines.join("\n")
}

#[test]
fn script_promises() {
    for &(source, expected) in CASES {
        assert_eq!(output(source), expected, "{source}")
    }
}

#[test]
fn unsupported_promise_operations_are_explicit() {
    for source in ["Promise.withResolvers.call(RegExp)"] {
        assert!(
            matches!(
                script(source).execute_value(1000),
                Err(Error::Unsupported { .. })
            ),
            "{source}"
        );
    }
    // Constructible proxy capability constructors now execute and enforce the
    // capability executor TypeError just like native JSC.
    assert!(matches!(
        script("Promise.resolve.call(new Proxy(function C(){},{}),1)").execute_value(1000),
        Err(Error::Thrown { .. })
    ));
}

#[test]
fn capability_construction_shares_the_script_budget() {
    let code = script(
        "function C(e){let n=0;for(let i=0;i<20;i++)n+=i;
         e(x=>{this.value=n+x},()=>{})}
         Promise.resolve.call(C,2).value",
    );
    assert!(matches!(code.execute(100), Err(Error::BudgetExceeded(_))));
    assert_eq!(code.execute(10000).unwrap().get_u32(), Some(192));
}

#[test]
fn combinators_share_the_script_budget() {
    // Synchronous iterator steps must be charged even if no promises settle.
    let iteration = script(
        "let n=0;let it={ [Symbol.iterator](){return this},
        next(){return {done:++n>20,value:n}}};
        try{Promise.race(it)}catch(e){print('caught')} n",
    );
    assert!(matches!(
        iteration.execute(200),
        Err(Error::BudgetExceeded(_))
    ));
    assert_eq!(iteration.execute(10000).unwrap().get_u32(), Some(21));

    // Measure setup and then verify that the checkpoint needs more budget.
    let code = script("Promise.allSettled(new Array(16)); print(1); 42");
    let mut saw_setup = false;
    let result = code.execute_value_with_output(172, |_| saw_setup = true);
    assert!(
        matches!(result, Err(Error::BudgetExceeded(_))),
        "{result:?}"
    );
    assert!(saw_setup);
    assert_eq!(code.execute(10000).unwrap().get_u32(), Some(42));
}

#[cfg(feature = "baseline-jit")]
#[test]
fn combinators_with_opt_in_baseline() {
    let code = script(
        "function add(a,b){return a+b}
        async function run(){let a=await Promise.all([2,3]);print(add(a[0],a[1]))}
        run();17",
    );
    let mut lines = Vec::new();
    let result = jsc_rs::baseline::execute_script_with_baseline_and_output(&code, 10000, |args| {
        lines.push(args[0].to_number())
    })
    .unwrap();
    assert_eq!(result.value.to_number(), 17.);
    assert_eq!(lines, [5.]);
}

#[test]
fn jobs_share_the_script_budget() {
    let code = script("function step(n){if(n<50)Promise.resolve(n+1).then(step)} step(0); 17");
    assert!(matches!(code.execute(200), Err(Error::BudgetExceeded(_))));
    assert_eq!(code.execute(10000).unwrap().get_u32(), Some(17));
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn native_promises() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    for &(source, _) in CASES {
        let reference = Command::new("timeout")
            .arg("20s")
            .arg(&native)
            .args(["-e", source])
            .output()
            .unwrap();
        assert!(
            reference.status.success() && reference.stderr.is_empty(),
            "{source}\n{reference:?}"
        );
        assert_eq!(
            output(source),
            String::from_utf8(reference.stdout)
                .unwrap()
                .trim_end_matches('\n'),
            "{source}"
        );
    }
}
