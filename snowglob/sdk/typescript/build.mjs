// Compiles src/ to dist/esm and dist/cjs. Needs only `tsc`.
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, rmSync, writeFileSync } from "node:fs";

process.chdir(import.meta.dirname ?? new URL(".", import.meta.url).pathname);
rmSync("dist", { recursive: true, force: true });
const tsc = existsSync("node_modules/.bin/tsc") ? "node_modules/.bin/tsc" : "tsc";
const run = (...args) => execFileSync(tsc, ["-p", "tsconfig.json", ...args], { stdio: "inherit" });
run();
mkdirSync("dist/cjs", { recursive: true });
writeFileSync("dist/cjs/package.json", '{"type":"commonjs"}\n');
// The nearest package.json decides the format of the output, so compile from a copy marked as CommonJS.
run("--module", "CommonJS", "--moduleResolution", "Bundler", "--verbatimModuleSyntax", "false", "--outDir", "dist/cjs");
