/** What stands above the message box: the tasks of the agent and the files it changed. */
import { createMemo, createSignal, For, Show } from "solid-js";
import { type Changed, keep, openAt, undo } from "../core/agents";
import { type Session, shortFolder, shownPath } from "../core/agentText";
import { diffLines } from "../editor/lineDiff";
import { FileIcon } from "../kit/fileIcons";
import { Icon } from "../kit/icons";
import { Rows } from "../kit/Rows";
import { Size } from "./agentSteps";
import { fileKind } from "./fileKinds";

export const done = (steps?: readonly { status: string }[]) =>
  !!steps?.length && steps.every((x) => x.status === "completed");

export function TaskList(props: { steps: { content: string; status: string }[]; live: boolean }) {
  return (
    <ol>
      <For each={props.steps}>
        {(x) => (
          <li class={x.status}>
            <Show
              when={x.status === "in_progress" && props.live}
              fallback={
                <i class="task-sign" aria-hidden="true">
                  <Show when={x.status === "completed"}>
                    <Icon name="check" size={10} />
                  </Show>
                </i>
              }
            >
              <span class="busy-ring" />
            </Show>
            <span>{x.content}</span>
          </li>
        )}
      </For>
    </ol>
  );
}

/** What the agent means to do, and how far it is. */
export function Tasks(props: { steps: { content: string; status: string }[]; live: boolean }) {
  const [open, setOpen] = createSignal<boolean>();
  const isOpen = () => open() ?? props.steps.length <= 6;
  const ready = () => props.steps.filter((x) => x.status === "completed").length;
  const now = () =>
    props.steps.find((x) => x.status === "in_progress") ??
    props.steps.find((x) => x.status !== "completed");
  return (
    <section class="tasks" aria-label="Tasks">
      <button
        type="button"
        class="shelf-row"
        aria-expanded={isOpen()}
        onClick={() => setOpen(!isOpen())}
      >
        <Icon name="chevron" size={12} class={isOpen() ? "" : "turn-right"} />
        <span class="strong">Tasks</span>
        <span class="num fg2">
          {ready()} of {props.steps.length}
        </span>
        <span class="grow truncate fg2">{isOpen() ? "" : (now()?.content ?? "")}</span>
      </button>
      <Show when={isOpen()}>
        <TaskList steps={props.steps} live={props.live} />
      </Show>
    </section>
  );
}

const lines = (t: string | null) => (t ? t.replace(/\n$/, "").split("\n") : []);
export function counts(f: Changed): { added: number; removed: number } {
  let added = 0;
  let removed = 0;
  for (const e of diffLines(lines(f.before), lines(f.after))) {
    removed += e.a[1] - e.a[0];
    added += e.b[1] - e.b[0];
  }
  return { added, removed };
}

export function Changes(props: { s: Session; files: Changed[] }) {
  const [open, setOpen] = createSignal<boolean>();
  const isOpen = () => open() ?? (!props.s.running && props.files.length <= 5);
  const all = createMemo(() => {
    const sum = { added: 0, removed: 0 };
    for (const f of props.files) {
      const n = counts(f);
      sum.added += n.added;
      sum.removed += n.removed;
    }
    return sum;
  });
  return (
    <section class="agent-changes" aria-label="What it changed">
      {/* One file needs no line above it that says the same again. */}
      <Show when={props.files.length > 1}>
        <div class="shelf-line">
          <button
            type="button"
            class="shelf-row"
            aria-expanded={isOpen()}
            onClick={() => setOpen(!isOpen())}
          >
            <Icon name="chevron" size={12} class={isOpen() ? "" : "turn-right"} />
            <span class="strong truncate">{props.files.length} files changed</span>
            <span class="num act-size">
              <Size {...all()} />
            </span>
          </button>
          <Show when={!props.s.running}>
            <button
              type="button"
              class="btn ghost sm"
              title="Put all files back"
              onClick={() => void undo(props.s.chat)}
            >
              Undo all
            </button>
            <button
              type="button"
              class="btn sm"
              title="All of it is good"
              onClick={() => void keep(props.s.chat)}
            >
              Keep all
            </button>
          </Show>
        </div>
      </Show>
      <Show when={isOpen() || props.files.length === 1}>
        <div class="agent-files" classList={{ one: props.files.length === 1 }}>
          <Rows each={props.files} by={(f) => f.file}>
            {(f) => <ChangedFile s={props.s} f={f()} alone={props.files.length === 1} />}
          </Rows>
        </div>
      </Show>
    </section>
  );
}

export function ChangedFile(props: {
  s: Session;
  f: Changed;
  alone: boolean;
  /** Shows the change here in place of the editor. */
  look?: (f: Changed) => void;
}) {
  const n = createMemo(() => counts(props.f));
  const path = () => shownPath(props.s, props.f.path);
  const name = () => props.f.path.split("/").pop() ?? props.f.path;
  const first = () => {
    const e = diffLines(lines(props.f.before), lines(props.f.after))[0];
    return e ? e.b[0] + 1 : 1;
  };
  const fate = () => (props.f.after === null ? "deleted" : props.f.before === null ? "new" : "");
  return (
    <div class="shelf-line agent-file">
      <button
        type="button"
        class="shelf-row"
        title={path()}
        disabled={props.f.after === null && !props.look}
        onClick={() =>
          props.look ? props.look(props.f) : openAt(props.s.chat, props.f.path, first())
        }
      >
        <FileIcon kind={fileKind(name())} />
        <span class="truncate" classList={{ gone: props.f.after === null }}>
          {name()}
        </span>
        <Show when={fate()}>{(w) => <span class="agent-fate">{w()}</span>}</Show>
        <span class="meta truncate grow">{shortFolder(path())}</span>
        <Show when={!props.f.unreadable} fallback={<span class="meta">not text</span>}>
          <span class="num act-size">
            <Size {...n()} />
          </span>
        </Show>
      </button>
      <Show when={!props.s.running}>
        <Show
          when={props.alone}
          fallback={
            <>
              <button
                type="button"
                class="icon-btn"
                title="Undo: put this file back"
                aria-label={`Undo ${name()}`}
                onClick={() => void undo(props.s.chat, props.f.path)}
              >
                <Icon name="back" size={14} />
              </button>
              <button
                type="button"
                class="icon-btn"
                title="Keep: this file is good"
                aria-label={`Keep ${name()}`}
                onClick={() => void keep(props.s.chat, props.f.path)}
              >
                <Icon name="check" size={14} />
              </button>
            </>
          }
        >
          <button
            type="button"
            class="btn ghost sm"
            title="Put this file back"
            onClick={() => void undo(props.s.chat, props.f.path)}
          >
            Undo
          </button>
          <button
            type="button"
            class="btn sm"
            title="This file is good"
            onClick={() => void keep(props.s.chat, props.f.path)}
          >
            Keep
          </button>
        </Show>
      </Show>
    </div>
  );
}
