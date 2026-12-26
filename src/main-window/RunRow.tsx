import { useEffect, useState } from "react";
import { useApi } from "../api";
import { ago, elapsed, repoLabel, statusOf, streakLabel } from "../format";
import { Icon, StatusIcon } from "../Icon";
import type { RunView } from "../types";
import { Menu } from "./Menu";
import { useAction } from "./useAction";

interface Props {
  view: RunView;
  repos: string[];
  now: number;
  /** One repository is on screen, so its name is left out. */
  solo?: boolean;
  /** The tray popup: only the one urgent button. */
  compact?: boolean;
  onLogs?: (view: RunView) => void;
  /** In select mode the row has a tick box instead of its buttons. */
  select?: { checked: boolean; toggle: () => void };
}

const COPIED = "Copied. Check for private names or data before you paste.";

export function RunRow({ view, repos, now, solo, compact, onLogs, select }: Props) {
  const api = useApi();
  const { run } = view;
  const status = statusOf(run);
  const { busy, error, done, act } = useAction();
  const [confirming, setConfirming] = useState(false);
  const what = `${run.workflow} on ${run.repo} ${run.branch}`;
  const rerun = (all: boolean) => act(() => api.rerun(run.repo, run.id, all), "Re-run requested.");
  /** Said on the button itself, where the eye already is. */
  const [copying, setCopying] = useState<"" | "busy" | "done">("");
  useEffect(() => {
    if (copying !== "done") return;
    const timer = setTimeout(() => setCopying(""), 3000);
    return () => clearTimeout(timer);
  }, [copying]);
  const copy = (forAi: boolean) => act(async () => {
    setCopying("busy");
    try {
      await api.copyError(run.repo, run.id, forAi);
      setCopying("done");
    } catch (reason) {
      setCopying("");
      throw reason;
    }
  }, COPIED);
  /** Then there is no log to read or copy. */
  const refused = view.refused !== null;
  const streak = view.needsYou ? streakLabel(view.streak) : "";

  return (
    <li className={`row ${view.needsYou ? "failed" : ""} ${compact ? "compact" : ""} ${select ? "selecting" : ""}`} tabIndex={-1} data-run={`${run.id}-${run.attempt}`}>
      {select && <input type="checkbox" aria-label={`Select ${what}`} checked={select.checked} onChange={select.toggle} />}
      <StatusIcon status={status.kind} label={status.name} />
      <div className="what">
        <div className="ref" title={`${run.repo} ${run.branch}`}>
          {!solo && <span className="repo">{repoLabel(run.repo, repos)}</span>} <span className="br">{run.branch}</span>
        </div>
        <div className={refused && !compact ? "sub whole" : "sub"} title={view.refused || undefined}>
          {run.workflow}
          {view.slow && <> · <span className="slow">longer than usual</span></>}
          {view.failedStep && <> · failed at <span className="step">{view.failedStep}</span></>}
          {refused && ` · Did not start${view.refused && `: ${view.refused}`}`}
          {streak && ` · ${streak}`} · {run.actor} · {run.commitMessage}
        </div>
      </div>
      {!compact && <span className="time">{status.kind === "running" ? elapsed(run.startedAt, now) : ago(run.updatedAt, now)}</span>}
      {!select && <div className="act">
        {(status.kind === "failed" || view.needsYou) && (
          <span className="split">
            <button className="btn solid" data-a="rerun" disabled={busy} aria-label={`Re-run failed jobs for ${what}`} onClick={() => rerun(false)}>
              {compact ? "Re-run" : "Re-run failed jobs"}
            </button>
            {!compact && (
              <Menu label={`More re-run options for ${what}`} items={[{ title: "Re-run all jobs", run: () => rerun(true) }]}><Icon name="down" /></Menu>
            )}
            </span>
        )}
        {(status.kind !== "running" || view.needsYou) && !compact && !refused && (
          <button className="btn" data-a="logs" aria-label={`View logs for ${what}`} onClick={() => onLogs?.(view)}>Logs</button>
        )}
        {(status.kind === "failed" || view.needsYou) && !compact && !refused && (
          <Menu
            label={`Copy error for ${what}`}
            items={[
              { title: "Copy error", detail: "Just the failing step's error lines", run: () => copy(false) },
              { title: "Copy for AI", detail: "Error plus repo, branch, commit and a ready-made question", run: () => copy(true) },
            ]}
          >
            {copying === "busy" ? "Copying…" : copying === "done" ? <span className="copied">✓ Copied</span> : <>Copy error <Icon name="down" /></>}
          </Menu>
        )}
        {status.kind === "running" && !confirming && (
          <button
            className="btn icon" aria-label={`Tell me when ${what} is done`} aria-pressed={view.belled} aria-disabled={busy}
            title={view.belled ? "You will be told when it is done" : "Tell me when it is done"}
            onClick={() => { if (!busy) void act(() => api.ringWhenDone(run.repo, run.id, !view.belled)); }}
          ><Icon name="bell" /></button>
        )}
        {status.kind === "running" && !confirming && (
          <button className="btn stop" aria-label={`Cancel ${what}`} disabled={busy} onClick={() => setConfirming(true)}>Cancel run</button>
        )}
        {confirming && (
          <>
            <span className="ask">Cancel this run?</span>
            <button className="btn stop" onClick={() => { setConfirming(false); void act(() => api.cancel(run.repo, run.id)); }}>Yes, cancel</button>
            <button className="btn" autoFocus onClick={() => setConfirming(false)}>Keep running</button>
          </>
        )}
        {!compact && (
          <button className="btn icon" aria-label={`Open on GitHub: ${what}`} title="Open on GitHub" onClick={() => act(() => api.openUrl(run.url))}><Icon name="external" /></button>
        )}
        {view.needsYou && !compact && (
          <button className="btn icon" aria-label={`Dismiss ${what}`} title="Dismiss" onClick={() => act(() => api.dismiss(run.id, run.attempt))}><Icon name="close" /></button>
        )}
      </div>}
      {error && <p className="note err" role="alert">{error}</p>}
      {done && <p className="note ok" role="status">{done}</p>}
    </li>
  );
}
