import { render } from "solid-js/web";
import "./kit/tokens.css";
import "./kit/base.css";
import "./shell/shell.css";
import "./views/views.css";
import { createEffect, createRoot } from "solid-js";
import App from "./App";
import { loadPrefs } from "./core/prefs";
import { connect, discover, noDaemon, status } from "./core/rpc";
import { applyTheme, loadAppearance } from "./kit/theme";

applyTheme(loadAppearance());
void discover().then((ep) => (ep ? connect(ep) : noDaemon()));
// Preferences live in the daemon: reload them on every (re)connect.
createRoot(() =>
  createEffect(() => {
    if (status() === "connected") void loadPrefs();
  }),
);
const root = document.getElementById("root");
if (root) render(() => <App />, root);
