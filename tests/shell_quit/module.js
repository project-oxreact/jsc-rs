print("start");
setTimeout(() => print("never"), 5);
Promise.resolve().then(() => print("micro"));
await null;
print("after await");
try { quit(); } finally { print("finally"); }
print("unreachable");
export {};
