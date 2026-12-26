import { useEffect, useState, type FormEvent } from "react";
import { useApi } from "../api";
import { useAction } from "../main-window/useAction";
import type { Account } from "../types";
import { Screen } from "./Screen";

const NEW_TOKEN = "https://github.com/settings/personal-access-tokens/new";

interface Props {
  onBack?: () => void;
  /** Sign this account in again instead of adding one. */
  again?: Account;
  onDone?: () => void;
}

export function SignIn({ onBack, again, onDone }: Props) {
  const api = useApi();
  const [token, setToken] = useState("");
  const [users, setUsers] = useState<string[] | null>(null);
  const { busy, error, act } = useAction();

  useEffect(() => {
    if (!again) void api.ghLogins().then(setUsers).catch(() => setUsers([]));
  }, [api, again]);

  const finish = (command: () => Promise<void>) => act(async () => { await command(); onDone?.(); });

  function submit(e: FormEvent) {
    e.preventDefault();
    const value = token;
    // Cleared at once so the token does not stay on screen.
    setToken("");
    void finish(() => (again ? api.signInAgain(again.id, value) : api.addAccount(value, null)));
  }

  return (
    <Screen title={again ? `Sign in again: ${again.name}` : onBack ? "Add account" : "Sign in to GitHub"} onBack={onBack}>
      {error && <p className="note err" role="alert">{error}</p>}

      {again?.source === "gh" && (
        <div className="card">
          <div className="item">
            <span className="what"><b>GitHub command line</b><span>Run <code>gh auth login</code> in a terminal for this user, then try again.</span></span>
            <button className="btn solid" disabled={busy} onClick={() => finish(() => api.signInAgain(again.id, null))}>Try again</button>
          </div>
        </div>
      )}

      {!again && users !== null && (
        <div className="card">
          {users.map((user) => (
            <div className="item" key={user}>
              <span className="what"><b>{user}</b><span>From the GitHub command line. No token needed.</span></span>
              <button className="btn solid" disabled={busy} onClick={() => finish(() => api.addAccount(null, user))}>Use {user}</button>
            </div>
          ))}
          {users.length === 0 && (
            <div className="item">
              <span className="what"><b>GitHub command line</b><span>No other login found. To add one there, run <code>gh auth login</code>, then reopen this screen.</span></span>
            </div>
          )}
        </div>
      )}

      {again?.source !== "gh" && (
        <section>
          <h2>{again ? "Paste a new token" : "Or paste a token"}</h2>
          <div className="card">
            <div className="item">
              <span className="what"><b>Fine-grained token</b><span>Create one for the repositories you want to watch.</span></span>
              <button className="btn" onClick={() => act(() => api.openUrl(NEW_TOKEN))}>Create a token on GitHub</button>
            </div>
            <div className="item">
              <span className="what">
                <span>Give it these repository permissions:</span>
                <ul className="perms">
                  <li>Actions: Read and write</li>
                  <li>Metadata: Read</li>
                  <li>Contents: Read (only to run workflows by hand)</li>
                  <li>Pull requests: Read-only (to list pull requests)</li>
                  <li>Administration: Read-only (to show your runners)</li>
                  <li>Account permission Plan: Read-only (to show minutes used)</li>
                </ul>
              </span>
            </div>
            <form className="item" onSubmit={submit}>
              <label className="token">
                Personal access token
                <input type="password" autoComplete="off" value={token} onChange={(e) => setToken(e.target.value)} />
              </label>
              <button className="btn" disabled={busy || !token.trim()}>Use this token</button>
            </form>
          </div>
        </section>
      )}

      <p className="hint">Tokens are kept in Windows Credential Manager.</p>
    </Screen>
  );
}
