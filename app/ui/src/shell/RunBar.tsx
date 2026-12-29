/**
 * The top bar's two widgets for the repository being worked on: its branch with
 * every Git action, and what it runs, with Run, Debug and Stop (IntelliJ has
 * them in the same place). They follow the file that is open.
 */
import { createEffect, on, onCleanup, Show } from "solid-js";
import { runCommand } from "../core/commands";
import { doingOf, followNews, gitHere, setGitHere } from "../core/gitNews";
import { nextStep, STEP_ICON, work } from "../core/gitNext";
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
import { activeFile, gitTick, workTick } from "../editor/state";
import { Icon } from "../kit/icons";
import { iconFor, keyWords, lookOf, RunPanel } from "./RunPanel";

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

  let asked = 0;
  // The project of the file; a folder with one repository is that one.
  createEffect(
    on([activeFile, () => ws()?.root], async ([f, folder]) => {
      const at = f ? `${f.root.replace(/[\\/]+$/, "")}/${f.path}` : folder ? `${folder}/_` : "";
      const mine = ++asked;
      if (!at) return setRepoHere(null);
      const project = await projectOf(at).catch(() => null);
      // An answer for the folder or file of before is no news.
      if (mine !== asked) return;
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

/** The one thing to do next for the branch, in one click: pull, push, both, or commit. */
function NextStep(props: { at: Status }) {
  const step = () => nextStep(props.at);
  const loose = () => (reviewOf(props.at.root) || props.at.state ? 0 : work(props.at).length);
  const now = () => doingOf(props.at.root);
  return (
    <Show
      when={step() || now()}
      fallback={
        <Show when={loose()}>
          <button
            type="button"
            class="btn ghost next-step"
            title={`${loose()} changed ${loose() === 1 ? "file" : "files"}: open the Git panel`}
            aria-label={`${loose()} changed: open the Git panel`}
            onClick={() => runCommand("git.changes")}
          >
            <Icon name="commit" size={13} />
            <span class="num">{loose()}</span>
          </button>
        </Show>
      }
    >
      <button
        type="button"
        class="btn ghost next-step"
        disabled={!!now()}
        aria-label={now() || step()?.label}
        title={now() || step()?.title}
        onClick={async () => {
          const s = step();
          const { root } = props.at;
          if (s) (await import("../core/gitSync")).takeStep(root, s.do);
        }}
      >
        <Show when={!now()} fallback={<span class="busy-ring" aria-hidden="true" />}>
          <Icon name={STEP_ICON[step()?.do ?? "sync"]} size={13} />
        </Show>
        {/* Beside the branch the sign and the number are enough. */}
        <Show
          when={!!props.at.upstream && !props.at.rewritten}
          fallback={<span>{step()?.label}</span>}
        >
          <Show when={props.at.behind && props.at.ahead}>
            <span class="num">
              ↓{props.at.behind} ↑{props.at.ahead}
            </span>
          </Show>
          <Show when={!(props.at.behind && props.at.ahead)}>
            <span class="num">{props.at.behind || props.at.ahead}</span>
          </Show>
        </Show>
      </button>
    </Show>
  );
}

/** The branch of the open file's repository; a click gives every Git action for it. */
export function BranchButton() {
  let asked = 0;
  createEffect(
    on([activeFile, repoHere, () => ws()?.root, gitTick, workTick], async ([f, r, folder]) => {
      const dir = r?.root ?? folder;
      const at = f ? `${f.root.replace(/[\\/]+$/, "")}/${f.path}` : dir ? `${dir}/_` : "";
      const mine = ++asked;
      if (!at) return setGitHere(null);
      const h = await headOf(at).catch(() => null);
      const s = h?.repo
        ? await call<Status>("git.status", { root: h.repo.root }).catch(() => null)
        : null;
      if (mine !== asked) return;
      setGitHere(s && h?.repo ? { ...s, root: h.repo.root } : null);
    }),
  );
  onCleanup(followNews());
  const menu = async (e: MouseEvent, b: Status) => {
    const button = e.currentTarget as HTMLElement;
    const { gitMenu } = await import("../core/gitSync");
    const r = button.getBoundingClientRect();
    openContextMenu(r.left, r.bottom + 4, gitMenu(b, { panel: () => runCommand("git.changes") }));
  };
  return (
    <Show when={gitHere()}>
      {(b) => (
        <>
          <button
            type="button"
            class="btn ghost run-pick branch-pick"
            title={`${repoName(b().root)} is on ${b().branch ?? "no branch"}: Git actions`}
            onClick={(e) => void menu(e, b())}
          >
            <span class="truncate fg2">{repoName(b().root)}</span>
            <Icon name="branch" size={13} />
            <span class="truncate mono">
              {b().branch ?? (reviewOf(b().root) ? `#${reviewOf(b().root)?.number}` : "no branch")}
            </span>
            <Icon name="chevron" size={12} />
          </button>
          <NextStep at={b()} />
        </>
      )}
    </Show>
  );
}
