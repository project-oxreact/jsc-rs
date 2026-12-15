import { x } from './dep.mjs';
Promise.resolve().then(() => print('a'));
drainMicrotasks();
print('main', x);
