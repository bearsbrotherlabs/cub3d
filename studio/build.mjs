import { readFile, writeFile, mkdir, copyFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { rollup } from "rollup";
import ts from "typescript";
import { minify } from "terser";

const dist = "../src/studio_dist/";
const bundle = await rollup({
  input: "src/main.ts",
  onwarn(warning) { throw Error(warning.message); },
  plugins: [{
    name: "studio",
    resolveId(name) {
      if (name === "three" || name.startsWith("three/")) return fileURLToPath(import.meta.resolve(name));
    },
    transform(code, id) {
      if (id.endsWith(".ts")) return ts.transpileModule(code, {
        compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext }
      }).outputText;
    }
  }]
});
const { output } = await bundle.generate({ format: "es" });
await bundle.close();
const result = await minify(output[0].code, { module: true, compress: false, format: { comments: "some" } });
if (!result.code || output.length !== 1) throw Error("Expected a single Studio module");
await mkdir(dist, { recursive: true });
await writeFile(dist + "main.js", result.code + "\n");
await copyFile("index.html", dist + "index.html");
console.log("Studio JS", Buffer.byteLength(result.code) + 1, "bytes");
for (const file of ["three.webgpu.min.js", "three.core.min.js", "LICENSE"]) {
  const original = await readFile("node_modules/three/" + (file === "LICENSE" ? "" : "build/") + file);
  if (!original.equals(await readFile("../examples/hologram-stage/vendor/" + file))) throw Error("Stale vendor file " + file);
}
