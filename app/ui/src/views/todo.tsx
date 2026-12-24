/** What the code says is still to do: TODO and FIXME, by repository and file. */
import {
  createEffect,
  createMemo,
  createSignal,
  Match,
  on,
  onCleanup,
  Show,
  Switch,
} from "solid-js";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { message, repoName } from "../core/running";
import type { Results } from "../editor/find";
import { goTo } from "../editor/goto";
import { savedAt } from "../editor/state";
import { Icon } from "../kit/icons";
import { VirtualList } from "../kit/VirtualList";
import type { ViewProps } from "./registry";

export interface Todo {
  kind: "TODO" | "FIXME";
  text: string;
  line: number;
  col: number;
}
/** The words after the mark, without what ends the comment. */
export function todoIn(line: string, at: number): Pick<Todo, "kind" | "text"> {
  const rest = line.slice(at);
  const kind = rest.startsWith("FIXME") ? "FIXME" : "TODO";
  const text = rest
    .slice(kind.length)
    .replace(/\s*(\*\/|-->|\*\))\s*$/, "")
    .replace(/^\s*[:\-–]?\s*/, "")
    .trim();
  return { kind, text };
}

interface Row {
  id: string;
  head?: string;
  sub?: string;
  count?: number;
  open?: boolean;
  root?: string;
  path?: string;
  todo?: Todo;
}

export function TodoView(props: ViewProps) {
  const [only, setOnly] = createSignal<"" | Todo["kind"]>("");
  const [words, setWords] = createSignal("");
  const [closed, setClosed] = createSignal<ReadonlySet<string>>(new Set());
  const [found, { refetch }] = createRead(
    () => props.ws.root ?? null,
    (root) =>
      call<Results>("search.text", {
        pattern: "\\b(TODO|FIXME)\\b",
        case_sensitive: true,
        max_results: 5000,
        max_per_file: 500,
        roots: [root],
      }),
  );
  // A saved file may have a new one or one less.
  createEffect(
    on(
      savedAt,
      () => {
        const t = window.setTimeout(() => void refetch(), 800);
        onCleanup(() => clearTimeout(t));
      },
      { defer: true },
    ),
  );
  const all = createMemo(() =>
    (found()?.files ?? []).map((f) => ({
      ...f,
      todos: f.matches.map((m): Todo => {
        const at = m.text.search(/\b(TODO|FIXME)\b/);
        return { ...todoIn(m.text, Math.max(0, at)), line: m.line + 1, col: m.col + 1 };
      }),
    })),
  );
  const rows = createMemo(() => {
    const want = words().trim().toLowerCase();
    const out: Row[] = [];
    const several = new Set(all().map((f) => f.root)).size > 1;
    for (const f of all()) {
      const list = f.todos.filter(
        (t) =>
          (!only() || t.kind === only()) &&
          (!want || `${t.text} ${f.path}`.toLowerCase().includes(want)),
      );
      if (!list.length) continue;
      const id = `${f.root}/${f.path}`;
      const open = !!want || !closed().has(id);
      out.push({
        id,
        head: f.path.split("/").pop(),
        sub: [several ? repoName(f.root) : "", f.path.split("/").slice(0, -1).join("/")]
          .filter(Boolean)
          .join("  ·  "),
        count: list.length,
        open,
      });
      if (open)
        list.forEach((todo, i) => {
          out.push({ id: `${id}#${i}`, root: f.root, path: f.path, todo });
        });
    }
    return out;
  });
  const count = (k: Todo["kind"]) =>
    all().reduce((n, f) => n + f.todos.filter((t) => t.kind === k).length, 0);
  const flip = (id: string) => {
    const next = new Set(closed());
    if (!next.delete(id)) next.add(id);
    setClosed(next);
  };
  const Kind = (p: { kind: Todo["kind"] }) => (
    <button
      type="button"
      class="find-toggle"
      classList={{ on: only() === p.kind }}
      aria-pressed={only() === p.kind}
      onClick={() => setOnly(only() === p.kind ? "" : p.kind)}
    >
      {p.kind} {count(p.kind)}
    </button>
  );
  return (
    <div class="spring">
      <div class="hier-head spring-head">
        <Kind kind="TODO" />
        <Kind kind="FIXME" />
        <input
          class="input grow"
          value={words()}
          placeholder="Filter"
          aria-label="Filter"
          onInput={(e) => setWords(e.currentTarget.value)}
        />
        <button
          type="button"
          class="icon-btn"
          title="Look again"
          aria-label="Look again"
          onClick={() => void refetch()}
        >
          <Icon name="reload" size={14} />
        </button>
      </div>
      <Show when={found()?.truncated}>
        <p class="spring-note meta">There are more than are shown: the first 5,000.</p>
      </Show>
      <Switch>
        <Match when={found.error}>
          <div class="view-empty">{message(found.error)}</div>
        </Match>
        <Match when={rows().length}>
          <VirtualList items={rows()} rowHeight={26} class="grow" role="tree" label="To do">
            {(r) => (
              <Show
                when={r.todo}
                fallback={
                  <button
                    type="button"
                    role="treeitem"
                    aria-level={1}
                    aria-expanded={r.open}
                    class="row spring-group"
                    onClick={() => flip(r.id)}
                  >
                    <Icon name="chevron" size={12} class={r.open ? "" : "rot"} />
                    <span class="truncate">{r.head}</span>
                    <span class="meta truncate grow">{r.sub}</span>
                    <span class="meta num">{r.count}</span>
                  </button>
                }
              >
                {(t) => (
                  <button
                    type="button"
                    role="treeitem"
                    aria-level={2}
                    class="row spring-row"
                    title={t().text}
                    onClick={() => goTo(r.root ?? "", r.path ?? "", t().line, t().col)}
                  >
                    <span class="spring-tag meta" classList={{ "todo-fix": t().kind === "FIXME" }}>
                      {t().kind}
                    </span>
                    <span class="truncate grow">{t().text || "without words"}</span>
                    <span class="meta mono num">{t().line}</span>
                  </button>
                )}
              </Show>
            )}
          </VirtualList>
        </Match>
        <Match when={!found()}>
          <div class="view-empty">Looking…</div>
        </Match>
        <Match when={true}>
          <div class="view-empty">Nothing is marked TODO or FIXME.</div>
        </Match>
      </Switch>
    </div>
  );
}
