/** The Local history part of the Git panel: what the app kept of the open file, or of the project. */
import { createMemo, createSignal, For, Show } from "solid-js";
import { ago } from "../core/estate";
import { type FileRow, fileView, treeRows } from "../core/fileRows";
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
import { FileIcon } from "../kit/fileIcons";
import { Icon } from "../kit/icons";
import { Rows } from "../kit/Rows";
import { fileKind } from "./fileKinds";
import { FolderRow, indent } from "./folderRow";
import { bringVersion, pastMenu, RowText, time } from "./pastRows";

const SHOWN = 150;
interface Kept {
  path: string;
  versions: Version[];
}
type DirRow = Extract<FileRow<Kept>, { kind: "dir" }>;
type FileOnly = Extract<FileRow<Kept>, { kind: "file" }>;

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
  const version = (r: Row, dir: boolean) =>
    r.kind === "version" ? r.v : r.kind === "group" && !dir ? r.of[0] : undefined;
  /** To its page, on this row: what it changed, or all that is different since. */
  const show = (r: Row, at: { path: string; dir: boolean }, now = false) => {
    const v = version(r, at.dir);
    if (v) openLocalHistory(v.path, false, { pick: r.kind === "group" ? r.id : `v${v.id}`, now });
    else openLocalHistory(at.path, at.dir, { pick: r.id, now });
  };
  /** Every file with a kept change, newest version first. */
  const files = createMemo(() => {
    const by = new Map<string, Version[]>();
    for (const v of known()?.versions ?? []) {
      const of = by.get(v.path);
      if (of) of.push(v);
      else by.set(v.path, [v]);
    }
    return [...by].map(([path, versions]): Kept => ({ path, versions }));
  });
  const tree = createMemo(() => {
    const from = (path()?.length ?? 0) + 1;
    return treeRows(
      files(),
      (f) => f.path.slice(from),
      (d) => !open().has(`d:${d}`),
    );
  });
  const Line = (props: { r: Row; dir: boolean; path: string; depth?: number }) => (
    // biome-ignore lint/a11y/noStaticElementInteractions: the page of the history offers the same
    <div
      class="past-row"
      classList={{ inside: props.r.kind === "version" && !!props.r.inside }}
      style={indent(props.depth ?? 0)}
      onContextMenu={(e) => {
        e.preventDefault();
        openContextMenu(
          e.clientX,
          e.clientY,
          pastMenu(props.r, {
            path: props.path,
            dir: props.dir,
            again,
            compare: () => show(props.r, props, true),
          }),
        );
      }}
    >
      <button
        type="button"
        class="past-says"
        title={
          props.r.kind === "version" ? `${props.r.v.path}\n${time(props.r.at)}` : time(props.r.at)
        }
        onClick={() => show(props.r, props)}
      >
        <RowText r={props.r} dir={props.dir} toggle={() => toggle(props.r.id)} />
      </button>
      <Show when={version(props.r, props.dir) && !version(props.r, props.dir)?.gone}>
        <button
          type="button"
          class="git-act"
          title="Compare with the file as it is now"
          aria-label="Compare with the file as it is now"
          onClick={() => show(props.r, props, true)}
        >
          <Icon name="compare" size={14} />
        </button>
        <button
          type="button"
          class="git-act"
          title="Bring this version back"
          aria-label="Bring this version back"
          onClick={() => {
            const v = version(props.r, props.dir);
            if (v) void bringVersion(v, again);
          }}
        >
          <Icon name="back" size={14} />
        </button>
      </Show>
    </div>
  );
  /** A file of the tree; its versions are below it when open. */
  const FileOf = (props: { of: Kept; depth: number }) => {
    const id = `f:${props.of.path}`;
    const last = () => props.of.versions[0] as Version;
    return (
      <>
        {/* biome-ignore lint/a11y/noStaticElementInteractions: the button does the main thing */}
        <div
          class="row change-row"
          style={indent(props.depth)}
          onContextMenu={(e) => {
            e.preventDefault();
            openContextMenu(e.clientX, e.clientY, [
              {
                label: "Local history of the file",
                icon: "clock",
                run: () => openLocalHistory(props.of.path),
              },
            ]);
          }}
        >
          <button
            type="button"
            class="space-toggle"
            aria-expanded={open().has(id)}
            title={props.of.path}
            onClick={() => toggle(id)}
          >
            <Icon name="chevron" size={12} class={open().has(id) ? "" : "rot"} />
            <FileIcon kind={fileKind(props.of.path)} />
            <span class="truncate" classList={{ fg3: last().gone }}>
              {nameOf(props.of.path)}
            </span>
            <span class="num fg3">{props.of.versions.length}</span>
          </button>
          <span class="num fg3 past-when" title={time(last().at)}>
            {ago(new Date(last().at).toISOString())}
          </span>
        </div>
        <Show when={open().has(id)}>
          <For each={rowsOf(props.of.versions, [], true, open())}>
            {(r) => <Line r={r} dir={false} path={props.of.path} depth={props.depth + 1} />}
          </For>
        </Show>
      </>
    );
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
      <div class="scroll grow past-tree">
        <Show
          when={rows().length}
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
          <Show
            when={dir() && fileView() === "tree"}
            fallback={
              <For each={rows()}>{(r) => <Line r={r} dir={dir()} path={path() ?? ""} />}</For>
            }
          >
            <Rows each={tree()} by={(x) => x.id}>
              {(x) =>
                x().kind === "dir" ? (
                  <FolderRow
                    name={(x() as DirRow).name}
                    path={(x() as DirRow).path}
                    depth={x().depth}
                    count={(x() as DirRow).files.length}
                    open={(x() as DirRow).open}
                    toggle={() => toggle(x().id)}
                    onMenu={(at, y) =>
                      openContextMenu(at, y, [
                        {
                          label: "Local history of the folder",
                          icon: "clock",
                          run: () =>
                            openLocalHistory(`${path() ?? ""}/${(x() as DirRow).path}`, true),
                        },
                      ])
                    }
                  />
                ) : (
                  <FileOf of={(x() as FileOnly).f} depth={x().depth} />
                )
              }
            </Rows>
          </Show>
        </Show>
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
