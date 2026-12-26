import { useApi } from "../api";
import { statusOf } from "../format";
import { useMonitor, useNow } from "../hooks";
import { AccountNotices } from "../main-window/AccountNotices";
import { RunRow } from "../main-window/RunRow";
import { troubled } from "../main-window/troubled";

/** The quick view from the tray icon: what needs you, then what is running. */
export function TrayPopup() {
  const api = useApi();
  const { snapshot, watched } = useMonitor();
  const now = useNow();
  const runs = snapshot?.runs ?? [];
  const sections = [
    { title: "Needs you", runs: runs.filter((v) => v.needsYou) },
    { title: "In progress", runs: runs.filter((v) => !v.needsYou && statusOf(v.run).kind === "running") },
  ].filter((s) => s.runs.length > 0);

  const blind = snapshot ? troubled(snapshot) : "none";
  const unchecked = (snapshot?.repoErrors.length ?? 0) > 0;
  const watching = snapshot?.connection.kind === "ok" && blind !== "all" && !(unchecked && runs.length === 0);

  return (
    <div className="tray">
      <div className="list">
        {snapshot?.connection.kind === "signedOut" && <p className="empty">Not signed in. Open the window to sign in.</p>}
        {snapshot?.connection.kind === "noRepos" && <p className="empty">No repositories chosen. Open the window to choose.</p>}
        {snapshot?.connection.kind === "offline" && <p className="banner">Offline. Showing the last results.</p>}
        {snapshot && <AccountNotices accounts={snapshot.accounts} />}
        {watching && blind === "none" && !unchecked && sections.length === 0 && <p className="empty">Nothing needs you.</p>}
        {snapshot?.connection.kind === "ok" && unchecked && sections.length === 0 && <p className="empty">Some repositories are not being checked. Open the window to see why.</p>}
        {sections.map((section) => (
          <section className="sec" key={section.title}>
            <h2>{section.title}<span>{section.runs.length}</span></h2>
            <ul>
              {section.runs.map((view) => (
                <RunRow key={`${view.run.id}-${view.run.attempt}`} view={view} repos={watched} now={now} compact />
              ))}
            </ul>
          </section>
        ))}
      </div>
      <footer className="keys">
        <span>{!snapshot ? "Checking GitHub…" : watching ? "Watching GitHub" : "Not watching"}</span>
        <span className="sp" />
        <button className="btn" onClick={() => void api.showMain()}>Open window</button>
      </footer>
    </div>
  );
}
