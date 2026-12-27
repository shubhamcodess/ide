/** The Shelf and Stash parts of the Git panel: what was put aside, and the ways back. */
import { createMemo, createSignal, For, type JSX, Show } from "solid-js";
import { ago } from "../core/estate";
import { type FileRow, fileRows, fileView } from "../core/fileRows";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { said, short } from "../editor/branches";
import {
  bringBack,
  type Item,
  type KeptFile,
  putAside,
  removeKept,
  renameShelf,
  type Shelf,
  type Stashed,
  shelveAgain,
  showKept,
  type Where,
} from "../editor/shelf";
import { gitTick } from "../editor/state";
import { FileIcon } from "../kit/fileIcons";
import { Icon } from "../kit/icons";
import { Rows } from "../kit/Rows";
import { fileKind } from "./fileKinds";
import { FolderRow, indent } from "./folderRow";

type DirRow = Extract<FileRow<KeptFile>, { kind: "dir" }>;
type FileOnly = Extract<FileRow<KeptFile>, { kind: "file" }>;

const WORD: Record<string, string> = {
  A: "new",
  M: "changed",
  D: "deleted",
  T: "type changed",
};
const NONE: Record<Where, string> = {
  shelf:
    "Nothing is on the shelf. Put changes there to work on something else, and bring them back when you like: all of them, or file by file.",
  stash: "There are no stashes. A stash is Git's own way to put changes aside.",
};

/** Several places of one repository see the same: each is shown once, in the first of them. */
export function inOrder(
  read: { root: string; shelves: Shelf[]; stashes: Stashed[] }[],
  kind: Where,
): { root: string; items: Item[] }[] {
  const seen = new Set<string>();
  return read.flatMap((r) => {
    const all: Item[] =
      kind === "shelf"
        ? r.shelves.map((it) => ({ root: r.root, kind: "shelf", it }))
        : r.stashes.map((it) => ({ root: r.root, kind: "stash", it }));
    const items = all.filter((x) => {
      const key = x.kind === "shelf" ? `${x.it.id} ${x.it.sha}` : x.it.sha;
      if (seen.has(key)) return false;
      seen.add(key);
      return true;
    });
    return items.length ? [{ root: r.root, items }] : [];
  });
}

export function KeptList(props: {
  kind: Where;
  /** Every repository of the workspace, the one at hand first. */
  roots: string[];
  at?: string;
}) {
  const [read] = createRead(
    () => ({ roots: props.roots, tick: gitTick() }),
    async ({ roots }) => {
      const out: { root: string; shelves: Shelf[]; stashes: Stashed[] }[] = [];
      let i = 0;
      // A few at a time: each is a program.
      const next = async (): Promise<void> => {
        const at = i++;
        const root = roots[at];
        if (root === undefined) return;
        const r = await call<{ shelves: Shelf[]; stashes: Stashed[] }>("git.kept", { root }).catch(
          (e) => {
            if (roots.length === 1) throw e;
            return { shelves: [], stashes: [] };
          },
        );
        out[at] = { root, ...r };
        await next();
      };
      await Promise.all(Array.from({ length: 6 }, next));
      return out;
    },
  );
  const [open, setOpen] = createSignal<ReadonlySet<string>>(new Set());
  const [went, setWent] = createSignal(false);
  const toggle = (id: string) => {
    const next = new Set(open());
    if (!next.delete(id)) next.add(id);
    setOpen(next);
  };
  const known = () => (read.error ? [] : (read.latest ?? []));
  const isDone = (x: Item) => x.kind === "shelf" && x.it.done;
  const groups = createMemo(() =>
    inOrder(known(), props.kind)
      .map((g) => ({ ...g, items: g.items.filter((x) => !isDone(x)) }))
      .filter((g) => g.items.length),
  );
  const done = createMemo(() =>
    inOrder(known(), props.kind)
      .flatMap((g) => g.items)
      .filter(isDone),
  );
  const verb = () => (props.kind === "shelf" ? "Shelve" : "Stash");
  const one = (x: Item) => (
    <One x={x} open={open().has(x.it.sha)} toggle={() => toggle(x.it.sha)} />
  );
  return (
    <>
      <div class="sync-bar">
        <span class="meta truncate grow">{props.at ? short(props.at) : "No project is open"}</span>
        <button
          type="button"
          class="btn ghost sm"
          disabled={!props.at}
          onClick={() => props.at && void putAside(props.kind, props.at)}
        >
          <Icon name={props.kind === "shelf" ? "shelf" : "layers"} size={13} />
          {verb()} changes…
        </button>
      </div>
      <div class="scroll grow">
        <Rows each={groups()} by={(g) => g.root}>
          {(g) => (
            <section class="kept-of">
              <Show when={props.roots.length > 1}>
                <h3>{short(g().root)}</h3>
              </Show>
              <For each={g().items}>{one}</For>
            </section>
          )}
        </Rows>
        <Show when={!groups().length}>
          <div class="view-empty">
            {read.error ? said(read.error) : read.latest ? NONE[props.kind] : "Loading…"}
          </div>
        </Show>
        <Show when={done().length}>
          <section class="kept-of went">
            <button
              type="button"
              class="space-toggle"
              aria-expanded={went()}
              title="They stay for 30 days after they were brought back or removed"
              onClick={() => setWent(!went())}
            >
              <Icon name="chevron" size={12} class={went() ? "" : "rot"} />
              <span>Brought back or removed</span>
              <span class="num fg3">{done().length}</span>
            </button>
            <Show when={went()}>
              <For each={done()}>{one}</For>
            </Show>
          </section>
        </Show>
      </div>
    </>
  );
}

