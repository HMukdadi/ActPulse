import { parse, since, type News } from "./changelog";

const versions = (news: News[]) => news.map((n) => n.version);
const all = parse(["0.12.0", "0.11.0", "0.10.0", "0.9.0", "0.8.0", "0.7.0", "0.6.0"].map((v) => `## ${v}\n- Change in ${v}\n`).join("\n"));

test("reads_versions_and_bullets", () => {
  expect(parse("# What changed\r\n\r\n## 1.1.0\r\n- One\r\n- Two\r\n\r\n## 1.0.0\r\n- Three\r\n")).toEqual([
    { version: "1.1.0", bullets: ["One", "Two"] }, { version: "1.0.0", bullets: ["Three"] },
  ]);
});

test("skipped_versions_are_all_shown", () => {
  expect(versions(since(all, "0.10.0", "0.12.0"))).toEqual(["0.12.0", "0.11.0"]);
  expect(versions(since(all, "0.1.0", "0.12.0"))).toHaveLength(5);
});

test("ten_comes_after_nine", () => {
  expect(versions(since(all, "0.9.0", "0.10.0"))).toEqual(["0.10.0"]);
});

test("without_a_known_version_only_the_newest", () => {
  expect(versions(since(all, null, "0.11.0"))).toEqual(["0.11.0"]);
});

test("an_older_version_installed_over_a_newer_one_has_no_news", () => {
  expect(since(all, "0.12.0", "0.11.0")).toEqual([]);
});
