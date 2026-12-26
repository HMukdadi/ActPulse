import { useEffect, useState } from "react";
import { useApi } from "../api";
import { useMonitor } from "../hooks";
import { useAction } from "../main-window/useAction";
import type { Account, Preferences } from "../types";
import { About } from "./About";
import { Accounts } from "./Accounts";
import { Allowance } from "./Allowance";
import { RepoName } from "./RepoName";
import { Screen } from "./Screen";
import { Switch } from "./Switch";

const DEFAULT_QUIET = { start: "22:00", end: "07:00" };
const THEMES: { id: Preferences["theme"]; name: string }[] = [
  { id: "system", name: "System default" }, { id: "light", name: "Light" }, { id: "dark", name: "Dark" },
];

const flip = <T,>(list: T[], item: T) => (list.includes(item) ? list.filter((x) => x !== item) : [...list, item]);

interface Props {
  onClose: () => void;
  onChooseRepos: () => void;
  onAddAccount: () => void;
  onSignInAgain: (account: Account) => void;
}

export function Settings({ onClose, onChooseRepos, onAddAccount, onSignInAgain }: Props) {
  const api = useApi();
  const { snapshot } = useMonitor();
  const [prefs, setPrefs] = useState<Preferences | null>(null);
  const { busy, error, act } = useAction();

  useEffect(() => {
    void api.getSettings().then(setPrefs);
  }, [api]);

  if (!prefs) return <Screen title="Settings" onBack={onClose}><p className="hint">Loading settings…</p></Screen>;

  const workflows = [...new Map((snapshot?.runs ?? []).map((v) => [v.run.workflowId, v.run])).values()];
  // From the latest value, so a change made after a wait does not undo one made during it.
  const change = (next: Partial<Preferences>) => setPrefs((latest) => latest && { ...latest, ...next });
  const muteRepo = (repo: string) => change({ mutes: { ...prefs.mutes, repos: flip(prefs.mutes.repos, repo) } });
  const muteWorkflow = (id: number) => change({ mutes: { ...prefs.mutes, workflows: flip(prefs.mutes.workflows, id) } });
  const time = (part: "start" | "end", label: string) => (
    <label className="item">
      <span className="what">{label}</span>
      <input type="time" value={prefs.quiet![part].slice(0, 5)} onChange={(e) => change({ quiet: { ...prefs.quiet!, [part]: e.target.value } })} />
    </label>
  );
  const count = prefs.watched.length;

  return (
    <Screen
      title="Settings"
      onBack={onClose}
      action={<button className="btn solid" disabled={busy} onClick={() => act(async () => { await api.saveSettings(prefs); onClose(); })}>Save</button>}
    >
      {error && <p className="note err" role="alert">{error}</p>}

      <Accounts
        problems={snapshot?.accounts ?? []}
        watched={prefs.watched}
        owners={prefs.owners}
        onAdd={onAddAccount}
        onAgain={onSignInAgain}
        onRemoved={async () => {
          // Only what a removal changes, so unsaved edits stay.
          const { watched, owners } = await api.getSettings();
          change({ watched, owners });
        }}
      />

      <section>
        <h2>Repositories</h2>
        <div className="card">
          <div className="item">
            <span className="what">
              <b>Watching {count} {count === 1 ? "repository" : "repositories"}</b>
              <span>{prefs.watched.map((repo) => repo.split("/")[1]).join(", ")}</span>
            </span>
            <button className="btn" onClick={onChooseRepos}>Choose</button>
          </div>
        </div>
      </section>

      {count > 0 && (
        <section>
          <h2>Notify me about</h2>
          <div className="card">
            {prefs.watched.map((repo) => {
              const repoOn = !prefs.mutes.repos.includes(repo);
              return (
                <div className="group" key={repo}>
                  <label className="item">
                    <RepoName repo={repo} />
                    <Switch label={`Notify me about ${repo}`} on={repoOn} onChange={() => muteRepo(repo)} />
                  </label>
                  {workflows.filter((run) => run.repo === repo).map((run) => (
                    <label className="item child" key={run.workflowId}>
                      <span className="what">{run.workflow}</span>
                      <Switch label={`Notify me about ${run.workflow} in ${repo}`} on={!prefs.mutes.workflows.includes(run.workflowId)} disabled={!repoOn} onChange={() => muteWorkflow(run.workflowId)} />
                    </label>
                  ))}
                </div>
              );
            })}
          </div>
        </section>
      )}

      <section>
        <h2>Quiet hours</h2>
        <div className="card">
          <label className="item">
            <span className="what"><b>Pause notifications at night</b><span>Failures still appear in the app.</span></span>
            <Switch label="Pause notifications at night" on={prefs.quiet !== null} onChange={(on) => change({ quiet: on ? DEFAULT_QUIET : null })} />
          </label>
          {prefs.quiet && <>{time("start", "From")}{time("end", "To")}</>}
        </div>
      </section>

      <Allowance dollars={prefs.includedDollars} onChange={(includedDollars) => change({ includedDollars })} />

      <section>
        <h2>Appearance</h2>
        <div className="card">
          <div className="item" role="radiogroup" aria-label="Theme">
            <span className="what"><b>Theme</b><span>System default follows Windows.</span></span>
            <span className="seg">
              {THEMES.map((theme) => (
                <label key={theme.id}>
                  <input type="radio" name="theme" checked={prefs.theme === theme.id} onChange={() => change({ theme: theme.id })} />
                  {theme.name}
                </label>
              ))}
            </span>
          </div>
        </div>
      </section>

      <section>
        <h2>This PC</h2>
        <div className="card">
          <label className="item">
            <span className="what"><b>Start with Windows</b><span>Opens quietly in the tray.</span></span>
            <Switch label="Start with Windows" on={prefs.autostart} onChange={(autostart) => change({ autostart })} />
          </label>
        </div>
      </section>

      <About />
    </Screen>
  );
}
