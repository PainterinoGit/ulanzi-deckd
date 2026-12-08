import { svelte } from "@sveltejs/vite-plugin-svelte";
import { createHash } from "node:crypto";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { defineConfig, type Plugin } from "vite";
import { viteSingleFile } from "vite-plugin-singlefile";

const root = import.meta.dirname;

/** SHA-256 over the interface's sources; a Rust test recomputes it to notice a forgotten build. */
function sourcesHash(): string {
  const files = ["vite.config.ts", "index.html", ...readdirSync(join(root, "src"), { recursive: true, withFileTypes: true })
    .filter((e) => e.isFile())
    .map((e) => join(e.parentPath, e.name).slice(root.length + 1).replaceAll("\\", "/"))].sort();
  const hash = createHash("sha256");
  for (const f of files) hash.update(`${f}\n${readFileSync(join(root, f), "utf8").replaceAll("\r\n", "\n")}`);
  return hash.digest("hex");
}

const stamp: Plugin = {
  name: "deckd-sources-hash",
  apply: "build",
  closeBundle: () => writeFileSync(join(root, "dist", "sources.sha256"), sourcesHash() + "\n"),
};

export default defineConfig(({ mode }) => ({
  plugins: [svelte(), viteSingleFile(), stamp],
  // One HTML file: the exe embeds it, and the page loads nothing else.
  build: { target: "es2022", modulePreload: { polyfill: false }, reportCompressedSize: false },
  resolve: mode === "test" ? { conditions: ["browser"] } : undefined,
  test: { environment: "jsdom", restoreMocks: true, setupFiles: ["tests/setup.ts"] },
}));
