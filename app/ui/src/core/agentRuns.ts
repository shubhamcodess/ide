/**
 * Commands of an answer in a terminal of the app (ADR-0103): the person runs
 * one, the session may read that terminal, and its output goes back on a click
 * or by itself.
 */
import { createStore } from "solid-js/store";
import { failed } from "./access";
import { agentPrefs, setLent, showWork, workShown } from "./agentPrefs";
import { say, session } from "./agents";
import { activate, openView, uid, ws } from "./layout";
import { call } from "./rpc";

/** Programs one types: a block without a language that starts with one is a command. */
const PROGRAMS = new Set(
  "open cd ls cat cp mv rm mkdir touch chmod ln find grep rg sed awk curl wget tar unzip ssh scp git gh glab docker podman colima kubectl helm k9s minikube kind terraform aws gcloud az java javac kotlin kotlinc mvn mvnw gradle gradlew sbt node npm npx pnpm yarn bun deno python python3 pip pip3 uv poetry go cargo rustup make cmake brew apt apt-get sudo export source sh bash zsh psql mysql redis-cli mongosh kcat kafka-topics kafka-console-consumer kafka-console-producer jq echo tail head ps kill lsof pkill code claude copilot codex xdg-open start".split(
    " ",
  ),
);
const SHELLS = /^(bash|sh|zsh|shell|fish|console|terminal|shell-?session)$/i;
const WINDOWS = /^(powershell|pwsh|ps1|cmd|bat|batch)$/i;
const PROMPT = /^\s*[$%❯]\s+(?=\S)/;

