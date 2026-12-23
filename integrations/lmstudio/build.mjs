import { build } from "esbuild";
import fs from "node:fs";

const binIndex = process.argv.indexOf("--bin");
const bin = binIndex === -1 ? undefined : process.argv[binIndex + 1];

const buildOne = async (entry, outfile) => {
  await build({
    entryPoints: [entry],
    bundle: true,
    platform: "node",
    format: "cjs",
    target: "node20",
    outfile,
    sourcemap: false,
    minify: false,
    logLevel: "info",
  });

  let js = fs.readFileSync(outfile, "utf8");
  if (bin !== undefined) {
    js = js.split('"__RHEBOK_BIN_PATH__"').join(JSON.stringify(bin));
  }
  fs.writeFileSync(outfile, js);
};

// The app loads the entry (SDK self-registration + preprocessor), while the
// Node test needs a plain bundle of the preprocessor without the SDK host.
await buildOne(".lmstudio/entry.ts", ".lmstudio/production.js");
await buildOne("src/promptPreprocessor.ts", "test/preprocessor.bundle.js");
console.log(`wrote .lmstudio/production.js and test/preprocessor.bundle.js${bin ? ` with RHEBOK_BIN=${bin}` : ""}`);