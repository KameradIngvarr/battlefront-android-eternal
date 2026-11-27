#!/usr/bin/env node
import assert from "node:assert/strict";
import yauzl from "yauzl";

const file = process.argv[2] || "android/app/build/outputs/apk/debug/app-debug.apk";
const zip = await yauzl.openPromise(file, { strictFileNames: true, validateEntrySizes: true });
const entries = new Set();
for await (const entry of zip.eachEntry()) {
  const name = entry.fileName;
  assert(!entries.has(name), "duplicate APK entry: " + name);
  assert(!/(^|\/)(maps|sides|common|audio)\//i.test(name) && !/\.bfepack$/i.test(name),
    "prepared content found in APK: " + name);
  if (name.startsWith("assets/")) {
    assert(/^assets\/(?:index\.html|assets\/[^/]+|licenses\/(?:LICENSE|THIRD-PARTY-NOTICES\.md|content-version\.json))$/.test(name),
      "unexpected APK asset: " + name);
  }
  entries.add(name);
}
for (const required of ["AndroidManifest.xml", "classes.dex", "assets/index.html", "assets/licenses/LICENSE",
  "assets/licenses/THIRD-PARTY-NOTICES.md", "assets/licenses/content-version.json"]) {
  assert(entries.has(required), "missing APK entry: " + required);
}
assert([...entries].some((name) => /^assets\/assets\/local-server-worker-.*\.js$/.test(name)), "local world worker missing");
assert([...entries].some((name) => /^assets\/assets\/basis_transcoder-.*\.wasm$/.test(name)), "Basis WASM missing");
assert(![...entries].some((name) => name.startsWith("lib/")), "APK ABI audit needs updating for native libraries");
console.log("Verified engine-only APK with no native libraries (" + entries.size + " ZIP entries).");
