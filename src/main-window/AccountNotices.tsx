import type { Snapshot } from "../types";

const time = (iso: string) => new Date(iso).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

/** Which accounts are not being checked, and why. */
export function AccountNotices({ accounts, onSignInAgain }: { accounts: Snapshot["accounts"]; onSignInAgain?: (id: string) => void }) {
  return (
    <>
      {accounts.map(({ id, name, problem }) =>
        problem?.kind === "signIn" ? (
          <div className="banner account" key={id}>
            <span>{name}: sign in again</span>
            {onSignInAgain && <button className="btn" onClick={() => onSignInAgain(id)}>Sign in again</button>}
          </div>
        ) : problem ? (
          <p className="banner" key={id}>{name}: GitHub's request limit is reached. Checking again at {time(problem.until)}.</p>
        ) : null,
      )}
    </>
  );
}
