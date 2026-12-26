import { useState, type RefObject } from "react";
import { repoLabel, statusOf } from "../format";
import { StatusIcon } from "../Icon";
import { PauseControl } from "./PauseControl";
import type { RunView, Snapshot } from "../types";

export type ViewChoice = { kind: "needs" } | { kind: "all" } | { kind: "running" } | { kind: "pulls" } | { kind: "insights" } | { kind: "repo"; repo: string };

interface Props {
  runs: RunView[];
  repos: string[];
  accounts: Snapshot["accounts"];
  owners: Snapshot["owners"];
  current: ViewChoice;
  searchRef: RefObject<HTMLInputElement | null>;
  onPick: (choice: ViewChoice) => void;
  onSettings?: () => void;
  onAddRepos?: () => void;
  pausedUntil: string | null;
  /** Open pull requests; none until first read. */
  pullCount: number;
}

export function Sidebar({ runs, repos, accounts, owners, current, searchRef, onPick, onSettings, onAddRepos, pausedUntil, pullCount }: Props) {
  const [query, setQuery] = useState("");
  const needs = runs.filter((v) => v.needsYou);
  const shown = repos.filter((repo) => repo.toLowerCase().includes(query.toLowerCase()));

  // With one account there is nothing to tell apart.
  const groups = accounts.length > 1
    ? [
        ...accounts.map((a) => ({ name: a.name, repos: shown.filter((repo) => owners[repo] === a.id) })),
        { name: "No account", repos: shown.filter((repo) => !accounts.some((a) => a.id === owners[repo])) },
      ].filter((group) => group.repos.length > 0)
    : [{ name: "", repos: shown }];

  const row = (repo: string) => (
    <button className="nav" key={repo} title={repo} aria-current={current.kind === "repo" && current.repo === repo} onClick={() => onPick({ kind: "repo", repo })}>
      <span className="nm">{repoLabel(repo, repos)}</span>
      <Count status="failed" value={needs.filter((v) => v.run.repo === repo).length} />
      <Count status="running" value={runs.filter((v) => v.run.repo === repo && statusOf(v.run).kind === "running").length} />
    </button>
  );

  return (
    <nav className="side" aria-label="Repositories">
      <input ref={searchRef} className="search" type="search" placeholder="Find a repository" aria-label="Find a repository" value={query} onChange={(e) => setQuery(e.target.value)} />
      <button className="nav top" aria-current={current.kind === "needs"} onClick={() => onPick({ kind: "needs" })}>
        <span className="nm">Needs you</span>
        <Count status="failed" value={needs.length} />
      </button>
      <button className="nav top" aria-current={current.kind === "all"} onClick={() => onPick({ kind: "all" })}>
        <span className="nm">All activity</span>
      </button>
      <button className="nav top" aria-current={current.kind === "running"} onClick={() => onPick({ kind: "running" })}>
        <span className="nm">Running now</span>
        <Count status="running" value={runs.filter((v) => statusOf(v.run).kind === "running").length} />
      </button>
      <button className="nav top" aria-current={current.kind === "pulls"} onClick={() => onPick({ kind: "pulls" })}>
        <span className="nm">Pull requests</span>
        {pullCount > 0 && <span className="ct">{pullCount}</span>}
      </button>
      <button className="nav top" aria-current={current.kind === "insights"} onClick={() => onPick({ kind: "insights" })}>
        <span className="nm">Insights</span>
      </button>
      <h2>Repositories</h2>
      {groups.map((group) => (
        <div key={group.name}>
          {group.name && <h3>{group.name}</h3>}
          {group.repos.map(row)}
        </div>
      ))}
      {onAddRepos && <button className="nav add" onClick={onAddRepos}>Add repositories</button>}
      <div className="foot">
        <PauseControl until={pausedUntil} />
        {onSettings && <button className="nav" onClick={onSettings}>Settings</button>}
      </div>
    </nav>
  );
}

function Count({ status, value }: { status: "failed" | "running"; value: number }) {
  if (value === 0) return null;
  return (
    <span className={`ct ${status}`}>
      <StatusIcon status={status} />
      {value}
      <span className="sr"> {status}</span>
    </span>
  );
}
