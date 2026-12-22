/**
 * Refactoring preview (bottom stack): files and changed lines with
 * checkboxes, the selected change before and after, Apply only the ticked.
 */

import { createEffect, createMemo, For, Show } from "solid-js";
import { relative } from "../editor/navigate";
import {
  applyPreview,
  around,
  discard,
  inline,
  key,
  preview,
  select,
  textOf,
  toggle,
} from "../editor/preview";
import { FileIcon } from "../kit/fileIcons";
import { Keys } from "../kit/Keys";
import { fileKind } from "./fileKinds";

interface Row {
  ci: number;
  ei: number;
  k: string;
}
interface FileGroup {
  path: string;
  rows: Row[];
  /** File operations: "rename to B.java", "create", "delete". */
  ops: string[];
}

const name = (p: string) => p.split("/").pop() ?? p;
const folder = (p: string) => {
  const rel = relative(p)?.path ?? p;
  return rel.split("/").slice(0, -1).join("/");
};

/** Where a file goes, in as few words as tell it: the new name, or the folder. */
function destination(kind: string, from: string, to: string): string {
  if (kind === "copy") return `copied to ${name(to)}`;
  if (folder(from) === folder(to)) return `becomes ${name(to)}`;
  const dir = `to ${folder(to).split("/").slice(-2).join("/") || "the workspace folder"}`;
  return name(from) === name(to) ? dir : `${dir}, as ${name(to)}`;
}

function Box(props: {
  on: boolean;
  mixed?: boolean;
  label: string;
  onChange: (on: boolean) => void;
}) {
  let el!: HTMLInputElement;
  createEffect(() => {
    el.indeterminate = Boolean(props.mixed);
  });
  return (
    <input
      type="checkbox"
      class="rf-box"
      checked={props.on}
      ref={el}
      aria-label={props.label}
      onClick={(e) => e.stopPropagation()}
      onChange={(e) => props.onChange(e.currentTarget.checked)}
    />
  );
}

