/** The Local history part of the Git panel: what the app kept of the open file, or of the project. */
import { createMemo, createSignal, For, Show } from "solid-js";
import { openContextMenu } from "../core/menu";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { said } from "../editor/branches";
import {
  importHistory,
  type Label,
  nameOf,
  openLocalHistory,
  putLabel,
  type Row,
  restoreDeleted,
  rowsOf,
  type Version,
} from "../editor/localHistory";
import { activeFile, filesTick, gitTick, savedAt, workTick } from "../editor/state";
import { Icon } from "../kit/icons";
import { bringVersion, pastMenu, RowText, time } from "./pastRows";

const SHOWN = 150;

export function Past(props: { root?: string }) {
  const [whole, setWhole] = createSignal(false);
  const [open, setOpen] = createSignal<ReadonlySet<string>>(new Set());
  const [tick, setTick] = createSignal(0);
  const again = () => setTick(tick() + 1);
  const file = () => {
    const f = activeFile();
    return f ? `${f.root.replace(/[\\/]+$/, "")}/${f.path}` : undefined;
  };
  const dir = () => whole() || !file();
  const path = () => (dir() ? props.root?.replace(/[\\/]+$/, "") : file());
  const [read] = createRead(
    () => {
      const at = path();
      return at
        ? { at, tick: [tick(), filesTick(), savedAt(), gitTick(), workTick()].join() }
        : null;
    },
    async ({ at }) => ({
      at,
      ...(await call<{ versions: Version[]; labels: Label[]; more: boolean }>(
        "localhistory.timeline",
        { path: at, limit: SHOWN },
        30_000,
      )),
    }),
  );
  const known = () => {
    const r = read.error ? undefined : read.latest;
    return r?.at === path() ? r : undefined;
  };
  const rows = createMemo(() => {
    const k = known();
    return k ? rowsOf(k.versions, k.labels, !dir(), open()) : [];
  });
  const toggle = (id: string) => {
    const next = new Set(open());
    if (!next.delete(id)) next.add(id);
    setOpen(next);
  };
  const version = (r: Row) =>
    r.kind === "version" ? r.v : r.kind === "group" && !dir() ? r.of[0] : undefined;
  /** To its page, on this row: what it changed, or all that is different since. */
  const show = (r: Row, now = false) => {
    const v = version(r);
    if (v) openLocalHistory(v.path, false, { pick: r.kind === "group" ? r.id : `v${v.id}`, now });
    else openLocalHistory(path() ?? "", dir(), { pick: r.id, now });
  };
  return (
    <>
      <div class="sync-bar">
        <div class="segmented">
          <button
            type="button"
            class="btn sm"
            classList={{ on: !dir() }}
            aria-pressed={!dir()}
            disabled={!file()}
            title={file() ? "Versions of the open file" : "No file is open"}
            onClick={() => setWhole(false)}
          >
            Open file
          </button>
          <button
            type="button"
            class="btn sm"
            classList={{ on: dir() }}
            aria-pressed={dir()}
            title="Every change in the project"
            onClick={() => setWhole(true)}
          >
            Project
          </button>
        </div>
        <span class="meta truncate grow" title={path()}>
          {nameOf(path() ?? "")}
        </span>
        <button
          type="button"
          class="icon-btn"
          title="More"
          aria-label="More for local history"
          aria-haspopup="menu"
          disabled={!path()}
          onClick={(e) => {
            const el = e.currentTarget;
            const at = el.getBoundingClientRect();
            const p = path() ?? "";
            openContextMenu(
              at.right,
              at.bottom + 3,
              [
                {
                  label: "Open as a page",
                  icon: "expand",
                  run: () => openLocalHistory(p, dir()),
                },
                "-",
                { label: "Put a label…", icon: "bookmark", run: () => putLabel(p, again) },
                {
                  label: "Restore deleted files…",
                  icon: "back",
                  disabled: !props.root,
                  run: () => void restoreDeleted(props.root ?? ""),
                },
                {
                  label: "Import from a file…",
                  disabled: !dir(),
                  reason: "For the project, not for one file",
                  run: () => void importHistory(p, again),
                },
              ],
              { back: el },
            );
          }}
        >
          <Icon name="more" size={14} />
        </button>
      </div>
      <div class="scroll grow">
        <For
          each={rows()}
          fallback={
            <div class="view-empty">
              {!path()
                ? "Open a file or a project to see its versions."
                : read.error
                  ? said(read.error)
                  : known()
                    ? "Nothing is kept yet. Each change is, from now on."
                    : "Loading…"}
            </div>
          }
        >
          {(r) => (
            // biome-ignore lint/a11y/noStaticElementInteractions: the page of the history offers the same
            <div
              class="past-row"
              classList={{ inside: r.kind === "version" && !!r.inside }}
              onContextMenu={(e) => {
                e.preventDefault();
                openContextMenu(
                  e.clientX,
                  e.clientY,
                  pastMenu(r, {
                    path: path() ?? "",
                    dir: dir(),
                    again,
                    compare: () => show(r, true),
                  }),
                );
              }}
            >
              <button
                type="button"
                class="past-says"
                title={r.kind === "version" ? `${r.v.path}\n${time(r.at)}` : time(r.at)}
                onClick={() => show(r)}
              >
                <RowText r={r} dir={dir()} toggle={() => toggle(r.id)} />
              </button>
              <Show when={version(r) && !version(r)?.gone}>
                <button
                  type="button"
                  class="git-act"
                  title="Compare with the file as it is now"
                  aria-label="Compare with the file as it is now"
                  onClick={() => show(r, true)}
                >
                  <Icon name="compare" size={14} />
                </button>
                <button
                  type="button"
                  class="git-act"
                  title="Bring this version back"
                  aria-label="Bring this version back"
                  onClick={() => {
                    const v = version(r);
                    if (v) void bringVersion(v, again);
                  }}
                >
                  <Icon name="back" size={14} />
                </button>
              </Show>
            </div>
          )}
        </For>
        <Show when={known()?.more}>
          <button
            type="button"
            class="btn ghost sm past-more"
            onClick={() => openLocalHistory(path() ?? "", dir())}
          >
            Show older versions
          </button>
        </Show>
      </div>
    </>
  );
}
