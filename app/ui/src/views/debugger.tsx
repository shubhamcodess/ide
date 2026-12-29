/**
 * The Debugger window: what is stopped where, the values there, expressions to
 * watch and to work out, steps, and every breakpoint in one list.
 */

import { createEffect, createMemo, createSignal, For, Match, on, Show, Switch } from "solid-js";
import { runCommand } from "../core/commands";
import { keyCaps, keyFor } from "../core/keymap";
import { openContextMenu } from "../core/menu";
import { openPicker } from "../core/palette";
import { configs, start } from "../core/running";
import { has } from "../core/wild";
import {
  ask,
  dropFrame,
  evaluate,
  evaluated,
  forget,
  frameName,
  muted,
  placeOf,
  session,
  sessions,
  setMuted,
  setShown,
  setWatches,
  showFrame,
  shown,
  showThread,
  stopTick,
  type Value,
  watches,
  whyNot,
} from "../editor/debug";
import { copyText } from "../editor/gitActions";
import { relative } from "../editor/navigate";
import { Grip, remembered } from "../kit/Grip";
import { Icon, type IconName } from "../kit/icons";
import { Breakpoints } from "./breakpoints";
import { asValue, Expression, Node, treeKeys, Values } from "./debugValues";
import { DebugLog } from "./runLog";
import { SqlSent } from "./sqlSent";
import { Transaction } from "./transaction";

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
  ["log", "Log"],
  ["sql", "SQL"],
  ["console", "Console"],
  ["breakpoints", "Breakpoints"],
] as const;
type Tab = (typeof TABS)[number][0];
const [tab, setTab] = createSignal<Tab>("values");
/** The log also stands beside the values, so that a step shows what it wrote. */
const [logOn, setLogOn] = remembered("debug.log.on", true);
const [logWide, setLogWide] = remembered("debug.log", 460);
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
  const beside = () =>
    logOn() && (tab() === "values" || tab() === "console") && !!(s()?.run || s()?.test);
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
        : x.reason === "step"
          ? "After a step"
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
        <Act
          icon="evaluate"
          label="Evaluate an expression"
          command="debug.evaluate"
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
        <span class="truncate debug-why" classList={{ bad: !!s()?.thrown }} title={why()}>
          {why()}
        </span>
        <Show when={stopped() && s()?.frames[0]}>
          {(f) => (
            <button
              type="button"
              class="link debug-place"
              title="Show where it stands"
              onClick={() => void showFrame(shown(), 0)}
            >
              {(f().source ?? frameName(f().name).owner) || "Here"}:{f().line}
            </button>
          )}
        </Show>
        <Transaction />
        <span class="grow" />
        <Show when={tab() === "values" || tab() === "console"}>
          <button
            type="button"
            class="icon-btn debug-log-on"
            classList={{ on: logOn() }}
            aria-pressed={logOn()}
            title="Log beside it"
            aria-label="Log beside it"
            onClick={() => setLogOn(!logOn())}
          >
            <Icon name="panelRight" size={14} />
          </button>
        </Show>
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
      <div class="debug-body">
        <div class="debug-part">
          <Switch>
            <Match when={tab() === "breakpoints"}>
              <Breakpoints />
            </Match>
            <Match when={!s()}>
              <div class="view-empty">
                Nothing is being debugged. Use Debug above a test or a main method, or{" "}
                <button type="button" class="link" onClick={() => runCommand("debug.attach")}>
                  attach to a running application
                </button>
                .
              </div>
            </Match>
            <Match when={tab() === "log"}>
              <DebugLog />
            </Match>
            <Match when={tab() === "sql"}>
              <SqlSent run={s()?.run ?? ""} />
            </Match>
            <Match when={s()?.state === "ended" && tab() === "values"}>
              <div class="view-empty">
                {s()?.name} has ended.{" "}
                <Show when={configs().find((c) => c.run === s()?.run)}>
                  {(c) => (
                    <button type="button" class="link" onClick={() => void start(c(), true)}>
                      Debug it again
                    </button>
                  )}
                </Show>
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
                                .filter((t) => has(t.name.toLowerCase(), q.toLowerCase()))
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
                                    (s()?.frames ?? [])
                                      .map((f) => `${f.name}:${f.line}`)
                                      .join("\n"),
                                    "the stack",
                                  ),
                              },
                            ]);
                          }}
                        >
                          <span class="truncate mono grow">
                            {frameName(x.f.name).method}{" "}
                            <span class="meta">{frameName(x.f.name).owner}</span>
                          </span>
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
                <div class="debug-values scroll" role="tree" tabIndex={-1} onKeyDown={treeKeys}>
                  <Watches />
                  <For each={s()?.scopes}>
                    {(scope, i) => (
                      <>
                        <Show when={(s()?.scopes.length ?? 0) > 1}>
                          <div class="section-label">{scope.name}</div>
                        </Show>
                        <Show
                          when={i() === 0}
                          fallback={
                            <Values
                              of={scope.reference}
                              depth={0}
                              place={`${placeOf(shown())}/${scope.name}`}
                            />
                          }
                        >
                          <For each={s()?.variables}>
                            {(v) => (
                              <Node
                                v={v}
                                parent={scope.reference}
                                depth={0}
                                place={`${placeOf(shown())}/${v.name}`}
                              />
                            )}
                          </For>
                        </Show>
                      </>
                    )}
                  </For>
                  <Show when={s()?.state === "running"}>
                    <div class="view-empty">Values are here when it stops.</div>
                  </Show>
                </div>
              </div>
            </Match>
          </Switch>
        </div>
        <Show when={beside()}>
          <Grip
            label="Width of the log"
            size={logWide()}
            min={220}
            max={1200}
            grows="left"
            set={setLogWide}
          />
          <div class="debug-log" style={{ "--wide": `${logWide()}px` }}>
            <DebugLog />
          </div>
        </Show>
      </div>
    </div>
  );
}

