import type { Snapshot } from "../types";

/** How many of the accounts that read watched repositories are not being checked. */
export function troubled({ accounts, owners }: Snapshot): "none" | "some" | "all" {
  const used = accounts.filter((a) => Object.values(owners).includes(a.id));
  const failing = used.filter((a) => a.problem !== null).length;
  if (failing === 0) return "none";
  return failing === used.length ? "all" : "some";
}
