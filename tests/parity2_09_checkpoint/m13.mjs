import('./sa.mjs').then(() => print('sa done'));
import('./sb.mjs').then(() => print('sb done'));
drainMicrotasks();
print('end');
