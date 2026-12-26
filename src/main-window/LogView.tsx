import { useEffect, useMemo, useRef, useState, type ReactNode, type Ref } from "react";
import { useApi } from "../api";
import { statusOf } from "../format";
import type { RunView } from "../types";
import { findMatches } from "./search";
import { useAction } from "./useAction";

type Part = "failed" | "full";
interface Loaded { text: string; hidden: number }

const MAX_MATCHES = 1000;

export function LogView({ view, onClose }: { view: RunView; onClose: () => void }) {
  const api = useApi();
  const { run } = view;
  const hasFailure = view.needsYou || statusOf(run).kind === "failed";
  const [part, setPart] = useState<Part>(hasFailure ? "failed" : "full");
  const [logs, setLogs] = useState<Partial<Record<Part, Loaded>>>({});
  /** Why a part did not load, until it is tried again. */
  const [failures, setFailures] = useState<Partial<Record<Part, string>>>({});
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);
  const [saved, setSaved] = useState("");
  const save = useAction();
  const current = useRef<HTMLElement>(null);
  const log = logs[part];
  const failure = failures[part];

  useEffect(() => {
    if (logs[part] || failures[part]) return;
    let wanted = true;
    const load = part === "full" ? api.runLog(run.repo, run.id) : api.failedLog(run.repo, run.id).then((text) => ({ text, hidden: 0 }));
    load.then(
      (loaded) => { if (wanted) setLogs((all) => ({ ...all, [part]: loaded })); },
      (reason) => { if (wanted) setFailures((all) => ({ ...all, [part]: String(reason) })); },
    );
    return () => { wanted = false; };
  }, [api, run.repo, run.id, part, logs, failures]);

  const matches = useMemo(() => findMatches(log?.text ?? "", query, MAX_MATCHES), [log, query]);
  const count = matches.at.length;
  const chosen = Math.min(index, Math.max(0, count - 1));
  useEffect(() => { current.current?.scrollIntoView?.({ block: "center" }); }, [matches, chosen]);

  const step = (by: number) => { if (count) setIndex((chosen + by + count) % count); };
  const restart = () => setIndex(0);

  return (
    <section className="log" aria-label="Run log">
      <div className="head">
        <button className="btn" autoFocus onClick={onClose}>Back</button>
        <h2>{run.workflow} on {run.repo} <span>{run.branch}</span></h2>
      </div>
      <div className="logtools">
        {hasFailure && (
          <div className="chips" role="group" aria-label="Which log">
            <button className="chip" aria-pressed={part === "failed"} onClick={() => { setPart("failed"); restart(); }}>Failed step</button>
            <button className="chip" aria-pressed={part === "full"} onClick={() => { setPart("full"); restart(); }}>Full log</button>
          </div>
        )}
        <input
          className="search" type="search" aria-label="Search the log" placeholder="Search the log" value={query}
          onChange={(e) => { setQuery(e.target.value); restart(); }}
          onKeyDown={(e) => { if (e.key === "Enter") step(e.shiftKey ? -1 : 1); }}
        />
        {query && <span className="sync" aria-live="polite">{count ? `${chosen + 1} of ${count}${matches.more ? "+" : ""}` : "No matches"}</span>}
        <span className="sp" />
        <button
          className="btn" disabled={save.busy}
          onClick={() => { setSaved(""); void save.act(async () => setSaved(`Saved to ${await api.saveLog(run.repo, run.id)}`)); }}
        >Save</button>
      </div>
      {log && log.hidden > 0 && <p className="note">Showing the last 5,000 lines. Save keeps all of them.</p>}
      {saved && <p className="note" role="status">{saved}</p>}
      {save.error && <p className="note err" role="alert">{save.error}</p>}
      {failure && (
        <p className="note err" role="alert">
          {failure}{" "}
          <button className="link" onClick={() => setFailures((all) => ({ ...all, [part]: undefined }))}>Try again</button>
        </p>
      )}
      <pre tabIndex={0} aria-label="Log text">
        {log ? marked(log.text, matches.at, query.length, chosen, current) : failure ? "" : "Loading the log…"}
      </pre>
    </section>
  );
}

function marked(text: string, at: number[], length: number, chosen: number, current: Ref<HTMLElement>): ReactNode {
  if (at.length === 0) return text;
  const parts: ReactNode[] = [];
  let end = 0;
  at.forEach((start, i) => {
    parts.push(text.slice(end, start));
    end = start + length;
    parts.push(
      <mark key={start} ref={i === chosen ? current : undefined} className={i === chosen ? "current" : undefined}>
        {text.slice(start, end)}
      </mark>,
    );
  });
  parts.push(text.slice(end));
  return parts;
}
