// await-ing module continuation drained from inside another body
import './dep.mjs';
print('m5');
drainMicrotasks();
print('m5 after');
