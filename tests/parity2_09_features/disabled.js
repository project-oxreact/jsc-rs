// One `//==` chunk per option the reference can switch off. The test runs each
// after the text above the first marker of features.js, with that option off.
const zeros = [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0];
function tell(body, o) { row(body, o); }
function show(f) { try { print(f()); } catch (e) { print(clean(e)); } }
//== useWasmSIMD
tell([0xfd,0x0c,...zeros, 0xfd,0x1b,0]);
//== useWasmRelaxedSIMD
tell([0xfd,0x0c,...zeros, 0xfd,0x0c,...zeros, 0xfd,0x80,2, 0xfd,0x1b,0]);
tell([0xfd,0x0c,...zeros, 0xfd,0x1b,0]);
//== useWasmTailCalls
tell([0x12,1], { more: [[0,[0,0x41,5,0x0b]]] });
//== useWasmWideArithmetic
tell([0x42,1, 0x42,0, 0x42,2, 0x42,0, 0xfc,0x13, 0x1a, 0xa7]);
//== useWasmMultiMemory
tell([0x41,7], { memory: [2,0,1,0,1] });
//== useWasmMemory64
tell([0x41,7], { memory: [1,4,1] });
tell([0x41,7], { table: [1,0x70,4,1] });
show(() => typeof new WebAssembly.Memory({ initial: 1n, address: "i64" }));
show(() => typeof new WebAssembly.Table({ initial: 1n, element: "externref", address: "i64" }));
//== useWasmMemoryToBufferAPIs
show(() => typeof WebAssembly.Memory.prototype.toResizableBuffer + " " + typeof WebAssembly.Memory.prototype.toFixedLengthBuffer);
//== useWasmJSStringBuiltins
show(() => { new WebAssembly.Module(build([0x41,7]), { builtins: ["js-string"], importedStringConstants: "s" }); return "compiled"; });
//== useJSPI
show(() => typeof WebAssembly.Suspending + " " + typeof WebAssembly.promising + " " + typeof WebAssembly.SuspendError);
//== useWasm
show(() => typeof WebAssembly);
