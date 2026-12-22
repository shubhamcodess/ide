/**
 * The history of a file, of some lines or of a method (northstar §9.5): its
 * versions on the left, what each one changed on the right. Up and Down step
 * through them, through renames too.
 */

import { createEffect, createMemo, createSignal, on, onCleanup, Show, untrack } from "solid-js";
import { ago } from "../core/estate";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { applyEditSet, undoRefactoring } from "../editor/apply";
import { openLog, said } from "../editor/branches";
import { headOf } from "../editor/compare";
import { type DiffHandle, showDiff } from "../editor/diffKit";
import { unix } from "../editor/doc";
import { copyText } from "../editor/gitActions";
import type { LogCommit } from "../editor/graph";
import { openTimeline } from "../editor/history";
import { filesTick, gitTick, openEditors } from "../editor/state";
import { Grip, remembered } from "../kit/Grip";
import { Icon } from "../kit/icons";
import { revealRow, VirtualList } from "../kit/VirtualList";
import { DiffLayout, DiffStat, unified } from "./diff";
import type { ViewProps } from "./registry";

const ROW = 40;
const PAGE = 200;
const [width, setWidth] = remembered("history", 320);

interface Line {
  kind: " " | "+" | "-";
  old?: number;
  new?: number;
  text: string;
}
interface Version extends LogCommit {
  path: string;
  old_path?: string;
  status: string;
  added: number;
  removed: number;
  part?: { hunks: { old_start: number; new_start: number; lines: Line[] }[] };
}
/** What is in the file now and in no commit. */
const NOW = "now";

interface Sides {
  of: string;
  before: string;
  after: string;
  start?: { old: number; new: number };
}
/** The chosen lines before and after one commit, as git followed them. */
function partOf(v: Version): Omit<Sides, "of"> {
  const lines = v.part?.hunks.flatMap((h) => h.lines) ?? [];
  const side = (not: string) =>
    lines
      .filter((l) => l.kind !== not)
      .map((l) => l.text)
      .join("\n");
  const first = v.part?.hunks[0];
  return {
    before: side("+"),
    after: side("-"),
    start: { old: Math.max(1, first?.old_start ?? 1), new: Math.max(1, first?.new_start ?? 1) },
  };
}

