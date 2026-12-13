// SPDX-License-Identifier: BSD-3-Clause
import { value } from "./answer.js";
const same = await import("./answer.js");
print(value, same.value, import.meta.filename);
