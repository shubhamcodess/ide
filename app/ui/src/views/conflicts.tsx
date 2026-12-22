/**
 * The conflict editor (U4b): the files that clash, and the open one as mine,
 * result and theirs. What only one side changed is merged already.
 */

import { createEffect, createMemo, createSignal, For, on, onCleanup, Show } from "solid-js";
import { setViewProps } from "../core/layout";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { act, said, short } from "../editor/branches";
import { type ConflictDraft, type ConflictHandle, mountConflict } from "../editor/conflictKit";
import { hasMarkers, linesOf, rebuildWith, type Side, type Span } from "../editor/merge3";
import { noticeOutside, type RepoState, runInTerminal, stateOf } from "../editor/replay";
import { gitTick } from "../editor/state";
import { FileIcon } from "../kit/fileIcons";
import { Icon } from "../kit/icons";
import { Mid } from "../kit/Mid";
import { fileKind } from "./fileKinds";
import { HalfDone } from "./halfDone";
import type { ViewProps } from "./registry";

interface Clash {
  path: string;
  kind: string;
  binary: boolean;
  base: string | null;
  ours: string | null;
  theirs: string | null;
  merged: string | null;
}
interface Party {
  name: string;
  rev: string | null;
  mine: boolean;
}
interface Clashes {
  state: string | null;
  sides: { ours: Party; theirs: Party };
  files: Clash[];
}
interface Read {
  root: string;
  at: RepoState;
  clashes: Clashes;
}
interface Blame {
  lines: { sha: string; line: number }[];
  commits: Record<string, { author: string; summary: string }>;
}

/** Unfinished answers, kept while the app is open: by repository, step and file. */
const drafts = new Map<string, { from: string; draft: ConflictDraft }>();
/** Files settled at this step, so they stay in the list. */
const [settled, setSettled] = createSignal<Record<string, string[]>>({});

