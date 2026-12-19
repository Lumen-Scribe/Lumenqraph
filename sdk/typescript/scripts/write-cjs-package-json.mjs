#!/usr/bin/env node
/**
 * Finish the CommonJS build in dist/cjs (#853).
 *
 * 1. Write a {"type": "commonjs"} marker. The package is "type": "module", so
 *    without it Node would load dist/cjs/index.js as ESM and fail on
 *    `exports`/`require`. The marker also tells TypeScript that
 *    dist/cjs/index.d.ts describes a CommonJS module.
 * 2. Re-point the declaration's import of the generated OpenAPI types. tsc
 *    keeps `../generated/api.js` verbatim, which is right from dist/ but one
 *    level short from dist/cjs/.
 */
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const cjsDir = join(dirname(fileURLToPath(import.meta.url)), "..", "dist", "cjs");
mkdirSync(cjsDir, { recursive: true });
writeFileSync(join(cjsDir, "package.json"), `${JSON.stringify({ type: "commonjs" }, null, 2)}\n`);
console.log(`wrote ${join(cjsDir, "package.json")}`);

const dts = join(cjsDir, "index.d.ts");
if (existsSync(dts)) {
  const before = readFileSync(dts, "utf8");
  const after = before.replaceAll('"../generated/api.js"', '"../../generated/api.js"');
  if (after !== before) {
    writeFileSync(dts, after);
    console.log(`rewrote generated-types import in ${dts}`);
  }
}
