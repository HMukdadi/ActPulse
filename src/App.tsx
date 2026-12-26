import { useEffect, useState } from "react";
import { useApi } from "./api";
import { useMonitor } from "./hooks";
import { MainWindow } from "./main-window/MainWindow";
import { RepoPicker } from "./settings/RepoPicker";
import { Settings } from "./settings/Settings";
import { SignIn } from "./settings/SignIn";
import type { Account } from "./types";
import "./theme.css";

type Screen = "main" | "settings" | "repos" | "addRepos" | "add" | { again: Account };

export default function App() {
  const api = useApi();
  const { snapshot } = useMonitor();
  const [screen, setScreen] = useState<Screen>("main");
  const connection = snapshot?.connection.kind;
  // Signing in from the first screen leaves nothing to go back to.
  useEffect(() => {
    if (connection === "signedOut") setScreen("main");
  }, [connection]);

  const toSettings = () => setScreen("settings");
  const signInAgain = (account: Account) => setScreen({ again: account });
  const other =
    connection === "signedOut" ? <SignIn />
    : screen === "add" ? <SignIn onBack={toSettings} onDone={toSettings} />
    : typeof screen === "object" ? <SignIn again={screen.again} onBack={toSettings} onDone={toSettings} />
    : screen === "settings" ? <Settings onClose={() => setScreen("main")} onChooseRepos={() => setScreen("repos")} onAddAccount={() => setScreen("add")} onSignInAgain={signInAgain} />
    : connection === "noRepos" || screen === "repos" || screen === "addRepos" ? (
      <RepoPicker
        onDone={() => setScreen("main")}
        onBack={screen === "repos" ? toSettings : screen === "addRepos" ? () => setScreen("main") : undefined}
        onAccounts={toSettings}
      />
    )
    : null;

  return (
    <>
      {/* Kept mounted so it can receive the view a notification asks for. */}
      <div hidden={other !== null}><MainWindow
          active={other === null}
          onAsked={() => setScreen("main")}
          onSettings={toSettings}
          onAddRepos={() => setScreen("addRepos")}
          onSignInAgain={(id) => {
            void api.listAccounts().then((accounts) => {
              const account = accounts.find((a) => a.id === id);
              if (account) signInAgain(account);
            });
          }}
        /></div>
      {other}
    </>
  );
}
