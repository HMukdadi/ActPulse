import { useCallback, useEffect, useRef, useState } from "react";
import { useApi } from "../api";

/**
 * An answer asked for while the window shows: when `key` changes, and again every `every` ms,
 * which may depend on the last answer. An empty key asks nothing. A failed request keeps the
 * last answer.
 */
export function useShownData<T>(load: () => Promise<T>, active: boolean, key: string, every?: number | ((last: T | null) => number)) {
  const api = useApi();
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  const latest = useRef(0);
  const asked = useRef(load);
  asked.current = load;

  const reload = useCallback(() => {
    const mine = ++latest.current;
    void asked.current().then(
      (next) => { if (mine === latest.current) { setData(next); setError(null); } },
      (reason) => { if (mine === latest.current) setError(String(reason)); },
    );
  }, []);

  const on = active && key !== "";
  const pace = typeof every === "function" ? every(data) : every;
  /** A request was skipped because the window was hidden in the tray. */
  const missed = useRef(false);
  const ifShown = useCallback((wanted: () => boolean) => void api.isShown().then((shown) => {
    if (!wanted()) return;
    missed.current = !shown;
    if (shown) reload();
  }), [api, reload]);

  useEffect(() => {
    if (!on) return;
    let stopped = false;
    const ask = () => ifShown(() => !stopped);
    const back = () => { if (missed.current) ask(); };
    ask();
    window.addEventListener("focus", back);
    return () => { stopped = true; window.removeEventListener("focus", back); };
  }, [on, key, ifShown]);

  // Apart from the first request, so that a new pace does not ask at once.
  useEffect(() => {
    if (!on || pace === undefined) return;
    let stopped = false;
    const timer = setInterval(() => ifShown(() => !stopped), pace);
    return () => { stopped = true; clearInterval(timer); };
  }, [on, key, pace, ifShown]);

  return { data, error, reload };
}
