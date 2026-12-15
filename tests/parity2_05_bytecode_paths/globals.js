// The direct eval keeps every global in the global object. A name this script
// creates is read and written there directly; one that existed before takes
// the general path.
var mine, count = 0, escape, parseInt;
Object.defineProperty(this, "seen", {value: [], configurable: true});
for (var cu = 0; cu < 4; ++cu) {
  var special = cu === 1 || cu === 2 || cu === 7;
  mine = eval("cu + 1");
  count += mine;
  count++;
  ++count;
  var shown = (special || false) === false;
  seen.push(special, shown, count, typeof mine);
}
print(seen.join(), mine, count);
print(typeof escape, typeof parseInt, escape("a b"), parseInt("12"));
escape = 1; escape++; print(escape, this.escape);
print(delete this.mine, delete this.escape, typeof escape, mine);
try { escape++; } catch (e) { print(e.constructor.name, e.message); }
try { print(absent); } catch (e) { print(e.constructor.name, e.message); }
