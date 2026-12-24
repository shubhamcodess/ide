/** Commands of running, testing and debugging (IntelliJ's "Run" menu). */

import { runTestAtCursor } from "../editor/codeTools";
import type { Step } from "../editor/debug";
import { activeFile, cursor } from "../editor/state";
import type { Command } from "./commands";
import { openView } from "./layout";
import { notify } from "./notify";
import { openPicker } from "./palette";
import {
  chosen,
  editConfigs,
  message,
  openGroups,
  repoHere,
  repoName,
  runs,
  setRunPanel,
  start,
  startCovered,
  stop,
  stopAll,
} from "./running";

const debug = () => import("../editor/debug");
const step = (kind: Step) => () => void debug().then((d) => d.step(kind));
const here = () => {
  const f = activeFile();
  const at = cursor();
  return f && at ? { file: `${f.root.replace(/[\\/]+$/, "")}/${f.path}`, line: at.line } : null;
};
const picked = (f: (c: NonNullable<ReturnType<typeof chosen>>) => void) => () => {
  const c = chosen();
  if (c) f(c);
  else editConfigs(repoHere()?.root ?? "");
};
const panel = (id: string) => () => openView(id, { singleton: true, where: "bottom" });

/** Applications that wait for a debugger: ours by name, any other by its port. */
function attachTo() {
  openPicker({
    title: "Attach the debugger",
    placeholder: "Port, or one of these",
    asTyped: true,
    items: (q) => {
      const typed = Number(q.trim());
      const go = (name: string, port: number, run?: string) => async () => {
        const root = repoHere()?.root;
        if (!root) return notify({ kind: "info", text: "Open a file of the application first." });
        try {
          await (await debug()).attach({ name, root, port, run });
        } catch (e) {
          notify({ kind: "error", text: `The debugger could not attach: ${message(e)}` });
        }
      };
      return [
        ...(Number.isInteger(typed) && typed > 0 && typed < 65536
          ? [
              {
                id: "port",
                label: `Port ${typed} on this computer`,
                description: `with the code of ${repoName(repoHere()?.root ?? "")}`,
                run: () => void go(`port ${typed}`, typed)(),
              },
            ]
          : []),
        ...runs()
          .filter((r) => r.debug_port && r.name.toLowerCase().includes(q.trim().toLowerCase()))
          .map((r) => ({
            id: r.run,
            label: r.name,
            description: `port ${r.debug_port}`,
            run: () => void go(r.name, r.debug_port ?? 0, r.run)(),
          })),
      ];
    },
  });
}

