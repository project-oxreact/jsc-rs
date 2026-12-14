function run(x){
 let n=1;
 try {
   "😀"; return x.missing;
 } catch(e){print(e.name,e.line,e.column,e.message);return n}
}
print(run(null));
