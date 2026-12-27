import { readFileSync } from "node:fs";
import { latestJson, notesOf } from "./latest-json.mjs";

test("points_installed_copies_at_the_signed_installer", () => {
  expect(latestJson("1.2.3", "SIGNED\n", new Date("2026-12-23T10:00:00Z"), ["Faster", "A fix"])).toEqual({
    version: "1.2.3",
    notes: "Faster\nA fix",
    pub_date: "2026-12-23T10:00:00.000Z",
    platforms: {
      "windows-x86_64": {
        signature: "SIGNED",
        url: "https://github.com/HMukdadi/ActPulse/releases/download/v1.2.3/ActPulse_1.2.3_x64-setup.exe",
      },
    },
  });
});

test("refuses_a_version_without_bullets", () => {
  expect(notesOf("## 1.2.3\n- Faster\n", "1.2.3")).toEqual(["Faster"]);
  for (const text of ["## 1.2.2\n- Faster\n", "## 1.2.3\n"]) expect(() => notesOf(text, "1.2.3")).toThrow("CHANGELOG.md says nothing about 1.2.3");
});

test("this_version_has_one_to_six_short_bullets", () => {
  const { version } = JSON.parse(readFileSync("src-tauri/tauri.conf.json", "utf8"));
  const bullets = notesOf(readFileSync("CHANGELOG.md", "utf8"), version);
  expect(bullets.length).toBeLessThanOrEqual(6);
  for (const bullet of bullets) expect(bullet.length).toBeLessThanOrEqual(110);
});
