/** The environment a `.http` file is sent with, over its top right corner. */
import { onMount } from "solid-js";
import { chooseEnv, envNow, front, lists, setEnvOpen } from "../core/http";
import {
  chooseFileEnv,
  ENV_FILE,
  envsOf,
  type FileAt,
  fileEnv,
  folderOf,
  loadEnvs,
} from "../core/httpEnv";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import { message } from "../core/running";
import { Icon } from "../kit/icons";
import { goTo } from "./goto";

const FIRST = `{
  "local": {
    "host": "http://localhost:8080"
  }
}
`;
async function make(f: FileAt) {
  const dir = folderOf(f.path);
  const path = dir ? `${dir}/${ENV_FILE}` : ENV_FILE;
  try {
    await call("file.create", { root: f.root, path, text: FIRST });
    await loadEnvs(f);
    chooseFileEnv("local");
    goTo(f.root, path, 3);
  } catch (e) {
    notify({ kind: "error", text: message(e) });
  }
}

export function HttpTool(p: FileAt) {
  const f = (): FileAt => ({ root: p.root, path: p.path });
  const now = () => fileEnv(f()) || envNow()?.name || "";
  const items = (): MenuEntry[] => {
    const own = envsOf(f());
    const names = Object.keys(own.all);
    const at = own.dir ? `${own.dir}/${ENV_FILE}` : ENV_FILE;
    return [
      {
        label: "No environment",
        checked: !now(),
        run: () => chooseFileEnv(""),
      },
      ...(names.length ? [{ label: "Of the project", heading: true } as MenuEntry] : []),
      ...names.map((n) => ({
        label: n,
        checked: fileEnv(f()) === n,
        run: () => chooseFileEnv(n),
      })),
      ...(lists.envs.length ? [{ label: "Of the HTTP window", heading: true } as MenuEntry] : []),
      ...lists.envs.map((e) => ({
        label: e.name,
        checked: envNow()?.id === e.id,
        run: () => chooseEnv(e.id),
      })),
      "-",
      own.dir === null
        ? { label: `New ${ENV_FILE}`, run: () => void make(f()) }
        : { label: `Open ${ENV_FILE}`, run: () => goTo(p.root, at, 1) },
      {
        label: "New one in the HTTP window…",
        run: () => {
          setEnvOpen({ id: "", name: "", place: "", vars: [] });
          front();
        },
      },
    ];
  };
  onMount(() => void loadEnvs(f()));
  return (
    <button
      type="button"
      class="etool http-env"
      aria-haspopup="menu"
      title="The environment these requests are sent with"
      onClick={(e) => {
        const el = e.currentTarget;
        void loadEnvs(f()).then(() => {
          const r = el.getBoundingClientRect();
          openContextMenu(r.left, r.bottom + 4, items(), { back: el });
        });
      }}
    >
      {now() || "No environment"}
      <Icon name="chevron" size={11} />
    </button>
  );
}
