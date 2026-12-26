import { useEffect, useState } from "react";
import { useApi } from "../api";
import { useAction } from "../main-window/useAction";

/** The version, and updating to a newer one when asked. */
export function About() {
  const api = useApi();
  const [version, setVersion] = useState("");
  /** Unset until checked; null when there is nothing newer. */
  const [newer, setNewer] = useState<string | null>();
  const [linksWork, setLinksWork] = useState(true);
  const { busy, error, act } = useAction();

  useEffect(() => {
    void api.appVersion().then(setVersion);
    void api.linksWork().then(setLinksWork);
  }, [api]);

  const check = () => act(async () => {
    setNewer(undefined);
    setNewer(await api.checkUpdate());
  });

  return (
    <section>
      <h2>About</h2>
      <div className="card">
        <div className="item">
          <span className="what">
            <b>ActPulse version {version}</b>
            <span role="status">
              {newer === null && "You have the latest version."}
              {newer && `Version ${newer} is available. Unsaved settings are lost when it restarts.`}
            </span>
          </span>
          {newer
            ? <button className="btn solid" disabled={busy} onClick={() => act(() => api.installUpdate())}>{busy ? "Downloading…" : "Update and restart"}</button>
            : <button className="btn" disabled={busy} onClick={check}>{busy ? "Checking…" : "Check for updates"}</button>}
        </div>
      </div>
      {!linksWork && (
        <p className="hint">
          Notifications can be clicked only while they are on screen: Windows did not accept the link that ActPulse
          needs. Security software can cause this. Installing ActPulse again tries once more.
        </p>
      )}
      {error && <p className="note err" role="alert">{error}</p>}
    </section>
  );
}
