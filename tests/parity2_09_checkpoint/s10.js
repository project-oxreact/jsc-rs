import('./dyn.mjs').then(m => print('loaded', m.default));
drainMicrotasks();
print('after');
