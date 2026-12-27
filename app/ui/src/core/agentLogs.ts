/**
 * Logs of running applications in a session (ADR-0112): attached by the person
 * or by the agent, read by the agent in parts, taken off with one click. Those
 * picked for a session that is not there yet wait under "".
 */
import { failed } from "./access";
import { type AgentLog, logs, sameLog, setLogs } from "./agentPrefs";
import { chosen, openAgents, session } from "./agents";
import { openTerminalOf } from "./agentTerminal";
import { openView, ws } from "./layout";
import { openPicker, type PickItem } from "./palette";
import { call, subscribe } from "./rpc";
import { alive, runs, setShownRun } from "./running";

type All = Record<string, AgentLog[]>;
const take = (all: All) => setLogs((was) => (was[""] ? { ...all, "": was[""] } : all));

let begun = false;
/** Follows what is attached, from the first time the agents are looked at. */
export function followLogs() {
  if (begun) return;
  begun = true;
  void (async () => {
    await subscribe(["ai.logs.changed"], (e) => {
      // Every listener hears every event.
      if (e.topic === "ai.logs.changed") take(e.payload as All);
    });
    take((await call<{ logs: All }>("ai.logs", {})).logs);
  })().catch(() => {
    begun = false;
  });
}

const id = ({ run, terminal, name }: AgentLog) => ({ run, terminal, name });

/** Attaches a log to a session, or takes it off. */
export async function attach(chat: string, l: AgentLog, on: boolean) {
  if (chat) {
    take((await call<{ logs: All }>("ai.logs.attach", { chat, ...id(l), on })).logs);
    return;
  }
  setLogs((all) => {
    const rest = (all[""] ?? []).filter((x) => !sameLog(x, l));
    return { ...all, "": on ? [...rest, id(l)] : rest };
  });
}

/** The same for the session one is in, from a window beside it: then it is shown. */
export async function toggleLog(l: AgentLog, on: boolean) {
  followLogs();
  try {
    await attach(session(chosen()) ? chosen() : "", l, on);
    if (on) openAgents();
  } catch (e) {
    failed(e);
  }
}

/** Shows where it is written. */
export function showLog(l: AgentLog) {
  if (l.terminal !== undefined) return void openTerminalOf(l.terminal, false);
  if (!l.run) return;
  setShownRun(l.run);
  openView("run", { singleton: true, where: "bottom" });
}

/** What can be attached: what was started here, then the open terminals. */
export async function pickLog(chat: string) {
  const { terminals } = await import("./agentRuns");
  const terms = await terminals().catch(() => []);
  const has = (l: AgentLog) => !!logs()[chat]?.some((x) => sameLog(x, l));
  const row = (l: AgentLog, group: string, description: string): PickItem => ({
    id: l.run ?? `t${l.terminal}`,
    label: l.name,
    description: has(l) ? "Attached" : description,
    icon: l.run ? "play" : "terminal",
    group,
    disabled: has(l),
    run: () => void attach(chat, l, true).catch(failed),
  });
  const mine = runs().filter((r) => !r.outside);
  const by = (term: number) => runs().find((r) => r.outside?.term === term)?.outside;
  const title = (term: number) =>
    Object.values(ws()?.views ?? {}).find(
      (v) => v.type === "terminal" && v.props?.term === String(term),
    )?.props?.title;
  const rows = [
    ...[...mine]
      .sort((a, b) => Number(alive(b)) - Number(alive(a)))
      .map((r) => {
        const port = Object.values(r.ports)[0];
        const state = alive(r) ? (port ? `port ${port}` : "runs") : "ended";
        return row({ run: r.run, name: r.name }, "Run and Debug", state);
      }),
    ...terms.map((t) => {
      const app = by(t.id);
      const name = String(title(t.id) ?? t.title);
      const what = app ? `${app.name}${app.ports[0] ? `, port ${app.ports[0]}` : ""}` : t.cwd;
      return row({ terminal: t.id, name }, "Terminals", what);
    }),
  ];
  openPicker({
    title: "Attach a running log",
    placeholder: rows.length ? "Application or terminal" : "Nothing runs, and no terminal is open",
    items: () => rows,
  });
}
