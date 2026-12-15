import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { BRIDGE_METHODS } from "../bridge";

// The Rust ⇄ TypeScript contract, read straight from the Windows sources.

const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");
const bridgeRs = join(repoRoot, "Windows/src/ui/bridge.rs");
const bundlePath = join(repoRoot, "Windows/assets/webui/index.html");

/** Every method name in the dispatch `match` of bridge.rs. */
function rustRPCMethods(): string[] {
  const source = readFileSync(bridgeRs, "utf8");
  const start = source.indexOf("let result = match method {");
  const end = source.indexOf("_ => Err(BridgeError::new(format!(", start);
  if (start < 0 || end < 0) throw new Error("dispatch match not found in bridge.rs");
  return [...source.slice(start, end).matchAll(/"([a-zA-Z]+(?:\.[a-zA-Z]+)+)"/g)].map((m) => m[1]!);
}

const sorted = (values: Iterable<string>) => [...values].sort();

describe("Rust ⇄ TypeScript bridge contract", () => {
  it("bridge.rs and BRIDGE_METHODS name exactly the same methods", () => {
    const rust = rustRPCMethods();
    expect(rust.length).toBeGreaterThan(0);
    expect(new Set(rust).size).toBe(rust.length);
    expect(new Set(BRIDGE_METHODS).size).toBe(BRIDGE_METHODS.length);
    expect(sorted(rust)).toEqual(sorted(BRIDGE_METHODS));
  });
});

describe("shipped bundle", () => {
  const html = readFileSync(bundlePath, "utf8");

  it("contains no mock fixtures", () => {
    for (const fixture of ["nik@nordfrete.de", "sofia@andes-cargo.cl", "MOCK_SNAPSHOT", "rafael@vela.com.br"]) {
      expect(html, `index.html ships mock fixture ${fixture}`).not.toContain(fixture);
    }
  });

  it("was built from the current bridge (no mock fallback)", () => {
    expect(html).toContain("Entrelinhas native bridge unavailable");
  });
});
