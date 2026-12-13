var bad = ['%', '%4', '%G0', '%C3', '%E0%A4%A', '%ED%A0%80', '%F4%90%80%80', '%80'];
print(bad.map(function (s) { try { return decodeURI(s) } catch (err) { return err.name + ':' + err.message } }).join('|'));
print(['\ud800', 'a\udc00', '😀'].map(function (s) { try { return encodeURIComponent(s) } catch (err) { return err.name + ':' + err.message } }).join('|'));
function g() { return decodeURI('%') }
try { g() } catch (err) { print(err instanceof URIError, String(err.stack).split('\n').slice(0, 2).map(function (l) { return l.replace(/@.*:\d+:\d+$/, '@L') }).join('|')) }
try { ['%'].map(decodeURI) } catch (err) { print(String(err.stack).split('\n').slice(0, 2).map(function (l) { return l.replace(/@.*:\d+:\d+$/, '@L') }).join('|')) }
var o = createGlobalObject();
try { o.decodeURI('%') } catch (err) { print(err instanceof o.URIError, err instanceof URIError) }
print(o.encodeURI === encodeURI, Object.getPrototypeOf(o.escape) === o.Function.prototype);