export function Refactoring() {
  const groups = createMemo<FileGroup[]>(() => {
    const p = preview();
    if (!p) return [];
    const by = new Map<string, FileGroup>();
    const group = (path: string) => {
      let g = by.get(path);
      if (!g) {
        g = { path, rows: [], ops: [] };
        by.set(path, g);
      }
      return g;
    };
    p.changes.forEach((c, ci) => {
      if (c.kind === "text" && c.path) {
        const g = group(c.path);
        // Edits come from the end of the file to the start; show them top-down.
        (c.edits ?? []).forEach((_, ei) => {
          g.rows.unshift({ ci, ei, k: key(ci, ei) });
        });
      } else if (
        (c.kind === "rename" || c.kind === "move" || c.kind === "copy") &&
        c.from &&
        c.to
      ) {
        group(c.from).ops.push(destination(c.kind, c.from, c.to));
      } else if (c.kind === "create" && c.path) {
        group(c.path).ops.push("new file");
      } else if (c.kind === "delete" && c.path) {
        group(c.path).ops.push("deleted");
      }
    });
    return [...by.values()];
  });

  const counts = createMemo(() => {
    const p = preview();
    if (!p) return { all: 0, on: 0, files: 0 };
    const all = groups().reduce((n, g) => n + g.rows.length, 0);
    const off = Object.keys(p.off).length;
    return {
      all,
      on: all - off,
      files: groups().filter((g) => g.rows.length).length || groups().length,
    };
  });

  const selectedDiff = createMemo(() => {
    const p = preview();
    const k = p?.selected;
    if (!p || !k) return null;
    const [ci, ei] = k.split(":").map(Number);
    const c = p.changes[ci ?? -1];
    const e = c?.edits?.[ei ?? -1];
    if (!c?.path || !e) return null;
    return { file: name(c.path), ...around(textOf(p, c.path), e) };
  });

  // Keys (⌘⏎, Esc, Space) work as soon as the preview opens.
  let root: HTMLDivElement | undefined;
  createEffect(() => {
    if (!preview()) return;
    queueMicrotask(() => root?.querySelector<HTMLElement>(".rf-row.on, .rf-row")?.focus());
  });

  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      void applyPreview();
    } else if (e.key === "Escape") {
      e.preventDefault();
      discard();
    }
  };

  return (
    <Show
      when={preview()}
      fallback={
        <div class="view-empty">
          Refactorings that change more than one file show their changes here before they apply.
        </div>
      }
    >
      {(p) => (
        // biome-ignore lint/a11y/noStaticElementInteractions: keys for the whole view
        <div class="rf" ref={root} onKeyDown={onKey}>
          <div class="rf-head">
            <b class="truncate">{p().label}</b>
            <span class="meta truncate">
              {counts().all} {counts().all === 1 ? "change" : "changes"} in {counts().files}{" "}
              {counts().files === 1 ? "file" : "files"}
              <Show when={counts().all - counts().on}>{(n) => <> · {n()} left out</>}</Show>
            </span>
            <span class="rf-actions">
              <button type="button" class="btn sm" onClick={discard}>
                Discard
              </button>
              <button
                type="button"
                class="btn sm primary"
                disabled={!counts().on && !groups().some((g) => g.ops.length)}
                onClick={() => void applyPreview()}
              >
                Apply {counts().on} {counts().on === 1 ? "change" : "changes"}
                <Keys keys="mod+enter" />
              </button>
            </span>
          </div>
          <For each={p().notes}>{(n) => <div class="rf-note">{n}</div>}</For>
          <div class="rf-body">
            <div class="rf-list scroll" role="tree" aria-label={`${p().label} changes`}>
              <For each={groups()}>
                {(g) => {
                  const on = () => g.rows.filter((r) => !p().off[r.k]).length;
                  return (
                    <>
                      <div
                        class="rf-file"
                        role="treeitem"
                        aria-level={1}
                        aria-selected={false}
                        tabIndex={-1}
                      >
                        <Show when={g.rows.length}>
                          <Box
                            on={on() > 0}
                            mixed={on() > 0 && on() < g.rows.length}
                            label={`Include every change in ${name(g.path)}`}
                            onChange={(v) =>
                              toggle(
                                g.rows.map((r) => r.k),
                                v,
                              )
                            }
                          />
                        </Show>
                        <FileIcon kind={fileKind(g.path)} />
                        <span class="truncate">{name(g.path)}</span>
                        <span class="meta truncate">{folder(g.path)}</span>
                        <For each={g.ops}>{(op) => <span class="meta rf-op">{op}</span>}</For>
                        <span class="meta num rf-n">{g.rows.length || ""}</span>
                      </div>
                      <For each={g.rows}>
                        {(r) => {
                          const edit = () => p().changes[r.ci]?.edits?.[r.ei];
                          const view = () => {
                            const e = edit();
                            return e ? inline(textOf(p(), g.path), e) : null;
                          };
                          const off = () => Boolean(p().off[r.k]);
                          return (
                            <Show when={view()}>
                              {(v) => (
                                <div
                                  role="treeitem"
                                  aria-level={2}
                                  aria-selected={p().selected === r.k}
                                  tabIndex={0}
                                  class="rf-row"
                                  classList={{ on: p().selected === r.k, off: off() }}
                                  onClick={() => select(r.k)}
                                  onKeyDown={(e) => {
                                    if (e.key === " ") {
                                      e.preventDefault();
                                      toggle([r.k], off());
                                    }
                                  }}
                                >
                                  <Box
                                    on={!off()}
                                    label={`Include line ${v().line}`}
                                    onChange={(x) => toggle([r.k], x)}
                                  />
                                  <span class="meta num rf-line">{v().line}</span>
                                  <span class="mono truncate rf-code">
                                    <For each={v().parts}>
                                      {(g) =>
                                        g.kind === "del" ? (
                                          <del class="rf-del">{g.text}</del>
                                        ) : g.kind === "ins" ? (
                                          <ins class="rf-ins">{g.text}</ins>
                                        ) : (
                                          g.text
                                        )
                                      }
                                    </For>
                                  </span>
                                </div>
                              )}
                            </Show>
                          );
                        }}
                      </For>
                    </>
                  );
                }}
              </For>
            </div>
            <Show
              when={selectedDiff()}
              fallback={<div class="view-empty">Select a change to see it before and after.</div>}
            >
              {(d) => (
                <div class="rf-diff mono">
                  <For each={[d().before, d().after]}>
                    {(side, i) => (
                      <div class="rf-side scroll">
                        <div class="meta rf-side-head">
                          {i() === 0 ? `Before · ${d().file}` : "After"}
                        </div>
                        <For each={side.lines}>
                          {(l, j) => (
                            <div
                              class="rf-dl"
                              classList={{
                                rm: i() === 0 && side.changed.has(j()),
                                ad: i() === 1 && side.changed.has(j()),
                              }}
                            >
                              <i>{side.first + j()}</i>
                              {l}
                            </div>
                          )}
                        </For>
                      </div>
                    )}
                  </For>
                </div>
              )}
            </Show>
          </div>
        </div>
      )}
    </Show>
  );
}
