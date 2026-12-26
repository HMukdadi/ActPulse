import { useState } from "react";
import { useApi } from "../api";
import { useNow } from "../hooks";
import { useAction } from "./useAction";

const inAnHour = () => new Date(Date.now() + 3_600_000);

function nextMorning() {
  const at = new Date();
  at.setHours(8, 0, 0, 0);
  if (at.getTime() <= Date.now()) at.setDate(at.getDate() + 1);
  return at;
}

/** Silences notifications for a while. `until` is the pause in force, if any. */
export function PauseControl({ until }: { until: string | null }) {
  const api = useApi();
  const now = useNow();
  const [choosing, setChoosing] = useState(false);
  const { busy, error, act } = useAction();
  const paused = until !== null && Date.parse(until) > now;
  const send = (to: Date | null) => act(async () => {
    await api.pauseNotifications(to && to.toISOString());
    setChoosing(false);
  });

  return (
    <>
      {paused ? (
        <>
          <p className="paused">Notifications paused until {new Date(until).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" })}</p>
          <button className="nav" disabled={busy} onClick={() => send(null)}>Resume</button>
        </>
      ) : (
        <>
          <button className="nav" aria-expanded={choosing} onClick={() => setChoosing(!choosing)}>Pause notifications</button>
          {choosing && (
            <>
              <button className="nav sub" disabled={busy} onClick={() => send(inAnHour())}>For 1 hour</button>
              <button className="nav sub" disabled={busy} onClick={() => send(nextMorning())}>Until 8:00 AM</button>
            </>
          )}
        </>
      )}
      {error && <p className="note err" role="alert">{error}</p>}
    </>
  );
}