const RUN = "Run";
export const runCommands: Command[] = [
  { id: "run.start", title: "Run", category: RUN, run: picked((c) => void start(c)) },
  { id: "run.debug", title: "Debug", category: RUN, run: picked((c) => void start(c, true)) },
  {
    id: "run.stop",
    title: "Stop what the top bar runs",
    category: RUN,
    run: picked((c) => void stop(c)),
  },
  { id: "run.groups", title: "Service groups", category: RUN, run: () => openGroups() },
  {
    id: "run.stopAll",
    title: "Stop everything that runs",
    category: RUN,
    run: () => void stopAll(),
  },
  {
    id: "run.cover",
    title: "Run with coverage",
    category: RUN,
    run: picked((c) =>
      c.kind === "tests"
        ? void startCovered(c)
        : notify({ kind: "info", text: "Coverage is for tests. Choose tests in the top bar." }),
    ),
  },
  {
    id: "run.choose",
    title: "Choose what to run",
    category: RUN,
    run: () => setRunPanel(true),
  },
  {
    id: "run.edit",
    title: "Edit run settings",
    category: RUN,
    run: () => editConfigs(repoHere()?.root ?? "", ""),
  },
  { id: "run.show", title: "Show the Run window", category: RUN, run: panel("run") },
  { id: "tests.show", title: "Show the Tests window", category: RUN, run: panel("tests") },
  { id: "debug.show", title: "Show the Debugger", category: RUN, run: panel("debugger") },
  {
    id: "code.debugTest",
    title: "Debug test at cursor",
    category: RUN,
    run: () => void runTestAtCursor(true),
  },
  {
    id: "tests.again",
    title: "Run the last tests again",
    category: RUN,
    run: () => void import("../editor/testing").then((t) => t.rerun()),
  },
  {
    id: "tests.failed",
    title: "Run the failed tests again",
    category: RUN,
    run: () => void import("../editor/testing").then((t) => t.rerunFailed()),
  },
  {
    id: "tests.cover",
    title: "Run the last tests with coverage",
    category: RUN,
    run: () => void import("../editor/testing").then((t) => t.rerunCovered()),
  },
  {
    id: "run.record",
    title: "Run and record from the start",
    category: RUN,
    run: picked((c) =>
      c.kind === "tests"
        ? notify({ kind: "info", text: "Tests are not recorded. Choose an application." })
        : void import("../views/performance").then((v) => v.startRecorded(c)),
    ),
  },
  {
    id: "performance.record",
    title: "Start or stop a performance recording",
    category: RUN,
    run: () => void import("../views/performance").then((v) => v.toggleRecording()),
  },
  { id: "performance.show", title: "Show Performance", category: RUN, run: panel("performance") },
  {
    id: "performance.marks",
    title: "Show or hide the numbers of a recording in the code",
    category: RUN,
    run: () => void import("./perf").then((p) => p.setInCode(!p.inCode())),
  },
  { id: "coverage.show", title: "Show the coverage", category: RUN, run: panel("coverage") },
  {
    id: "coverage.marks",
    title: "Show or hide coverage in the code",
    category: RUN,
    run: () => void import("../editor/coverage").then((c) => c.setMarksOn(!c.marksOn())),
  },
  { id: "debug.attach", title: "Attach the debugger to a port", category: RUN, run: attachTo },
  { id: "debug.resume", title: "Go on (resume)", category: RUN, run: step("continue") },
  { id: "debug.pause", title: "Pause", category: RUN, run: step("pause") },
  { id: "debug.over", title: "Step over", category: RUN, run: step("next") },
  { id: "debug.into", title: "Step into", category: RUN, run: step("step_in") },
  { id: "debug.out", title: "Step out", category: RUN, run: step("step_out") },
  {
    id: "debug.intoOne",
    title: "Step into one of the calls",
    category: RUN,
    run: async () => {
      const d = await debug();
      const list = await d.stepTargets().catch(() => []);
      if (list.length < 2) return void d.step("step_in", list[0]?.id);
      openPicker({
        title: "Step into",
        placeholder: "Call",
        items: (q) =>
          list
            .filter((t) => t.label.toLowerCase().includes(q.toLowerCase()))
            .map((t) => ({
              id: String(t.id),
              label: t.label,
              run: () => void d.step("step_in", t.id),
            })),
      });
    },
  },
  {
    id: "debug.toCursor",
    title: "Run to the cursor",
    category: RUN,
    run: () => {
      const at = here();
      if (at) void debug().then((d) => d.runToLine(at.file, at.line));
    },
  },
  {
    id: "debug.drop",
    title: "Leave this method and call it again (drop frame)",
    category: RUN,
    run: async () => {
      const d = await debug();
      const f = d.frameHere();
      if (f) void d.dropFrame(f.id);
    },
  },
  {
    id: "debug.swap",
    title: "Put the changed code into the running application",
    category: RUN,
    run: () => void debug().then((d) => d.swapCode(undefined, true)),
  },
  {
    id: "debug.stop",
    title: "Stop debugging",
    category: RUN,
    run: () => void debug().then((d) => d.finish()),
  },
  {
    id: "debug.breakpoint",
    title: "Breakpoint on this line (on or off)",
    category: RUN,
    run: () => {
      const at = here();
      if (at) void debug().then((d) => d.toggleBreakpoint(at.file, at.line));
    },
  },
  {
    id: "debug.breakpoints",
    title: "All breakpoints",
    category: RUN,
    run: () => {
      panel("debugger")();
      void import("../views/debugger").then((v) => v.showBreakpoints());
    },
  },
  {
    id: "debug.evaluate",
    title: "Evaluate an expression",
    category: RUN,
    run: async () => {
      const d = await debug();
      if (d.session()?.state !== "stopped")
        return notify({ kind: "info", text: "Nothing is stopped in the debugger." });
      const { activeSurface } = await import("../editor/state");
      const at = activeSurface();
      const here = at && d.standsAt(at.file) ? at.cursorPoint() : null;
      d.setPeek({
        text: (here && at?.expression()) || "",
        x: here?.x ?? window.innerWidth / 3,
        y: here ? here.y + 4 : window.innerHeight / 4,
        ask: true,
      });
    },
  },
];
