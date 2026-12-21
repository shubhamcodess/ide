/**
 * The diff viewer: what changed, how much, and the code (editor/diffKit.ts).
 * Its own chunk: the merge code loads only when a diff opens.
 */
import { createEffect, createResource, createSignal, onCleanup, Show } from "solid-js";
import { keyFor } from "../core/keymap";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import { loadSides } from "../editor/compare";
import { type DiffHandle, mountDiff } from "../editor/diffKit";
import { gitTick, setGitTick } from "../editor/state";
import { Icon } from "../kit/icons";
import type { ViewProps } from "./registry";

const UNIFIED = "ui.diff.unified";

interface Hunk {
  index: number;
  new_start: number;
  new_lines: number;
  lines: { kind: string; new?: number }[];
}

/** `+8 −2` and five small blocks in proportion, as a glance at the size of a change. */
export function DiffStat(props: { added: number; removed: number }) {
  const blocks = () => {
    const all = props.added + props.removed;
    if (!all) return [];
    const add = Math.round((props.added / all) * 5);
    const fit = props.added && props.removed ? Math.min(4, Math.max(1, add)) : add;
    return Array.from({ length: 5 }, (_, i) => (i < fit ? "add" : "del"));
  };
  return (
    <span class="df-stat num">
      <Show when={props.added}>
        <span class="df-add">+{props.added}</span>
      </Show>
      <Show when={props.removed}>
        <span class="df-del">−{props.removed}</span>
      </Show>
      <span class="df-blocks" aria-hidden="true">
        {blocks().map((b) => (
          <span class={b} />
        ))}
      </span>
    </span>
  );
}

export function Diff(props: ViewProps) {
  const [sides] = createResource(
    () => props.view.props ?? {},
    (p) => loadSides(p),
  );
  const [unified, setUnified] = createSignal(localStorage.getItem(UNIFIED) === "1");
  /** For a file against HEAD in git: its unstaged and staged hunks, to stage blocks one by one. */
  const [blocks, { refetch: reread }] = createResource(
    () => {
      const p = props.view.props;
      return p?.mode === "head"
        ? { root: p.root ?? "", path: p.path ?? "", tick: gitTick() }
        : null;
    },
    async (p) => {
      const ask = (staged: boolean) =>
        call<{ files: { hunks: Hunk[] }[] }>("git.diff", { root: p.root, path: p.path, staged })
          .then((r) => r.files[0]?.hunks ?? [])
          .catch(() => [] as Hunk[]);
      const [unstaged, staged] = await Promise.all([ask(false), ask(true)]);
      return { unstaged, staged };
    },
  );
  const actionsFor = (b: { from: number; to: number }, h: { unstaged: Hunk[]; staged: Hunk[] }) => {
    const p = props.view.props ?? {};
    const hit = (list: Hunk[]) =>
      list.find(
        (x) =>
          x.lines.some(
            (l) => l.kind !== " " && l.new !== undefined && l.new >= b.from && l.new <= b.to,
          ) ||
          (x.new_start <= b.from && b.from <= x.new_start + Math.max(x.new_lines, 1)),
      );
    const act = (command: string, index: number) => async () => {
      try {
        await call(command, { root: p.root, path: p.path, hunks: [index] });
        setGitTick(gitTick() + 1);
        await reread();
      } catch (e) {
        notify({ kind: "error", text: e instanceof Error ? e.message : String(e) });
      }
    };
    const out: { label: string; run: () => void }[] = [];
    const un = hit(h.unstaged);
    if (un) out.push({ label: "Stage block", run: act("git.stage", un.index) });
    const st = hit(h.staged);
    if (st && !un) out.push({ label: "Staged · Unstage", run: act("git.unstage", st.index) });
    return out;
  };
  const [diff, setDiff] = createSignal<DiffHandle | null>(null);
  let host: HTMLDivElement | undefined;
  const path = () => props.view.props?.path ?? props.view.props?.b ?? "";

  createEffect(() => {
    const s = sides();
    const one = unified();
    blocks();
    queueMicrotask(() => {
      if (!s || !host) return;
      diff()?.destroy();
      const hunks = blocks();
      setDiff(
        mountDiff(host, {
          before: s.left,
          after: s.right,
          path: path(),
          unified: one,
          blockActions: hunks ? (b) => actionsFor(b, hunks) : undefined,
        }),
      );
    });
  });
  onCleanup(() => diff()?.destroy());

  const layout = (one: boolean) => {
    setUnified(one);
    localStorage.setItem(UNIFIED, one ? "1" : "0");
  };
  const step = (dir: 1 | -1) => diff()?.step(dir);
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "F7") {
      e.preventDefault();
      step(e.shiftKey ? -1 : 1);
    }
  };
  const what = () => {
    const d = diff();
    if (!d) return "";
    if (d.kind === "new") return "New file";
    if (d.kind === "deleted") return "Deleted file";
    if (d.kind === "same") return "No differences";
    return d.changes === 1 ? "1 change" : `${d.changes} changes`;
  };

  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: F7 / Shift+F7 move between changes
    <div class="diff-view" onKeyDown={onKey}>
      <div class="diff-bar">
        <span class="strong truncate" title={path()}>
          {path().split("/").pop()}
        </span>
        <Show
          when={diff()}
          fallback={
            <span class="meta">
              {sides.error ? String(sides.error.message ?? sides.error) : "Loading…"}
            </span>
          }
        >
          {(d) => (
            <>
              <span class="fg3">{what()}</span>
              <DiffStat added={d().added} removed={d().removed} />
            </>
          )}
        </Show>
        <span class="grow" />
        <Show when={diff()?.kind === "changed"}>
          <span class="fg3 truncate diff-label">
            {sides()?.leftLabel} → {sides()?.rightLabel}
          </span>
          <button
            type="button"
            class="icon-btn"
            aria-label="Previous change"
            title={`Previous change (${keyFor("diff.prev") ?? "⇧F7"})`}
            onClick={() => step(-1)}
          >
            <Icon name="up" size={14} />
          </button>
          <button
            type="button"
            class="icon-btn"
            aria-label="Next change"
            title={`Next change (${keyFor("diff.next") ?? "F7"})`}
            onClick={() => step(1)}
          >
            <Icon name="down" size={14} />
          </button>
          <div class="segmented">
            <button
              type="button"
              class="btn sm"
              classList={{ on: !unified() }}
              aria-pressed={!unified()}
              onClick={() => layout(false)}
            >
              Split
            </button>
            <button
              type="button"
              class="btn sm"
              classList={{ on: unified() }}
              aria-pressed={unified()}
              onClick={() => layout(true)}
            >
              Unified
            </button>
          </div>
        </Show>
      </div>
      <div
        class="diff-host cm-host"
        ref={(el) => {
          host = el;
        }}
      />
    </div>
  );
}
