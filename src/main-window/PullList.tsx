import { useApi } from "../api";
import { ago, repoLabel } from "../format";
import { Icon, StatusIcon } from "../Icon";
import type { PullRow, Pulls, Snapshot } from "../types";
import { checksOf, type Checks } from "./checks";
import { useAction } from "./useAction";

const checks = {
  passed: ["Checks passed", "passed"], failed: ["Checks failed", "failed"],
  running: ["Checks running", "running"], none: ["No checks", "other"],
  ready: ["Ready to merge", "passed"],
  unread: ["Checks not read yet", "other"],
} as const;
const reviews = { approved: "Approved", changesRequested: "Changes requested", notReviewed: "Not reviewed" };

interface Props {
  pulls: Pulls | null;
  error: string | null;
  snapshot: Snapshot | null;
  watched: string[];
  now: number;
}

export function PullList({ pulls, error, snapshot, watched, now }: Props) {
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
        {pulls?.rows.map((row) => <Row key={`${row.repo}#${row.number}`} row={row} state={checksFor(row)} label={repoLabel(row.repo, watched)} now={now} />)}
      </ul>
      {!pulls && !error && <div className="empty"><strong>Reading pull requests…</strong></div>}
      {pulls && pulls.rows.length === 0 && pulls.failed.length === 0 && (
        <div className="empty"><strong>No open pull requests</strong><span>They appear here when someone opens one.</span></div>
      )}
    </>
  );
}

function Row({ row, state, label, now }: { row: PullRow; state: Checks | "unread"; label: string; now: number }) {
  const api = useApi();
  const { busy, error, act } = useAction();
  // The runs and the review on screen may be newer than the last look.
  const ready = row.ready && !row.draft && row.review !== "changesRequested" && state !== "failed" && state !== "running";
  const [check, kind] = ready ? checks.ready : checks[state];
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
      <button className="btn icon" disabled={busy} aria-label={`Open pull request ${row.number} on GitHub`} title="Open on GitHub" onClick={() => act(() => api.openUrl(row.url))}><Icon name="external" /></button>
      {error && <p className="note err" role="alert">{error}</p>}
    </li>
  );
}
