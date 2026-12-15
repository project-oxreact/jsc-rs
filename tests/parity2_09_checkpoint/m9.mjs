print('start');
const p = import('./sb.mjs');
p.then(() => print('sb done'));
await 0;
print('mid');
drainMicrotasks();
print('after drain');
await p;
print('end');
