// SPDX-License-Identifier: BSD-3-Clause
print(this === globalThis, typeof load);
import("./virtual.js").then(ns => print(ns.value));
import("./answer.js").catch(error => print(error.name));
42;
