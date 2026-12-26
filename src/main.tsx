import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { TrayPopup } from "./tray/TrayPopup";

// The tray window loads the same page with #tray.
const Root = window.location.hash === "#tray" ? TrayPopup : App;

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <Root />
  </React.StrictMode>,
);
