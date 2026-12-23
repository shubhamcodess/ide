/**
 * The diff viewer: what changed, how much, and the code (editor/diffKit.ts).
 * Its own chunk: the merge code loads only when a diff opens.
 */

import { Text } from "@codemirror/state";
import { createEffect, createMemo, createSignal, onCleanup, Show, untrack } from "solid-js";
import { keyFor } from "../core/keymap";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { copyToClipboard } from "../core/os";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import {
  carry,
  comment,
  lines,
  loadTalk,
  type PrFile,
  type Row,
  rowsOf,
  type Side,
  talkOf,
} from "../core/talk";
import { applyEditSet, lastApplied, undoRefactoring } from "../editor/apply";
import { type Block, type Hunk, type LineSel, linesAt, linesOfBlock } from "../editor/blocks";
import { headOf, loadSides } from "../editor/compare";
import { type BlockAction, type BlockEdit, type DiffHandle, showDiff } from "../editor/diffKit";
import { setUnified, unified } from "../editor/diffLayout";
import { diffLines } from "../editor/lineDiff";
import { ReviewViews } from "../editor/ReviewViews";
import { gitTick, openEditors, setGitTick } from "../editor/state";
import { ofSide, talkMarks } from "../editor/talkMarks";
import { Icon } from "../kit/icons";
import type { ViewProps } from "./registry";

export { unified };

