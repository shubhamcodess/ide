/** Commands of agents in terminals of the app (ADR-0107): looked at, and stopped. */
import { failed } from "./access";
import { showWork, workShown } from "./agentPrefs";
import type { Did, Out } from "./agentText";
import { activate, openView, uid, ws } from "./layout";
import { call } from "./rpc";

/** Ends the command; what it printed stays. */
export const stopCommand = (term: number) => call("terminal.stop", { id: term }).catch(failed);

/** Shows a terminal beside the conversation, in the tab it has or in a new one; `quiet` leaves the cursor where it is. */
export async function openTerminalOf(term: number, own: boolean, quiet = false) {
  const open = Object.values(ws()?.views ?? {}).find(
    (v) => v.type === "terminal" && v.props?.term === String(term),
  );
  try {
    if (!workShown()) showWork(true);
    if (open) return activate(open.id);
    const { terminals } = await call<{ terminals: { id: number; title: string; cwd: string }[] }>(
      "terminal.list",
      {},
    );
    const t = terminals.find((x) => x.id === term);
    if (!t) throw new Error("This terminal is closed.");
    openView("terminal", {
      // Closing the tab of a command does not end the command: the agent waits for it.
      props: {
        ...{ title: t.title, cwd: t.cwd, key: uid(), term: String(term), kept: own ? "" : "1" },
        ...(quiet ? { quiet: "1" } : {}),
      },
      where: "bottom",
    });
  } catch (e) {
    failed(e);
  }
}

/** The terminal an agent typed in with the tool of the app; its answer begins with it. */
export function typedIn(s: Did): number | undefined {
  if (s.ours !== "terminal_run" && s.ours !== "kube_sign_in") return undefined;
  const at = s.out.map((o) => /^\[terminal (\d+)\]/.exec(o.text ?? "")?.[1]).find(Boolean);
  return at ? Number(at) : undefined;
}

/** How a command ended, in a few words; nothing when all went well. */
export function howEnded(o: Out): string {
  if (!o.ended) return "";
  if (o.by_person) return "You stopped it";
  if (o.stopped) return "Stopped";
  return o.exit ? `Ended with code ${o.exit}` : "";
}
