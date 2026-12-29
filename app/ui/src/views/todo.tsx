/** What the code says is still to do: by repository and file, of all, the changed or the open file. */

import {
  createEffect,
  createMemo,
  createSignal,
  For,
  Match,
  on,
  onCleanup,
  Show,
  Switch,
} from "solid-js";
import { openSettings } from "../core/commands";
import { openContextMenu } from "../core/menu";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { message, repoName } from "../core/running";
import { has } from "../core/wild";
import { copyText } from "../editor/fileActions";
import type { Results } from "../editor/find";
import { gitMarks, workIn } from "../editor/gitStatus";
import { goTo } from "../editor/goto";
import { activeFile, filesTick, gitTick, savedAt } from "../editor/state";
import { markPattern, marks, type Todo, type TodoFile, todosOf } from "../editor/todos";
import { FileIcon } from "../kit/fileIcons";
import { Icon } from "../kit/icons";
import { revealRow, VirtualList } from "../kit/VirtualList";
import { fileKind } from "./fileKinds";
import type { ViewProps } from "./registry";

const ROW = 26;
const MOST = 5000;
type Scope = "all" | "changed" | "file";
const SCOPES: [Scope, string, string][] = [
  ["all", "All", "Every file of the workspace"],
  ["changed", "Changed files", "Files with changes that are not committed"],
  ["file", "This file", "The file in the editor"],
];
const absolute = (f: { root: string; path: string }) =>
  `${f.root.replace(/[\\/]+$/, "")}/${f.path}`;

export type TodoRow =
  | { id: string; file: TodoFile; count: number; open: boolean; todo?: undefined }
  | { id: string; file: TodoFile; todo: Todo };

/** The rows that are shown: a file, and under it what is to do in it. */
export function todoRows(
  files: TodoFile[],
  want: { kind: string; words: string },
  closed: ReadonlySet<string>,
): TodoRow[] {
  const words = want.words.trim().toLowerCase();
  const out: TodoRow[] = [];
  for (const file of files) {
    const list = file.todos.filter(
      (t) =>
        (!want.kind || t.kind === want.kind) &&
        (!words || has(`${t.kind} ${t.who} ${t.text} ${file.path}`.toLowerCase(), words)),
    );
    if (!list.length) continue;
    const id = absolute(file);
    const open = !!words || !closed.has(id);
    out.push({ id, file, count: list.length, open });
    if (open) for (const todo of list) out.push({ id: `${id}#${todo.line}`, file, todo });
  }
  return out;
}

