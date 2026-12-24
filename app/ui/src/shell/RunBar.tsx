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
import { call } from "../core/rpc";
import {
  alive,
  type Config,
  candidates,
  configs,
  configsOf,
  editConfigs,
  message,
  pick,
  pickedFor,
  preparing,
  profileFor,
  refreshRuns,
  repoHere,
  repoName,
  runningOf,
  runs,
  saveProfile,
  setRepoHere,
  showRun,
  start,
  startCovered,
  stop,
} from "../core/running";
import { projectOf } from "../editor/codeTools";
import { headOf } from "../editor/compare";
import type { Status } from "../editor/gitStatus";
import { activeFile, gitTick } from "../editor/state";
import { Icon } from "../kit/icons";

const [branch, setBranch] = createSignal<Status | null>(null);

/** Where a menu opens: under the button that asked. */
const under = (e: MouseEvent, items: MenuEntry[]) => {
  const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
  openContextMenu(r.left, r.bottom + 4, items);
};

export function RunBar() {
  const root = () => repoHere()?.root ?? "";
  const now = () => (root() ? pickedFor(root()) : undefined);
  const running = () => runningOf(now());
  const busy = () => preparing()[now()?.run ?? ""];
  const testing = () => now()?.kind === "tests";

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

  const make = async () => {
    try {
      const found = await candidates(root());
      if (!found.length) return editConfigs(root());
      if (found.length === 1 && found[0])
        return pick(await saveProfile(profileFor(root(), found[0])));
      const { openPicker } = await import("../core/palette");
      openPicker({
        title: `What to run in ${repoName(root())}`,
        placeholder: "Class",
        items: () =>
          found.map((c) => ({
            id: c.main,
            label: c.main.split(".").pop() ?? c.main,
            description: c.main,
            icon: c.kind === "spring_boot" ? "bean" : "play",
            run: async () => pick(await saveProfile(profileFor(root(), c))),
          })),
      });
    } catch (e) {
      notify({ kind: "error", text: message(e) });
    }
  };

  const menu = (e: MouseEvent) => {
    const row = (c: Config): MenuEntry => ({
      label: c.name,
      meta: alive(runningOf(c)) ? "running" : c.kind === "tests" ? "tests" : undefined,
      items: [
        { label: "Run", run: () => void start(c) },
        { label: "Debug", run: () => void start(c, true) },
        ...(c.kind === "tests"
          ? [{ label: "Run with coverage", run: () => void startCovered(c) }]
          : []),
        ...(alive(runningOf(c))
          ? [
              { label: "Stop", run: () => void stop(c) },
              { label: "Show output", run: () => showRun(c.run) },
            ]
          : []),
        "-" as const,
        { label: "Choose for the top bar", run: () => pick(c) },
        { label: "Edit…", run: () => editConfigs(c.root, c.run) },
      ],
    });
    const here = configsOf(root());
    const others = runs().filter((r) => alive(r) && !here.some((c) => c.run === r.run));
    under(e, [
      { label: repoName(root()), heading: true },
      ...here.map(row),
      { label: "Add what this repository starts…", run: () => void make() },
      ...(others.length
        ? [
            "-" as const,
            { label: "Running in other repositories", heading: true },
            ...others.flatMap((r) => {
              const c = configs().find((x) => x.run === r.run);
              return c ? [row(c)] : [];
            }),
          ]
        : []),
      "-",
      { label: "Edit run settings…", run: () => editConfigs(root(), now()?.run) },
    ]);
  };

  const go = (debug: boolean) => {
    const c = now();
    if (c) void start(c, debug);
    else
      void make().then(() => {
        const made = now();
        if (made) void start(made, debug);
      });
  };

  return (
    <Show when={repoHere()}>
      <div class="run-bar">
        <button
          type="button"
          class="btn ghost run-pick"
          title={`Run settings of ${repoName(root())}`}
          onClick={menu}
        >
          <span
            class="run-dot"
            classList={{ live: alive(running()), wait: !!busy() }}
            aria-hidden="true"
          />
          <Icon
            name={testing() ? "flask" : now()?.kind === "spring_boot" ? "bean" : "server"}
            size={14}
          />
          <span class="truncate">
            {busy() ? `${busy()}…` : (now()?.name ?? "Add a run setting")}
          </span>
          <Icon name="chevron" size={12} />
        </button>
        <button
          type="button"
          class="icon-btn run-go"
          aria-label={alive(running()) ? "Run again" : "Run"}
          title={`${alive(running()) ? "Run again" : "Run"} ${now()?.name ?? repoName(root())}`}
          disabled={!!busy()}
          onClick={() => go(false)}
        >
          <Icon name={alive(running()) ? "reload" : "play"} />
        </button>
        <button
          type="button"
          class="icon-btn run-go"
          aria-label="Debug"
          title={`Debug ${now()?.name ?? repoName(root())}`}
          disabled={!!busy()}
          onClick={() => go(true)}
        >
          <Icon name="bug" />
        </button>
        <button
          type="button"
          class="icon-btn run-stop"
          aria-label="Stop"
          title={`Stop ${now()?.name ?? ""}`}
          disabled={!alive(running())}
          onClick={() => {
            const c = now();
            if (c) void stop(c);
          }}
        >
          <Icon name="stop" />
        </button>
      </div>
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
          <span class="truncate mono">{b().branch ?? "no branch"}</span>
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
