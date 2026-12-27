import { useState } from "react";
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
}

export function PullList({ pulls, error, snapshot, watched, now, merges }: Props) {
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
        {pulls?.rows.map((row) => <Row key={mergeKey(row)} row={row} state={checksFor(row)} label={repoLabel(row.repo, watched)} now={now} merges={merges} />)}
      </ul>
      {!pulls && !error && <div className="empty"><strong>Reading pull requests…</strong></div>}
      {pulls && pulls.rows.length === 0 && pulls.failed.length === 0 && (
        <div className="empty"><strong>No open pull requests</strong><span>They appear here when someone opens one.</span></div>
      )}
    </>
  );
}

const ways: Record<MergeWay, string> = { squash: "as one commit", merge: "with a merge commit", rebase: "by adding its commits" };

function Row({ row, state, label, now, merges }: { row: PullRow; state: Checks | "unread"; label: string; now: number; merges: Merges }) {
  const api = useApi();
  const { busy, error, act } = useAction();
  /** The way it would be merged, while the question shows. */
  const [asking, setAsking] = useState<MergeWay | null>(null);
  const merge = merges.of(row);
  // The runs and the review on screen may be newer than the last look.
  const ready = row.ready && !row.draft && row.review !== "changesRequested" && state !== "failed" && state !== "running";
  const [check, kind] = merge === "done" ? checks.merged : ready ? checks.ready : checks[state];
  return (
    <li className={`row compact${state === "failed" ? " failed" : ""}`}>
      <StatusIcon status={kind} label={check} />
      <div className="what">
        <div className="ref" title={`${row.repo} #${row.number} ${row.title}`}>
          <span className="repo">{label}</span> <span className="br">#{row.number}</span> <span className="name">{row.title}</span>
        </div>
        <div className="sub">
          {check} · {reviews[row.review]}{row.draft && " · Draft"} · {row.author} · {ago(row.updatedAt, now)}
        </div>
      </div>
      <div className="act">
        {ready && merge !== "done" && !asking && (
          <button className="btn solid" disabled={busy || merge === "sending"} aria-label={`Merge pull request ${row.number}`} onClick={() => act(async () => setAsking(await api.mergeWay(row.repo)))}>
            {merge === "sending" ? "Merging…" : "Merge"}
          </button>
        )}
        <button className="btn icon" disabled={busy} aria-label={`Open pull request ${row.number} on GitHub`} title="Open on GitHub" onClick={() => act(() => api.openUrl(row.url))}><Icon name="external" /></button>
      </div>
      {ready && asking && (
        <div className="confirm">
          <span className="ask">Merge into <b>{row.base}</b> {ways[asking]}? This can start a deployment.</span>
          <button className="btn solid" onClick={() => { setAsking(null); merges.send(row, label, asking); }}>Yes, merge</button>
          <button className="btn" autoFocus onClick={() => setAsking(null)}>Not now</button>
        </div>
      )}
      {error && <p className="note err" role="alert">{error}</p>}
    </li>
  );
}
