/** What a window shows of a running application, as something an agent can read (ADR-0112). */
import type { AgentLog } from "./agentPrefs";
import type { ViewInst } from "./layout";
import { alive, configs, runs, shownRun } from "./running";

/** The log of a run setting; of one that runs in a terminal, that terminal. */
export function logOfRun(run: string): AgentLog | undefined {
  const r = runs().find((x) => x.run === run);
  if (r?.outside)
    return r.outside.term ? { terminal: r.outside.term, name: r.outside.name } : undefined;
  const name = r?.name ?? configs().find((c) => c.run === run)?.name;
  return name ? { run, name } : undefined;
}

/** What goes along when the tab of a window is dragged. */
export function logOfView(v: ViewInst): AgentLog | undefined {
  if (v.type === "terminal" && v.props?.term)
    return { terminal: Number(v.props.term), name: v.props.title || "Terminal" };
  if (v.type === "run") return logOfRun(shownRun());
  if (v.type !== "debugger") return;
  const all = runs().filter((r) => r.debug_port && alive(r));
  const one = all.find((r) => r.run === shownRun()) ?? (all.length === 1 ? all[0] : undefined);
  return one && logOfRun(one.run);
}
