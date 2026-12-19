#!/usr/bin/env node
/**
 * Packed-tarball smoke test (#853).
 *
 * Packs the SDK exactly as `npm publish` would, installs the tarball into two
 * clean throwaway projects (one ESM, one CommonJS), and loads it from each:
 * `import` from the ESM project and `require()` from the CommonJS one. It
 * fails if either cannot load the package or does not get a working client.
 *
 * Run after `npm run build`:
 *   node scripts/smoke-pack.mjs
 *
 * Or test a tarball packed earlier (CI packs once, then installs it on every
 * supported Node version; this mode needs no build tooling):
 *   node scripts/smoke-pack.mjs path/to/lumenqraph-sdk-0.1.0.tgz
 */
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const work = mkdtempSync(join(tmpdir(), "lumenqraph-sdk-smoke-"));
const npm = process.platform === "win32" ? "npm.cmd" : "npm";

function run(cmd, args, cwd) {
  return execFileSync(cmd, args, { cwd, stdio: ["ignore", "pipe", "inherit"], encoding: "utf8" });
}

// The same checks for both module systems; `load` is the import/require line.
function checks(load) {
  return `${load}
if (typeof sdk.LumenqraphClient !== "function") throw new Error("LumenqraphClient missing");
if (typeof sdk.verifyWebhook !== "function") throw new Error("verifyWebhook missing");
if (typeof sdk.ledgerKeyHash !== "function") throw new Error("ledgerKeyHash missing");
if (!/^lumenqraph-sdk-js\\/\\d/.test(sdk.sdkUserAgent())) throw new Error("bad user agent");
const lq = new sdk.LumenqraphClient({ baseUrl: "http://localhost:1", fetch: async () => new Response("{}") });
if (typeof lq.getWebhook !== "function") throw new Error("client methods missing");
console.log("ok", sdk.SDK_VERSION);
`;
}

try {
  let tarball;
  if (process.argv[2]) {
    tarball = resolve(process.argv[2]);
    console.log(`ℹ️  Using ${tarball} (Node ${process.version})`);
  } else {
    const packed = JSON.parse(run(npm, ["pack", "--json", "--pack-destination", work], root));
    tarball = join(work, packed[0].filename);
    console.log(`ℹ️  Packed ${tarball} (Node ${process.version})`);
  }

  const fixtures = [
    {
      name: "esm",
      pkg: { name: "smoke-esm", private: true, type: "module" },
      file: "index.mjs",
      code: checks('import * as sdk from "@lumenqraph/sdk";'),
    },
    {
      name: "cjs",
      pkg: { name: "smoke-cjs", private: true, type: "commonjs" },
      file: "index.cjs",
      code: checks('const sdk = require("@lumenqraph/sdk");'),
    },
  ];

  for (const fx of fixtures) {
    const dir = join(work, fx.name);
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, "package.json"), JSON.stringify(fx.pkg, null, 2));
    writeFileSync(join(dir, fx.file), fx.code);
    run(npm, ["install", "--no-audit", "--no-fund", "--ignore-scripts", tarball], dir);
    const out = run(process.execPath, [fx.file], dir).trim();
    console.log(`✅ ${fx.name}: ${out}`);
  }
} finally {
  rmSync(work, { recursive: true, force: true });
}