export function History(props: ViewProps) {
  let list: HTMLDivElement | undefined;
  let host: HTMLDivElement | undefined;
  const p = () => props.view.props ?? {};
  const root = () => p().root ?? "";
  const lines = () => !!p().from;
  const [limit, setLimit] = createSignal(PAGE);
  const [on_, setOn] = createSignal("");
  /** Against the file as it is now, instead of the version before. */
  const [toNow, setToNow] = createSignal(false);
  const what = createMemo(() => `${root()}\n${p().path}\n${p().from}\n${p().to}`);
  createEffect(
    on(what, () => {
      setLimit(PAGE);
      setOn("");
      setToNow(false);
    }),
  );

  const [read] = createRead(
    () => ({ key: what(), limit: limit(), tick: gitTick(), files: filesTick() }),
    async (q) => {
      const { path, from, to, file } = p();
      const [h, now] = await Promise.all([
        call<{ commits: Version[]; more: boolean }>(
          "git.history",
          {
            root: root(),
            path,
            limit: q.limit,
            ...(from ? { from: Number(from), to: Number(to) } : {}),
          },
          120_000,
        ),
        from ? null : headOf(file ?? `${root()}/${path}`).catch(() => null),
      ]);
      return { key: q.key, ...h, head: now?.text ?? null };
    },
  );
  const known = () => {
    const r = read.error ? undefined : read.latest;
    return r?.key === what() ? r : undefined;
  };
  /** The file's text now, saved or not. */
  const [text] = createRead(
    () => ({ file: p().file ?? "", tick: gitTick(), files: filesTick() }),
    async ({ file }) => {
      const open = openEditors.get(file);
      if (open) return open.text();
      const cut = file.lastIndexOf("/");
      return call<{ text: string | null }>("file.read", {
        root: file.slice(0, cut),
        path: file.slice(cut + 1),
      }).then(
        (r) => r.text ?? "",
        () => null,
      );
    },
  );
  const nowText = () => (text.error ? null : (text.latest ?? null));
  const rows = createMemo((): (Version | typeof NOW)[] => {
    const k = known();
    if (!k) return [];
    const now = nowText();
    // Line ends alone are no change: an open file has `\n`, whatever is on disk.
    const own = !lines() && now !== null && k.head !== null && unix(k.head) !== unix(now);
    return own ? [NOW, ...k.commits] : k.commits;
  });
  const idOf = (r: Version | typeof NOW | undefined) => (r === NOW || !r ? (r ?? "") : r.sha);
  const at = createMemo(() => rows().findIndex((r) => idOf(r) === on_()));
  const current = () => rows()[at()];
  // The newest one is open from the start; a choice stays while the list grows.
  createEffect(() => {
    if (rows().length && at() < 0) setOn(idOf(rows()[0]));
  });
  const move = (i: number) => {
    const to = Math.max(0, Math.min(rows().length - 1, i));
    setOn(idOf(rows()[to]));
    revealRow(list, to, ROW);
  };

  const fileAt = (rev: string | undefined, path: string) =>
    rev
      ? call<{ text: string | null; binary: boolean }>("git.file", {
          root: root(),
          path,
          rev,
        }).then((f) => {
          if (f.binary) throw new Error("This file is not text.");
          return f.text ?? "";
        })
      : Promise.resolve("");
  const sidesOf = async (
    v: Version | typeof NOW,
    now: string | null,
  ): Promise<Omit<Sides, "of">> => {
    if (v === NOW) return { before: known()?.head ?? "", after: now ?? "" };
    if (now === null && lines()) return partOf(v);
    if (now !== null) return { before: await fileAt(v.sha, v.path), after: now };
    const [before, after] = await Promise.all([
      v.status === "added" ? "" : fileAt(v.parents[0], v.old_path ?? v.path),
      v.status === "deleted" ? "" : fileAt(v.sha, v.path),
    ]);
    return { before, after };
  };
  const [sides] = createRead(
    () => {
      const v = current();
      return v ? { v, now: v === NOW || toNow() ? (nowText() ?? "") : null } : null;
    },
    async ({ v, now }): Promise<Sides> => ({
      of: `${idOf(v)} ${now === null}`,
      ...(await sidesOf(v, now)),
    }),
  );
  const [diff, setDiff] = createSignal<DiffHandle | null>(null);
  createEffect(() => {
    const s = sides.error ? undefined : sides();
    const one = unified();
    if (!s || !host) return;
    setDiff(showDiff(host, untrack(diff), { ...s, path: p().path ?? "", unified: one }));
  });
  onCleanup(() => diff()?.destroy());

  /** Puts a version's text into the file as one change that can be taken back. */
  const bringBack = async (v: Version) => {
    const file = p().file ?? "";
    try {
      const [old, now] = [await fileAt(v.sha, v.path), nowText()];
      if (now === null) throw new Error("The file is not there any more.");
      const all = now.split("\n");
      const end = { line: all.length - 1, col: all.at(-1)?.length ?? 0 };
      const done = await applyEditSet(
        {
          changes: [
            {
              kind: "text",
              path: file,
              edits: [{ range: { start: { line: 0, col: 0 }, end }, text: old }],
            },
          ],
          edits: 1,
          files: 1,
        },
        "Bring a version back",
        { expect: { [file]: now } },
      );
      if (done)
        notify({
          kind: "success",
          text: `The file is as it was in ${v.sha.slice(0, 8)}.`,
          actions: [{ label: "Undo", run: () => void undoRefactoring() }],
        });
    } catch (e) {
      notify({ kind: "error", text: said(e) });
    }
  };
  const menu = (v: Version): MenuEntry[] => [
    { label: "Show the whole commit", run: () => openLog(root(), v.sha) },
    {
      label: "Compare with the file as it is now",
      run: () => {
        setOn(v.sha);
        setToNow(true);
      },
    },
    {
      label: "Bring this version of the file back",
      disabled: v.status === "deleted",
      run: () => void bringBack(v),
    },
    "-",
    { label: "Copy the commit id", run: () => void copyText(v.sha, v.sha.slice(0, 8)) },
    { label: "Copy the message", run: () => void copyText(v.subject, "the message") },
  ];
  const label = () => {
    const v = current();
    if (!v) return "";
    if (v === NOW) return "Last commit → now";
    const id = v.sha.slice(0, 8);
    return toNow() ? `${id} → now` : `Before → ${id}`;
  };

  return (
    <div class="diff-view">
      <div class="diff-bar">
        <span class="strong truncate" title={p().path}>
          {p().path?.split("/").pop()}
          <Show when={p().name}>
            <span class="fg3">, {p().name}</span>
          </Show>
        </span>
        <span class="fg3">
          {known()
            ? `${known()?.commits.length}${known()?.more ? "+" : ""} ${known()?.commits.length === 1 ? "commit" : "commits"}`
            : ""}
        </span>
        <span class="grow" />
        <span class="fg3 truncate diff-label">{label()}</span>
        <button
          type="button"
          class="icon-btn"
          aria-label="Newer version"
          title="Newer version (↑ in the list)"
          disabled={at() <= 0}
          onClick={() => move(at() - 1)}
        >
          <Icon name="up" size={14} />
        </button>
        <button
          type="button"
          class="icon-btn"
          aria-label="Older version"
          title="Older version (↓ in the list)"
          disabled={at() < 0 || at() >= rows().length - 1}
          onClick={() => move(at() + 1)}
        >
          <Icon name="down" size={14} />
        </button>
        <div class="segmented">
          <button
            type="button"
            class="btn sm"
            classList={{ on: !toNow() }}
            aria-pressed={!toNow()}
            title="What this commit changed"
            onClick={() => setToNow(false)}
          >
            This change
          </button>
          <button
            type="button"
            class="btn sm"
            classList={{ on: toNow() }}
            aria-pressed={toNow()}
            title="Everything that is different in the file since then"
            onClick={() => setToNow(true)}
          >
            Since then
          </button>
        </div>
        <DiffLayout />
        <button
          type="button"
          class="icon-btn"
          aria-label="Timeline of this file"
          title="Timeline of this file"
          onClick={() => openTimeline(root(), p().path)}
        >
          <Icon name="clock" size={14} />
        </button>
      </div>
      <Show
        when={rows().length}
        fallback={
          <div class="view-empty">
            {read.error
              ? said(read.error)
              : known()
                ? "This file is in no commit yet."
                : "Reading the history…"}
          </div>
        }
      >
        <div class="hist-main">
          <div class="hist-side" style={{ "flex-basis": `${width()}px` }}>
            <VirtualList
              items={rows()}
              rowHeight={ROW}
              role="listbox"
              label="Versions"
              class="hist-list"
              activeId={at() >= 0 ? `${props.view.id}-${at()}` : undefined}
              ref={(el) => {
                list = el;
                el.addEventListener(
                  "scroll",
                  () => {
                    if (!known()?.more || read.loading) return;
                    if (el.scrollTop + el.clientHeight > el.scrollHeight - 20 * ROW)
                      setLimit(limit() + PAGE * 2);
                  },
                  { passive: true },
                );
              }}
              onKeyDown={(e) => {
                const page = Math.max(1, Math.floor((list?.clientHeight ?? 400) / ROW) - 1);
                const to: Record<string, number> = {
                  ArrowDown: at() + 1,
                  ArrowUp: at() - 1,
                  PageDown: at() + page,
                  PageUp: at() - page,
                  Home: 0,
                  End: rows().length - 1,
                };
                const i = to[e.key];
                if (i === undefined) return;
                e.preventDefault();
                move(i);
              }}
            >
              {(v, i) => (
                <button
                  type="button"
                  role="option"
                  id={`${props.view.id}-${i}`}
                  tabIndex={-1}
                  aria-selected={idOf(v) === on_()}
                  class="row tree-row hist-row"
                  classList={{ on: idOf(v) === on_() }}
                  title={v === NOW ? undefined : `${v.subject}\n${v.path}`}
                  onClick={() => {
                    setOn(idOf(v));
                    list?.focus();
                  }}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    if (v === NOW) return;
                    setOn(v.sha);
                    openContextMenu(e.clientX, e.clientY, menu(v));
                  }}
                >
                  <Show
                    when={v !== NOW ? v : undefined}
                    fallback={<span class="hist-top strong">Now, not committed</span>}
                  >
                    {(c) => (
                      <>
                        <span class="hist-top">
                          <span class="grow truncate">{c().subject}</span>
                          <DiffStat added={c().added} removed={c().removed} />
                        </span>
                        <span class="hist-by meta">
                          <span class="truncate">{c().author}</span>
                          <Show when={c().old_path}>
                            <span class="truncate hist-was">
                              was {c().old_path?.split("/").pop()}
                            </span>
                          </Show>
                          <span class="grow" />
                          <span class="num" title={new Date(c().date).toLocaleString()}>
                            {ago(c().date)}
                          </span>
                        </span>
                      </>
                    )}
                  </Show>
                </button>
              )}
            </VirtualList>
          </div>
          <Grip
            label="Width of the versions"
            size={width()}
            min={200}
            max={700}
            grows="right"
            set={setWidth}
          />
          <div class="hist-diff">
            <Show when={sides.error}>
              <div class="view-empty">{said(sides.error)}</div>
            </Show>
            <div
              class="diff-host cm-host"
              classList={{ gone: !!sides.error }}
              ref={(el) => {
                host = el;
              }}
            />
          </div>
        </div>
      </Show>
    </div>
  );
}