export function TodoView(props: ViewProps) {
  let list: HTMLDivElement | undefined;
  const [scope, setScope] = createSignal<Scope>("all");
  const [only, setOnly] = createSignal("");
  const [words, setWords] = createSignal("");
  const [closed, setClosed] = createSignal<ReadonlySet<string>>(new Set());
  const [chosen, setChosen] = createSignal("");
  const [found, { refetch }] = createRead(
    () => (props.ws.root ? { root: props.ws.root, marks: marks() } : null),
    (w) =>
      call<Results>("search.text", {
        pattern: markPattern(w.marks),
        case_sensitive: true,
        max_results: MOST,
        max_per_file: 500,
        roots: [w.root],
      }),
  );
  const [work, { refetch: lookAgain }] = createRead(
    () => (scope() === "changed" && props.ws.root ? props.ws.root : null),
    (root) => workIn({ root, space: props.ws.space }),
  );
  const again = () => {
    void refetch();
    if (scope() === "changed") void lookAgain();
  };
  // A saved file, or one that came with a pull, may have a new one or one less.
  createEffect(
    on(
      [savedAt, filesTick, gitTick],
      () => {
        const t = window.setTimeout(again, 800);
        onCleanup(() => clearTimeout(t));
      },
      { defer: true },
    ),
  );
  const all = createMemo(() => todosOf(found()?.files ?? []));
  const inScope = createMemo(() => {
    const s = scope();
    if (s === "all") return all();
    if (s === "file") {
      const f = activeFile();
      const at = f && absolute(f);
      return all().filter((x) => absolute(x) === at);
    }
    const root = (props.ws.root ?? "").replace(/[\\/]+$/, "");
    const mark = gitMarks(root, work() ?? []);
    return all().filter((x) => !!mark(absolute(x).slice(root.length + 1)));
  });
  const counts = createMemo(() => {
    const by = new Map<string, number>();
    for (const f of inScope()) for (const t of f.todos) by.set(t.kind, (by.get(t.kind) ?? 0) + 1);
    return by;
  });
  const several = createMemo(() => new Set(all().map((f) => f.root)).size > 1);
  const rows = createMemo(() => todoRows(inScope(), { kind: only(), words: words() }, closed()));
  const at = createMemo(() => rows().findIndex((r) => r.id === chosen()));
  const allClosed = () => inScope().length > 0 && inScope().every((f) => closed().has(absolute(f)));
  const fold = (id: string, open: boolean) => {
    const next = new Set(closed());
    if (open) next.delete(id);
    else next.add(id);
    setClosed(next);
  };
  const act = (r: TodoRow | undefined) => {
    if (r?.todo) goTo(r.file.root, r.file.path, r.todo.line, r.todo.col);
    else if (r) fold(r.id, !r.open);
  };
  const move = (i: number) => {
    const to = Math.max(0, Math.min(rows().length - 1, i));
    setChosen(rows()[to]?.id ?? "");
    revealRow(list, to, ROW);
  };
  const keys = (e: KeyboardEvent) => {
    const r = rows()[at()];
    const page = Math.max(1, Math.floor((list?.clientHeight ?? 240) / ROW) - 1);
    if (e.key === "ArrowDown") move(at() + 1);
    else if (e.key === "ArrowUp") move(at() - 1);
    else if (e.key === "PageDown") move(at() + page);
    else if (e.key === "PageUp") move(at() - page);
    else if (e.key === "Home") move(0);
    else if (e.key === "End") move(rows().length - 1);
    else if (e.key === "Enter" || e.key === " ") act(r);
    else if (e.key === "ArrowRight" && r && !r.todo) {
      if (r.open) move(at() + 1);
      else fold(r.id, true);
    } else if (e.key === "ArrowLeft" && r) {
      if (r.todo) move(rows().findIndex((x) => x.id === absolute(r.file)));
      else fold(r.id, false);
    } else return;
    e.preventDefault();
  };
  const menu = (e: MouseEvent, r: TodoRow) => {
    e.preventDefault();
    setChosen(r.id);
    const t = r.todo;
    openContextMenu(e.clientX, e.clientY, [
      t
        ? { label: "Go to the line", run: () => act(r) }
        : { label: "Open the file", run: () => goTo(r.file.root, r.file.path, 1) },
      "-",
      ...(t ? [{ label: "Copy the words", run: () => void copyText(t.text, "Words copied") }] : []),
      {
        label: "Copy the place",
        run: () => void copyText(t ? `${r.file.path}:${t.line}` : r.file.path, "Place copied"),
      },
      {
        label: "Copy what is shown as a list",
        run: () =>
          void copyText(
            rows()
              .flatMap((x) =>
                x.todo ? [`- ${x.todo.kind} ${x.todo.text} (${x.file.path}:${x.todo.line})`] : [],
              )
              .join("\n"),
            "List copied",
          ),
      },
      "-",
      { label: "Choose the words that count…", run: () => openSettings("Editor") },
    ]);
  };
  const nothing = () => {
    if (scope() === "changed" && work.error) return message(work.error);
    if (scope() === "changed" && !work()) return "Looking…";
    if (scope() === "file" && !activeFile()) return "No file is open in the editor.";
    if (words() || only()) return "Nothing matches the filter.";
    const said = marks().join(", ");
    return scope() === "all"
      ? `No comment says ${said}.`
      : `No comment says ${said} ${scope() === "file" ? "in this file" : "in the changed files"}.`;
  };
  return (
    <div class="spring todo">
      <div class="hier-head spring-head">
        <For each={SCOPES}>
          {([id, name, title]) => (
            <button
              type="button"
              class="find-toggle"
              classList={{ on: scope() === id }}
              aria-pressed={scope() === id}
              title={title}
              onClick={() => setScope(id)}
            >
              {name}
            </button>
          )}
        </For>
        <span class="todo-gap" />
        <For each={marks().filter((m) => counts().get(m) || only() === m)}>
          {(m) => (
            <button
              type="button"
              class="find-toggle num"
              classList={{ on: only() === m }}
              aria-pressed={only() === m}
              title={only() === m ? "Show every word again" : `Only ${m}`}
              onClick={() => setOnly(only() === m ? "" : m)}
            >
              {m} {counts().get(m) ?? 0}
            </button>
          )}
        </For>
        <input
          class="input grow"
          value={words()}
          placeholder="Filter"
          aria-label="Filter"
          onInput={(e) => setWords(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key !== "ArrowDown" || !rows().length) return;
            e.preventDefault();
            list?.focus();
            move(Math.max(0, at()));
          }}
        />
        <button
          type="button"
          class="icon-btn"
          title={allClosed() ? "Open all files" : "Fold all files"}
          aria-label={allClosed() ? "Open all files" : "Fold all files"}
          disabled={!inScope().length}
          onClick={() =>
            setClosed(allClosed() ? new Set<string>() : new Set(inScope().map(absolute)))
          }
        >
          <Icon name={allClosed() ? "unfold" : "fold"} size={14} />
        </button>
        <button
          type="button"
          class="icon-btn"
          title="Look again"
          aria-label="Look again"
          onClick={again}
        >
          <Icon name="reload" size={14} />
        </button>
      </div>
      <Show when={found()?.truncated}>
        <p class="spring-note meta">There are more than are shown: only the first are read.</p>
      </Show>
      <Switch>
        <Match when={found.error}>
          <div class="view-empty">{message(found.error)}</div>
        </Match>
        <Match when={rows().length}>
          <VirtualList
            items={rows()}
            rowHeight={ROW}
            class="grow"
            role="tree"
            label="To do"
            activeId={at() >= 0 ? `todo-row-${at()}` : undefined}
            ref={(el) => {
              list = el;
            }}
            onKeyDown={keys}
          >
            {(r, i) => (
              <button
                type="button"
                role="treeitem"
                id={`todo-row-${i}`}
                tabIndex={-1}
                aria-level={r.todo ? 2 : 1}
                aria-expanded={r.todo ? undefined : r.open}
                aria-selected={chosen() === r.id}
                class={r.todo ? "row spring-row" : "row spring-group"}
                classList={{ on: chosen() === r.id }}
                title={r.todo ? r.todo.text : r.file.path}
                onClick={() => {
                  setChosen(r.id);
                  act(r);
                }}
                onContextMenu={(e) => menu(e, r)}
              >
                {r.todo ? (
                  <>
                    <span
                      class="spring-tag meta"
                      classList={{ "todo-fix": r.todo.kind === "FIXME" }}
                    >
                      {r.todo.kind}
                    </span>
                    <span class="truncate grow">{r.todo.text || "without words"}</span>
                    <span class="meta">{r.todo.who}</span>
                    <span class="meta mono num">{r.todo.line}</span>
                  </>
                ) : (
                  <>
                    <Icon name="chevron" size={12} class={r.open ? "" : "rot"} />
                    <FileIcon kind={fileKind(r.file.path)} />
                    <span class="truncate">{r.file.path.split("/").pop()}</span>
                    <span class="meta truncate grow">
                      {[
                        several() ? repoName(r.file.root) : "",
                        r.file.path.split("/").slice(0, -1).join("/"),
                      ]
                        .filter(Boolean)
                        .join("  ·  ")}
                    </span>
                    <span class="meta num">{r.count}</span>
                  </>
                )}
              </button>
            )}
          </VirtualList>
        </Match>
        <Match when={!found()}>
          <div class="view-empty">Looking…</div>
        </Match>
        <Match when={true}>
          <div class="view-empty">{nothing()}</div>
        </Match>
      </Switch>
    </div>
  );
}
