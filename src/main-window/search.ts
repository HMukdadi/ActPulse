/** Where `query` occurs in `text`, ignoring case and reading the query literally. At most `max` places. */
export function findMatches(text: string, query: string, max: number): { at: number[]; more: boolean } {
  const at: number[] = [];
  if (!query) return { at, more: false };
  const literal = new RegExp(query.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "gi");
  for (const found of text.matchAll(literal)) {
    if (at.length === max) return { at, more: true };
    at.push(found.index);
  }
  return { at, more: false };
}
