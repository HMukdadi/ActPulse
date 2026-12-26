import { useRef, useState } from "react";
import { useApi } from "../api";
import type { RunView } from "../types";
import { eligible, keyOf, type BulkAction } from "./bulk";

/**
 * Sends one action to several runs. `runs` is the latest list, so a run that goes while the others
 * are being sent is left alone. Lives above the tick boxes, so leaving select mode loses nothing.
 */
export function useBulk(runs: RunView[], onDone: (accepted: Set<string>) => void) {
  const api = useApi();
  const latest = useRef(runs);
  latest.current = runs;
  const [sending, setSending] = useState(false);
  const [result, setResult] = useState("");

  async function send(action: BulkAction, targets: RunView[]) {
    setSending(true);
    setResult("");
    const accepted = new Set<string>();
    const reasons: string[] = [];
    let skipped = 0;
    // One after another, so GitHub is not hit all at once.
    for (const target of targets) {
      const key = keyOf(target);
      if (!latest.current.some((v) => keyOf(v) === key && eligible(v, action))) {
        skipped += 1;
        continue;
      }
      const { repo, id, workflow, branch } = target.run;
      try {
        await (action === "rerun" ? api.rerun(repo, id, false) : api.cancel(repo, id));
        accepted.add(key);
      } catch (reason) {
        reasons.push(`${workflow} on ${repo} ${branch}: ${String(reason)}`);
      }
    }
    const left = skipped ? ` ${skipped} skipped because it changed or left the list.` : "";
    const failed = reasons.length ? ` ${reasons.length} failed: ${reasons.join("; ")}` : "";
    setResult(`${accepted.size} requested.${left}${failed}`);
    setSending(false);
    onDone(accepted);
  }

  return { sending, result, send, clear: () => setResult("") };
}
