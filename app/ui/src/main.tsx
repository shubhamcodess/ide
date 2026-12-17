import { render } from "solid-js/web";
import "./kit/tokens.css";
import "./kit/base.css";
import "./shell/shell.css";
import "./views/views.css";
import App from "./App";
import { applyTheme, loadAppearance } from "./kit/theme";

applyTheme(loadAppearance());
const root = document.getElementById("root");
if (root) render(() => <App />, root);
