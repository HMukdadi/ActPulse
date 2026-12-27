import { useCallback, useEffect, useRef, useState } from "react";
import { useApi } from "../api";
import { repoLabel, statusOf, type Status } from "../format";
import { useMonitor, useNow } from "../hooks";
import { Icon } from "../Icon";
import { WhatsNew } from "../WhatsNew";
import { Insights } from "./Insights";
import type { RunView, Snapshot } from "../types";
import { BulkBar } from "./BulkBar";
import { keyOf } from "./bulk";
import { LogView } from "./LogView";
import { Notices } from "./Notices";
import { PullList } from "./PullList";
import { useMerges } from "./useMerges";
import { RunList } from "./RunList";
import { RunWorkflow } from "./RunWorkflow";
import { troubled } from "./troubled";
import { Sidebar, type ViewChoice } from "./Sidebar";
import { useBulk } from "./useBulk";
import { useKeys } from "./useKeys";
import { usePulls } from "./usePulls";

type Filter = "all" | Exclude<Status, "other">;
const filters: { id: Filter; name: string }[] = [
  { id: "all", name: "All" }, { id: "failed", name: "Failed" }, { id: "running", name: "Running" }, { id: "passed", name: "Passed" },
];
const matches = (view: RunView, filter: Filter) => filter === "all" || statusOf(view.run).kind === filter;

interface Props {
  onSettings?: () => void;
  onAddRepos?: () => void;
  onSignInAgain?: (accountId: string) => void;
  /** A clicked notification asks for this screen. */
  onAsked?: () => void;
  /** False while another screen covers this one. */
  active?: boolean;
}

