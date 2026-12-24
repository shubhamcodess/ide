/**
 * The Debugger window: what is stopped where, the values there, expressions to
 * watch and to work out, steps, and every breakpoint in one list.
 */
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  type JSX,
  Match,
  on,
  Show,
  Switch,
} from "solid-js";
import { runCommand } from "../core/commands";
import { keyCaps, keyFor } from "../core/keymap";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { message, repoName } from "../core/running";
import {
  breakpoints,
  changeBreakpoint,
  children,
  dropFrame,
  evaluate,
  exceptions,
  forget,
  muted,
  PAGE,
  removeAllBreakpoints,
  session,
  sessions,
  setExceptions,
  setMuted,
  setShown,
  setValue,
  setWatches,
  showFrame,
  shown,
  showThread,
  stopTick,
  toggleBreakpoint,
  type Value,
  type Variable,
  watches,
  watchField,
} from "../editor/debug";
import { copyText } from "../editor/gitActions";
import { goTo } from "../editor/goto";
import { relative } from "../editor/navigate";
import { Icon, type IconName } from "../kit/icons";

const hint = (command: string) => {
  const key = keyFor(command);
  return key
    ? keyCaps(key)
        .map((c) => c.join(""))
        .join(" ")
    : "";
};
const TABS = [
  ["values", "Values"],
  ["console", "Console"],
  ["breakpoints", "Breakpoints"],
] as const;
type Tab = (typeof TABS)[number][0];
const [tab, setTab] = createSignal<Tab>("values");
export const showBreakpoints = () => setTab("breakpoints");

function Act(props: {
  icon: IconName;
  label: string;
  command: string;
  off?: boolean;
  class?: string;
}) {
  return (
    <button
      type="button"
      class={`icon-btn ${props.class ?? ""}`}
      title={[props.label, hint(props.command)].filter(Boolean).join("  ")}
      aria-label={props.label}
      disabled={props.off}
      onClick={() => runCommand(props.command)}
    >
      <Icon name={props.icon} size={14} />
    </button>
  );
}

