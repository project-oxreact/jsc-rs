for(let id of ["en-US","de-DE","fr-FR","ar-EG"]) {
  for(let opts of [{year:"numeric",month:"short",day:"numeric"},{hour:"numeric",minute:"numeric"}]){
    let f=new Intl.DateTimeFormat(id,opts);
    for(let end of [0,opts.hour?3600000:86400000]){
      print(f.formatRange(0,end));
      print(JSON.stringify(f.formatRangeToParts(0,end)));
    }
  }
}
let f=new Intl.DateTimeFormat("en-US");
let x={valueOf(){print("x");return NaN}},y={valueOf(){print("y");return 0}};
for(let g of [()=>f.formatRange(x),()=>f.formatRange(x,y),()=>f.formatRangeToParts(Symbol(),y),
  ()=>f.formatRange.call({},x,y),()=>f.formatToParts.call({},x),
  ()=>f.formatRange({valueOf(){throw "stop"}},y)])try{g();print("miss")}catch(e){print(e.name||e)}
print(f.formatToParts.length,f.formatRange.length,f.formatRangeToParts.length);
