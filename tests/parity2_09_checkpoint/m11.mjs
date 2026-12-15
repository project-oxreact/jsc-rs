Promise.resolve().then(() => { print('r1'); Promise.resolve().then(() => print('r2')); drainMicrotasks(); print('r1 end'); });
drainMicrotasks();
print('end');
await 0;
print('tla');
