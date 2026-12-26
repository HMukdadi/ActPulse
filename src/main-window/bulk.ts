import { statusOf } from "../format";
import type { RunView } from "../types";

export type BulkAction = "rerun" | "cancel";

export const keyOf = ({ run }: RunView) => `${run.id}-${run.attempt}`;

/** Re-running applies to failed runs, cancelling to ones still going. */
export function eligible(view: RunView, action: BulkAction): boolean {
  const { kind } = statusOf(view.run);
  if (action === "cancel") return kind === "running";
  // A cancelled re-run of a failure still needs one.
  return kind === "failed" || (view.needsYou && kind !== "running");
}
