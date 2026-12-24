/** Find and replace in files: query, options, results by file; replace goes through the preview. */

import { createEffect, createMemo, createSignal, For, type JSX, on, Show } from "solid-js";
import {
  error,
  find,
  focusTick,
  replaceAll,
  replacementFor,
  results,
  runSearch,
  searching,
  setFind,
} from "../editor/find";
import { type FindRow, fileKey, findRows, matchLine } from "../editor/findRows";
import { goTo } from "../editor/goto";
import type { Tok } from "../editor/hoverText";
import { FileIcon } from "../kit/fileIcons";
import { Icon, type IconName } from "../kit/icons";
import { revealRow, VirtualList } from "../kit/VirtualList";
import { fileKind } from "./fileKinds";

const ROW = 24;

let timer: ReturnType<typeof setTimeout> | undefined;
const later = () => {
  clearTimeout(timer);
  timer = setTimeout(() => void runSearch(), 250);
};

function Toggle(props: { on: boolean; label: string; set: (v: boolean) => void; text: string }) {
  return (
    <button
      type="button"
      class="fbox-btn mono"
      classList={{ on: props.on, word: props.label === "Whole word" }}
      aria-pressed={props.on}
      title={props.label}
      aria-label={props.label}
      onClick={() => {
        props.set(!props.on);
        void runSearch();
      }}
    >
      {props.text}
    </button>
  );
}

function Tool(props: {
  icon: IconName;
  label: string;
  on?: boolean;
  disabled?: boolean;
  run: () => void;
}) {
  return (
    <button
      type="button"
      class="fbox-btn"
      classList={{ on: props.on }}
      aria-pressed={props.on}
      disabled={props.disabled}
      title={props.label}
      aria-label={props.label}
      onClick={props.run}
    >
      <Icon name={props.icon} size={14} />
    </button>
  );
}

/** One framed line: what it is, the text, and its own buttons inside the frame. */
function Box(props: {
  lead: JSX.Element;
  label: string;
  hint: string;
  value: string;
  set: (v: string) => void;
  ref?: (el: HTMLInputElement) => void;
  onKeyDown?: (e: KeyboardEvent) => void;
  bad?: boolean;
  children?: JSX.Element;
}) {
  return (
    <div class="fbox" classList={{ bad: props.bad }}>
      {props.lead}
      <input
        ref={props.ref}
        placeholder={props.hint}
        aria-label={props.label}
        aria-invalid={props.bad}
        spellcheck={false}
        autocomplete="off"
        value={props.value}
        onInput={(e) => props.set(e.currentTarget.value)}
        onKeyDown={props.onKeyDown}
      />
      {props.children}
    </div>
  );
}

const Code = (props: { list: Tok[] }) => (
  <For each={props.list}>{(t) => (t.cls ? <span class={t.cls}>{t.text}</span> : t.text)}</For>
);