export function DebuggerView() {
  const s = session;
  const stopped = () => s()?.state === "stopped";
  const ended = () => !s() || s()?.state === "ended";
  const [all, setAll] = createSignal(false);
  // The person's own code first; the framework's frames are there when asked for.
  const frames = createMemo(() => {
    const list = (s()?.frames ?? []).map((f, i) => ({ f, i, own: !!relative(f.path ?? null) }));
    return all() || !list.some((x) => x.own)
      ? list
      : list.filter((x) => x.own || x.i === s()?.frame || x.i === 0);
  });
  const hidden = () => (s()?.frames.length ?? 0) - frames().length;
  const why = () => {
    const x = s();
    if (!x) return "";
    if (x.state === "ended") return "Ended";
    if (x.state === "running") return "Running";
    return x.thrown
      ? `Thrown: ${x.thrown}`
      : x.reason === "breakpoint"
        ? "At a breakpoint"
        : "Stopped";
  };

  return (
    <div class="debug-view">
      <div class="hier-head">
        <Show when={Object.keys(sessions).length > 1}>
          <For each={Object.values(sessions)}>
            {(x) => (
              <button
                type="button"
                class="find-toggle"
                classList={{ on: x.id === shown() }}
                onClick={() => {
                  setShown(x.id);
                  if (x.state === "stopped") void showFrame(x.id, x.frame);
                }}
              >
                {x.name}
                {x.state === "ended" ? " (ended)" : ""}
              </button>
            )}
          </For>
          <span class="tool-gap" />
        </Show>
        <Show
          when={!stopped()}
          fallback={<Act icon="resume" label="Go on" command="debug.resume" class="run-go" />}
        >
          <Act icon="pause" label="Pause" command="debug.pause" off={ended()} />
        </Show>
        <Act icon="stop" label="Stop" command="debug.stop" off={ended()} class="run-stop" />
        <span class="tool-gap" />
        <Act icon="stepOver" label="Step over" command="debug.over" off={!stopped()} />
        <Act icon="stepInto" label="Step into" command="debug.into" off={!stopped()} />
        <Act
          icon="target"
          label="Step into one of the calls"
          command="debug.intoOne"
          off={!stopped()}
        />
        <Act icon="stepOut" label="Step out" command="debug.out" off={!stopped()} />
        <Act icon="runTo" label="Run to the cursor" command="debug.toCursor" off={!stopped()} />
        <Act
          icon="drop"
          label="Leave this method and call it again"
          command="debug.drop"
          off={!stopped()}
        />
        <span class="tool-gap" />
        <Act
          icon="bolt"
          label="Put the changed code into the running application"
          command="debug.swap"
          off={ended() || s()?.language !== "java"}
        />
        <button
          type="button"
          class="icon-btn"
          classList={{ on: muted() }}
          aria-pressed={muted()}
          title="Switch all breakpoints off and on"
          aria-label="Switch all breakpoints off and on"
          onClick={() => setMuted(!muted())}
        >
          <Icon name="mute" size={14} />
        </button>
        <span class="truncate grow debug-why" classList={{ bad: !!s()?.thrown }} title={why()}>
          {why()}
        </span>
        <For each={TABS}>
          {([id, label]) => (
            <button
              type="button"
              class="find-toggle"
              classList={{ on: tab() === id }}
              aria-pressed={tab() === id}
              onClick={() => setTab(id)}
            >
              {label}
            </button>
          )}
        </For>
        <Show when={s()?.state === "ended"}>
          <button
            type="button"
            class="icon-btn"
            title="Take this one off the list"
            aria-label="Take this one off the list"
            onClick={() => forget(shown())}
          >
            <Icon name="close" size={14} />
          </button>
        </Show>
      </div>
      <Switch>
        <Match when={tab() === "breakpoints"}>
          <Breakpoints />
        </Match>
        <Match when={!s()}>
          <div class="view-empty">
            Nothing is being debugged. Use Debug above a test or a main method, or{" "}
            <button type="button" class="link" onClick={() => runCommand("debug.attach")}>
              attach to a running JVM
            </button>
            .
          </div>
        </Match>
        <Match when={tab() === "console"}>
          <Console />
        </Match>
        <Match when={true}>
          <div class="debug-body">
            <div class="debug-frames">
              <Show when={s()?.threads.length}>
                <button
                  type="button"
                  class="row debug-thread"
                  title="Choose a thread"
                  onClick={() => {
                    const x = s();
                    if (x)
                      openPicker({
                        title: "Threads",
                        placeholder: "Thread",
                        items: (q) =>
                          x.threads
                            .filter((t) => t.name.toLowerCase().includes(q.toLowerCase()))
                            .map((t) => ({
                              id: String(t.id),
                              label: t.name,
                              icon: "layers" as IconName,
                              run: () => void showThread(x.id, t.id),
                            })),
                      });
                  }}
                >
                  <Icon name="layers" size={13} />
                  <span class="truncate grow">
                    {s()?.threads.find((t) => t.id === s()?.thread)?.name ?? "Threads"}
                  </span>
                  <Icon name="chevron" size={12} />
                </button>
              </Show>
              <div class="scroll" role="listbox" aria-label="Frames">
                <For each={frames()}>
                  {(x) => (
                    <button
                      type="button"
                      role="option"
                      aria-selected={x.i === s()?.frame}
                      class="row"
                      classList={{ on: x.i === s()?.frame, fg3: !x.own }}
                      title={x.f.path ?? x.f.name}
                      onClick={() => void showFrame(shown(), x.i)}
                      onContextMenu={(e) => {
                        e.preventDefault();
                        openContextMenu(e.clientX, e.clientY, [
                          {
                            label: "Leave this method and call it again",
                            run: () => void dropFrame(x.f.id),
                          },
                          {
                            label: "Copy the stack",
                            run: () =>
                              void copyText(
                                (s()?.frames ?? []).map((f) => `${f.name}:${f.line}`).join("\n"),
                                "Stack copied",
                              ),
                          },
                        ]);
                      }}
                    >
                      <span class="truncate mono">{x.f.name}</span>
                      <span class="meta num">{x.f.line > 0 ? x.f.line : ""}</span>
                    </button>
                  )}
                </For>
                <Show when={hidden() > 0 || all()}>
                  <button type="button" class="row link" onClick={() => setAll(!all())}>
                    {all() ? "Only my code" : `${hidden()} frames of libraries`}
                  </button>
                </Show>
                <Show when={s()?.state === "running"}>
                  <div class="view-empty">Running. It stops at the next breakpoint.</div>
                </Show>
              </div>
            </div>
            <div class="debug-values scroll">
              <Watches />
              <For each={s()?.scopes}>
                {(scope, i) => (
                  <>
                    <Show when={(s()?.scopes.length ?? 0) > 1}>
                      <div class="section-label">{scope.name}</div>
                    </Show>
                    <Show when={i() === 0} fallback={<Values of={scope.reference} depth={0} />}>
                      <For each={s()?.variables}>
                        {(v) => <Node v={v} parent={scope.reference} depth={0} />}
                      </For>
                    </Show>
                  </>
                )}
              </For>
            </div>
          </div>
        </Match>
      </Switch>
    </div>
  );
}

