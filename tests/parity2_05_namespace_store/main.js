// A store to a deferred namespace is refused without evaluating its module,
// whether or not the realm has a proxy.
import defer * as ns from "./dep.js";

function attempt(key) {
    try {
        ns[key] = "new";
        print(key, "stored");
    } catch (error) {
        print(key, error.constructor.name);
    }
    print("evaluated", globalThis.ran === true);
}

attempt("exported");
new Proxy({}, {});
attempt("exported");
attempt("missing");
print(ns.exported);
print("evaluated", globalThis.ran === true);
