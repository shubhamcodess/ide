/**
 * The top bar's two widgets for the repository being worked on: its branch with
 * every Git action, and what it runs, with Run, Debug and Stop (IntelliJ has
 * them in the same place). They follow the file that is open.
 */
import { createEffect, createSignal, on, Show } from "solid-js";
import { remote, Told } from "../core/access";
import { runCommand } from "../core/commands";
import { ws } from "../core/layout";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { holds } from "../core/places";
import { reviewOf } from "../core/review";
import { call } from "../core/rpc";
import {
  again,
  allRunning,
  type Config,
  candidates,
  chosen,
  configs,
  editConfigs,
  message,
  pick,
  preparing,
  profileFor,
  refreshRuns,
  repoHere,
  repoName,
  runPanel,
  saveProfile,
  setRepoHere,
  setRunPanel,
  start,
  startCovered,
  stayed,
  stop,
  stopAll,
  stoppable,
} from "../core/running";
import { projectOf } from "../editor/codeTools";
import { headOf } from "../editor/compare";
import type { Status } from "../editor/gitStatus";
import { activeFile, gitTick } from "../editor/state";
import { Icon } from "../kit/icons";
import { iconFor, keyWords, lookOf, RunPanel } from "./RunPanel";

const [branch, setBranch] = createSignal<Status | null>(null);

/** Where a menu opens: under the button that asked. */
const under = (e: MouseEvent, items: MenuEntry[]) => {
  const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
  openContextMenu(r.left, r.bottom + 4, items);
};

export function RunBar() {
  let anchor!: HTMLButtonElement;
  const now = chosen;
  const look = () => lookOf(now());
  const busy = () => !!preparing()[now()?.run ?? ""];

  // The project of the file; a folder with one repository is that one.
  createEffect(
    on([activeFile, () => ws()?.root], async ([f, folder]) => {
      const at = f ? `${f.root.replace(/[\\/]+$/, "")}/${f.path}` : folder ? `${folder}/_` : "";
      if (!at) return setRepoHere(null);
      const project = await projectOf(at).catch(() => null);
      if (activeFile() !== f) return;
      if (project) {
        setRepoHere({ root: project, build: true });
        if (!configs().length) void refreshRuns().catch(() => undefined);
      } else if (!repoHere() || !f) setRepoHere(null);
    }),
  );

  /** The first setting of a repository; true when there is one to start then. */
  const make = async (): Promise<Config | undefined> => {
    const root = repoHere()?.root ?? "";
    // Several projects and no file open: the person says which.
    if (!root) return void setRunPanel(true);
    try {
      const found = await candidates(root);
      if (found.length === 1 && found[0]) {
        const c = await saveProfile(profileFor(root, found[0]));
        pick(c);
        return c;
      }
      if (found.length) setRunPanel(true);
      else editConfigs(root);
    } catch (e) {
      notify({ kind: "error", text: message(e) });
    }
  };
  const go = async (debug: boolean) => {
    const c = now() ?? (await make());
    if (c) await start(c, debug);
  };
  const stopMenu = (e: MouseEvent) =>
    under(e, [
      ...allRunning().map((c) => ({
        label: `Stop ${c.name}`,
        meta: repoName(c.root),
        run: () => void stop(c),
      })),
      "-",
      { label: "Stop all", danger: true, run: () => void stopAll() },
    ]);
  const moreMenu = (e: MouseEvent) => {
    const c = now();
    under(e, [
      {
        label: "Run with coverage",
        command: "run.cover",
        disabled: c?.kind !== "tests",
        reason: "Coverage is for tests: run one from the code, or choose tests here.",
        run: () => c && void startCovered(c),
      },
      { label: "Attach the debugger…", command: "debug.attach" },
      { label: "Put changed code into the running application", command: "debug.swap" },
      "-",
      { label: "Show the output", command: "run.show" },
      { label: "Show the tests", command: "tests.show" },
      "-",
      {
        label: "Stop everything that runs",
        command: "run.stopAll",
        disabled: !allRunning().length,
        reason: "Nothing runs.",
      },
      "-",
      {
        label: "Edit run settings…",
        run: () => editConfigs(c?.root ?? "", c?.tests ? "" : c?.run),
      },
    ]);
  };
  const others = () => allRunning().filter((c) => c.run !== now()?.run);
  const name = () => now()?.name ?? repoName(repoHere()?.root ?? "");

  return (
    <Show when={repoHere() || now() || holds()?.projects.length || allRunning().length}>
      <div class="run-bar">
        <button
          type="button"
          class="btn ghost run-pick"
          ref={anchor}
          aria-haspopup="dialog"
          aria-expanded={runPanel()}
          title={`${now() ? `${name()}${now()?.root ? ` in ${repoName(now()?.root ?? "")}` : ""}${look().words ? `: ${look().words}` : ""}` : "Choose what to run"}${keyWords("run.choose")}`}
          onClick={() => setRunPanel(!runPanel())}
        >
          <Show when={now()}>
            <span class={`run-dot ${look().dot}`} aria-hidden="true" />
          </Show>
          <Icon name={iconFor(now())} size={14} />
          <Show when={stayed()}>
            {(c) => (
              <Show when={c().root}>
                <span class="truncate run-of">{repoName(c().root)}</span>
              </Show>
            )}
          </Show>
          <span class="truncate run-pick-name">{now()?.name ?? "Choose what to run"}</span>
          <Show when={look().short}>
            <span class="meta num run-short">{look().short}</span>
          </Show>
          <Icon name="chevron" size={12} />
        </button>
        <button
          type="button"
          class="icon-btn run-go"
          aria-label={again(now()) ? "Run again" : "Run"}
          title={`${again(now()) ? "Run again" : "Run"} ${name()}${keyWords("run.start")}`}
          disabled={busy()}
          onClick={() => void go(false)}
        >
          <Icon name={again(now()) ? "reload" : "play"} />
        </button>
        <button
          type="button"
          class="icon-btn run-go"
          aria-label="Debug"
          title={`Debug ${name()}${keyWords("run.debug")}`}
          disabled={busy()}
          onClick={() => void go(true)}
        >
          <Icon name="bug" />
        </button>
        <button
          type="button"
          class="icon-btn run-stop"
          aria-label="Stop"
          title={
            stoppable(now())
              ? `Stop ${name()}${keyWords("run.stop")}`
              : others().length
                ? `${others().length === 1 ? `${others()[0]?.name} runs` : `${others().length} others run`}: choose what to stop`
                : "Nothing runs"
          }
          disabled={!stoppable(now()) && !others().length}
          onClick={(e) => {
            const c = now();
            if (c && stoppable(c)) void stop(c);
            else stopMenu(e);
          }}
          onContextMenu={(e) => {
            e.preventDefault();
            if (allRunning().length) stopMenu(e);
          }}
        >
          <Icon name="stop" />
          <Show when={others().length}>
            <span class="run-count num" title={`${others().length} more run`}>
              {others().length}
            </span>
          </Show>
        </button>
        <button
          type="button"
          class="icon-btn"
          aria-label="More for running"
          title="More"
          onClick={moreMenu}
        >
          <Icon name="more" />
        </button>
      </div>
      <Show when={runPanel()}>
        <RunPanel anchor={anchor} close={() => setRunPanel(false)} />
      </Show>
    </Show>
  );
}

