// SPDX-License-Identifier: BSD-3-Clause
let log = [];
class Pattern extends RegExp {
    exec(input) {
        log.push(this instanceof Pattern,this.lastIndex);
        return super.exec(input);
    }
}
let pattern = new Pattern('a','g');
pattern.lastIndex = 1.9;
let it = 'aaa'.matchAll(pattern);
print(it.next().value.index,it.next().value.index,it.next().done,pattern.lastIndex,log.join('|'));
class Override extends Pattern {
    [Symbol.matchAll](input){return this.source + ':' + input;}
}
print('abc'.matchAll(new Override('q','g')));
let re = Reflect.construct(RegExp, ['b','g'], Pattern);
print(re instanceof Pattern, re instanceof RegExp, 'abc'.matchAll(re).next().value.index);
let fake = {get [Symbol.match](){print('match');return true;},get source(){print('source');return 'a';},get flags(){print('flags');return 'g';}};
let other = new Pattern(fake);
print(other.source,other.flags);
let r = new Pattern('a','g');
r.lastIndex = Infinity;
print(r[Symbol.matchAll]('aaa').next().done);
