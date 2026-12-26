import { latestJson } from "./latest-json.mjs";

test("points_installed_copies_at_the_signed_installer", () => {
  expect(latestJson("1.2.3", "SIGNED\n", new Date("2026-12-23T10:00:00Z"))).toEqual({
    version: "1.2.3",
    pub_date: "2026-12-23T10:00:00.000Z",
    platforms: {
      "windows-x86_64": {
        signature: "SIGNED",
        url: "https://github.com/HMukdadi/ActPulse-releases/releases/download/v1.2.3/ActPulse_1.2.3_x64-setup.exe",
      },
    },
  });
});