export function Conflicts(props: ViewProps) {
  const root = () => props.view.props?.root ?? "";
  // Both at once: the answers belong to the step they were read at.
  const [data] = createRead(
    () => (root() ? { root: root(), tick: gitTick() } : null),
    async (q): Promise<Read | undefined> => {
      const [at, clashes] = await Promise.all([
        stateOf(q.root),
        call<Clashes>("git.conflicts", { root: q.root }, 60_000),
      ]);
      return { root: q.root, at, clashes };
    },
  );
  const read = () => (data.error || data.latest?.root !== root() ? undefined : data.latest);
  noticeOutside(read);
  const at = () => read()?.at;
  const now = () => read()?.clashes;
  /** One stop of one operation: answers belong to it alone. */
  const step = () => `${root()}\n${at()?.state}\n${at()?.stopped_at ?? at()?.head}`;
  const done = () =>
    (settled()[step()] ?? []).filter((p) => !now()?.files.some((f) => f.path === p));
  const picked = () => props.view.props?.file ?? "";
  const pick = (path: string) => setViewProps(props.view.id, { file: path });
  const file = createMemo(
    () => now()?.files.find((f) => f.path === picked()) ?? now()?.files[0],
    undefined,
    // Read again but the same: what is being typed stays.
    { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) },
  );
  const mineIs = (): "ours" | "theirs" => (now()?.sides.ours.mine ? "ours" : "theirs");
  const theirsIs = (): "ours" | "theirs" => (mineIs() === "ours" ? "theirs" : "ours");
  const nameOf = (side: Side) => now()?.sides[side === "mine" ? mineIs() : theirsIs()].name ?? "";

  const [open, setOpen] = createSignal(0);
  const [clashes, setClashes] = createSignal(0);
  const [base, setBase] = createSignal(false);
  const [answered, setAnswered] = createSignal(false);
  let host: HTMLDivElement | undefined;
  let kit: ConflictHandle | null = null;
  let shown: { key: string; from: string } | null = null;
  const keep = () => {
    if (kit && shown) drafts.set(shown.key, { from: shown.from, draft: kit.draft() });
  };
  const close = () => {
    keep();
    kit?.destroy();
    kit = null;
    shown = null;
  };
  onCleanup(close);

  const text = (f: Clash) => !f.binary && f.ours !== null && f.theirs !== null;
  const blames = new Map<string, Promise<Blame>>();
  const who =
    (f: Clash) =>
    async (side: Side, [from, to]: Span) => {
      const rev = now()?.sides[side === "mine" ? mineIs() : theirsIs()].rev;
      if (!rev) return "";
      const key = `${rev}\n${f.path}`;
      let b = blames.get(key);
      if (!b) {
        b = call<Blame>("git.blame", { root: root(), path: f.path, rev }, 60_000);
        blames.set(key, b);
      }
      const { lines, commits } = await b;
      const shas = [
        ...new Set(lines.filter((l) => l.line > from && l.line <= to).map((l) => l.sha)),
      ];
      const c = commits[shas[0] ?? ""];
      if (!c) return "";
      return `${c.author}: ${c.summary}${shas.length > 1 ? ` and ${shas.length - 1} more` : ""}`;
    };
  const fresh = (f: Clash, draft?: ConflictDraft, answer?: string[]) => {
    kit?.destroy();
    kit = null;
    if (!host) return;
    kit = mountConflict(host, {
      path: f.path,
      base: linesOf(f.base ?? ""),
      mine: linesOf(f[mineIs()] ?? ""),
      theirs: linesOf(f[theirsIs()] ?? ""),
      draft,
      answer,
      who: who(f),
      onChange: setOpen,
    });
    setClashes(kit.clashes);
    if (base()) kit.showBase(true);
  };
  createEffect(
    on([file, () => !!at()], ([f, ready]) => {
      close();
      setAnswered(false);
      if (!f || !ready || !text(f)) return;
      const key = `${step()}\n${f.path}`;
      const from = f.merged ?? "";
      queueMicrotask(() => {
        const old = drafts.get(key);
        shown = { key, from };
        // Without marks the file has its answer: remembered by git, or typed elsewhere.
        const whole = f.merged !== null && !hasMarkers(f.merged);
        setAnswered(whole);
        if (old?.from === from) fresh(f, old.draft);
        else fresh(f, undefined, whole ? linesOf(f.merged ?? "") : undefined);
      });
    }),
  );

  const settle = (f: Clash, how: Record<string, unknown>) =>
    act(async () => {
      const key = step();
      await call("git.resolve", { root: root(), path: f.path, ...how });
      drafts.delete(`${key}\n${f.path}`);
      shown = null;
      setSettled({ ...settled(), [key]: [...new Set([...(settled()[key] ?? []), f.path])] });
      pick("");
      return undefined;
    });
  const save = (f: Clash) => {
    if (!kit) return;
    if (open()) {
      kit.step(1, true);
      notify({ kind: "info", text: "Choose or type an answer for this clash first." });
      return;
    }
    const eol = (f.ours ?? f.theirs ?? "").includes("\r\n") ? "\r\n" : "\n";
    const out = kit.text();
    if (hasMarkers(out)) {
      notify({ kind: "error", text: "Git's marks (<<<<<<<) are still in the result." });
      return;
    }
    void settle(f, { text: out.replace(/\n/g, eol), expect: f.merged ?? undefined });
  };
  const again = (path: string, forget = false) =>
    void act(async () => {
      drafts.delete(`${step()}\n${path}`);
      shown = null;
      await call("git.reopen", { root: root(), path, forget });
      pick(path);
      return undefined;
    });
  const takeWhole = (f: Clash, side: Side) =>
    void settle(f, { take: side === "mine" ? mineIs() : theirsIs() });
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "F7") {
      e.preventDefault();
      kit?.step(e.shiftKey ? -1 : 1);
    } else if (e.altKey && !e.ctrlKey && !e.metaKey && /^Digit[123]$/.test(e.code)) {
      e.preventDefault();
      kit?.take(e.code === "Digit1" ? "mine" : e.code === "Digit2" ? "both" : "theirs");
    }
  };
  /** One side deleted it, or it cannot be merged as text. */
  const why = (f: Clash) => {
    const mine = f[mineIs()] !== null || f.binary;
    const theirs = f[theirsIs()] !== null || f.binary;
    if (f.kind.startsWith("deleted"))
      return mine && !(f.kind === "deleted_by_us" && mineIs() === "ours")
        ? "You changed this file; the other side deleted it."
        : "You deleted this file; the other side changed it.";
    if (!mine || !theirs) return "Only one side has this file.";
    return "This file is not plain UTF-8 text, or is very large: one side is taken whole.";
  };
  const gone = (f: Clash, side: Side) => {
    const s = side === "mine" ? mineIs() : theirsIs();
    return (
      (f.kind === "deleted_by_us" && s === "ours") ||
      (f.kind === "deleted_by_them" && s === "theirs")
    );
  };

  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: F7 moves between clashes, ⌥1–3 choose
    <div class="cf" onKeyDown={onKey}>
      <Show when={at()?.state || at()?.bisect ? at() : undefined}>
        {(s) => <HalfDone root={root()} at={s()} solving />}
      </Show>
      <div class="cf-body">
        <nav class="cf-files" aria-label="Files that clash">
          <div class="cf-files-head">
            <Mid text={short(root())} class="strong" />
            <span class="meta num">
              {done().length} of {done().length + (now()?.files.length ?? 0)} settled
            </span>
          </div>
          <div class="scroll grow">
            <For each={now()?.files ?? []}>
              {(f) => (
                <button
                  type="button"
                  class="row tree-row cf-file"
                  classList={{ on: file()?.path === f.path }}
                  aria-current={file()?.path === f.path}
                  title={f.path}
                  onClick={() => pick(f.path)}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    openContextMenu(e.clientX, e.clientY, [
                      { label: "Take all of mine", run: () => takeWhole(f, "mine") },
                      { label: "Take all of theirs", run: () => takeWhole(f, "theirs") },
                      "-",
                      { label: "Start over", run: () => again(f.path, true) },
                    ]);
                  }}
                >
                  <Icon name="alert" size={14} class="s-warn" />
                  <FileIcon kind={fileKind(f.path)} />
                  <span class="truncate">{f.path.split("/").pop()}</span>
                  <span class="meta truncate">{f.path.split("/").slice(0, -1).join("/")}</span>
                </button>
              )}
            </For>
            <For each={done()}>
              {(p) => (
                <button
                  type="button"
                  class="row tree-row cf-file done"
                  title={`${p}\nSettled. Click to open it again.`}
                  onClick={() => again(p)}
                >
                  <Icon name="check" size={14} class="s-ok" />
                  <span class="truncate">{p.split("/").pop()}</span>
                  <span class="meta truncate">{p.split("/").slice(0, -1).join("/")}</span>
                </button>
              )}
            </For>
          </div>
        </nav>
        <div class="cf-main">
          <Show
            when={file()}
            fallback={
              <div class="view-empty">
                {data.error
                  ? said(data.error)
                  : !now()
                    ? "Reading the files…"
                    : at()?.state
                      ? "Everything is settled. Go on from the bar above."
                      : "Nothing clashes."}
              </div>
            }
          >
            {(f) => (
              <>
                <div class="diff-bar">
                  <span class="strong truncate" title={f().path}>
                    {f().path.split("/").pop()}
                  </span>
                  <Show when={text(f())}>
                    <span class="fg3 truncate" role="status">
                      {answered()
                        ? "Already answered: remembered from last time, or typed. Check it."
                        : open()
                          ? `${open()} of ${clashes()} ${clashes() === 1 ? "clash" : "clashes"} open`
                          : "Nothing open"}
                    </span>
                  </Show>
                  <span class="grow" />
                  <Show when={text(f())}>
                    <Show
                      when={!answered()}
                      fallback={
                        <button
                          type="button"
                          class="btn ghost sm"
                          onClick={() => again(f().path, true)}
                        >
                          Forget it and start over
                        </button>
                      }
                    >
                      <button
                        type="button"
                        class="icon-btn"
                        aria-label="Previous clash"
                        title="Previous clash (⇧F7)"
                        onClick={() => kit?.step(-1)}
                      >
                        <Icon name="up" size={14} />
                      </button>
                      <button
                        type="button"
                        class="icon-btn"
                        aria-label="Next clash"
                        title="Next clash (F7)"
                        onClick={() => kit?.step(1)}
                      >
                        <Icon name="down" size={14} />
                      </button>
                      <button
                        type="button"
                        class="btn ghost sm"
                        classList={{ on: base() }}
                        aria-pressed={base()}
                        title="The lines as they were before either change"
                        onClick={() => {
                          setBase(!base());
                          kit?.showBase(base());
                        }}
                      >
                        Show before
                      </button>
                      <button
                        type="button"
                        class="icon-btn"
                        aria-label="More"
                        title="Take one side for all, or start over"
                        onClick={(e) => {
                          const b = e.currentTarget.getBoundingClientRect();
                          openContextMenu(b.left, b.bottom, [
                            { label: "Mine for every clash", run: () => kit?.takeAll("mine") },
                            { label: "Theirs for every clash", run: () => kit?.takeAll("theirs") },
                            "-",
                            { label: "Start over", run: () => fresh(f()) },
                          ]);
                        }}
                      >
                        <Icon name="more" size={14} />
                      </button>
                    </Show>
                    <button
                      type="button"
                      class="btn sm"
                      classList={{ primary: !open() }}
                      title={
                        open() ? "Clashes are still open" : "Save the result and settle the file"
                      }
                      onClick={() => save(f())}
                    >
                      Mark as settled
                    </button>
                  </Show>
                </div>
                <Show when={rebuildWith(f().path)}>
                  {(cmd) => (
                    <div class="cf-hint">
                      <span class="grow">
                        A tool writes this file. Take one side whole, then let the tool put it
                        right.
                      </span>
                      <button type="button" class="btn sm" onClick={() => takeWhole(f(), "mine")}>
                        Take mine
                      </button>
                      <button type="button" class="btn sm" onClick={() => takeWhole(f(), "theirs")}>
                        Take theirs
                      </button>
                      <button
                        type="button"
                        class="btn ghost sm"
                        title="In a terminal, once a side is taken"
                        onClick={() =>
                          void settle(f(), { take: theirsIs() }).then(() =>
                            runInTerminal(
                              `${root()}/${f().path.split("/").slice(0, -1).join("/")}`,
                              "Rebuild",
                              cmd(),
                            ),
                          )
                        }
                      >
                        Take theirs and run {cmd()}
                      </button>
                    </div>
                  )}
                </Show>
                <Show
                  when={text(f())}
                  fallback={
                    <div class="cf-choice">
                      <p>{why(f())}</p>
                      <div class="cf-choice-btns">
                        <button type="button" class="btn" onClick={() => takeWhole(f(), "mine")}>
                          {gone(f(), "mine") ? "Delete it, as I did" : "Keep my file"}
                        </button>
                        <button type="button" class="btn" onClick={() => takeWhole(f(), "theirs")}>
                          {gone(f(), "theirs") ? "Delete it, as they did" : "Take their file"}
                        </button>
                      </div>
                    </div>
                  }
                >
                  <div class="cf-heads">
                    <span class="truncate" title={nameOf("mine")}>
                      <span class="strong">Mine</span> <span class="fg3">{nameOf("mine")}</span>
                    </span>
                    <span class="truncate">
                      <span class="strong">Result</span>{" "}
                      <span class="fg3">what will be saved; type in it</span>
                    </span>
                    <span class="truncate" title={nameOf("theirs")}>
                      <span class="strong">Theirs</span> <span class="fg3">{nameOf("theirs")}</span>
                    </span>
                  </div>
                  <div
                    class="cf-cols cm-host"
                    ref={(el) => {
                      host = el;
                    }}
                  />
                </Show>
              </>
            )}
          </Show>
        </div>
      </div>
    </div>
  );
}
