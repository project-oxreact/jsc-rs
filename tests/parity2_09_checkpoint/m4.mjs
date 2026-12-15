async function f() { Promise.resolve().then(() => print('in f')); drainMicrotasks(); print('f after'); await 1; print('f end'); }
f().then(() => print('f done'));
print('sync');
drainMicrotasks();
print('main end');
await null;
