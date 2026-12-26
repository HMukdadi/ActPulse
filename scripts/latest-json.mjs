// Writes the file installed copies read to learn about a new release.
import { readFileSync, writeFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

const RELEASES = "https://github.com/HMukdadi/ActPulse-releases/releases/download";

export function latestJson(version, signature, date) {
  return {
    version,
    pub_date: date.toISOString(),
    platforms: {
      "windows-x86_64": {
        signature: signature.trim(),
        url: `${RELEASES}/v${version}/ActPulse_${version}_x64-setup.exe`,
      },
    },
  };
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  const folder = "src-tauri/target/release/bundle/nsis";
  const { version } = JSON.parse(readFileSync("src-tauri/tauri.conf.json", "utf8"));
  const signature = readFileSync(`${folder}/ActPulse_${version}_x64-setup.exe.sig`, "utf8");
  writeFileSync(`${folder}/latest.json`, JSON.stringify(latestJson(version, signature, new Date()), null, 2));
  console.log(`${folder}/latest.json`);
}
