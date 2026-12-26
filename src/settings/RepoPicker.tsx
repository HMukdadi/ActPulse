import { useEffect, useState } from "react";
import { useApi } from "../api";
import { useAction } from "../main-window/useAction";
import type { Account, Listing, Preferences } from "../types";
import { RepoName } from "./RepoName";
import { Screen } from "./Screen";

interface Props {
  onDone: () => void;
  onBack?: () => void;
  onAccounts: () => void;
}

export function RepoPicker({ onDone, onBack, onAccounts }: Props) {
  const api = useApi();
  const [listing, setListing] = useState<Listing | null>(null);
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [settings, setSettings] = useState<Preferences | null>(null);
  const [chosen, setChosen] = useState<string[]>([]);
  /** The account the user picked for a repository that several see. */
  const [picks, setPicks] = useState<Record<string, string>>({});
  const [query, setQuery] = useState("");
  const { busy, error, act } = useAction();

  const load = () =>
    act(async () => {
      const current = await api.getSettings();
      setSettings(current);
      setChosen(current.watched);
      setPicks(current.owners);
      setAccounts(await api.listAccounts());
      setListing(await api.listRepos());
    });

  useEffect(() => {
    void load();
    // Load once when the screen opens.
  }, [api]);

  const toggle = (repo: string) =>
    setChosen((list) => (list.includes(repo) ? list.filter((r) => r !== repo) : [...list, repo]));
  const listed = new Map((listing?.repos ?? []).map((r) => [r.name, r]));
  /** The account to read a repo with: the picked one, unless it is gone or answered without it. */
  const owner = (repo: string): string | undefined => {
    const picked = picks[repo];
    const account = accounts.find((a) => a.id === picked);
    const usable = account && (listing?.failed.some((f) => f.account === account.name) || (listed.get(repo)?.accounts.includes(account.id) ?? true));
    return usable ? picked : listed.get(repo)?.default ?? picked;
  };
  // Watched repositories stay listed even if GitHub no longer returns them, so they can be removed.
  const all = [...new Set([...chosen, ...listed.keys()])].sort();
  const shown = all.filter((r) => r.toLowerCase().includes(query.toLowerCase()));
  const grouped = accounts.length > 1;
  const groups = grouped
    ? [
        ...accounts.map((a) => ({ name: a.name, repos: shown.filter((r) => owner(r) === a.id) })),
        { name: "No account", repos: shown.filter((r) => !accounts.some((a) => a.id === owner(r))) },
      ].filter((g) => g.repos.length > 0)
    : [{ name: "", repos: shown }];

  async function save() {
    if (!settings) return;
    await act(async () => {
      const owners = Object.fromEntries(chosen.flatMap((repo) => {
        const id = owner(repo);
        return id ? [[repo, id]] : [];
      }));
      await api.saveSettings({ ...settings, watched: chosen, owners });
      onDone();
    });
  }

  const row = (repo: string) => {
    const seenBy = listed.get(repo)?.accounts ?? [];
    const choices = accounts.filter((a) => seenBy.includes(a.id) || a.id === owner(repo));
    return (
      <label className="item" key={repo}>
        <input type="checkbox" aria-label={repo} checked={chosen.includes(repo)} onChange={() => toggle(repo)} />
        <RepoName repo={repo} />
        {seenBy.length > 0 && choices.length > 1 && (
          <select aria-label={`Account for ${repo}`} value={owner(repo)} onChange={(e) => setPicks({ ...picks, [repo]: e.target.value })}>
            {choices.map((a) => <option key={a.id} value={a.id}>{a.name}</option>)}
          </select>
        )}
      </label>
    );
  };

  return (
    <Screen
      title="Choose repositories"
      onBack={onBack}
      action={
        <button className="btn solid" disabled={busy || !settings || chosen.length === 0} onClick={save}>
          Save
        </button>
      }
    >
      {error && <p className="note err" role="alert">{error}</p>}
      {listing?.failed.map((f) => <p className="note err" key={f.account}>{f.account}: {f.message}</p>)}
      <input className="search" type="search" aria-label="Search your repositories" placeholder="Search your repositories" value={query} onChange={(e) => setQuery(e.target.value)} />
      <section>
        <div className="tools">
          <h2>{chosen.length} of {all.length} selected</h2>
          <button className="link" onClick={() => setChosen([...new Set([...chosen, ...shown])])}>Select all</button>
          <button className="link" onClick={() => setChosen(chosen.filter((r) => !shown.includes(r)))}>Clear</button>
          <button className="link" disabled={busy} onClick={() => void load()}>Refresh list</button>
        </div>
        {listing === null && !error && <p className="hint">Loading your repositories…</p>}
        {listing !== null && all.length === 0 && <p className="hint">No repositories found. Check that the token can see them.</p>}
        {all.length > 0 && shown.length === 0 && <p className="hint">No repository matches your search.</p>}
        {shown.length > 0 && groups.map((group) => (
          <div key={group.name}>
            {grouped && <h3>{group.name}</h3>}
            <div className="card">{group.repos.map(row)}</div>
          </div>
        ))}
      </section>
      <button className="link out" onClick={onAccounts}>Manage accounts</button>
    </Screen>
  );
}