/** What is inside a value, read when it is opened; long lists come in pages. */
function Values(props: { of: number; depth: number; indexed?: number }) {
  const [list, setList] = createSignal<Variable[]>([]);
  const [bad, setBad] = createSignal("");
  const more = async () => {
    try {
      const paged = (props.indexed ?? 0) > PAGE;
      const got = await children(shown(), props.of, paged ? list().length : undefined);
      setList((l) => [...l, ...got]);
    } catch (e) {
      setBad(message(e));
    }
  };
  void more();
  return (
    <>
      <For each={list()}>{(v) => <Node v={v} parent={props.of} depth={props.depth} />}</For>
      <Show when={(props.indexed ?? 0) > list().length && list().length}>
        <button
          type="button"
          class="row link"
          style={{ "padding-left": `${props.depth * 14 + 24}px` }}
          onClick={() => void more()}
        >
          {(props.indexed ?? 0) - list().length} more
        </button>
      </Show>
      <Show when={bad()}>
        <div class="meta">{bad()}</div>
      </Show>
    </>
  );
}

function Node(props: { v: Variable; parent: number; depth: number; tail?: JSX.Element }) {
  const [open, setOpen] = createSignal(false);
  const [editing, setEditing] = createSignal(false);
  const v = () => props.v;
  const set = async (text: string) => {
    setEditing(false);
    if (text === v().value) return;
    try {
      await setValue(props.parent, v().name, text);
    } catch (e) {
      notify({ kind: "error", text: `${v().name} was not changed: ${message(e)}` });
    }
  };
  return (
    <>
      <div
        class="row debug-value"
        style={{ "padding-left": `${props.depth * 14 + 8}px` }}
        role="treeitem"
        aria-expanded={v().reference ? open() : undefined}
        tabIndex={-1}
        onContextMenu={(e) => {
          e.preventDefault();
          openContextMenu(e.clientX, e.clientY, [
            { label: "Set value…", run: () => setEditing(true) },
            { label: "Copy value", run: () => void copyText(v().value, "Value copied") },
            {
              label: "Add to watches",
              run: () => setWatches([...new Set([...watches(), v().expression || v().name])]),
            },
            {
              label: "Stop when it is written",
              run: () => void watchField(props.parent, v().name),
            },
          ]);
        }}
      >
        <button
          type="button"
          class="hier-twisty bare"
          aria-label={open() ? "Close" : "Open"}
          disabled={!v().reference}
          onClick={() => setOpen(!open())}
        >
          <Show when={v().reference}>
            <Icon name="chevron" size={12} class={open() ? "" : "rot"} />
          </Show>
        </button>
        <span class="mono debug-name">{v().name}</span>
        <Show
          when={!editing()}
          fallback={
            <input
              class="input mono grow"
              value={v().value}
              aria-label={`New value of ${v().name}`}
              ref={(el) => queueMicrotask(() => el.select())}
              onKeyDown={(e) => {
                if (e.key === "Enter" || e.key === "Escape") e.stopPropagation();
                if (e.key === "Enter") void set(e.currentTarget.value);
                else if (e.key === "Escape") setEditing(false);
              }}
              onBlur={() => setEditing(false)}
            />
          }
        >
          {/* biome-ignore lint/a11y/noStaticElementInteractions: the menu has "Set value" for the keyboard */}
          <span
            class="mono truncate grow"
            title={[v().type, v().value].filter(Boolean).join("\n")}
            onDblClick={() => setEditing(true)}
          >
            {v().value}
          </span>
        </Show>
        {props.tail}
      </div>
      <Show when={open() && v().reference}>
        <Values of={v().reference} depth={props.depth + 1} indexed={v().indexed ?? 0} />
      </Show>
    </>
  );
}

function Watches() {
  const [values, setValues] = createSignal<Record<string, Value | string>>({});
  createEffect(
    on([stopTick, watches, shown], async () => {
      if (session()?.state !== "stopped") return;
      const got = await Promise.all(
        watches().map(
          async (w) => [w, await evaluate(w, "watch").catch((e) => message(e))] as const,
        ),
      );
      setValues(Object.fromEntries(got));
    }),
  );
  return (
    <div class="debug-watches">
      <input
        class="input mono"
        placeholder="Work out or watch an expression"
        aria-label="Expression to watch"
        onKeyDown={(e) => {
          const text = e.currentTarget.value.trim();
          if (e.key !== "Enter" || !text) return;
          setWatches([...new Set([...watches(), text])]);
          e.currentTarget.value = "";
        }}
      />
      <For each={watches()}>
        {(w) => {
          const got = () => values()[w];
          const v = (): Variable => {
            const g = got();
            return typeof g === "object"
              ? { name: w, value: g.result, type: g.type, reference: g.reference }
              : { name: w, value: g ?? "", reference: 0 };
          };
          return (
            <Node
              v={v()}
              parent={0}
              depth={0}
              tail={
                <button
                  type="button"
                  class="icon-btn"
                  aria-label={`Stop watching ${w}`}
                  title="Stop watching"
                  onClick={() => setWatches(watches().filter((x) => x !== w))}
                >
                  <Icon name="close" size={12} />
                </button>
              }
            />
          );
        }}
      </For>
    </div>
  );
}

