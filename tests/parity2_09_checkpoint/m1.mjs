Promise.resolve().then(() => print('a'));
drainMicrotasks();
print('b');
await 0;
print('c');
