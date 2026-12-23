/** What a commit, a stash or a comparison holds: message, who, where it is, files by folder. */

import { createMemo, createSignal, For, type JSX, Show } from "solid-js";
import { ago } from "../core/estate";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { copyText } from "../editor/gitActions";
import { byFolder, type LogCommit, refsOf } from "../editor/graph";
import { gitTick } from "../editor/state";
import { FileIcon } from "../kit/fileIcons";
import { Grip, remembered } from "../kit/Grip";
import { Icon } from "../kit/icons";
import { DiffStat } from "./diff";
import { fileKind } from "./fileKinds";

export interface FileDiff {
  path: string;
  old_path?: string | null;
  status: string;
  binary?: boolean;
  hunks: { lines: { kind: string }[] }[];
}
export interface Shown {
  commit: LogCommit;
  message: string;
  files: FileDiff[];
}

const size = (f: FileDiff, kind: string) =>
  f.hunks.reduce((n, h) => n + h.lines.filter((l) => l.kind === kind).length, 0);
/** Files drawn at once; a commit of generated code can hold thousands. */
const FILES = 400;

const [width, setWidth] = remembered("git.detail", 420);
const [grouped, setGrouped] = remembered("git.byFolder", true);
const [folded, setFolded] = createSignal<ReadonlySet<string>>(new Set<string>());

/** The pane on the right: a title, a way to close it, and an edge to drag. */
export function DetailPane(props: {
  title: JSX.Element;
  more?: () => MenuEntry[];
  close: () => void;
  children: JSX.Element;
}) {
  return (
    <>
      <Grip
        label="Width of the details"
        size={width()}
        min={260}
        max={900}
        grows="left"
        set={setWidth}
      />
      <section class="log-detail" aria-label="Details" style={{ "flex-basis": `${width()}px` }}>
        <header class="log-detail-bar">
          <span class="grow truncate">{props.title}</span>
          <Show when={props.more}>
            {(more) => (
              <button
                type="button"
                class="icon-btn"
                title="Actions"
                aria-label="Actions on this commit"
                onClick={(e) => {
                  const box = e.currentTarget.getBoundingClientRect();
                  openContextMenu(box.left, box.bottom + 2, more()());
                }}
              >
                <Icon name="more" size={14} />
              </button>
            )}
          </Show>
          <button
            type="button"
            class="icon-btn"
            title="Close the details (Esc)"
            aria-label="Close the details"
            onClick={() => props.close()}
          >
            <Icon name="close" size={14} />
          </button>
        </header>
        <div class="log-detail-body scroll">{props.children}</div>
      </section>
    </>
  );
}

/** Who, when, which branches hold it, what came before it. */
export function CommitFacts(props: {
  root: string;
  s: Shown;
  showRev: (rev: string, sha?: string) => void;
}) {
  const c = () => props.s.commit;
  const text = () => {
    const [first = "", ...rest] = props.s.message.split("\n");
    return { first, rest: rest.join("\n").trim() };
  };
  const [held] = createRead(
    () => ({ root: props.root, rev: c().sha, tick: gitTick() }),
    (q) =>
      call<{ local: string[]; remote: string[] }>("git.containing", {
        root: q.root,
        rev: q.rev,
      }),
  );
  const branches = () => {
    const h = held.error ? undefined : held.latest;
    return h ? [...h.local, ...h.remote] : [];
  };
  const [all, setAll] = createSignal(false);
  const tags = () => refsOf(c().refs).filter((r) => r.kind === "tag");
  const person = (name: string, mail: string, date: string) => (
    <span>
      {name} <span class="log-mail">{mail}</span>
      <br />
      <span class="meta">
        {new Date(date).toLocaleString()} ({ago(date)})
      </span>
    </span>
  );
  return (
    <>
      <div class="log-message">
        <div class="strong">{text().first}</div>
        <Show when={text().rest}>
          <div class="log-text">{text().rest}</div>
        </Show>
      </div>
      <dl class="log-facts">
        <dt>Author</dt>
        <dd>{person(c().author, c().email, c().date)}</dd>
        <Show when={c().committer && c().committer !== c().author}>
          <dt>Committed by</dt>
          <dd>
            {person(c().committer ?? "", c().committer_email ?? "", c().committed ?? c().date)}
          </dd>
        </Show>
        <dt>Commit</dt>
        <dd>
          <button
            type="button"
            class="log-id mono"
            title={`${c().sha}\nClick to copy`}
            onClick={() => void copyText(c().sha, c().sha.slice(0, 8))}
          >
            {c().sha.slice(0, 8)}
          </button>
        </dd>
        <Show when={c().parents.length}>
          <dt>{c().parents.length > 1 ? "Merges" : "Comes after"}</dt>
          <dd>
            <For each={c().parents}>
              {(p) => (
                <button
                  type="button"
                  class="log-id mono"
                  title="Go to that commit"
                  onClick={() => props.showRev("", p)}
                >
                  {p.slice(0, 8)}
                </button>
              )}
            </For>
          </dd>
        </Show>
        <Show when={tags().length}>
          <dt>Tags</dt>
          <dd>
            <For each={tags()}>{(t) => <span class="log-ref tag">{t.name}</span>}</For>
          </dd>
        </Show>
        <Show when={branches().length}>
          <dt>In branches</dt>
          <dd>
            <For each={all() ? branches() : branches().slice(0, 6)}>
              {(b) => (
                <button
                  type="button"
                  class="log-ref truncate"
                  title={`Show the history of ${b}`}
                  onClick={() => props.showRev(b, c().sha)}
                >
                  {b}
                </button>
              )}
            </For>
            <Show when={!all() && branches().length > 6}>
              <button type="button" class="log-ref more" onClick={() => setAll(true)}>
                {branches().length - 6} more
              </button>
            </Show>
          </dd>
        </Show>
      </dl>
    </>
  );
}

