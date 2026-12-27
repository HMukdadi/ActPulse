/** What a version changed, in the words of someone who uses the app. */
export interface News {
  version: string;
  bullets: string[];
}

/** Most versions shown at once. */
const MOST = 5;

/** Reads CHANGELOG.md: "## 1.2.3", then "- " lines, newest first. */
export function parse(text: string): News[] {
  const all: News[] = [];
  for (const line of text.split(/\r?\n/)) {
    if (line.startsWith("## ")) all.push({ version: line.slice(3).trim(), bullets: [] });
    else if (line.startsWith("- ")) all[all.length - 1]?.bullets.push(line.slice(2).trim());
  }
  return all;
}

/** The versions after `from` up to `to`; only `to` when nobody knows what was there before. */
export function since(all: News[], from: string | null, to: string): News[] {
  if (from === null) return all.filter((n) => n.version === to);
  return all.filter((n) => compare(n.version, from) > 0 && compare(n.version, to) <= 0).slice(0, MOST);
}

function compare(a: string, b: string): number {
  const [x, y] = [a, b].map((version) => version.split(".").map(Number));
  return x[0] - y[0] || x[1] - y[1] || x[2] - y[2];
}
