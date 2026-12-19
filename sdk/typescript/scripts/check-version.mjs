#!/usr/bin/env node
/**
 * Fail when src/version.ts and package.json disagree (#856).
 *
 * The SDK reports SDK_VERSION in its User-Agent, so a release that bumps
 * package.json without bumping src/version.ts would misreport itself.
 */
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const pkg = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
const source = readFileSync(join(root, "src", "version.ts"), "utf8");
const match = /export const SDK_VERSION = "([^"]+)";/.exec(source);

if (!match) {
  console.error("❌ src/version.ts does not export SDK_VERSION as a string literal.");
  process.exit(1);
}
if (match[1] !== pkg.version) {
  console.error(
    `❌ src/version.ts has SDK_VERSION "${match[1]}" but package.json has version "${pkg.version}".\n` +
      "   Update src/version.ts so the User-Agent reports the published version.",
  );
  process.exit(1);
}
console.log(`✅ SDK_VERSION matches package.json (${pkg.version}).`);
