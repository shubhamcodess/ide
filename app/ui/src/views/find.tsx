/** Find and replace in files: query, options, results by file; replace goes through the preview. */
import { createEffect, createMemo, For, on, Show } from "solid-js";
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
import { goTo } from "../editor/goto";

let timer: ReturnType<typeof setTimeout> | undefined;
const later = () => {
  clearTimeout(timer);
  timer = setTimeout(() => void runSearch(), 250);
};

function Toggle(props: { on: boolean; label: string; text: string; set: (v: boolean) => void }) {
  return (
    <button
      type="button"
      class="find-toggle mono"
      classList={{ on: props.on }}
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

export function Find() {
  let input: HTMLInputElement | undefined;
  createEffect(
    on(focusTick, () => {
      queueMicrotask(() => {
        input?.focus();
        input?.select();
      });
    }),
  );
  const count = createMemo(() => {
    const r = results();
    if (!r) return "";
    const files = r.files.length;
    return `${r.total}${r.truncated ? "+" : ""} ${r.total === 1 ? "match" : "matches"} in ${files} ${files === 1 ? "file" : "files"}`;
  });
  return (
    <div class="find">
      <div class="find-form">
        <div class="find-row">
          <button
            type="button"
            class="find-toggle"
            aria-label={find.showReplace ? "Hide replace" : "Show replace"}
            aria-expanded={find.showReplace}
            onClick={() => setFind("showReplace", !find.showReplace)}
          >
            {find.showReplace ? "▾" : "▸"}
          </button>
          <input
            ref={input}
            class="find-input"
            placeholder="Find in files"
            aria-label="Find in files"
            value={find.query}
            onInput={(e) => {
              setFind("query", e.currentTarget.value);
              later();
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") void runSearch();
            }}
          />
          <Toggle
            on={find.caseSensitive}
            label="Match case"
            text="Aa"
            set={(v) => setFind("caseSensitive", v)}
          />
          <Toggle
            on={find.wholeWord}
            label="Whole word"
            text="W"
            set={(v) => setFind("wholeWord", v)}
          />
          <Toggle
            on={find.regex}
            label="Regular expression"
            text=".*"
            set={(v) => setFind("regex", v)}
          />
        </div>
        <Show when={find.showReplace}>
          <div class="find-row">
            <span class="find-gap" />
            <input
              class="find-input"
              placeholder="Replace"
              aria-label="Replace with"
              value={find.replace}
              onInput={(e) => setFind("replace", e.currentTarget.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) void replaceAll();
              }}
            />
            <button
              type="button"
              class="btn sm"
              disabled={!results()?.total}
              title="Shows every replacement first; untick any you want to keep"
              onClick={() => void replaceAll()}
            >
              Replace all…
            </button>
          </div>
        </Show>
        <div class="find-row">
          <span class="find-gap" />
          <input
            class="find-input"
            placeholder="Files to include, e.g. *.java, src/**"
            aria-label="Files to include"
            value={find.include}
            onInput={(e) => {
              setFind("include", e.currentTarget.value);
              later();
            }}
          />
        </div>
        <div class="find-row">
          <span class="find-gap" />
          <input
            class="find-input"
            placeholder="Files to exclude"
            aria-label="Files to exclude"
            value={find.exclude}
            onInput={(e) => {
              setFind("exclude", e.currentTarget.value);
              later();
            }}
          />
        </div>
        <div class="meta find-count" aria-live="polite">
          {error() ?? (searching() ? "Searching…" : count())}
        </div>
      </div>
      <div class="find-results scroll" role="tree" aria-label="Matches">
        <For each={results()?.files ?? []}>
          {(f) => (
            <>
              <div
                class="prob-file"
                role="treeitem"
                aria-level={1}
                aria-selected={false}
                tabIndex={-1}
              >
                <span class="truncate">{f.path.split("/").pop()}</span>
                <span class="meta truncate">{f.path.split("/").slice(0, -1).join("/")}</span>
                <span class="meta num rf-n">{f.matches.length}</span>
              </div>
              <For each={f.matches}>
                {(m) => {
                  const lead = m.text.length - m.text.trimStart().length;
                  const hit = m.text.slice(m.col, m.end_col);
                  return (
                    <button
                      type="button"
                      role="treeitem"
                      aria-level={2}
                      class="row prob-row ref-row"
                      onClick={() => goTo(f.root, f.path, m.line + 1, m.col + 1)}
                    >
                      <span class="meta mono num ref-pos">{m.line + 1}</span>
                      <span class="ref-code mono truncate">
                        {m.text.slice(Math.min(lead, m.col), m.col)}
                        <Show
                          when={find.showReplace && find.replace !== ""}
                          fallback={<mark>{hit}</mark>}
                        >
                          <del class="rf-del">{hit}</del>
                          <ins class="rf-ins">{replacementFor(hit)}</ins>
                        </Show>
                        {m.text.slice(m.end_col)}
                      </span>
                    </button>
                  );
                }}
              </For>
            </>
          )}
        </For>
        <Show when={results() && !results()?.total && !error()}>
          <div class="view-empty">No matches.</div>
        </Show>
      </div>
    </div>
  );
}
