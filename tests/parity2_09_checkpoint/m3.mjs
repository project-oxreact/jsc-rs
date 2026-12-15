import('./dyn.mjs').then(m => print('loaded', m.default));
drainMicrotasks();
print('after drain');
await 0;
print('end');
