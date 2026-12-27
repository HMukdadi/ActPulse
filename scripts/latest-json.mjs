// Writes the file installed copies read to learn about a new release, and the notes of its page.
import { readFileSync, writeFileSync } from "node:fs";
import { pathToFileURL } from "node:url";
import { parse, since } from "../src/changelog.ts";

const RELEASES = "https://github.com/HMukdadi/ActPulse/releases/download";

/** What CHANGELOG.md says about a version. There is no release without it. */
export function notesOf(changelog, version) {
  const bullets = since(parse(changelog), null, version)[0]?.bullets ?? [];
  if (bullets.length === 0) throw new Error(`CHANGELOG.md says nothing about ${version}`);
  return bullets;
}

export function latestJson(version, signature, date, notes) {
  return {
    version,
    notes: notes.join("\n"),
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
  const notes = notesOf(readFileSync("CHANGELOG.md", "utf8"), version);
  const signature = readFileSync(`${folder}/ActPulse_${version}_x64-setup.exe.sig`, "utf8");
  writeFileSync(`${folder}/latest.json`, JSON.stringify(latestJson(version, signature, new Date(), notes), null, 2));
  writeFileSync(`${folder}/notes.md`, notes.map((note) => `- ${note}\n`).join(""));
  console.log(`${folder}/latest.json`);
}
