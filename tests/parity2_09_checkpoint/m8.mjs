import { v } from './sc.mjs';
print('main', v);
Promise.resolve().then(() => print('tick'));
drainMicrotasks();
print('end', v);
