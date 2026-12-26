import { useEffect, useState } from "react";
import { useApi } from "./api";
import type { Snapshot } from "./types";

export function useNow(everyMs = 1000): number {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), everyMs);
    return () => clearInterval(timer);
  }, [everyMs]);
  return now;
}

/** The latest snapshot and the watched repositories, kept current by events from Rust. */
export function useMonitor() {
  const api = useApi();
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null);
  const [watched, setWatched] = useState<string[]>([]);

  useEffect(() => {
    let stopped = false;
    let unlisten = () => {};
    const show = (next: Snapshot) => {
      setSnapshot(next);
      void api.getSettings().then((s) => { if (!stopped) setWatched(s.watched); });
    };
    void api.onSnapshot(show).then((stop) => { if (stopped) stop(); else unlisten = stop; });
    void api.getSnapshot().then((first) => { if (first && !stopped) show(first); });
    void api.getSettings().then((s) => { if (!stopped) setWatched(s.watched); });
    return () => { stopped = true; unlisten(); };
  }, [api]);

  return { snapshot, watched };
}
