// the drain runs a job that resolves the awaited promise of this module's own TLA
var r; var p = new Promise(res => r = res);
Promise.resolve().then(() => { print('resolving'); r(7) });
drainMicrotasks();
print('awaiting', await p);