/** The changed files, under their folders or as one list. */
export function FileList(props: {
  files: FileDiff[];
  open: (f: FileDiff) => void;
  menu?: (f: FileDiff) => MenuEntry[];
  /** The path of the file that is shown beside the list. */
  chosen?: string;
}) {
  const [whole, setWhole] = createSignal(false);
  const files = () => (whole() ? props.files : props.files.slice(0, FILES));
  const groups = createMemo(() => (grouped() ? byFolder(files()) : [{ dir: "", files: files() }]));
  const total = (kind: string) => props.files.reduce((n, f) => n + size(f, kind), 0);
  const fold = (dir: string) => {
    const next = new Set(folded());
    if (!next.delete(dir)) next.add(dir);
    setFolded(next);
  };
  const Row = (p: { f: FileDiff }) => (
    <button
      type="button"
      class="row tree-row log-file"
      classList={{
        inside: grouped() && p.f.path.includes("/"),
        on: props.chosen === p.f.path,
      }}
      title={p.f.old_path && p.f.old_path !== p.f.path ? `${p.f.old_path} → ${p.f.path}` : p.f.path}
      onClick={() => !p.f.binary && props.open(p.f)}
      onContextMenu={(e) => {
        e.preventDefault();
        const m = props.menu?.(p.f);
        if (m) openContextMenu(e.clientX, e.clientY, m);
      }}
    >
      <span class={`log-kind ${p.f.status}`}>{KIND[p.f.status] ?? "M"}</span>
      <FileIcon kind={fileKind(p.f.path)} />
      <span class="find-name truncate">{p.f.path.split("/").pop()}</span>
      <span class="find-dir meta truncate">
        {grouped() ? "" : p.f.path.split("/").slice(0, -1).join("/")}
      </span>
      <Show when={!p.f.binary} fallback={<span class="meta">binary</span>}>
        <DiffStat added={size(p.f, "+")} removed={size(p.f, "-")} />
      </Show>
    </button>
  );
  return (
    <>
      <div class="log-files-head">
        <span class="grow">
          {props.files.length || "No"} {props.files.length === 1 ? "file" : "files"} changed
        </span>
        <DiffStat added={total("+")} removed={total("-")} />
        <button
          type="button"
          class="icon-btn"
          classList={{ on: grouped() }}
          aria-pressed={grouped()}
          title={grouped() ? "Show the files as one list" : "Group the files by folder"}
          aria-label="Group the files by folder"
          onClick={() => setGrouped(!grouped())}
        >
          <Icon name="folder" size={14} />
        </button>
      </div>
      <For each={groups()}>
        {(g) => (
          <>
            <Show when={g.dir}>
              <button
                type="button"
                class="row tree-row log-dir"
                title={g.dir}
                aria-expanded={!folded().has(g.dir)}
                onClick={() => fold(g.dir)}
              >
                <Icon name="chevron" size={12} class={folded().has(g.dir) ? "rot" : ""} />
                <span class="log-dir-name truncate">
                  <bdi>{g.dir}</bdi>
                </span>
                <span class="meta">{g.files.length}</span>
              </button>
            </Show>
            <Show when={!g.dir || !folded().has(g.dir)}>
              <For each={g.files}>{(f) => <Row f={f} />}</For>
            </Show>
          </>
        )}
      </For>
      <Show when={props.files.length > files().length}>
        <button type="button" class="btn ghost sm" onClick={() => setWhole(true)}>
          Show the other {props.files.length - files().length} files
        </button>
      </Show>
    </>
  );
}
const KIND: Record<string, string> = {
  added: "A",
  deleted: "D",
  modified: "M",
  renamed: "R",
  copied: "C",
};
