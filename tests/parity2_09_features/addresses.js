for (const [body,opts] of [
 [[0x42,0,0x28,2,0],{memory:[1,4,1]}],
 [[0x3f,0],{memory:[1,4,1],sig:[0x60,0,1,I64]}],
 [[0xfc,16,0],{table:[1,0x70,4,1],sig:[0x60,0,1,I64]}],
 [[0x41,0,0x28,0x42,1,0],{memory:[2,0,1,0,1]}],
 [[0x41,0,0x41,0,0x41,1,0xfc,10,1,0,0x41,0],{memory:[2,0,1,0,1]}],
 [[0x41,0,0x41,7,0x36,2,0,0x41,0,0x28,2,0],{memory:[1,3,1,2]}]
]) {
 const f = new WebAssembly.Instance(new WebAssembly.Module(build(body,opts))).exports.f;
 let r;
 for(let i=0;i<200;i++)r=f();
 print(r);
}