function One(props: { x: Item; open: boolean; toggle: () => void }): JSX.Element {
  const it = () => props.x.it;
  const n = () => it().files.length;
  const menu = (): MenuEntry[] => {
    const x = props.x;
    if (x.kind === "shelf" && x.it.done)
      return [
        {
          label: "Put on the shelf again",
          icon: "shelf",
          run: () => void shelveAgain(x.root, x.it),
        },
        { label: "Bring back into the files", icon: "back", run: () => void bringBack(x) },
        "-",
        { label: "Delete for good…", icon: "trash", danger: true, run: () => void removeKept(x) },
      ];
    return [
      { label: "Bring back", icon: "back", run: () => void bringBack(x) },
      {
        label: `Bring back and keep it ${x.kind === "shelf" ? "on the shelf" : "in the stash"}`,
        run: () => void bringBack(x, { keep: true }),
      },
      "-",
      ...(x.kind === "shelf"
        ? [{ label: "Rename…", icon: "edit" as const, run: () => renameShelf(x.root, x.it) }]
        : []),
      {
        label: x.kind === "shelf" ? "Remove" : "Delete…",
        icon: "trash",
        danger: true,
        run: () => void removeKept(x),
      },
    ];
  };
  const fileMenu = (f: KeptFile): MenuEntry[] => [
    { label: "Show what changed", run: () => showKept(props.x, f) },
    { label: "Compare with the file as it is now", run: () => showKept(props.x, f, true) },
    "-",
    {
      label: "Bring back this file",
      icon: "back",
      run: () => void bringBack(props.x, { paths: [f.path] }),
    },
  ];
  const x = () => props.x;
  const [shut, setShut] = createSignal<ReadonlySet<string>>(new Set());
  const File = (props: { f: KeptFile; depth: number }) => (
    // biome-ignore lint/a11y/noStaticElementInteractions: the button beside it does the main thing
    <div
      class="row change-row"
      style={indent(props.depth)}
      onContextMenu={(e) => {
        e.preventDefault();
        openContextMenu(e.clientX, e.clientY, fileMenu(props.f));
      }}
    >
      <button
        type="button"
        class="change-name"
        title={props.f.path}
        onClick={() => showKept(x(), props.f)}
      >
        <FileIcon kind={fileKind(props.f.path)} />
        <span class="truncate">{props.f.path.split("/").pop()}</span>
        <Show when={fileView() === "list"}>
          <span class="meta truncate">{props.f.path.split("/").slice(0, -1).join("/")}</span>
        </Show>
      </button>
      <span
        class="change-mark"
        classList={{
          "df-add": props.f.status === "A",
          "df-del": props.f.status === "D",
          fg3: props.f.status !== "A" && props.f.status !== "D",
        }}
      >
        {WORD[props.f.status] ?? "changed"}
      </span>
      <button
        type="button"
        class="git-act"
        title="Bring back this file only"
        aria-label={`Bring back ${props.f.path}`}
        onClick={() => void bringBack(x(), { paths: [props.f.path] })}
      >
        <Icon name="back" size={13} />
      </button>
    </div>
  );
  const Folder = (props: { row: DirRow }) => {
    const back = () => void bringBack(x(), { paths: props.row.files.map((f) => f.path) });
    return (
      <FolderRow
        name={props.row.name}
        path={props.row.path}
        depth={props.row.depth}
        count={props.row.files.length}
        open={props.row.open}
        toggle={() => {
          const next = new Set(shut());
          if (!next.delete(props.row.path)) next.add(props.row.path);
          setShut(next);
        }}
        onMenu={(at, y) =>
          openContextMenu(at, y, [{ label: "Bring back this folder", icon: "back", run: back }])
        }
      >
        <button
          type="button"
          class="git-act"
          title="Bring back this folder only"
          aria-label={`Bring back ${props.row.path}`}
          onClick={back}
        >
          <Icon name="back" size={13} />
        </button>
      </FolderRow>
    );
  };
  return (
    <div class="kept">
      {/* biome-ignore lint/a11y/noStaticElementInteractions: the dots open the same menu */}
      <div
        class="kept-head"
        onContextMenu={(e) => {
          e.preventDefault();
          openContextMenu(e.clientX, e.clientY, menu());
        }}
      >
        <button
          type="button"
          class="space-toggle"
          aria-expanded={props.open}
          title={it().name}
          onClick={() => props.toggle()}
        >
          <Icon name="chevron" size={12} class={props.open ? "" : "rot"} />
          <span class="kept-says">
            <span class="truncate">{it().name}</span>
            <span class="meta truncate">
              {[`${n()} ${n() === 1 ? "file" : "files"}`, it().branch, ago(it().date)]
                .filter(Boolean)
                .join(", ")}
            </span>
          </span>
        </button>
        <button
          type="button"
          class="git-act"
          title="Bring back into the files"
          aria-label={`Bring back ${it().name}`}
          onClick={() => void bringBack(props.x)}
        >
          <Icon name="back" size={14} />
          <span class="git-word">Bring back</span>
        </button>
        <button
          type="button"
          class="git-act"
          title="More"
          aria-label={`More for ${it().name}`}
          aria-haspopup="menu"
          onClick={(e) => {
            const el = e.currentTarget;
            const at = el.getBoundingClientRect();
            openContextMenu(at.right, at.bottom + 3, menu(), { back: el });
          }}
        >
          <Icon name="more" size={14} />
        </button>
      </div>
      <Show when={props.open}>
        <Rows
          each={fileRows(
            it().files,
            (f) => f.path,
            (d) => !shut().has(d),
          )}
          by={(r) => r.id}
        >
          {(r) =>
            r().kind === "dir" ? (
              <Folder row={r() as DirRow} />
            ) : (
              <File f={(r() as FileOnly).f} depth={r().depth} />
            )
          }
        </Rows>
      </Show>
    </div>
  );
}
