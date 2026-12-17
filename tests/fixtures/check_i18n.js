// Fails when a French interface string has no English translation in web/i18n.js.
// Checks the literal keys: t("…"), pl(n, "…", "…") and the data-i18n attributes of index.html.
// Usage: node tests/fixtures/check_i18n.js
const fs = require("fs");
const path = require("path");
const read = (f) => fs.readFileSync(path.join(__dirname, "../../web", f), "utf8");
const i18n = read("i18n.js");
const start = i18n.indexOf("const EN");
const EN = new Function(i18n.slice(start, i18n.indexOf("};", start) + 2) + "; return EN;")();
const app = read("app.js");
const html = read("index.html");
const lit = String.raw`"((?:[^"\\]|\\.)*)"`;
const keys = new Set();
for (const m of app.matchAll(new RegExp(String.raw`\bt\(` + lit, "g"))) keys.add(JSON.parse(`"${m[1]}"`));
for (const m of app.matchAll(new RegExp(String.raw`\bpl\([^,]+,\s*` + lit + String.raw`,\s*` + lit, "g"))) {
  keys.add(JSON.parse(`"${m[1]}"`));
  keys.add(JSON.parse(`"${m[2]}"`));
}
for (const m of html.matchAll(/data-i18n(?:-[a-z]+)?="([^"]*)"/g)) keys.add(m[1]);
const missing = [...keys].filter((k) => !(k in EN));
if (missing.length) {
  console.error(`${missing.length} string(s) without an English translation in web/i18n.js:`);
  for (const k of missing) console.error(`  ${JSON.stringify(k)}`);
  process.exit(1);
}
console.log(`${keys.size} interface strings, all translated.`);
