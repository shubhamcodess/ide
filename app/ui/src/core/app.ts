/** The app itself: what it is, and starting it anew. */
import { reconcile } from "solid-js/store";
import { saveBeforeMove } from "../editor/apply";
import { dirtyFiles, setDirtyFiles } from "../editor/state";
import { failed } from "./access";
import { inShell, restartShell } from "./os";
import { openPicker } from "./palette";
import { call } from "./rpc";

export interface AppInfo {
  name: string;
  version: string;
  pid: number;
  os: string;
  arch: string;
  /** Seconds since 1970. */
  built?: number | null;
}
export const appInfo = () => call<AppInfo>("kernel.info");

const SYSTEMS: Record<string, string> = { macos: "macOS", windows: "Windows", linux: "Linux" };
const CHIPS: Record<string, string> = { aarch64: "ARM 64-bit", x86_64: "Intel or AMD 64-bit" };

/** What one tells somebody who helps. */
export const infoRows = (i: AppInfo): [string, string][] => [
  ["Version", i.version],
  [
    "Built",
    i.built
      ? new Date(i.built * 1000).toLocaleString([], { dateStyle: "medium", timeStyle: "short" })
      : "Unknown",
  ],
  ["System", `${SYSTEMS[i.os] ?? i.os}, ${CHIPS[i.arch] ?? i.arch}`],
  ["Local service", `Process ${i.pid}`],
];

export const unsaved = () => Object.keys(dirtyFiles).filter((f) => dirtyFiles[f]);
export async function saveAll() {
  for (const f of unsaved()) await saveBeforeMove(f);
}

/** Goes on once nothing unsaved is lost: at once where there is nothing to ask. */
function ask(title: string, action: string, body: string, go: () => unknown) {
  const n = unsaved().length;
  if (!n && !body) return void go();
  const run = (save: boolean) => async () => {
    try {
      if (save) await saveAll();
      setDirtyFiles(reconcile({}));
      await go();
    } catch (e) {
      failed(e);
    }
  };
  openPicker({
    title,
    placeholder: body || "Text that is not saved would be lost.",
    items: () => [
      ...(n
        ? [
            {
              id: "save",
              label: `Save ${n === 1 ? "1 file" : `${n} files`} and ${action}`,
              description: body,
              run: run(true),
            },
            {
              id: "lose",
              label: `${action[0]?.toUpperCase()}${action.slice(1)} without saving`,
              description: "text that is not saved is lost",
              run: run(false),
            },
          ]
        : [
            {
              id: "go",
              label: `${action[0]?.toUpperCase()}${action.slice(1)}`,
              description: body,
              run: run(false),
            },
          ]),
      { id: "no", label: "Cancel", run: () => {} },
    ],
  });
}

/** Whether there is a window of its own to start anew (not in a browser). */
export const canRestart = inShell;

/** Ends the app and its local service, and opens it again. */
export const restartApp = () =>
  ask("Restart", "restart", "programs, terminals and agents that run are stopped", async () => {
    // First the window, which then waits for the service to end.
    await restartShell();
    void call("kernel.stop").catch(() => undefined);
  });

/** Draws the window anew; what runs goes on. */
export const reloadWindow = () =>
  ask("Reload the window", "reload", "", () => window.location.reload());