/** The branch of the open file's repository; a click gives every Git action for it. */
export function BranchButton() {
  createEffect(
    on([activeFile, repoHere, gitTick], async ([f, r]) => {
      const at = f ? `${f.root.replace(/[\\/]+$/, "")}/${f.path}` : r ? `${r.root}/_` : "";
      if (!at) return setBranch(null);
      const h = await headOf(at).catch(() => null);
      const s = h?.repo
        ? await call<Status>("git.status", { root: h.repo.root }).catch(() => null)
        : null;
      if (activeFile() !== f) return;
      setBranch(s && h?.repo ? { ...s, root: h.repo.root } : null);
    }),
  );
  const talk = async (cmd: string, root: string, done: string): Promise<void> => {
    try {
      await remote(cmd, { root }, () => void talk(cmd, root, done));
      notify({ kind: "success", text: done });
    } catch (e) {
      // A refused key has told its own repairs.
      if (!(e instanceof Told)) notify({ kind: "error", text: message(e) });
    }
  };
  const menu = (e: MouseEvent, b: Status) => {
    const { root } = b;
    const name = repoName(root);
    under(e, [
      { label: name, heading: true },
      {
        label: "Branches…",
        run: async () => (await import("../editor/branches")).openBranches(root),
      },
      {
        label: "New branch…",
        run: async () => (await import("../editor/branches")).newBranch(root),
      },
      "-",
      {
        label: "Get news (fetch)",
        run: () => void talk("git.fetch", root, `The news of ${name} is here.`),
      },
      {
        label: "Pull",
        meta: b.behind ? `${b.behind} behind` : undefined,
        disabled: !b.upstream,
        reason: "This branch is not on the server yet.",
        run: () => void talk("git.pull", root, `${name} is up to date.`),
      },
      {
        label: "Commit and push…",
        meta: [
          b.files.length ? `${b.files.length} changed` : "",
          b.ahead ? `${b.ahead} to push` : "",
        ]
          .filter(Boolean)
          .join(", "),
        run: () => runCommand("git.changes"),
      },
      "-",
      {
        label: "Log",
        run: async () => (await import("../editor/branches")).openLog(root),
      },
      { label: "Stashes, tags, worktrees", run: () => runCommand("git.page") },
      { label: "Pull requests", run: () => runCommand("pulls.list") },
      {
        label: "New pull request…",
        run: async () => (await import("../core/newPull")).openNewPull(root, b.branch ?? undefined),
      },
      {
        label: "Undo a Git action…",
        run: async () => (await import("../editor/gitActions")).openUndoList(root),
      },
    ]);
  };
  return (
    <Show when={branch()}>
      {(b) => (
        <button
          type="button"
          class="btn ghost run-pick branch-pick"
          title={`${repoName(b().root)} is on ${b().branch ?? "no branch"}: Git actions`}
          onClick={(e) => menu(e, b())}
        >
          <span class="truncate fg2">{repoName(b().root)}</span>
          <Icon name="branch" size={13} />
          <span class="truncate mono">
            {b().branch ?? (reviewOf(b().root) ? `#${reviewOf(b().root)?.number}` : "no branch")}
          </span>
          <Show when={b().behind || b().ahead}>
            <span class="meta num">
              {[b().behind ? `↓${b().behind}` : "", b().ahead ? `↑${b().ahead}` : ""]
                .filter(Boolean)
                .join(" ")}
            </span>
          </Show>
          <Icon name="chevron" size={12} />
        </button>
      )}
    </Show>
  );
}
