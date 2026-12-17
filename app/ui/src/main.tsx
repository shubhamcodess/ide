import { render } from "solid-js/web";
import "./kit/tokens.css";
import "./kit/base.css";
import "./shell/shell.css";
import "./views/views.css";
import App from "./App";
import { connect, discover, noDaemon } from "./core/rpc";
import { applyTheme, loadAppearance } from "./kit/theme";

applyTheme(loadAppearance());
void discover().then((ep) => (ep ? connect(ep) : noDaemon()));
const root = document.getElementById("root");
if (root) render(() => <App />, root);
