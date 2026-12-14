// Generează static/licenses.json, citit de pagina „Despre".
//
//   cargo install cargo-about --locked --features cli   (o singură dată)
//   npm run licenses
//
// Se rulează când se schimbă dependențele; fișierul rezultat se pune în git,
// ca build-ul să nu aibă nevoie de cargo-about.
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
process.chdir(root);

/** text normalizat -> { name, text, used_by } */
const found = new Map();
function add(name, text, user) {
  const clean = text.replace(/\r\n/g, "\n").trim();
  const entry = found.get(clean) ?? { name, text: clean, used_by: new Set() };
  entry.used_by.add(user);
  found.set(clean, entry);
}

// 1. Crate-urile Rust care ajung în aplicație (vezi about.toml).
const about = JSON.parse(
  execFileSync("cargo", ["about", "generate", "--format", "json", "-m", "src-tauri/Cargo.toml"], {
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
    stdio: ["ignore", "pipe", "inherit"],
  }),
);
for (const l of about.licenses) {
  for (const { crate } of l.used_by) add(l.name, l.text, `${crate.name} ${crate.version}`);
}

// 2. Bibliotecile C compilate din crate-uri: cargo-about vede doar licența
//    crate-ului, nu și pe a codului C din el.
const metadata = JSON.parse(
  execFileSync("cargo", ["metadata", "--format-version", "1", "--locked"], {
    encoding: "utf8",
    maxBuffer: 256 * 1024 * 1024,
    stdio: ["ignore", "pipe", "ignore"],
  }),
);
const crateDir = (name) => {
  const p = metadata.packages.find((p) => p.name === name);
  if (!p) throw new Error(`${name} nu mai e printre dependențe: actualizează scripts/licenses.mjs`);
  return dirname(p.manifest_path);
};
add('BSD 3-Clause "New" or "Revised" License', readFileSync(join(crateDir("opusic-sys"), "opus/COPYING"), "utf8"), "libopus (C)");
crateDir("libsqlite3-sys");
add("Public domain", "The author disclaims copyright to this source code. https://sqlite.org/copyright.html", "SQLite (C)");

// 3. Pachetele npm care ajung în interfață (nu și uneltele de build).
const require = createRequire(import.meta.url);
for (const name of ["@tauri-apps/api", "@tauri-apps/plugin-dialog", "svelte", "@sveltejs/kit", "clsx", "devalue", "esm-env"]) {
  const dir = join("node_modules", name);
  const { version, license } = require(join(root, dir, "package.json"));
  const file = readdirSync(dir).find((f) => /^licen[sc]e/i.test(f) && !/spdx/i.test(f));
  const text = file && existsSync(join(dir, file)) ? readFileSync(join(dir, file), "utf8") : `Licență: ${license}`;
  add(license === "MIT" ? "MIT License" : license, text, `${name} ${version}`);
}

const list = [...found.values()]
  .map((l) => ({ ...l, used_by: [...l.used_by].sort() }))
  .sort((a, b) => a.name.localeCompare(b.name) || b.used_by.length - a.used_by.length || a.used_by[0].localeCompare(b.used_by[0]));
writeFileSync("static/licenses.json", JSON.stringify(list, null, 1) + "\n");
console.log(`static/licenses.json: ${list.length} texte, ${new Set(list.flatMap((l) => l.used_by)).size} componente`);