export function MainWindow({ onSettings, onAddRepos, onSignInAgain, onAsked, active = true }: Props) {
  const api = useApi();
  const { snapshot, watched } = useMonitor();
  const now = useNow();
  const { pulls, error: pullsError, reload } = usePulls(active, watched);
  const merging = useMerges(reload);
  const [choice, setChoice] = useState<ViewChoice>({ kind: "needs" });
  const [filter, setFilter] = useState<Filter>("all");
  const [sidebar, setSidebar] = useState(true);
  const [logs, setLogs] = useState<RunView | null>(null);
  /** The ticked runs; null outside select mode. */
  const [picked, setPicked] = useState<Set<string> | null>(null);
  /** The repository whose "Run workflow" form is open. */
  const [starting, setStarting] = useState<string | null>(null);
  const [refreshed, setRefreshed] = useState(0);
  const [note, setNote] = useState("");
  /** The run a notification asked for, until its row is there to focus. */
  const [opened, setOpened] = useState<number | null>(null);
  const list = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);
  /** Set when the repository search should take focus, once the list is on screen. */
  const [finding, setFinding] = useState(false);
  useKeys(
    list,
    useCallback(() => { setSidebar(true); setFinding(true); }, []),
    useCallback(() => { setLogs(null); setPicked(null); setStarting(null); }, []),
    active,
  );
  useEffect(() => {
    if (finding && search.current) { search.current.focus(); setFinding(false); }
  }, [finding, sidebar]);

  const pick = (next: ViewChoice) => { setChoice(next); setFilter("all"); setLogs(null); setPicked(null); setStarting(null); setNote(""); setOpened(null); bulk.clear(); merging.clear(); };

  // Shows what a clicked notification asked for, also when that was before this screen was ready.
  useEffect(() => {
    let stopped = false;
    let unlisten = () => {};
    const take = async () => {
      const view = await api.takeView();
      if (!view) return;
      onAsked?.();
      pick({ kind: view.kind === "run" ? "all" : view.kind });
      if (view.kind === "run") {
        setOpened(view.run[0]);
        setNote(view.problem ?? "");
      } else {
        // Already open, it would keep what is older than the notification.
        if (view.kind === "insights") setRefreshed((n) => n + 1);
        else reload();
      }
    };
    void api.onViewAsked(() => void take())
      .then((stop) => { if (stopped) stop(); else { unlisten = stop; void take(); } });
    return () => { stopped = true; unlisten(); };
  }, [api]);
  useEffect(() => {
    // A hidden row cannot take the focus, so wait until this screen shows.
    const row = active && opened !== null && list.current?.querySelector<HTMLElement>(`li[data-run^="${opened}-"]`);
    if (row) { row.focus(); setOpened(null); }
    else if (active && opened !== null && snapshot && answered(snapshot) && !snapshot.runs.some((v) => v.run.id === opened)) {
      // The reason a re-run was refused says more.
      setNote((said) => said || GONE);
      setOpened(null);
    }
  });

  const runs = snapshot?.runs ?? [];
  const inView = runs.filter((v) =>
    choice.kind === "needs" ? v.needsYou
    : choice.kind === "running" ? statusOf(v.run).kind === "running"
    : choice.kind === "repo" ? v.run.repo === choice.repo : true);
  /** These views have no run filter. */
  const filtered = choice.kind === "needs" || choice.kind === "running" || choice.kind === "pulls" || choice.kind === "insights";
  /** Pull requests and Insights are pages of their own: nothing about runs applies to them. */
  const onPulls = choice.kind === "pulls";
  const onInsights = choice.kind === "insights";
  const onRuns = !onPulls && !onInsights;
  const shown = filtered ? inView : inView.filter((v) => matches(v, filter));
  const title = choice.kind === "needs" ? "Needs you" : choice.kind === "all" ? "All activity" : choice.kind === "running" ? "Running now" : choice.kind === "pulls" ? "Pull requests" : choice.kind === "insights" ? "Insights" : repoLabel(choice.repo, watched);

  // Only drops ticks: it never turns select mode back on.
  const bulk = useBulk(runs, (accepted) => setPicked((all) => all && new Set([...all].filter((key) => !accepted.has(key)))));
  const selected = picked ? shown.filter((v) => picked.has(keyOf(v))) : [];
  const toggle = (key: string) => setPicked((all) => {
    const next = new Set(all);
    if (!next.delete(key)) next.add(key);
    return next;
  });

  return (
    <div className="body">
      {sidebar && <Sidebar runs={runs} repos={watched} accounts={snapshot?.accounts ?? []} owners={snapshot?.owners ?? {}} current={choice} searchRef={search} onPick={pick} onSettings={onSettings} onAddRepos={onAddRepos} pausedUntil={snapshot?.pausedUntil ?? null} pullCount={pulls?.rows.length ?? 0} />}
      <main className="pane">
        <header className="head">
          <button className="btn icon" aria-label={sidebar ? "Hide repository list" : "Show repository list"} aria-expanded={sidebar} onClick={() => setSidebar(!sidebar)}><Icon name="menu" /></button>
          <h1>{title}</h1>
          {!filtered && (
            <div className="chips" role="group" aria-label="Filter runs">
              {filters.map((f) => (
                <button className="chip" key={f.id} aria-pressed={filter === f.id} onClick={() => setFilter(f.id)}>
                  {f.name} <b>{inView.filter((v) => matches(v, f.id)).length}</b>
                </button>
              ))}
            </div>
          )}
          <span className="sp" />
          <span className="sync">
            {snapshot ? `Updated ${Math.max(0, Math.round((now - Date.parse(snapshot.updatedAt)) / 1000))}s ago` : "Checking GitHub…"}
          </span>
          {choice.kind === "repo" && !logs && !starting && (
            <button className="btn" onClick={() => { setNote(""); setStarting(choice.repo); }}>Run workflow</button>
          )}
          {onRuns && !logs && !starting && (
            <button className="btn" onClick={() => setPicked(picked ? null : new Set())}>{picked ? "Done" : "Select"}</button>
          )}
          <button className="btn" onClick={() => { void api.refresh(); reload(); setRefreshed((n) => n + 1); }}>Refresh</button>
          {/* The side bar carries it; this stands in while the bar is hidden. */}
          {!sidebar && onSettings && <button className="btn" onClick={onSettings}>Settings</button>}
        </header>
        {note && <p className="banner" role="status">{note}</p>}
        {merging.merged && <p className="banner" role="status">{merging.merged}</p>}
        {Object.entries(merging.refused).map(([key, why]) => <p className="banner" role="alert" key={key}>{why}</p>)}
        {bulk.result && <p className="banner" role="status">{bulk.result}</p>}
        {starting ? (
          <RunWorkflow key={starting} repo={starting} onClose={() => setStarting(null)} onStarted={setNote} />
        ) : logs ? (
          <LogView view={logs} onClose={() => setLogs(null)} />
        ) : (
          <div className="list" ref={list}>
            <WhatsNew />
            {snapshot && <Notices snapshot={snapshot} onSignInAgain={onSignInAgain} />}
            {onPulls ? <PullList pulls={pulls} error={pullsError} snapshot={snapshot} watched={watched} now={now} merges={merging.merges} onChange={reload} />
            : onInsights ? <Insights active={active} watched={watched} now={now} asked={refreshed} />
            : <>
            {picked && <BulkBar selected={selected} sending={bulk.sending} onSend={(action, targets) => void bulk.send(action, targets)} />}
            <RunList runs={shown} repos={watched} now={now} solo={choice.kind === "repo"} onLogs={setLogs} title={title} selection={picked ? { picked, toggle } : undefined} />
            {snapshot && shown.length === 0 && <Empty choice={choice} none={inView.length === 0} name={title} blind={troubled(snapshot) !== "none" || snapshot.repoErrors.some((e) => choice.kind !== "repo" || e.repo === choice.repo)} />}
            </>}
          </div>
        )}
        <footer className="keys">
          {onRuns && <><kbd>↑</kbd><kbd>↓</kbd> move <kbd>R</kbd> re-run failed <kbd>L</kbd> logs </>}<kbd>/</kbd> find repository
        </footer>
      </main>
    </div>
  );
}

const GONE = "That run is no longer in the list. You can still find it on GitHub.";

/** Every watched repository has been read, so a run that is missing is not just late. */
const answered = (snapshot: Snapshot) =>
  snapshot.connection.kind === "ok" && snapshot.repoErrors.length === 0 && troubled(snapshot) === "none";

function Empty({ choice, none, name, blind }: { choice: ViewChoice; none: boolean; name: string; blind: boolean }) {
  const [head, detail] =
    blind && none ? ["Some repositories are not being checked", "See the note above."]
    : choice.kind === "running" ? ["Nothing is running", "Runs appear here while they are queued or in progress."]
    : choice.kind === "needs" ? ["Nothing needs you", "Every run in your repositories is passing or still running."]
    : none && choice.kind === "repo" ? [`No runs yet in ${name}`, "Runs appear here the next time a workflow starts."]
    : none ? ["No runs yet", "Runs appear here the next time a workflow starts."]
    : ["No runs match this filter", "Choose All to see every run."];
  return <div className="empty"><strong>{head}</strong><span>{detail}</span></div>;
}
