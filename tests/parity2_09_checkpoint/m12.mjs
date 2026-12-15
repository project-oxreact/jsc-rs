import('./nope.mjs').catch(e => print('caught', e.name));
drainMicrotasks();
print('end');
await null;
print('tail');
