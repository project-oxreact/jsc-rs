print("start");
setTimeout(() => print("t1"), 1);
await new Promise(r => setTimeout(r, 3));
print("after await");
setTimeout(() => print("t0"), 0);
Promise.resolve().then(() => print("micro"));
await null;
print("end");
export {};
