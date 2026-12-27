/**
 * The assistant of a terminal (ADR-0109): plain words on the line become a
 * command there, to read and to run with Enter. It never presses Enter itself.
 * Words are told by a word before them (`/t`), or, in agent mode, by how they
 * read; every other line goes to the shell as if nothing were here.
 */
import type { Terminal } from "@xterm/xterm";
import { createSignal, type JSX, onCleanup, onMount, Show } from "solid-js";
import { agentPrefs, saveAgentPref, termAgent, termOutput, used } from "../core/agentPrefs";
import { NOBODY } from "../core/commitAgent";
import { isMac, keyFor, strokeOf } from "../core/keymap";
import { call } from "../core/rpc";
import { noteRan } from "../core/termPast";
import { LineReader } from "../editor/termLine";
import { askedWith, isWords, riskOf, safeText } from "../editor/termWords";
import { Icon } from "../kit/icons";
import { AgentMark } from "./agentMark";

const ENTER = "\r";
const ESCAPE = "\u001b";
const STOP = "\u0003";
/** To the end of the line and away with all of it, in every shell's usual keys. */
const CLEAR = "\u0005\u0015";
/** After these the shell writes a new prompt: Enter, or Control with C, D, L or Z. */
const OVER = ["\r", "\u0003", "\u0004", "\u000c", "\u001a"];
const LAST_ROWS = 60;
const THINK = 200_000;

interface Where {
  cwd: string;
  /** Whether the shell waits for a command; null where that is not known. */
  waits: boolean | null;
  own_shell: boolean;
  shell: string;
}
interface Answer {
  command?: string;
  about?: string;
  says?: string;
  by?: string;
  stopped?: boolean;
  /** Its name among all that were asked. */
  ask?: string;
}
interface Wish {
  line: string;
  say: string;
  output?: string;
  not: string[];
}
type State =
  | { kind: "idle" }
  /** The question is on its way; the words are still on the line. */
  | { kind: "thinking"; by: string }
  | { kind: "put"; command: string; about: string; by: string; ask: string }
  | { kind: "says"; text: string; by?: string; setUp?: boolean };

/** The assistants of the terminals on screen, for the key that asks. */
const all = new Set<Help>();
export const askHere = () => {
  for (const h of all) if (h.focused()) h.ask();
};

/** What stood in a terminal when it was hidden, by its number, to go on with. */
interface Kept {
  line: string;
  state: State;
  wish: Wish | null;
}
const kept = new Map<number, Kept>();

export type Help = ReturnType<typeof termHelp>;