/** What of a block one would type; null when it is no command. */
export function commandsIn(code: string, lang = "", windows = false): string | null {
  const lines = code.replace(/\r\n/g, "\n").replace(/\s+$/, "").split("\n");
  if (WINDOWS.test(lang)) return windows ? lines.join("\n") : null;
  if (lang && !SHELLS.test(lang)) return null;
  // Typed lines and what came out of them: only what was typed.
  if (lines.some((l) => PROMPT.test(l))) {
    const out: string[] = [];
    let goesOn = false;
    for (const l of lines) {
      if (!PROMPT.test(l) && !goesOn) continue;
      out.push(goesOn ? l : l.replace(PROMPT, ""));
      goesOn = l.endsWith("\\");
    }
    return out.join("\n");
  }
  const said = lines.join("\n").replace(/^\n+/, "");
  if (!said.trim()) return null;
  if (/^(bash|sh|zsh|shell|fish)$/i.test(lang)) return said;
  const first = said.split("\n").find((l) => l.trim() && !/^\s*#/.test(l)) ?? "";
  const word =
    first
      .trim()
      .replace(/^(?:[A-Z_][A-Z0-9_]*=\S*\s+)+/, "")
      .split(/\s/)[0] ?? "";
  const known = PROGRAMS.has(word) || /^(\.{1,2}|~)?\/[\w./-]+$/.test(word);
  return known && lines.length <= 12 && !/[;{]\s*$/.test(first) ? said : null;
}

export interface Ran {
  title: string;
  term: number;
  from: number;
  command: string;
  state: "starts" | "runs" | "done" | "gone";
  /** Its output was given to the agent. */
  told?: boolean;
}
const [runs, setRuns] = createStore<Record<string, Ran | undefined>>({});
/** Where a command stands: its session, the answer, and what it says. */
export interface Spot {
  chat: string;
  n: number;
  command: string;
}
const keyOf = (at: Spot) => `${at.chat}|${at.n}|${at.command}`;
export const ranOf = (at: Spot) => runs[keyOf(at)];

export interface Term {
  id: number;
  title: string;
  cwd: string;
  running: boolean;
  busy: boolean;
}
export const terminals = () =>
  call<{ terminals: Term[] }>("terminal.list", {}).then((r) =>
    // Only those that have a tab: the person sees what is typed.
    r.terminals.filter((t) => t.running && viewOf(t.id)),
  );
const viewOf = (term: number) =>
  Object.values(ws()?.views ?? {}).find(
    (v) => v.type === "terminal" && v.props?.term === String(term),
  );

/** The terminal a session ran its last command in. */
const last = new Map<string, number>();

async function place(chat: string, where?: number): Promise<{ id: number; title: string }> {
  const open = await terminals();
  const of = where ?? last.get(chat);
  const same = open.find((t) => t.id === of && (where !== undefined || !t.busy));
  if (same) {
    const v = viewOf(same.id);
    if (v) activate(v.id);
    return { id: same.id, title: v?.props?.title ?? same.title };
  }
  const cwd = session(chat)?.root ?? ws()?.root ?? "";
  const { freeTitle } = await import("../editor/terminal");
  const title = freeTitle(cwd.split(/[\\/]/).pop() || "Terminal");
  const { id } = await call<{ id: number }>("terminal.open", { cwd, title });
  // Its own start is over before anything is typed.
  await call("terminal.said", { id, wait_ms: 8000 }, 15_000);
  openView("terminal", { props: { title, cwd, key: uid(), term: String(id) }, where: "bottom" });
  return { id, title };
}

/** Lets a session read a terminal, or no more. */
export const lend = (chat: string, terminal: number, on: boolean) =>
  call<Record<string, number[]>>("ai.terminal.lend", { chat, terminal, on }).then(setLent);

/** Runs it where the person sees it: in the session's terminal, a given one, or a new one. */
export async function runCommands(
  spot: Spot,
  how: { where?: number | "new"; tell?: boolean } = {},
) {
  const { chat, command } = spot;
  const key = keyOf(spot);
  try {
    if (!workShown()) showWork(true);
    if (how.where === "new") last.delete(chat);
    const at = await place(chat, how.where === "new" ? undefined : how.where);
    last.set(chat, at.id);
    setRuns(key, { ...at, term: at.id, from: 0, command, state: "starts" });
    await lend(chat, at.id, true);
    const r = await call<{ from: number }>("terminal.run", { id: at.id, text: command }, 20_000);
    setRuns(key, { state: "runs", from: r.from });
    if (!(await ended(key, r.from))) return;
    if (how.tell || agentPrefs().output) await tellOutput(spot);
  } catch (e) {
    setRuns(key, undefined);
    failed(e);
  }
}

interface SaidByShell {
  text: string;
  busy: boolean;
  ended: boolean;
}
/** Follows it to its end; a server that runs for long is left alone after a while. */
async function ended(key: string, from: number): Promise<boolean> {
  for (let i = 0; i < 20; i++) {
    const now = runs[key];
    // Run once more meanwhile: that one is followed.
    if (!now || now.from !== from) return false;
    let r: SaidByShell;
    try {
      r = await call<SaidByShell>("terminal.said", { id: now.term, from, wait_ms: 60_000 }, 80_000);
    } catch {
      if (runs[key]?.from === from) setRuns(key, "state", "gone");
      return false;
    }
    if (r.busy) continue;
    if (runs[key]?.from !== from) return false;
    setRuns(key, "state", r.ended ? "gone" : "done");
    return true;
  }
  return false;
}

const MOST = 40_000;
/** Says what came out, so that the agent goes on from there. */
export async function tellOutput(spot: Spot) {
  const { chat, command } = spot;
  const key = keyOf(spot);
  const ran = runs[key];
  if (!ran) return;
  try {
    const r = await call<SaidByShell>("terminal.said", { id: ran.term, from: ran.from });
    const out = r.text.trim();
    const text = out.length > MOST ? `…\n${out.slice(-MOST)}` : out;
    const line = command.split("\n")[0] ?? "";
    const words = r.busy
      ? `I ran this in the terminal "${ran.title}". It still runs; this is its output so far.`
      : `I ran this in the terminal "${ran.title}". This is its output.`;
    setRuns(key, "told", true);
    const title = `Output of ${line.length > 40 ? `${line.slice(0, 40)}…` : line}`;
    if (!(await say(chat, words, [{ title, text: text || "(no output)" }])))
      setRuns(key, "told", false);
  } catch (e) {
    failed(e);
  }
}
/** Brings the terminal of a run forward. */
export function showRun(ran: Ran) {
  if (!workShown()) showWork(true);
  const v = viewOf(ran.term);
  if (v) activate(v.id);
}
