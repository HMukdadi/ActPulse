import { useRef, useState } from "react";
import { useApi } from "../api";
import { ago, repoLabel } from "../format";
import { Icon, StatusIcon } from "../Icon";
import type { MergeWay, PullRow, Pulls, Snapshot } from "../types";
import { checksOf, type Checks } from "./checks";
import { useAction } from "./useAction";
import { mergeKey, type Merges } from "./useMerges";

const checks = {
  passed: ["Checks passed", "passed"], failed: ["Checks failed", "failed"],
  running: ["Checks running", "running"], none: ["No checks", "other"],
  ready: ["Ready to merge", "passed"], merged: ["Merged", "passed"],
  unread: ["Checks not read yet", "other"],
} as const;
const reviews = { approved: "Approved", changesRequested: "Changes requested", notReviewed: "Not reviewed" };

interface Props {
  pulls: Pulls | null;
  error: string | null;
  snapshot: Snapshot | null;
  watched: string[];
  now: number;
  merges: Merges;
  /** What the list says of a row may no longer hold. */
  onChange: () => void;
}

export function PullList({ pulls, error, snapshot, watched, now, merges, onChange }: Props) {
  /** The account reading a repository, to say whose token was refused. */
  const reader = (repo: string) => snapshot?.accounts.find((a) => a.id === snapshot.owners[repo])?.name;
  const runs = snapshot?.runs.map((v) => v.run) ?? [];
  /** "No checks" is only claimed for a repository whose runs have been read. */
  const checksFor = (row: PullRow) => {
    const found = checksOf(row.headSha, runs.filter((r) => r.repo === row.repo));
    const unread = !snapshot || snapshot.repoErrors.some((e) => e.repo === row.repo);
    return found === "none" && unread ? "unread" : found;
  };
  return (
    <>
      {error && <p className="banner" role="alert">Could not refresh: {error}</p>}
      {pulls?.failed.map(({ repo, reason }) => (
        <p className="banner" role="alert" key={repo}>{repo}{reader(repo) && ` (${reader(repo)})`}: {reason}</p>
      ))}
      <ul>
        {/* A question or an answer about one commit and branch says nothing about another. */}
        {pulls?.rows.map((row) => <Row key={mergeKey(row)} row={row} state={checksFor(row)} label={repoLabel(row.repo, watched)} now={now} merges={merges} onChange={onChange} />)}
      </ul>
      {!pulls && !error && <div className="empty"><strong>Reading pull requests…</strong></div>}
      {pulls && pulls.rows.length === 0 && pulls.failed.length === 0 && (
        <div className="empty"><strong>No open pull requests</strong><span>They appear here when someone opens one.</span></div>
      )}
    </>
  );
}

const ways: Record<MergeWay, string> = { squash: "as one commit", merge: "with a merge commit", rebase: "by adding its commits" };

interface RowProps {
  row: PullRow;
  state: Checks | "unread";
  label: string;
  now: number;
  merges: Merges;
  onChange: () => void;
}

function Row({ row, state, label, now, merges, onChange }: RowProps) {
  const api = useApi();
  const { busy, error, act } = useAction();
  /** What the question is about, while it shows. */
  const [asking, setAsking] = useState<{ way: MergeWay; later: boolean } | null>(null);
  /** What was just agreed or cancelled, until the list has been read again. */
  const [agreed, setAgreed] = useState<{ row: PullRow; waiting: boolean } | null>(null);
  const waiting = agreed?.row === row ? agreed.waiting : row.waiting;
  const merge = merges.of(row);
  // The runs and the review on screen may be newer than the last look.
  const open = !row.draft && row.review !== "changesRequested" && !waiting && merge !== "done";
  const ready = row.ready && open && state !== "failed" && state !== "running";
  const canWait = open && !merge && state === "running";
  // The question is about what was shown, so it does not come back by itself.
  if (asking && !(asking.later ? canWait : ready)) setAsking(null);
  const [check, kind] = merge === "done" ? checks.merged : ready ? checks.ready : checks[state];
  const ask = (later: boolean) => act(async () => setAsking({ way: await api.mergeWay(row.repo), later }));
  /** Set at once, so that a double click agrees once. */
  const agreeing = useRef(false);
  const wait = (way: MergeWay) => act(async () => {
    if (agreeing.current) return;
    agreeing.current = true;
    try {
      await api.mergeLater({ repo: row.repo, number: row.number, sha: row.headSha, base: row.base }, way);
    } finally {
      agreeing.current = false;
    }
    setAgreed({ row, waiting: true });
    onChange();
  });
  const cancel = () => act(async () => {
    // Also when it fails: it may be cancelled only until a restart.
    const cancelled = await api.cancelMerge(row.repo, row.number).finally(() => {
      setAgreed({ row, waiting: false });
      onChange();
    });
    if (!cancelled) throw "Too late to cancel. See the notification.";
  });
  const yes = ({ way, later }: { way: MergeWay; later: boolean }) => {
    setAsking(null);
    if (later) void wait(way);
    else merges.send(row, label, way);
  };
  return (
    <li className={`row compact${state === "failed" ? " failed" : ""}`}>
      <StatusIcon status={kind} label={check} />
      <div className="what">
        <div className="ref" title={`${row.repo} #${row.number} ${row.title}`}>
          <span className="repo">{label}</span> <span className="br">#{row.number}</span> <span className="name">{row.title}</span>
        </div>
        <div className="sub">
          {waiting && "Will merge when ready · "}{check} · {reviews[row.review]}{row.draft && " · Draft"} · {row.author} · {ago(row.updatedAt, now)}
        </div>
      </div>
      <div className="act">
        {canWait && !asking && (
          <button className="btn" disabled={busy} aria-label={`Merge pull request ${row.number} when ready`} onClick={() => ask(true)}>Merge when ready</button>
        )}
        {waiting && <button className="btn" disabled={busy} aria-label={`Cancel merging pull request ${row.number}`} onClick={cancel}>Cancel</button>}
        {ready && !asking && (
          <button className="btn solid" disabled={busy || merge === "sending"} aria-label={`Merge pull request ${row.number}`} onClick={() => ask(false)}>
            {merge === "sending" ? "Merging…" : "Merge"}
          </button>
        )}
        <button className="btn icon" disabled={busy} aria-label={`Open pull request ${row.number} on GitHub`} title="Open on GitHub" onClick={() => act(() => api.openUrl(row.url))}><Icon name="external" /></button>
      </div>
      {asking && (
        <div className="confirm">
          <span className="ask">Merge into <b>{row.base}</b> {ways[asking.way]}{asking.later && " when its checks pass"}? This can start a deployment.</span>
          <button className="btn solid" onClick={() => yes(asking)}>{asking.later ? "Yes, when ready" : "Yes, merge"}</button>
          <button className="btn" autoFocus onClick={() => setAsking(null)}>Not now</button>
        </div>
      )}
      {error && <p className="note err" role="alert">{error}</p>}
    </li>
  );
}
