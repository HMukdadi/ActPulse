import { useRef, useState } from "react";
import { useApi } from "../api";
import type { MergeWay, PullRow } from "../types";

export interface Merges {
  of: (row: PullRow) => "sending" | "done" | undefined;
  send: (row: PullRow, label: string, way: MergeWay) => void;
}

/** One commit and target branch: what is said of it says nothing about another. */
export const mergeKey = (row: PullRow) => `${row.repo}#${row.number} ${row.headSha} ${row.base}`;

/** The merges sent. Kept above the list, so that an answer is seen after its row is gone. */
export function useMerges(onAnswer: () => void) {
  const api = useApi();
  const [sent, setSent] = useState<Record<string, "sending" | "done" | undefined>>({});
  const [merged, setMerged] = useState("");
  const [refused, setRefused] = useState<Record<string, string>>({});
  /** Set at once, so that a double click sends one merge. */
  const taken = useRef(new Set<string>());

  const clear = () => { setMerged(""); setRefused({}); };

  async function send(row: PullRow, label: string, way: MergeWay) {
    const key = mergeKey(row);
    if (taken.current.has(key)) return;
    taken.current.add(key);
    setMerged("");
    setRefused(({ [key]: _, ...others }) => others);
    setSent((all) => ({ ...all, [key]: "sending" }));
    const what = `${label} #${row.number}`;
    try {
      await api.mergePull({ repo: row.repo, number: row.number, sha: row.headSha, base: row.base }, way);
      setSent((all) => ({ ...all, [key]: "done" }));
      setMerged(`Merged ${what} into ${row.base}.`);
    } catch (reason) {
      taken.current.delete(key);
      setSent((all) => ({ ...all, [key]: undefined }));
      setRefused((all) => ({ ...all, [key]: `${what}: ${String(reason)}` }));
    }
    onAnswer();
  }

  const merges: Merges = { of: (row) => sent[mergeKey(row)], send: (...merge) => void send(...merge) };
  return { merges, merged, refused, clear };
}