/** Side by side, or one text; the same for every difference in the app. */
export function DiffLayout() {
  const layout = setUnified;
  return (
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
  );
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
  const [sides] = createRead(
    () => ({ ...(props.view.props ?? {}), tick: String(gitTick()) }),
    (p) => loadSides(p),
  );
  const head = () => props.view.props?.mode === "head";
  /** Full path of the side on the right, the one that can change. */
  const file = () => {
    const p = props.view.props ?? {};
    const rel = head() ? p.path : p.mode === "files" ? p.b : undefined;
    return rel ? `${(p.root ?? "").replace(/[\\/]+$/, "")}/${rel}` : null;
  };
  const askHunks = async () => {
    const at = file();
    const repo = at ? (await headOf(at)).repo : undefined;
    if (!repo) return null;
    const ask = (staged: boolean) =>
      call<{ files: { hunks: Hunk[] }[] }>("git.diff", { ...repo, staged }).then(
        (r) => r.files[0]?.hunks ?? [],
      );
    const [unstaged, staged] = await Promise.all([ask(false), ask(true)]);
    return { repo, unstaged, staged };
  };
  /** For a file against HEAD: its unstaged and staged hunks, to keep blocks one by one. */
  const [hunks] = createRead(
    () => (head() ? { ...props.view.props, tick: gitTick() } : null),
    () => askHunks().catch(() => null),
  );

  /** Stages a block, or takes it back out. Reads git again first, so it acts on what is there now. */
  const stage = async (
    pick: (h: { unstaged: Hunk[]; staged: Hunk[] }) => { unstaged: LineSel[]; staged: LineSel[] },
    on: boolean,
  ): Promise<boolean> => {
    let done = false;
    try {
      const open = openEditors.get(file() ?? "");
      if (open && open.text() !== open.savedText()) await open.save();
      const now = await askHunks();
      const lines = now && pick(now)[on ? "unstaged" : "staged"];
      if (lines?.length) {
        await call(on ? "git.stage" : "git.unstage", { ...now?.repo, lines });
        done = true;
      }
    } catch (e) {
      notify({ kind: "error", text: e instanceof Error ? e.message : String(e) });
    }
    setGitTick(gitTick() + 1);
    return done;
  };
  /** Puts the old text of a block back into the file; one undo brings the change back. */
  const revert = async (e: BlockEdit) => {
    const at = file();
    const text = sides()?.right;
    if (!at || text === undefined) return;
    const open = openEditors.get(at);
    const wasSaved = open ? open.text() === open.savedText() : false;
    const doc = Text.of(text.split(/\r?\n/));
    const pos = (o: number) => {
      const line = doc.lineAt(o);
      return { line: line.number - 1, col: o - line.from };
    };
    const insert = text.includes("\r\n") ? e.insert.replace(/\n/g, "\r\n") : e.insert;
    const edit = { range: { start: pos(e.from), end: pos(e.to) }, text: insert };
    const done = await applyEditSet(
      { changes: [{ kind: "text", path: at, edits: [edit] }], edits: 1, files: 1 },
      "Revert block",
      { expect: { [at]: text } },
    );
    if (!done) return;
    const save = async () => {
      if (wasSaved) await openEditors.get(at)?.save();
      setGitTick(gitTick() + 1);
    };
    await save();
    // Only the latest one can be taken back: an older undo would act on the wrong change.
    const mine = lastApplied();
    notify({
      kind: "success",
      text: "Block reverted.",
      actions: [
        {
          label: "Undo",
          run: () => {
            if (lastApplied() === mine) void undoRefactoring().then(save);
            else notify({ kind: "info", text: "A later change is undone first." });
          },
        },
      ],
    });
  };
  /** The pull request this compares a file of, as a whole; comments go to its lines. */
  const prFile = createMemo<PrFile | null>(
    () => {
      const p = props.view.props ?? {};
      if (!p.pull || !p.root || !p.path || !p.rev || !p.from) return null;
      return { root: p.root, number: Number(p.pull), path: p.path, head: p.rev, from: p.from };
    },
    null,
    { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) },
  );
  createEffect(() => {
    const f = prFile();
    if (f && !untrack(() => talkOf(f))) void loadTalk(f);
  });
  /** Since the last look the left side is another text than the one comments go to. */
  const sayable = (side: Side) =>
    side === "new" || props.view.props?.base === props.view.props?.from;
  const extra = (side: Side, both: boolean) => {
    const rows = (): Row[] => {
      const f = prFile();
      const s = sides();
      if (!f || !s) return [];
      const all = rowsOf(f);
      if (!both) return sayable(side) ? ofSide(all, side) : [];
      const old = sayable("old") ? ofSide(all, "old") : [];
      const edits = old.length ? diffLines(lines(s.left), lines(s.right)) : [];
      // A line that was taken out: its box stands where the line was.
      const at = (n: number) => carry(edits, n, true) ?? 1;
      return [
        ...ofSide(all, "new"),
        ...old.map((r) => ({ ...r, spot: { from: at(r.spot.from), to: at(r.spot.to) } })),
      ];
    };
    return talkMarks({
      file: () => (sayable(side) && prFile() && talkOf(prFile() as PrFile) ? prFile() : null),
      rows,
      add: (at, quote, suggest) => {
        const f = prFile();
        if (f) comment(f, side, at, quote, suggest);
      },
    });
  };
  const sayMenu = (side: Side, from: number, to: number, e: MouseEvent) => {
    const f = prFile();
    const all = lines((side === "old" ? sides()?.left : sides()?.right) ?? "");
    if (!f || !talkOf(f) || !sayable(side)) return;
    e.preventDefault();
    const what = from === to ? "this line" : "these lines";
    const quote = all.slice(from - 1, to).join("\n");
    const picked = window.getSelection()?.toString() ?? "";
    openContextMenu(e.clientX, e.clientY, [
      { label: `Comment on ${what}`, run: () => comment(f, side, { from, to }, quote) },
      {
        label: "Suggest a change",
        disabled: side === "old",
        reason: "Only the new code can be changed",
        run: () => comment(f, side, { from, to }, quote, true),
      },
      "-",
      {
        label: "Copy",
        disabled: !picked,
        run: () => void copyToClipboard(picked).catch(() => {}),
      },
    ]);
  };
  const lineMenu = (side: "old" | "new", from: number, to: number, e: MouseEvent) => {
    const h = hunks();
    if (!h) return;
    e.preventDefault();
    const pick = (x: { unstaged: Hunk[]; staged: Hunk[] }) =>
      linesAt(side, from, to, x.unstaged, x.staged);
    const have = pick(h);
    const what = from === to ? "this line" : "these lines";
    const picked = window.getSelection()?.toString() ?? "";
    openContextMenu(e.clientX, e.clientY, [
      {
        label: `Keep ${what} (stage)`,
        disabled: !have.unstaged.length,
        run: () => void stage(pick, true),
      },
      {
        label: `Take ${what} out of the commit`,
        disabled: !have.staged.length,
        run: () => void stage(pick, false),
      },
      "-",
      {
        label: "Copy",
        disabled: !picked,
        run: () => void copyToClipboard(picked).catch(() => {}),
      },
    ]);
  };
  const actionsFor = (b: Block, back: BlockEdit): BlockAction[] => {
    const h = hunks();
    const out: BlockAction[] = [
      {
        label: "Revert",
        icon: "revert",
        title: head() ? "Revert: put the old lines back" : "Copy the left lines over",
        run: () => void revert(back),
      },
    ];
    const mine = h && linesOfBlock(b, h.unstaged, h.staged);
    if (mine && (mine.unstaged.length || mine.staged.length)) {
      const kept = !mine.unstaged.length;
      out.push({
        label: kept ? "Kept" : "Keep",
        icon: "keep",
        on: kept,
        title: kept ? "Staged for the commit; click to take it out" : "Keep: stage for the commit",
        run: () => stage((h) => linesOfBlock(b, h.unstaged, h.staged), !kept),
      });
    }
    return out;
  };
  const [diff, setDiff] = createSignal<DiffHandle | null>(null);
  let host: HTMLDivElement | undefined;
  const path = () => props.view.props?.path ?? props.view.props?.b ?? "";

  createEffect(() => {
    const s = sides();
    const one = unified();
    hunks();
    queueMicrotask(() => {
      if (!s || !host || sides.error) return;
      setDiff(
        showDiff(host, untrack(diff), {
          before: s.left,
          after: s.right,
          path: path(),
          unified: one,
          blockActions: file() ? actionsFor : undefined,
          onMenu: head() ? lineMenu : prFile() ? sayMenu : undefined,
          extra: prFile() ? extra : undefined,
        }),
      );
    });
  });
  onCleanup(() => diff()?.destroy());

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
          <Show when={!props.view.props?.review}>
            <DiffLayout />
          </Show>
        </Show>
        <Show when={props.view.props?.review}>
          <ReviewViews
            root={props.view.props?.root ?? ""}
            path={path()}
            now={unified() ? "unified" : "split"}
            diff={props.view.id}
          />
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