function Console() {
  const [said, setSaid] = createSignal<{ q: string; a: string; bad?: boolean }[]>([]);
  const past: string[] = [];
  let at = 0;
  let box: HTMLDivElement | undefined;
  createEffect(() => {
    said();
    session()?.output.length;
    queueMicrotask(() => box?.scrollTo(0, box.scrollHeight));
  });
  const ask = async (q: string) => {
    past.push(q);
    at = past.length;
    try {
      const v = await evaluate(q);
      setSaid((l) => [...l, { q, a: v.result }]);
      const s = session();
      // It may have changed something.
      if (s) void showFrame(s.id, s.frame);
    } catch (e) {
      setSaid((l) => [...l, { q, a: message(e), bad: true }]);
    }
  };
  return (
    <div class="debug-console">
      <div class="scroll selectable mono" ref={box}>
        <For each={session()?.output}>
          {(o) => <pre classList={{ bad: o.kind === "stderr" }}>{o.text}</pre>}
        </For>
        <For each={said()}>
          {(x) => (
            <>
              <pre class="fg3">{x.q}</pre>
              <pre classList={{ bad: x.bad }}>{x.a}</pre>
            </>
          )}
        </For>
      </div>
      <input
        class="input mono"
        placeholder={
          session()?.state === "stopped"
            ? "Expression, worked out where it stands"
            : "Expressions can be worked out while it is stopped"
        }
        aria-label="Expression"
        disabled={session()?.state !== "stopped"}
        onKeyDown={(e) => {
          const el = e.currentTarget;
          if (e.key === "Enter" && el.value.trim()) {
            void ask(el.value.trim());
            el.value = "";
          } else if (e.key === "ArrowUp" && at > 0) el.value = past[--at] ?? "";
          else if (e.key === "ArrowDown" && at < past.length) el.value = past[++at] ?? "";
        }}
      />
    </div>
  );
}

function Breakpoints() {
  const list = createMemo(() =>
    Object.entries(breakpoints).flatMap(([file, l]) => l.map((b) => ({ file, b }))),
  );
  const [classes, setClasses] = createSignal(exceptions().classes.join(", "));
  const flip = (k: "caught" | "uncaught") =>
    setExceptions({ ...exceptions(), [k]: !exceptions()[k] });
  return (
    <div class="scroll debug-breaks">
      <div class="debug-exceptions">
        <span>Stop when an exception is thrown</span>
        <label>
          <input
            type="checkbox"
            checked={exceptions().uncaught}
            onChange={() => flip("uncaught")}
          />{" "}
          and not caught
        </label>
        <label>
          <input type="checkbox" checked={exceptions().caught} onChange={() => flip("caught")} />{" "}
          and caught
        </label>
        <input
          class="input mono grow"
          value={classes()}
          placeholder="Any class. Or only these: java.lang.IllegalStateException"
          aria-label="Only these exception classes"
          onInput={(e) => setClasses(e.currentTarget.value)}
          onChange={(e) =>
            setExceptions({
              ...exceptions(),
              classes: e.currentTarget.value.split(/[\s,]+/).filter(Boolean),
            })
          }
        />
        <button
          type="button"
          class="btn ghost sm"
          disabled={!list().length}
          onClick={removeAllBreakpoints}
        >
          Remove all
        </button>
      </div>
      <Show
        when={list().length}
        fallback={
          <div class="view-empty">
            No breakpoints. Click beside a line number to add one; right-click it for conditions.
          </div>
        }
      >
        <For each={list()}>
          {({ file, b }) => {
            const at = relative(file);
            return (
              <div class="row">
                <input
                  type="checkbox"
                  checked={b.on}
                  aria-label={`Breakpoint at line ${b.line}`}
                  onChange={() => changeBreakpoint(file, b.line, { on: !b.on })}
                />
                <button
                  type="button"
                  class="link truncate"
                  onClick={() => at && goTo(at.root, at.path, b.line)}
                >
                  {file.split("/").pop()}:{b.line}
                </button>
                <span class="meta truncate grow">
                  {[
                    b.condition && `when ${b.condition}`,
                    b.hits && `from hit ${b.hits}`,
                    b.log && `says ${b.log}`,
                    b.once && "once",
                    at && repoName(at.root),
                  ]
                    .filter(Boolean)
                    .join(", ")}
                </span>
                <button
                  type="button"
                  class="icon-btn"
                  aria-label="Remove"
                  title="Remove"
                  onClick={() => toggleBreakpoint(file, b.line)}
                >
                  <Icon name="close" size={12} />
                </button>
              </div>
            );
          }}
        </For>
      </Show>
    </div>
  );
}
