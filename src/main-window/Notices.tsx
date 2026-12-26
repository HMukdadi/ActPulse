import type { Snapshot } from "../types";
import { AccountNotices } from "./AccountNotices";

/** Why the list may be incomplete or out of date. */
export function Notices({ snapshot, onSignInAgain }: { snapshot: Snapshot; onSignInAgain?: (id: string) => void }) {
  const { connection, repoErrors, accounts } = snapshot;
  return (
    <div role="status">
      {connection.kind === "offline" && <p className="banner">Offline. Showing the last results.</p>}
      <AccountNotices accounts={accounts} onSignInAgain={onSignInAgain} />
      {repoErrors.map((e) => <p className="banner" key={e.repo}>{e.repo}: {e.message}</p>)}
    </div>
  );
}
