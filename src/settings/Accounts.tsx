import { useEffect, useState } from "react";
import { useApi } from "../api";
import { useAction } from "../main-window/useAction";
import type { Account, Snapshot } from "../types";

interface Props {
  problems: Snapshot["accounts"];
  watched: string[];
  owners: Record<string, string>;
  onAdd: () => void;
  onAgain: (account: Account) => void;
  onRemoved: () => Promise<void>;
}

export function Accounts({ problems, watched, owners, onAdd, onAgain, onRemoved }: Props) {
  const api = useApi();
  const [accounts, setAccounts] = useState<Account[]>([]);
  /** The account being asked about, and how many watched repositories only it can see. */
  const [leaving, setLeaving] = useState<{ account: Account; only: number } | null>(null);
  const { busy, error, act } = useAction();

  useEffect(() => {
    void api.listAccounts().then(setAccounts);
  }, [api]);

  const ask = (account: Account) =>
    act(async () => {
      const listing = await api.listRepos();
      // When another account could not be asked, nothing is dropped.
      const unknown = listing.failed.some((f) => f.account !== account.name);
      const shared = (repo: string) => listing.repos.some((r) => r.name === repo && r.accounts.some((id) => id !== account.id));
      const only = unknown ? 0 : watched.filter((repo) => owners[repo] === account.id && !shared(repo)).length;
      setLeaving({ account, only });
    });

  const remove = (account: Account) =>
    act(async () => {
      await api.removeAccount(account.id);
      setLeaving(null);
      setAccounts(await api.listAccounts());
      await onRemoved();
    });

  return (
    <section>
      <h2>GitHub accounts</h2>
      {error && <p className="note err" role="alert">{error}</p>}
      <div className="card">
        {accounts.map((account) => (
          <div className="item" key={account.id}>
            <span className="what">
              <b>{account.name}</b>
              <span>
                {leaving?.account.id === account.id
                  ? question(account.name, leaving.only)
                  : account.source === "gh" ? "Command line" : "Token"}
              </span>
            </span>
            {leaving?.account.id === account.id ? (
              <>
                <button className="btn stop" disabled={busy} onClick={() => remove(account)}>Remove</button>
                <button className="btn" autoFocus onClick={() => setLeaving(null)}>Keep</button>
              </>
            ) : (
              <>
                {problems.find((p) => p.id === account.id)?.problem?.kind === "signIn" && (
                  <button className="btn solid" onClick={() => onAgain(account)}>Sign in again</button>
                )}
                <button className="btn stop" disabled={busy} aria-label={`Remove ${account.name}`} onClick={() => ask(account)}>Remove</button>
              </>
            )}
          </div>
        ))}
        <div className="item">
          <span className="what"><span>Watch repositories from another login.</span></span>
          <button className="btn" onClick={onAdd}>Add account</button>
        </div>
      </div>
    </section>
  );
}

function question(name: string, only: number): string {
  if (only === 0) return `Remove ${name}?`;
  const repos = only === 1 ? "1 repository" : `${only} repositories`;
  return `Remove ${name}? ${repos} only it can see will stop being watched.`;
}
