// Writes the licences of everything that goes inside the installer, as those licences ask:
//   node third_party_licenses.mjs <output.txt>
// The Rust crates linked into entrelinhas.exe (from cargo metadata), the npm packages in the
// interface, and the native libraries shipped next to it (their texts are in Vendor/).
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const out = process.argv[2];
if (!out) { console.error("uso: node third_party_licenses.mjs <saída.txt>"); process.exit(1); }
const windows = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const repo = resolve(windows, "..");

const LICENSE_FILE = /^(licen[sc]e|copying|notice|copyright|unlicense|ofl)/i;

/** The licence texts in a package's folder. */
const textsIn = (dir) => existsSync(dir)
  ? readdirSync(dir, { withFileTypes: true })
    .filter((f) => f.isFile() && LICENSE_FILE.test(f.name))
    .map((f) => readFileSync(join(dir, f.name), "utf8").replace(/\r\n/g, "\n").trim())
  : [];

function crates() {
  const meta = JSON.parse(execFileSync(
    "cargo",
    ["metadata", "--format-version", "1", "--locked", "--filter-platform", "x86_64-pc-windows-msvc"],
    { cwd: windows, encoding: "utf8", maxBuffer: 256 * 1024 * 1024 },
  ));
  const packages = new Map(meta.packages.map((p) => [p.id, p]));
  const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
  const seen = new Set();
  const todo = [meta.resolve.root];
  while (todo.length) {
    const id = todo.pop();
    if (seen.has(id)) continue;
    seen.add(id);
    // Only what is linked in: not the tools that build or test.
    for (const d of nodes.get(id).deps) if (d.dep_kinds.some((k) => k.kind === null)) todo.push(d.pkg);
  }
  seen.delete(meta.resolve.root);
  return [...seen].map((id) => {
    const p = packages.get(id);
    return { name: `${p.name} ${p.version}`, license: p.license ?? "ver o projeto", url: p.repository ?? `https://crates.io/crates/${p.name}`, texts: textsIn(dirname(p.manifest_path)) };
  });
}

function npm() {
  const lock = JSON.parse(readFileSync(join(repo, "WebUI", "package-lock.json"), "utf8"));
  return Object.entries(lock.packages)
    .filter(([path, p]) => path && !p.dev && !path.includes("@types/"))
    .map(([path, p]) => {
      const name = path.replace(/^.*node_modules\//, "");
      const dir = join(repo, "WebUI", path);
      if (!existsSync(dir)) throw new Error(`falta ${path}: rode "npm ci" em WebUI`);
      return { name: `${name} ${p.version}`, license: p.license ?? "ver o projeto", url: `https://www.npmjs.com/package/${name}`, texts: textsIn(dir) };
    });
}

const vendor = (file) => [readFileSync(join(repo, "Vendor", file), "utf8").replace(/\r\n/g, "\n").trim()];
const native = [
  { name: "llama.cpp / ggml", license: "MIT", url: "https://github.com/ggml-org/llama.cpp", texts: vendor("LICENSE-llama.cpp") },
  { name: "sherpa-onnx", license: "Apache-2.0", url: "https://github.com/k2-fsa/sherpa-onnx", texts: vendor("LICENSE-sherpa-onnx") },
  { name: "ONNX Runtime", license: "MIT", url: "https://github.com/microsoft/onnxruntime", texts: vendor("LICENSE-onnxruntime") },
  { name: "Cicada (partes da interpretação)", license: "Apache-2.0", url: "https://github.com/wquguru/cicada", texts: vendor("LICENSE-cicada") },
  { name: "text-processing-rs", license: "Apache-2.0", url: "https://github.com/FluidInference/text-processing-rs", texts: vendor("LICENSE-text-processing-rs") },
  { name: "lazy_static", license: "MIT", url: "https://github.com/rust-lang-nursery/lazy-static.rs", texts: vendor("LICENSE-lazy_static-MIT") },
  { name: "Manrope", license: "OFL-1.1", url: "https://github.com/googlefonts/manrope", texts: [readFileSync(join(repo, "WebUI", "src", "fonts", "OFL-Manrope.txt"), "utf8").replace(/\r\n/g, "\n").trim()] },
  { name: "transcribe.cpp", license: "MIT (textos em transcribe\\licenses)", url: "https://github.com/handy-computer/transcribe.cpp", texts: [] },
  { name: "DirectML", license: "Microsoft Software License (redistribuível)", url: "https://www.nuget.org/packages/Microsoft.AI.DirectML", texts: [] },
  { name: "Visual C++ Runtime", license: "Microsoft Software License (redistribuível)", url: "https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist", texts: [] },
];

const all = [...native, ...npm(), ...crates()].sort((a, b) => a.name.localeCompare(b.name, "en"));
// Most crates carry the very same texts: each is written once, with who uses it.
const byText = new Map();
for (const p of all) for (const t of p.texts) byText.set(t, [...(byText.get(t) ?? []), p.name]);

const rule = "=".repeat(80);
const doc = [
  "Entrelinhas: licenças de terceiros",
  "",
  "O código do Entrelinhas está sob a licença MIT (LICENSE.txt) e os créditos estão em NOTICE.txt.",
  "Este arquivo lista os programas de terceiros que vão no instalador. Quando há mais de uma",
  "licença (\"MIT OR Apache-2.0\"), vale qualquer uma delas. O código-fonte de cada um está no",
  "endereço ao lado. Os modelos de IA não vão no instalador: veja docs/modelos.md no repositório.",
  "",
  ...all.map((p) => `- ${p.name} · ${p.license} · ${p.url}`),
  ...[...byText].flatMap(([text, names]) => ["", rule, names.join(", "), rule, "", text]),
  "",
].join("\n");
writeFileSync(out, doc);
console.log(`${all.length} pacotes, ${byText.size} textos → ${out}`);