export function termHelp(o: {
  term: Terminal;
  id: () => number;
  send: (data: string) => Promise<void>;
  /** Agent mode as it was when this terminal was shown last. */
  mode: string | undefined;
  keepMode: (on: boolean) => void;
}) {
  const { term } = o;
  const was = kept.get(o.id());
  kept.delete(o.id());
  const line = new LineReader(term, was?.line);
  const [mode, setMode] = createSignal(o.mode ? o.mode === "1" : agentPrefs().terminal_mode);
  const [state, setState] = createSignal<State>(was?.state ?? { kind: "idle" });
  /** It is a shell of the person that this can help in. */
  const [able, setAble] = createSignal<boolean>();
  /** Nothing ran here yet: the hint is of use. */
  const [fresh, setFresh] = createSignal(!o.mode);
  let names: Set<string> | null = null;
  let live = true;
  /** Keys typed while a line is looked at; null when none is. */
  let held: string | null = null;
  /** What the person wrote, and what was offered for it. */
  let wish: Wish | null = was?.wish ?? null;
  let turn = 0;

  const on = () => (used() || !!termAgent()) && termAgent() !== NOBODY;
  const where = () => call<Where>("terminal.where", { id: o.id() });
  const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));

  const learn = async () => {
    if (names || !mode() || !on() || !o.id()) return;
    const r = await call<{ names: string[] | null }>("terminal.names", { id: o.id() }, 30_000);
    if (r.names?.length) names = new Set(r.names);
  };
  const begin = async () => {
    setAble((await where()).own_shell);
    await learn();
  };
  const switchTo = (to: boolean) => {
    setMode(to);
    o.keepMode(to);
    setFresh(false);
    if (!to && state().kind === "says") setState({ kind: "idle" });
    void learn().catch(() => {});
    term.focus();
  };

  /** Puts something else on the shell's line; says whether it stands there. */
  const put = async (text: string): Promise<boolean> => {
    /** Until the line reads so, as the shell writes it back; not for ever. */
    const reads = async (want: string) => {
      for (let i = 0; i < 20; i++) {
        await pause(30);
        if ((line.read() ?? "") === want) return true;
      }
      return false;
    };
    line.keys(CLEAR);
    await o.send(CLEAR);
    if (!(await reads(""))) {
      // A line editor with other keys: taken back letter by letter.
      await o.send("\u007f".repeat([...(line.read() ?? "")].length));
      if (!(await reads(""))) return false;
    }
    if (!text) return true;
    await o.send(text);
    if (await reads(text)) return true;
    // Something in the shell added to it, such as closing quotes: as one paste.
    if (!term.modes.bracketedPasteMode) return false;
    await o.send(CLEAR);
    await reads("");
    await o.send(`\u001b[200~${text}\u001b[201~`);
    return reads(text);
  };

  const think = async () => {
    const w = wish;
    if (!w || !live) return;
    const mine = ++turn;
    const old = () => mine !== turn || !live;
    let by = "";
    setState({ kind: "thinking", by });
    try {
      const at = await where();
      const { writersFor } = await import("../core/commitAgent");
      by = (await writersFor(at.cwd, termAgent()))[0]?.id ?? "";
      if (old()) return;
      if (!by)
        return void setState({
          kind: "says",
          text: "No agent is set up for this folder yet.",
          setUp: true,
        });
      setState({ kind: "thinking", by });
      const a = await call<Answer>(
        "ai.terminal.ask",
        {
          id: o.id(),
          root: at.cwd,
          say: w.say,
          shell: at.shell,
          output: w.output,
          not: w.not,
          agent: by,
        },
        THINK,
      );
      if (old()) return;
      if (a.stopped) return void setState({ kind: "idle" });
      const command = safeText(a.command ?? "");
      if (!command || command.includes("\n"))
        return void setState({ kind: "says", text: a.says || "There is no command for this.", by });
      // It may have begun something else meanwhile, from here or by an agent.
      if ((await where()).waits === false)
        return void setState({ kind: "says", text: `Something runs here now. ${command}`, by });
      held = "";
      const stands = await put(command);
      if (old()) return;
      names?.add(command.split(/\s/)[0] ?? "");
      setState(
        stands
          ? { kind: "put", command, about: a.about ?? "", by, ask: a.ask ?? "" }
          : { kind: "says", text: `The shell changed the command. It was: ${command}`, by },
      );
    } catch (e) {
      if (!old()) setState({ kind: "says", text: e instanceof Error ? e.message : String(e), by });
    } finally {
      if (live) letGo();
    }
  };
  const stop = () => {
    turn++;
    setState({ kind: "idle" });
    void call("ai.terminal.stop", { id: o.id() }).catch(() => {});
  };
  /** The keys that waited go on, as if typed now. */
  const letGo = () => {
    const keys = held;
    held = null;
    if (keys) for (const k of keys.split(/(\r)/)) if (k && !taken(k)) void o.send(k);
  };

  /** Enter on words: is the shell the one that listens? A password is no question. */
  const look = async (whole: string, say: string) => {
    held = "";
    const at = await where().catch(() => null);
    // Typed fast, the last letters are on their way back. What is never shown is no question.
    for (let i = 0; i < 6 && line.read()?.trim() !== whole.trim(); i++) await pause(40);
    if (!live) return;
    if (!at || at.waits === false || line.read()?.trim() !== whole.trim()) {
      line.over();
      await o.send(ENTER);
      return letGo();
    }
    held = null;
    wish = { line: whole, say, not: [] };
    setFresh(false);
    await think();
  };

  /** Keys on their way to the shell; true when they are kept from it. */
  const taken = (data: string): boolean => {
    if (held !== null) {
      held += data;
      return true;
    }
    const s = state();
    if (s.kind === "thinking") {
      if (data === ESCAPE || data === STOP) stop();
      return true;
    }
    if (data === ESCAPE && s.kind !== "idle") {
      setState({ kind: "idle" });
      if (s.kind === "put" && wish) void put(wish.line);
      return true;
    }
    if (data !== ENTER) {
      if (OVER.some((k) => data.endsWith(k))) line.over();
      else line.keys(data);
      if (data === STOP) setState({ kind: "idle" });
      return false;
    }
    if (on() && able()) {
      const now = line.read() ?? line.typed() ?? "";
      const say = askedWith(now, agentPrefs().terminal_word.trim());
      const offered = s.kind === "put" && now === s.command;
      if (say || (mode() && !offered && isWords(now, names))) {
        void look(now, say ?? now);
        return true;
      }
      if (s.kind === "put" && s.ask && now.trim()) noteRan(s.ask, now);
    }
    line.over();
    setState({ kind: "idle" });
    setFresh(false);
    return false;
  };

  /** What the terminal shows above the line. */
  const last = () => {
    const b = term.buffer.active;
    const to = b.baseY + b.cursorY;
    const rows: string[] = [];
    for (let y = Math.max(0, to - LAST_ROWS); y < to; y++) {
      const row = b.getLine(y);
      const text = row?.translateToString(true) ?? "";
      if (row?.isWrapped && rows.length) rows[rows.length - 1] += text;
      else rows.push(text);
    }
    return rows.join("\n").trim();
  };

  const help = {
    taken,
    mode,
    focused: () => !!term.element?.contains(document.activeElement),
    /** The key: what is on the line becomes a question; with nothing there, the mode changes. */
    ask: () => {
      if (!on() || !able() || held !== null || state().kind === "thinking") return;
      const now = line.read()?.trim();
      const s = state();
      if (!now || (s.kind === "put" && now === s.command)) return switchTo(!mode());
      void look(now, askedWith(now, agentPrefs().terminal_word.trim()) ?? now);
    },
    /** `Attach` is the button that gives the terminal to the chat. */
    Bar: (props: { Attach: () => JSX.Element }) => {
      onMount(() => void begin().catch(() => setAble((was) => was ?? false)));
      const s = <K extends State["kind"]>(kind: K) => {
        const now = state();
        return now.kind === kind ? (now as Extract<State, { kind: K }>) : null;
      };
      const calm = () => state().kind === "idle";
      const hint = () => calm() && !mode() && fresh() && agentPrefs().terminal_hint;
      const output = termOutput;
      const word = () => agentPrefs().terminal_word.trim();
      const more = () => {
        const p = s("put");
        if (!p || !wish) return;
        wish.not.push(p.command);
        term.focus();
        void think();
      };
      const wrong = () => {
        const say =
          "Look at the output: what went wrong, and which command puts it right or shows more?";
        wish = { line: line.read() ?? "", say, output: last(), not: [] };
        term.focus();
        void think();
      };
      return (
        <Show
          when={on() && able()}
          fallback={
            <Show when={!on() || able() === false}>
              <div class="term-over">
                <props.Attach />
              </div>
            </Show>
          }
        >
          <Show when={calm() && !mode() && !hint()}>
            <div class="term-over">
              <props.Attach />
              <button
                type="button"
                class="term-agent"
                title={`Agent mode: plain words become a command${keyFor("terminal.ask") ? ` (${isMac ? "⌘I" : "Alt+I"})` : ""}`}
                onClick={() => switchTo(true)}
              >
                Agent mode
              </button>
            </div>
          </Show>
          <Show when={!calm() || mode() || hint()}>
            <div class="term-say term-help" role="status">
              <Show when={hint()}>
                <button type="button" class="btn sm" onClick={() => switchTo(true)}>
                  Agent mode
                </button>
                <props.Attach />
                <span class="grow truncate meta">
                  Say in plain words what you need and get the command.
                  <Show when={word()}>
                    {" Or begin a line with "}
                    <code>{word()}</code>.
                  </Show>
                </span>
                <button
                  type="button"
                  class="fbox-btn"
                  aria-label="Do not show this again"
                  title="Do not show this again"
                  onClick={() => void saveAgentPref("terminal_hint", false)}
                >
                  <Icon name="close" size={12} />
                </button>
              </Show>
              <Show when={calm() && mode()}>
                <span class="grow truncate meta">
                  Agent mode. Commands run as always, plain words become a command to check.
                </span>
                <Show when={output()}>
                  <button
                    type="button"
                    class="btn ghost sm"
                    title="Sends the last lines of this terminal to the agent"
                    onClick={wrong}
                  >
                    What went wrong?
                  </button>
                </Show>
                <props.Attach />
                <button type="button" class="btn ghost sm" onClick={() => switchTo(false)}>
                  Turn off
                </button>
              </Show>
              <Show when={s("thinking")}>
                {(t) => (
                  <>
                    <AgentMark agent={t().by} size={14} />
                    <span class="grow truncate meta">Looking for the command…</span>
                    <button type="button" class="btn ghost sm" onClick={stop}>
                      Stop <kbd>Esc</kbd>
                    </button>
                  </>
                )}
              </Show>
              <Show when={s("put")}>
                {(p) => (
                  <>
                    <AgentMark agent={p().by} size={14} />
                    <Show when={riskOf(p().command)}>
                      {(r) => <span class="chip warn">{r()}</span>}
                    </Show>
                    <span class="grow truncate" title={p().about}>
                      {p().about || "Read it, then press Enter to run it."}
                    </span>
                    <button type="button" class="btn ghost sm" onClick={more}>
                      Another
                    </button>
                    <button
                      type="button"
                      class="btn ghost sm"
                      onClick={() => {
                        taken(ESCAPE);
                        term.focus();
                      }}
                    >
                      Back to my words <kbd>Esc</kbd>
                    </button>
                  </>
                )}
              </Show>
              <Show when={s("says")}>
                {(a) => (
                  <>
                    <Show when={a().by}>{(by) => <AgentMark agent={by()} size={14} />}</Show>
                    <span class="grow term-help-text">{a().text}</span>
                    <Show when={a().setUp}>
                      <button
                        type="button"
                        class="btn sm"
                        onClick={() =>
                          void import("../core/commands").then((c) => c.openSettings("Agents"))
                        }
                      >
                        Set one up
                      </button>
                    </Show>
                    <button
                      type="button"
                      class="fbox-btn"
                      aria-label="Dismiss"
                      onClick={() => {
                        setState({ kind: "idle" });
                        term.focus();
                      }}
                    >
                      <Icon name="close" size={12} />
                    </button>
                  </>
                )}
              </Show>
            </div>
          </Show>
        </Show>
      );
    },
  };
  // The key that asks is not one for the shell.
  term.attachCustomKeyEventHandler(
    (e) => e.type !== "keydown" || !on() || strokeOf(e) !== keyFor("terminal.ask"),
  );
  all.add(help);
  onCleanup(() => {
    live = false;
    all.delete(help);
    if (state().kind === "thinking") stop();
    const now = line.read() ?? line.typed() ?? "";
    if (o.id() && (now || state().kind !== "idle"))
      kept.set(o.id(), { line: now, state: state(), wish });
  });
  return help;
}
