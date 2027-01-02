/**
 * Changes (U4): every repository of the workspace with work in it; tick files
 * to stage them, write the message, commit and push. Discarding says what is
 * lost, asks, and can be undone.
 */

import {
  createEffect,
  createMemo,
  createRenderEffect,
  createSignal,
  For,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
import { failed } from "../core/access";
import { ago } from "../core/estate";
import { type FileRow, fileRows, fileView } from "../core/fileRows";
import { ask, askDue, askedOf, gitHere, LOOKED_AFTER } from "../core/gitNews";
import { pressable, standing } from "../core/gitNext";
import { gitMenu } from "../core/gitSync";
import { GIT_TABS, gitTab, setGitTab } from "../core/gitTab";
import { openFolder, ws } from "../core/layout";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { createRead } from "../core/read";
import { reviewFor, reviewOf } from "../core/review";
import { removeCopy, busy as removing } from "../core/reviewWork";
import { call } from "../core/rpc";
import { isOn } from "../core/tools";
import { trust } from "../core/trust";
import { openBranches, short } from "../editor/branches";
import { compareWithHead } from "../editor/compare";
import { BUILD, type Changed, COPY, calm, held, type Status, workIn } from "../editor/gitStatus";
import { openConflicts } from "../editor/replay";
import { putAside } from "../editor/shelf";
import { filesTick, gitTick, setFilesTick, setGitTick, workTick } from "../editor/state";
import { FileIcon } from "../kit/fileIcons";
import { Icon } from "../kit/icons";
import { Mid } from "../kit/Mid";
import { Rows } from "../kit/Rows";
import { CommitBox, staged } from "./commitBox";
import { fileKind } from "./fileKinds";
import { FolderRow, indent, ViewPick } from "./folderRow";
import { AskGit, HalfDoneAt } from "./halfDone";
import { KeptList } from "./kept";
import { Past } from "./past";
import { SyncButtons } from "./syncButtons";

interface Reply {
  seq?: number;
  confirm_required?: boolean;
}

const WORD: Record<string, string> = {
  A: "added",
  M: "changed",
  D: "deleted",
  R: "renamed",
  C: "copied",
  T: "type changed",
};
export const changeWord = (f: Changed) =>
  f.conflicted
    ? "in conflict"
    : f.untracked
      ? "new"
      : (WORD[f.index !== "." ? f.index : f.worktree] ?? "changed");

export interface Group {
  id: "conflicts" | "changed" | "new" | "build";
  title: string;
  files: Changed[];
}
/** A repository's files by what they are; build output apart, so it hides nothing and is not staged by accident. */
export function groupsOf(files: Changed[]): Group[] {
  const by = (id: Group["id"], title: string, want: (f: Changed) => boolean): Group => ({
    id,
    title,
    files: files.filter(want),
  });
  const built = (f: Changed) => f.untracked && BUILD.test(f.path);
  return [
    by("conflicts", "In conflict", (f) => f.conflicted),
    by("changed", "Changed", (f) => !f.conflicted && !f.untracked),
    by("new", "New files", (f) => f.untracked && !built(f)),
    by("build", "Build output", built),
  ].filter((g) => g.files.length);
}

type DirRow = Extract<FileRow<Changed>, { kind: "dir" }>;
type FileOnly = Extract<FileRow<Changed>, { kind: "file" }>;

const text = (e: unknown) => (e instanceof Error ? e.message : String(e));

const within = (folder: string, root: string) =>
  `${root}/`.startsWith(`${folder.replace(/[\\/]+$/, "")}/`);

/** The buttons say it already, with their numbers. */
const counted = (s: Status) =>
  pressable(s) && !!s.upstream && !s.rewritten && !!(s.ahead || s.behind);

export function Changes() {
  const [repos, { refetch, mutate }] = createRead(() => {
    const w = ws();
    return w?.root ? { root: w.root, space: w.space, tick: gitTick() + workTick() } : null;
  }, workIn);
  const [picked, setPicked] = createSignal("");
  const [busy, setBusy] = createSignal("");
  /** Open or closed, as the person left it; build output starts closed. */
  const [folds, setFolds] = createSignal<Record<string, boolean>>({});
  const isOpen = (key: string, otherwise = true) => folds()[key] ?? otherwise;
  const fold = (key: string, otherwise = true) =>
    setFolds({ ...folds(), [key]: !isOpen(key, otherwise) });
  const all = createMemo((): Status[] => {
    const list = repos.latest ?? [];
    // The project one works in is there also when nothing in it is waiting.
    const here = gitHere();
    const root = ws()?.root;
    return here && root && within(root, here.root) && !list.some((r) => r.root === here.root)
      ? [here, ...list]
      : list;
  });
  /** A pull request opened to read: a folder of its own that holds nothing of one's own. */
  const copyOf = (r: Status) => {
    const p = COPY.test(r.root) ? reviewOf(r.root) : undefined;
    return p && !r.files.length && !r.branch && r.head === p.head ? p : undefined;
  };
  const projects = () => all().filter((r) => !copyOf(r));
  const copies = () =>
    all().flatMap((r) => {
      const p = copyOf(r);
      return p ? [{ root: r.root, p }] : [];
    });
  createEffect(() => {
    for (const r of all()) if (COPY.test(r.root)) void reviewFor(r.root);
  });
  const current = createMemo(() => {
    const list = projects();
    const at = (root?: string) => list.find((r) => r.root === root);
    return at(picked()) ?? at(gitHere()?.root) ?? list.find((r) => r.files.length) ?? list[0];
  });
  // While the panel is looked at, the servers of what it lists are asked now and then.
  const looked = () => [
    ...served(),
    ...calm()
      .slice(0, LOOKED_AFTER)
      .map((root) => ({ root, upstream: "any" })),
  ];
  createEffect(() => void askDue(looked()));
  const [clock, setClock] = createSignal(Date.now());
  const timer = setInterval(() => {
    setClock(Date.now());
    void askDue(looked());
  }, 30_000);
  onCleanup(() => clearInterval(timer));
  const [asking, setAsking] = createSignal(false);
  const served = () => projects().filter((r) => r.upstream);
  const askAll = async () => {
    setAsking(true);
    // A few at a time: each is a program and a connection.
    const left = [...served().map((r) => r.root), ...calm()];
    const next = async (): Promise<void> => {
      const root = left.shift();
      if (!root) return;
      await ask(root);
      await next();
    };
    await Promise.all([next(), next(), next()]);
    setAsking(false);
    setClock(Date.now());
    setGitTick(gitTick() + 1);
  };
  /** When the servers were asked, or which of them did not answer. */
  const news = () => {
    if (asking()) return "Fetching…";
    const list = served().map((r) => ({ name: short(r.root), a: askedOf(r.root) }));
    const mute = list.filter((x) => x.a?.failed).map((x) => x.name);
    if (mute.length)
      return `Could not fetch ${mute[0]}${mute.length > 1 ? ` and ${mute.length - 1} more` : ""}`;
    const times = list.flatMap((x) => (x.a ? [x.a.at] : []));
    if (!times.length || times.length < list.length) return "Not fetched yet";
    return `Fetched ${ago(Math.min(...times) / 1000, Math.max(clock(), Date.now()))}`;
  };

  /** Every project, the ones with work first. */
  const roots = createMemo(
    () => [...new Set([...projects().map((r) => r.root), ...calm()])].filter((r) => !COPY.test(r)),
    [],
    { equals: (a, b) => a.join("\n") === b.join("\n") },
  );

  onMount(() => {
    const again = () => void refetch();
    window.addEventListener("focus", again);
    onCleanup(() => window.removeEventListener("focus", again));
  });

  const sources = (r: Status) =>
    groupsOf(r.files)
      .filter((g) => g.id !== "build")
      .flatMap((g) => g.files);

  const run = async (what: string, job: () => Promise<void>): Promise<boolean> => {
    setBusy(what);
    try {
      await job();
      return true;
    } catch (e) {
      failed(e);
      return false;
    } finally {
      setBusy("");
      // This view reads again on it too.
      setGitTick(gitTick() + 1);
    }
  };
  const stage = (r: Status, files: Changed[], on: boolean) =>
    run("", async () => {
      setPicked(r.root);
      await call(on ? "git.stage" : "git.unstage", {
        root: r.root,
        paths: files.map((f) => f.path),
      });
      // This repository's answer at once; the look at all of them follows.
      const now = await call<Status>("git.status", { root: r.root });
      mutate((all) => all?.map((x) => (x.root === r.root ? now : x)));
    });
  /** A tick shows at once, and goes back when git said no. */
  const tick = (box: HTMLInputElement, r: Status, files: Changed[]) =>
    void stage(r, files, box.checked).then((ok) => {
      if (!ok) box.checked = !box.checked;
    });
  const discard = async (r: Status, files: Changed[], folder?: string) => {
    const ask = { root: r.root, paths: files.map((f) => f.path) };
    const n = files.length;
    const what = folder ? `${folder} (${n} ${n === 1 ? "file" : "files"})` : (files[0]?.path ?? "");
    const first = await call<Reply>("git.discard", ask).catch((e) => {
      notify({ kind: "error", text: text(e) });
      return null;
    });
    if (!first?.confirm_required) return;
    openPicker({
      title: `Discard the changes in ${what}?`,
      placeholder: files.every((f) => f.untracked)
        ? `The new ${n === 1 ? "file is" : "files are"} deleted`
        : files.some((f) => f.untracked)
          ? "New files are deleted, the others go back to the last commit"
          : `${n === 1 ? "It goes" : "They go"} back to the last commit`,
      items: () => [
        {
          id: "go",
          label: "Discard changes",
          description: "can be undone from the notice",
          run: () =>
            void run("", async () => {
              const done = await call<Reply>("git.discard", { ...ask, confirm: true });
              setFilesTick(filesTick() + 1);
              notify({
                kind: "success",
                text: `Discarded the changes in ${what}.`,
                actions: done.seq
                  ? [
                      {
                        label: "Undo",
                        run: () =>
                          void run("", async () => {
                            await call("git.undo", { root: r.root, seq: done.seq });
                            setFilesTick(filesTick() + 1);
                          }),
                      },
                    ]
                  : undefined,
              });
            }),
        },
      ],
    });
  };
  const File = (props: { r: Status; f: Changed; depth: number }) => (
    // biome-ignore lint/a11y/noStaticElementInteractions: the row's menu repeats what its button and checkbox do
    <div
      class="row change-row"
      style={indent(props.depth)}
      onContextMenu={(e) => {
        e.preventDefault();
        openContextMenu(e.clientX, e.clientY, [
          {
            label: "Compare with HEAD",
            run: () => compareWithHead(props.r.root, props.f.path),
          },
          {
            label: "Local history",
            icon: "clock",
            run: () =>
              void import("../editor/localHistory").then((m) =>
                m.openLocalHistory(`${props.r.root}/${props.f.path}`, props.f.path.endsWith("/")),
              ),
          },
          "-",
          {
            label: "Shelve…",
            icon: "shelf",
            run: () => void putAside("shelf", props.r.root, [props.f.path]),
          },
          {
            label: "Stash…",
            icon: "layers",
            run: () => void putAside("stash", props.r.root, [props.f.path]),
          },
          "-",
          {
            label: "Discard changes…",
            danger: true,
            run: () => void discard(props.r, [props.f]),
          },
        ]);
      }}
    >
      <input
        type="checkbox"
        aria-label={`Stage ${props.f.path}`}
        checked={staged(props.f) === "all"}
        ref={(el) => {
          createRenderEffect(() => {
            el.indeterminate = staged(props.f) === "part";
          });
        }}
        onChange={(e) => tick(e.currentTarget, props.r, [props.f])}
      />
      <button
        type="button"
        class="change-name"
        title={props.f.path}
        onClick={() =>
          props.f.conflicted
            ? openConflicts(props.r.root, props.f.path)
            : compareWithHead(props.r.root, props.f.path)
        }
      >
        <FileIcon kind={fileKind(props.f.path)} />
        <span class="truncate">{props.f.path.split("/").filter(Boolean).pop()}</span>
        <Show when={fileView() === "list"}>
          <span class="meta truncate">{props.f.path.split("/").slice(0, -1).join("/")}</span>
        </Show>
      </button>
      <span
        class="change-mark"
        classList={{
          "s-danger": props.f.conflicted,
          "df-add": changeWord(props.f) === "new" || changeWord(props.f) === "added",
          "df-del": changeWord(props.f) === "deleted",
          fg3: changeWord(props.f) === "changed",
        }}
      >
        {changeWord(props.f)}
      </span>
    </div>
  );
  /** Everything below a folder, as one. */
  const Folder = (props: { r: Status; row: DirRow; at: string }) => {
    const files = () => props.row.files;
    const paths = () => files().map((f) => f.path);
    return (
      <FolderRow
        name={props.row.name}
        path={props.row.path}
        depth={props.row.depth}
        count={files().length}
        open={props.row.open}
        toggle={() => fold(`${props.at}|${props.row.path}`)}
        onMenu={(x, y) =>
          openContextMenu(x, y, [
            {
              label: "Local history",
              icon: "clock",
              run: () =>
                void import("../editor/localHistory").then((m) =>
                  m.openLocalHistory(`${props.r.root}/${props.row.path}`, true),
                ),
            },
            "-",
            {
              label: "Shelve…",
              icon: "shelf",
              run: () => void putAside("shelf", props.r.root, paths()),
            },
            {
              label: "Stash…",
              icon: "layers",
              run: () => void putAside("stash", props.r.root, paths()),
            },
            "-",
            {
              label: "Discard changes…",
              danger: true,
              run: () => void discard(props.r, files(), props.row.path),
            },
          ])
        }
        lead={
          <input
            type="checkbox"
            aria-label={`Stage all in ${props.row.path}`}
            checked={files().every((f) => staged(f) === "all")}
            ref={(el) => {
              createRenderEffect(() => {
                el.indeterminate =
                  files().some((f) => staged(f) !== "none") &&
                  !files().every((f) => staged(f) === "all");
              });
            }}
            onChange={(e) => tick(e.currentTarget, props.r, files())}
          />
        }
      />
    );
  };
  return (
    <div class="home changes">
      <div class="git-top">
        <div class="git-tabs" role="tablist" aria-label="Parts of the Git panel">
          <For each={GIT_TABS}>
            {(t, i) => (
              <button
                type="button"
                role="tab"
                aria-selected={gitTab() === t.id}
                tabIndex={gitTab() === t.id ? 0 : -1}
                title={t.title}
                onClick={() => setGitTab(t.id)}
                onKeyDown={(e) => {
                  const by = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
                  const to = GIT_TABS[(i() + by + GIT_TABS.length) % GIT_TABS.length];
                  if (!by || !to) return;
                  e.preventDefault();
                  setGitTab(to.id);
                  const all = e.currentTarget.parentElement?.querySelectorAll("button");
                  all?.[GIT_TABS.indexOf(to)]?.focus();
                }}
              >
                {t.label}
              </button>
            )}
          </For>
        </div>
        <ViewPick />
      </div>
      <Show when={gitTab() === "shelf"}>
        <KeptList
          kind="shelf"
          roots={roots()}
          at={current()?.root ?? gitHere()?.root ?? roots()[0]}
        />
      </Show>
      <Show when={gitTab() === "stash"}>
        <KeptList
          kind="stash"
          roots={roots()}
          at={current()?.root ?? gitHere()?.root ?? roots()[0]}
        />
      </Show>
      <Show when={gitTab() === "past"}>
        <Past root={ws()?.root} />
      </Show>
      {/* Kept while another part is looked at: what was typed and folded stays. */}
      <div class="git-commit" hidden={gitTab() !== "commit"}>
        <Show when={served().length || calm().length || current()}>
          <div class="sync-bar">
            <span class="meta truncate grow">{news()}</span>
            <Show when={current()}>
              {(r) => (
                <button
                  type="button"
                  class="icon-btn"
                  title={`Search the branches of ${short(r().root)}, here and on the server`}
                  aria-label={`Branches of ${short(r().root)}`}
                  onClick={() => void openBranches(r().root)}
                >
                  <Icon name="branch" size={14} />
                </button>
              )}
            </Show>
            <Show when={current()}>
              {(r) => (
                <button
                  type="button"
                  class="icon-btn"
                  title={`Shelve changes of ${short(r().root)}…`}
                  aria-label={`Shelve changes of ${short(r().root)}`}
                  disabled={!sources(r()).length}
                  onClick={() => void putAside("shelf", r().root)}
                >
                  <Icon name="shelf" size={14} />
                </button>
              )}
            </Show>
            <button
              type="button"
              class="icon-btn"
              title="Fetch all projects"
              aria-label="Fetch all projects"
              aria-busy={asking()}
              disabled={asking()}
              onClick={() => void askAll()}
            >
              <Show when={!asking()} fallback={<span class="busy-ring" aria-hidden="true" />}>
                <Icon name="reload" size={13} />
              </Show>
            </button>
          </div>
        </Show>
        <div class="scroll grow">
          <For each={held()}>
            {(root) => (
              <div class="held" role="status">
                <span class="grow">
                  <span class="strong">{root.split(/[\\/]/).pop()}</span> is not read: its Git
                  settings or hooks start programs.
                </span>
                <button type="button" class="btn sm" onClick={() => void trust(root)}>
                  Trust folder
                </button>
              </div>
            )}
          </For>
          <Rows
            each={projects()}
            by={(r) => r.root}
            fallback={
              <div class="view-empty">
                {repos.loading
                  ? "Looking for changes…"
                  : held().length
                    ? ""
                    : "Nothing changed and nothing to push."}
              </div>
            }
          >
            {(r) => (
              <section class="space">
                <div
                  class="space-head"
                  classList={{ on: projects().length > 1 && current()?.root === r().root }}
                >
                  <Show when={sources(r()).length} fallback={<span class="no-tick" />}>
                    <input
                      type="checkbox"
                      aria-label="Stage all"
                      title="Stage all or none (not build output)"
                      checked={
                        sources(r()).length > 0 && sources(r()).every((f) => staged(f) === "all")
                      }
                      onChange={(e) => tick(e.currentTarget, r(), sources(r()))}
                    />
                  </Show>
                  <button
                    type="button"
                    class="space-toggle"
                    aria-expanded={isOpen(r().root)}
                    onClick={() => {
                      // The first click on another repository chooses it; the next folds it.
                      if (current()?.root === r().root || !isOpen(r().root)) fold(r().root);
                      setPicked(r().root);
                    }}
                  >
                    <Icon name="chevron" size={12} class={isOpen(r().root) ? "" : "rot"} />
                    <Mid text={short(r().root)} class="strong" />
                    <Show when={!isOpen(r().root) && r().files.length}>
                      <span class="meta num">{r().files.length}</span>
                    </Show>
                  </button>
                </div>
                <div class="space-says">
                  <button
                    type="button"
                    class="fbox-btn words change-branch"
                    title="Branches"
                    onClick={() => void openBranches(r().root)}
                  >
                    <Icon name="branch" size={12} />
                    <span class="truncate">{r().branch ?? "no branch"}</span>
                  </button>
                  <span
                    class="truncate grow"
                    classList={{ "said-by-signs": pressable(r()) && !COPY.test(r().root) }}
                    title={standing(r())}
                  >
                    {COPY.test(r().root) && reviewOf(r().root)
                      ? `copy of pull request #${reviewOf(r().root)?.number}, changed by you`
                      : counted(r())
                        ? ""
                        : standing(r())}
                  </span>
                  <SyncButtons at={r()} busy={!!busy()} />
                  <button
                    type="button"
                    class="git-act"
                    title="More Git actions"
                    aria-label={`More Git actions for ${short(r().root)}`}
                    aria-haspopup="menu"
                    onClick={(e) => {
                      const el = e.currentTarget;
                      const at = el.getBoundingClientRect();
                      openContextMenu(at.right, at.bottom + 3, gitMenu(r()), { back: el });
                    }}
                  >
                    <Icon name="more" size={14} />
                  </button>
                </div>
                <HalfDoneAt root={r().root} />
                <Show when={isOpen(r().root)}>
                  <Rows each={groupsOf(r().files)} by={(g) => g.id}>
                    {(g) => {
                      const key = `${r().root}|${g().id}`;
                      const first = g().id !== "build";
                      return (
                        <>
                          <div class="change-group">
                            <input
                              type="checkbox"
                              aria-label={`Stage ${g().title.toLowerCase()}`}
                              checked={g().files.every((f) => staged(f) === "all")}
                              ref={(el) => {
                                createRenderEffect(() => {
                                  el.indeterminate =
                                    g().files.some((f) => staged(f) !== "none") &&
                                    !g().files.every((f) => staged(f) === "all");
                                });
                              }}
                              onChange={(e) => tick(e.currentTarget, r(), g().files)}
                            />
                            <button
                              type="button"
                              class="space-toggle"
                              aria-expanded={isOpen(key, first)}
                              onClick={() => fold(key, first)}
                            >
                              <Icon
                                name="chevron"
                                size={12}
                                class={isOpen(key, first) ? "" : "rot"}
                              />
                              <span>{g().title}</span>
                              <span class="num fg3">{g().files.length}</span>
                            </button>
                          </div>
                          <Show when={isOpen(key, first)}>
                            <Rows
                              each={fileRows(
                                g().files,
                                (f) => f.path,
                                (d) => isOpen(`${key}|${d}`),
                              )}
                              by={(x) => x.id}
                            >
                              {(x) => {
                                return x().kind === "dir" ? (
                                  <Folder r={r()} row={x() as DirRow} at={key} />
                                ) : (
                                  <File r={r()} f={(x() as FileOnly).f} depth={x().depth} />
                                );
                              }}
                            </Rows>
                          </Show>
                        </>
                      );
                    }}
                  </Rows>
                </Show>
              </section>
            )}
          </Rows>
          <Show when={copies().length}>
            <section class="copies">
              <h3 title="The app made these folders when you opened a pull request to read. Your own work is not in them.">
                Pull requests opened to read
              </h3>
              <For each={copies()}>
                {(c) => (
                  <div class="copy-row">
                    <Icon name="pull" size={13} />
                    <span class="grow">
                      <span class="truncate" title={c.p.title}>
                        <span class="num">#{c.p.number}</span> {c.p.title}
                      </span>
                      <span class="meta truncate" title={c.root}>
                        {short(c.p.home)}, a folder apart from your work
                      </span>
                    </span>
                    <button type="button" class="btn ghost sm" onClick={() => openFolder(c.root)}>
                      Open
                    </button>
                    <button
                      type="button"
                      class="btn ghost sm"
                      disabled={removing()}
                      title="Removes this folder from your computer. The pull request stays as it is."
                      onClick={async () => {
                        await removeCopy(c.root);
                        setGitTick(gitTick() + 1);
                      }}
                    >
                      Remove
                    </button>
                  </div>
                )}
              </For>
            </section>
          </Show>
        </div>
        <Show when={current() && isOn("agents")}>
          <div class="git-stuck">
            <span class="meta truncate grow">Stuck in a Git operation?</span>
            <AskGit root={current()?.root} />
          </div>
        </Show>
        <Show when={current()}>
          {(r) => (
            <CommitBox
              at={r()}
              all={projects()}
              busy={busy()}
              run={run}
              onPick={(root) => {
                setPicked(root);
                if (!isOpen(root)) fold(root);
              }}
              onTickAll={() => void stage(r(), sources(r()), true)}
            />
          )}
        </Show>
      </div>
    </div>
  );
}
