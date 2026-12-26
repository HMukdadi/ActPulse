import { useState } from "react";

/** Runs one command at a time and keeps what to tell the user about it. */
export function useAction() {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [done, setDone] = useState("");

  async function act(command: () => Promise<void>, success = "") {
    setBusy(true);
    setError("");
    setDone("");
    try {
      await command();
      setDone(success);
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  }

  return { busy, error, done, act };
}