/** Evaluates something, and keeps what is watched. */
function Watches() {
  const [values, setValues] = createSignal<Record<string, Value | string>>({});
  const [once, setOnce] = createSignal<{ q: string; got: Value | string; stop: number } | null>(
    null,
  );
  const s = session;
  const stopped = () => s()?.state === "stopped";
  createEffect(
    on([stopTick, watches, shown], async () => {
      if (!stopped()) return;
      const got = await Promise.all(
        watches().map(async (w) => [w, await evaluate(w, "watch").catch(whyNot)] as const),
      );
      setValues(Object.fromEntries(got));
    }),
  );
  const ask = async (q: string) => {
    const got = await evaluated(q).catch(whyNot);
    setOnce({ q, got, stop: s()?.stops ?? 0 });
  };
  const keep = (q: string) => {
    setWatches([...new Set([...watches(), q])]);
    setOnce(null);
  };
  // What was evaluated at an earlier stop is no longer true.
  const now = () => {
    const o = once();
    return stopped() && o?.stop === s()?.stops ? o : null;
  };
  const Drop = (props: { label: string; run: () => void; icon: IconName }) => (
    <button
      type="button"
      class="icon-btn"
      aria-label={props.label}
      title={props.label}
      onClick={props.run}
    >
      <Icon name={props.icon} size={12} />
    </button>
  );
  return (
    <div class="debug-watches">
      <div class="debug-ask">
        <Expression
          label="Expression"
          place={stopped() ? "Evaluate an expression, ⇧Enter watches it" : "Watch an expression"}
          onEnter={(text, shift) => {
            if (shift || !stopped()) keep(text);
            else void ask(text);
            return true;
          }}
        />
      </div>
      <Show when={now()}>
        {(o) => (
          <Node
            v={asValue(o().q, o().got)}
            bad={typeof o().got === "string"}
            parent={0}
            depth={0}
            place="once"
            loose
            tail={
              <>
                <Drop label="Keep watching it" icon="pin" run={() => keep(o().q)} />
                <Drop label="Take it away" icon="close" run={() => setOnce(null)} />
              </>
            }
          />
        )}
      </Show>
      <For each={watches()}>
        {(w) => (
          <Node
            v={asValue(w, stopped() ? values()[w] : "")}
            bad={typeof values()[w] === "string"}
            parent={0}
            depth={0}
            place={`watch/${w}`}
            loose
            tail={
              <Drop
                label={`Stop watching ${w}`}
                icon="close"
                run={() => setWatches(watches().filter((x) => x !== w))}
              />
            }
          />
        )}
      </For>
    </div>
  );
}

function Console() {
  let box: HTMLDivElement | undefined;
  createEffect(() => {
    session()?.output.length;
    queueMicrotask(() => box?.scrollTo(0, box.scrollHeight));
  });
  const past = () => (session()?.output ?? []).filter((o) => o.kind === "asked").map((o) => o.text);
  const stopped = () => session()?.state === "stopped";
  return (
    <div class="debug-console">
      <div class="scroll selectable mono" ref={box}>
        <For each={session()?.output}>
          {(o) => (
            <pre classList={{ bad: o.kind === "stderr", fg3: o.kind === "asked" }}>{o.text}</pre>
          )}
        </For>
        <Show when={!session()?.output.length}>
          <div class="view-empty">
            What breakpoints say comes here, and what you evaluate below.
          </div>
        </Show>
      </div>
      <div class="debug-ask">
        <Expression
          label="Expression"
          place={
            stopped()
              ? "Evaluate an expression where it stands"
              : "Expressions can be evaluated while it is stopped"
          }
          disabled={!stopped()}
          past={past()}
          onEnter={(q) => {
            void ask(q);
            return true;
          }}
        />
      </div>
    </div>
  );
}
