function loop(n,seed) { var x=seed, y=1,j=n; while(j>0) { x=x+y; y=y+1; --j; } return x; }
function choose(a,b,c) { var x=a+b, y=a-b; if (c) x=x*y; else y=x+y; return x-y; }
let sum=0;
for(let i=0;i<10000;i++) { sum+=loop(5,i)+choose(i,3,i%2); }
print(sum);
