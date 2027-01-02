import { render } from "solid-js/web";
import { applyFrame } from "./shell/frame";

// The desktop shell describes the window frame (who draws the window buttons
// and where); the top bar is laid out from it, with no platform numbers here.
applyFrame();

import "./kit/tokens.css";
import "./kit/base.css";
import "./shell/shell.css";
import "./views/views.css";
import "./kit/overlays.css";
import "./kit/diff.css";
import "./kit/doc/doc.css";
import "./kit/finish.css";
import { createEffect, createRoot } from "solid-js";
import App from "./App";
import { reloadWindow } from "./core/app";
import { watchJobs } from "./core/background";
import { watchIndexing } from "./core/indexing";
import { loadMarks } from "./core/marks";
import { notify } from "./core/notify";
import { loadPrefs } from "./core/prefs";
import { findDaemon, moved, status } from "./core/rpc";
import { loadTrust } from "./core/trust";
import { watchUpdates } from "./core/updates";
import { hearErrors } from "./core/windowErrors";
import { watchWork } from "./core/workNews";
import { applyTheme, loadAppearance } from "./kit/theme";

applyTheme(loadAppearance());
createRoot(watchWork);
hearErrors();
void findDaemon();
createRoot(() =>
  createEffect(() => {
    if (!moved()) return;
    notify({
      kind: "error",
      text: "The local service started anew at another address. Reload the window to go on.",
      actions: [{ label: "Reload the window", run: reloadWindow }],
    });
  }),
);
// Preferences live in the daemon: reload them on every (re)connect.
createRoot(() =>
  createEffect(() => {
    if (status() === "connected") {
      void loadPrefs();
      void loadTrust();
      void loadMarks();
      watchIndexing();
      watchJobs();
      watchUpdates();
    }
  }),
);
const root = document.getElementById("root");
if (root) render(() => <App />, root);