export function Find() {
  let input: HTMLInputElement | undefined;
  let list: HTMLDivElement | undefined;
  const [filters, setFilters] = createSignal(!!(find.include || find.exclude));
  const [closed, setClosed] = createSignal<ReadonlySet<string>>(new Set());
  const [at, setAt] = createSignal(-1);
  createEffect(
    on(focusTick, () => {
      queueMicrotask(() => {
        input?.focus();
        input?.select();
      });
    }),
  );
  const files = () => results()?.files ?? [];
  const rows = createMemo(() => findRows(files(), closed()));
  createEffect(
    on(results, () => {
      setAt(-1);
      if (list) list.scrollTop = 0;
    }),
  );
  const count = createMemo(() => {
    const r = results();
    if (!r?.total) return "";
    const n = r.files.length;
    const total = r.total.toLocaleString();
    return `${total}${r.truncated ? "+" : ""} ${r.total === 1 ? "match" : "matches"} in ${n.toLocaleString()} ${n === 1 ? "file" : "files"}`;
  });
  const allClosed = () => files().length > 0 && files().every((f) => closed().has(fileKey(f)));
  const foldAll = () => {
    setClosed(allClosed() ? new Set<string>() : new Set(files().map(fileKey)));
    setAt(-1);
  };
  const fold = (key: string, open: boolean) => {
    const next = new Set(closed());
    if (open) next.delete(key);
    else next.add(key);
    setClosed(next);
  };
  const act = (r: FindRow | undefined) => {
    if (r?.kind === "file") fold(r.key, !r.open);
    else if (r) goTo(r.file.root, r.file.path, r.match.line + 1, r.match.col + 1);
  };
  const move = (i: number) => {
    const to = Math.max(0, Math.min(rows().length - 1, i));
    setAt(to);
    revealRow(list, to, ROW);
  };
  const toList = () => {
    if (!rows().length) return;
    list?.focus();
    move(Math.max(0, at()));
  };
  const listKeys = (e: KeyboardEvent) => {
    const r = rows()[at()];
    const page = Math.max(1, Math.floor((list?.clientHeight ?? 240) / ROW) - 1);
    if (e.key === "ArrowUp" && at() <= 0) input?.focus();
    else if (e.key === "ArrowDown") move(at() + 1);
    else if (e.key === "ArrowUp") move(at() - 1);
    else if (e.key === "PageDown") move(at() + page);
    else if (e.key === "PageUp") move(at() - page);
    else if (e.key === "Home") move(0);
    else if (e.key === "End") move(rows().length - 1);
    else if (e.key === "Enter" || e.key === " ") act(r);
    else if (e.key === "ArrowRight" && r?.kind === "file") {
      if (r.open) move(at() + 1);
      else fold(r.key, true);
    } else if (e.key === "ArrowLeft" && r) {
      const head = rows().findIndex((x) => x.kind === "file" && x.file === r.file);
      if (r.kind === "file") fold(r.key, false);
      else move(head);
    } else return;
    e.preventDefault();
  };
  const down = (e: KeyboardEvent) => {
    if (e.key !== "ArrowDown") return;
    e.preventDefault();
    toList();
  };
  const empty = () => {
    if (error() || rows().length) return "";
    if (!find.query) return "Type to search every file in the open folder.";
    if (searching() || !results()) return "";
    return find.include || find.exclude
      ? `Nothing matches “${find.query}” in the files you filtered to.`
      : `Nothing matches “${find.query}”.`;
  };

  return (
    <div class="find">
      <div class="find-form">
        <Box
          lead={<Icon name="search" size={14} />}
          label="Find in files"
          hint="Find in files"
          value={find.query}
          bad={!!error()}
          ref={(el) => {
            input = el;
          }}
          set={(v) => {
            setFind("query", v);
            later();
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") void runSearch();
            down(e);
          }}
        >
          <Show when={find.query}>
            <Tool
              icon="close"
              label="Clear"
              run={() => {
                setFind("query", "");
                void runSearch();
                input?.focus();
              }}
            />
          </Show>
          <Toggle
            on={find.caseSensitive}
            label="Match case"
            text="Aa"
            set={(v) => setFind("caseSensitive", v)}
          />
          <Toggle
            on={find.wholeWord}
            label="Whole word"
            text="ab"
            set={(v) => setFind("wholeWord", v)}
          />
          <Toggle
            on={find.regex}
            label="Regular expression"
            text=".*"
            set={(v) => setFind("regex", v)}
          />
        </Box>
        <Show when={find.showReplace}>
          <Box
            lead={<Icon name="replace" size={14} />}
            label="Replace with"
            hint="Replace with"
            value={find.replace}
            set={(v) => setFind("replace", v)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) void replaceAll();
              down(e);
            }}
          >
            <button
              type="button"
              class="fbox-btn words"
              disabled={!results()?.total}
              title="Shows every replacement first; untick any you want to keep"
              onClick={() => void replaceAll()}
            >
              Review…
            </button>
          </Box>
        </Show>
        <Show when={filters()}>
          <Box
            lead={<span class="fbox-lead">In</span>}
            label="Files to include"
            hint="All files, or *.java, src/**"
            value={find.include}
            set={(v) => {
              setFind("include", v);
              later();
            }}
            onKeyDown={down}
          />
          <Box
            lead={<span class="fbox-lead">Not in</span>}
            label="Files to exclude"
            hint="e.g. **/test/**, *.json"
            value={find.exclude}
            set={(v) => {
              setFind("exclude", v);
              later();
            }}
            onKeyDown={down}
          />
        </Show>
        <div class="find-foot">
          <span
            class="find-count meta num truncate"
            classList={{ bad: !!error() }}
            aria-live="polite"
          >
            {error() ?? (count() || (searching() ? "Searching…" : ""))}
          </span>
          <Tool
            icon="replace"
            label={find.showReplace ? "Hide replace" : "Replace"}
            on={find.showReplace}
            run={() => setFind("showReplace", !find.showReplace)}
          />
          <Tool
            icon="filter"
            label={filters() ? "Hide file filters" : "Filter files"}
            on={filters() || !!(find.include || find.exclude)}
            run={() => setFilters(!filters())}
          />
          <Tool
            icon={allClosed() ? "unfold" : "fold"}
            label={allClosed() ? "Open all files" : "Fold all files"}
            disabled={!rows().length}
            run={foldAll}
          />
        </div>
      </div>
      <Show when={rows().length} fallback={<div class="view-empty">{empty()}</div>}>
        <VirtualList
          items={rows()}
          rowHeight={ROW}
          role="tree"
          label="Matches"
          class="find-list"
          activeId={at() >= 0 ? `find-row-${at()}` : undefined}
          ref={(el) => {
            list = el;
          }}
          onKeyDown={listKeys}
        >
          {(r, i) => (
            <button
              type="button"
              role="treeitem"
              id={`find-row-${i}`}
              tabIndex={-1}
              aria-level={r.kind === "file" ? 1 : 2}
              aria-expanded={r.kind === "file" ? r.open : undefined}
              aria-selected={at() === i}
              class={r.kind === "file" ? "row tree-row find-file" : "row tree-row find-match"}
              classList={{ on: at() === i }}
              onClick={() => {
                setAt(i);
                act(r);
              }}
            >
              {r.kind === "file" ? (
                <>
                  <Icon name="chevron" size={12} class={r.open ? "" : "rot"} />
                  <FileIcon kind={fileKind(r.file.path)} />
                  <span class="find-name truncate">{r.file.path.split("/").pop()}</span>
                  <span class="find-dir meta truncate" title={r.file.path}>
                    {r.file.path.split("/").slice(0, -1).join("/")}
                  </span>
                  <span class="meta num">{r.file.matches.length}</span>
                </>
              ) : (
                <Hit row={r} />
              )}
            </button>
          )}
        </VirtualList>
      </Show>
    </div>
  );
}

function Hit(props: { row: Extract<FindRow, { kind: "match" }> }) {
  const l = matchLine(props.row.match);
  return (
    <>
      <span class="find-line mono num">{props.row.match.line + 1}</span>
      <span class="find-code mono truncate">
        <Code list={l.before} />
        <Show when={find.showReplace && find.replace !== ""} fallback={<mark>{l.hit}</mark>}>
          <del>{l.hit}</del>
          <ins>{replacementFor(l.hit)}</ins>
        </Show>
        <Code list={l.after} />
      </span>
    </>
  );
}
