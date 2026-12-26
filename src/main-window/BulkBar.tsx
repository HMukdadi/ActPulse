import { useState } from "react";
import type { RunView } from "../types";
import { eligible, type BulkAction } from "./bulk";

interface Props {
  /** The ticked runs that are on screen. */
  selected: RunView[];
  sending: boolean;
  onSend: (action: BulkAction, targets: RunView[]) => void;
}

const runs = (n: number) => (n === 1 ? "1 run" : `${n} runs`);

export function BulkBar({ selected, sending, onSend }: Props) {
  const [asking, setAsking] = useState<BulkAction | null>(null);
  const rerun = selected.filter((v) => eligible(v, "rerun"));
  const cancel = selected.filter((v) => eligible(v, "cancel"));

  return (
    <div className="bulk">
      {asking ? (
        <>
          <span className="ask">
            {asking === "rerun" ? `Re-run the failed jobs in ${runs(rerun.length)}?` : `Cancel ${runs(cancel.length)}?`}
          </span>
          <button className="btn solid" onClick={() => { setAsking(null); onSend(asking, asking === "rerun" ? rerun : cancel); }}>
            {asking === "rerun" ? "Yes, re-run" : "Yes, cancel"}
          </button>
          <button className="btn" autoFocus onClick={() => setAsking(null)}>Keep as is</button>
        </>
      ) : (
        <>
          <button className="btn solid" disabled={sending || rerun.length === 0} onClick={() => setAsking("rerun")}>Re-run failed ({rerun.length})</button>
          <button className="btn stop" disabled={sending || cancel.length === 0} onClick={() => setAsking("cancel")}>Cancel runs ({cancel.length})</button>
        </>
      )}
    </div>
  );
}
