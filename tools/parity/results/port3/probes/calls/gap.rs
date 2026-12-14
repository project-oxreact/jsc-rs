use jsc_rs::{application::Context,handles::Vm,heap::{Trace,Tracer}};
use std::time::Instant;
struct Item;
impl Trace for Item{fn trace(&self,_:&mut Tracer<'_,Self>){}}
fn main(){
 for k in [0,512,2048,4096] {
  for anchor in [false,true] {
   let vm=Vm::new();
   let low=vm.alloc(Item).unwrap();
   vm.protect(low).unwrap();
   for _ in 0..k {vm.alloc(Item).unwrap();}
   let high=vm.alloc(Item).unwrap();
   if anchor {vm.protect(high).unwrap();}
   let tip=vm.alloc(Item).unwrap();
   let start=Instant::now();
   for _ in 0..2000 {vm.protect(tip).unwrap();assert!(vm.unprotect(tip).unwrap());}
   let ns=start.elapsed().as_nanos()/2000;
   assert_eq!(vm.protect_count(tip).unwrap(),0);
   let mut app=Context::new(&[],&[],|_,_|unreachable!()).unwrap();
   let f=app.evaluate(&"(function(){return 1})".encode_utf16().collect::<Vec<_>>(),100000).unwrap();
   let s=format!("var xs=[];for(var i=0;i<{k};i++)xs.push({{}});({{}})");
   let h=app.evaluate(&s.encode_utf16().collect::<Vec<_>>(),1000000).unwrap();
   let held=anchor.then_some(h);
   let start=Instant::now();
   for _ in 0..256 { assert_eq!(app.call(&f,&[],10000).unwrap().value().as_scalar().unwrap().as_number(),Some(1.)); }
   println!("{k} {anchor} {ns} {}",start.elapsed().as_nanos()/256);
   drop(held);
  }
 }
}
