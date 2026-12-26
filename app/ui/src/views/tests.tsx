/** The Tests window: results as they come, the output as it is written, and what a failed one says. */
import { createEffect, createMemo, createSignal, For, on, Show } from "solid-js";
import { askEntry, askNow } from "../core/askAgent";
import { openContextMenu } from "../core/menu";
import { call } from "../core/rpc";
import { repoName, type TestResult, testRun } from "../core/running";
import { isOn } from "../core/tools";
import { runCovered } from "../editor/coverage";
import { copyText } from "../editor/gitActions";
import { goTo } from "../editor/goto";
import { relative } from "../editor/navigate";
import {
  failed,
  onSave,
  rerun,
  rerunCovered,
  rerunFailed,
  runTests,
  setOnSave,
  setShownTest,
  shownTest,
  stopTests,
  testOutput,
} from "../editor/testing";
import { Icon } from "../kit/icons";
import { createOutput, type OutLine } from "../kit/Output";
import { VirtualList } from "../kit/VirtualList";

interface Row {
  key: string;
  cls?: string;
  count?: string;
  ms: number;
  open?: boolean;
  bad?: boolean;
  result?: TestResult;
}
const short = (c: string) => c.split(".").pop() ?? c;
export const took = (ms: number) =>
  ms >= 60_000
    ? `${Math.floor(ms / 60_000)} min ${Math.round((ms % 60_000) / 1000)} s`
    : ms >= 1000
      ? `${(ms / 1000).toFixed(1)} s`
      : `${Math.round(ms)} ms`;

/** What was expected and what came, from the words of the usual assertion libraries. */
export function compared(message: string): { expected: string; actual: string } | null {
  for (const r of [
    // JUnit 5: `expected: <200> but was: <500>`, also after words of one's own
    /expected: <([\s\S]*?)> but was: <([\s\S]*)>/,
    // JUnit 4, Spring's MockMvc: `Status expected:<200> but was:<500>`
    /expected:\s?<([\s\S]*?)> but was:\s?<([\s\S]*)>/,
    // Hamcrest
    /Expected: ([\s\S]*?)\r?\n\s+but: (?:was )?([\s\S]*)/,
    // AssertJ
    /expected: ([\s\S]*?)\r?\n\s*but was: ([\s\S]*)/i,
    // Kotlin: `expected:<[a]> but was:<[b]>` is taken above; Truth
    /expected\s*: ([\s\S]*?)\r?\nbut was\s*: ([\s\S]*)/,
  ]) {
    const m = r.exec(message);
    if (m) return { expected: (m[1] ?? "").trim(), actual: (m[2] ?? "").trim() };
  }
  return null;
}
/** The part in the middle in which two texts differ. */
export function differs(a: string, b: string): { start: number; endA: number; endB: number } {
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let endA = a.length;
  let endB = b.length;
  while (endA > start && endB > start && a[endA - 1] === b[endB - 1]) {
    endA--;
    endB--;
  }
  return { start, endA, endB };
}

export function TestsView() {
  const [only, setOnly] = createSignal(false);
  const [slow, setSlow] = createSignal(false);
  const [closed, setClosed] = createSignal<ReadonlySet<string>>(new Set());
  const results = () => testRun()?.results ?? [];
  const running = () => testRun()?.state === "running";
  const root = () => testRun()?.root ?? "";
  const out = createOutput(testOutput, root);
  // It is read anew all the time; only another run starts at the end again.
  const which = createMemo(() => testRun()?.id);
  createEffect(on(which, () => out.setFollow(true)));

  const rows = createMemo<Row[]>(() => {
    const by = new Map<string, TestResult[]>();
    for (const r of results()) by.set(r.class, [...(by.get(r.class) ?? []), r]);
    const sum = (l: TestResult[]) => l.reduce((n, r) => n + r.time_ms, 0);
    const list: Row[] = [];
    // Classes with a failure come first, unless one looks for slow ones.
    const order = [...by].sort((a, b) =>
      slow() ? sum(b[1]) - sum(a[1]) : Number(b[1].some(failed)) - Number(a[1].some(failed)),
    );
    for (const [cls, all] of order) {
      const bad = all.filter(failed).length;
      if (only() && !bad) continue;
      const open = !closed().has(cls);
      list.push({
        key: cls,
        cls,
        open,
        bad: !!bad,
        ms: sum(all),
        count: bad ? `${bad} of ${all.length} failed` : `${all.length}`,
      });
      if (!open) continue;
      const shown = all
        .map((r, i) => ({ key: `${cls}#${r.name}#${i}`, result: r, ms: r.time_ms }))
        .filter((r) => !only() || failed(r.result));
      if (slow()) shown.sort((a, b) => b.ms - a.ms);
      list.push(...shown);
    }
    return list;
  });
  // What failed first is shown once the run has ended; until then its output.
  createEffect(
    on(
      createMemo(() => testRun()?.state),
      (state) => {
        if (!state || state === "running" || shownTest()) return;
        // Who reads further up in the output keeps it.
        if (!out.follow()) return;
        const first = rows().find((r) => r.result && failed(r.result));
        if (first) setShownTest(first.key);
      },
    ),
  );
  const chosen = () => {
    const at = shownTest();
    if (!at) return undefined;
    // The code asks for `class#method`; a row also has its name and place.
    return (
      rows().find((r) => r.key === at) ??
      rows().find((r) => r.result && `${r.result.class}#${r.result.method}` === at) ??
      rows().find((r) => r.result && r.result.class === at && failed(r.result))
    )?.result;
  };
  const counts = () => testRun()?.counts;
  const bad = () => (counts()?.failed ?? 0) + (counts()?.errors ?? 0);
  const state = () => {
    const s = testRun()?.state ?? "";
    const said: Record<string, string> = {
      running: "Running",
      passed: "Passed",
      failed: "Failed",
      build_failed: "The code does not compile",
      timed_out: "Took too long",
      stopped: "Stopped",
      error: "The tests could not run",
    };
    return said[s] ?? s;
  };
  const open = async (r: TestResult) => {
    const t = testRun();
    if (!t) return;
    const d = await call<{ modules: { classes: { id: string; file: string; line: number }[] }[] }>(
      "test.discover",
      { path: t.root },
      120_000,
    ).catch(() => null);
    const outer = r.class.split("$")[0];
    const all = d?.modules.flatMap((m) => m.classes) ?? [];
    const at = all.find((c) => c.id === r.class) ?? all.find((c) => c.id === outer);
    if (!at) return;
    // The way the workspace names it, so an open tab is used again.
    const place = relative(`${t.root}/${at.file}`) ?? { root: t.root, path: at.file };
    goTo(place.root, place.path, r.location?.line ?? at.line + 1);
  };
  const again = (r: { class: string; method?: string }, debug: boolean) => {
    const t = testRun();
    if (t) void runTests(t.root, [{ class: r.class, method: r.method }], debug);
  };

  const cover = (r: { class: string; method?: string }) => {
    const t = testRun();
    if (t) void runCovered(t.root, [{ class: r.class, method: r.method }]);
  };

  const Tool = (p: {
    icon: Parameters<typeof Icon>[0]["name"];
    title: string;
    class?: string;
    off?: boolean;
    on?: boolean;
    run: () => void;
  }) => (
    <button
      type="button"
      class={`icon-btn ${p.class ?? ""}`}
      classList={{ on: !!p.on }}
      aria-pressed={p.on}
      title={p.title}
      aria-label={p.title}
      disabled={p.off}
      onClick={p.run}
    >
      <Icon name={p.icon} size={14} />
    </button>
  );

  return (
    <div class="tests-view">
      <div class="hier-head">
        <Show
          when={running()}
          fallback={
            <Tool
              icon="reload"
              class="run-go"
              title="Run the same tests again"
              off={!testRun()}
              run={() => rerun()}
            />
          }
        >
          <Tool icon="stop" class="run-stop" title="Stop" run={() => void stopTests()} />
        </Show>
        <Tool
          icon="bug"
          class="run-go"
          title="Debug the same tests"
          off={!testRun()}
          run={() => rerun(true)}
        />
        <Tool
          icon="cover"
          class="run-go"
          title="Run the same tests with coverage"
          off={!testRun() || running()}
          run={rerunCovered}
        />
        <button
          type="button"
          class="btn ghost sm"
          disabled={running() || !bad()}
          onClick={() => rerunFailed()}
        >
          Run failed again
        </button>
        <span class="tool-gap" />
        <Tool
          icon="error"
          title="Show only the failed ones"
          on={only()}
          run={() => setOnly(!only())}
        />
        <Tool icon="clock" title="Slowest first" on={slow()} run={() => setSlow(!slow())} />
        <Tool
          icon="follow"
          title="Run them again after each save"
          on={onSave()}
          run={() => setOnSave(!onSave())}
        />
        <span class="tool-gap" />
        <span class="truncate grow tests-head" aria-live="polite">
          <Show when={testRun()}>
            <strong
              classList={{
                bad: ["failed", "build_failed", "error", "timed_out"].includes(
                  testRun()?.state ?? "",
                ),
                good: testRun()?.state === "passed",
              }}
            >
              {state()}
            </strong>
            <Show when={counts()?.total}>
              <Show when={bad()}>
                <span class="bad">{bad()} failed</span>
              </Show>
              <Show when={counts()?.passed}>
                <span>{counts()?.passed} passed</span>
              </Show>
              <Show when={counts()?.skipped}>
                <span class="meta">{counts()?.skipped} skipped</span>
              </Show>
            </Show>
            <Show when={testRun()?.elapsed_ms}>
              {(ms) => <span class="meta num">{took(ms())}</span>}
            </Show>
          </Show>
        </span>
        <span class="meta truncate">{testRun() ? repoName(root()) : ""}</span>
        <out.Tools />
      </div>
      <Show when={counts()?.total}>
        {(all) => (
          <div class="tests-bar" aria-hidden="true">
            <span class="good" style={{ flex: (counts()?.passed ?? 0) / all() }} />
            <span class="bad" style={{ flex: bad() / all() }} />
            <span style={{ flex: (counts()?.skipped ?? 0) / all() }} />
          </div>
        )}
      </Show>
      <Show
        when={testRun()}
        fallback={
          <div class="view-empty">
            No tests ran yet. Use Run above a test, or on a folder in the tree.
          </div>
        }
      >
        <div class="tests-body">
          <div class="tests-list">
            <button
              type="button"
              class="row tests-all"
              classList={{ on: !chosen() }}
              onClick={() => setShownTest("")}
            >
              <Icon name="terminal" size={13} />
              <span class="truncate grow">Output of the whole run</span>
            </button>
            <VirtualList items={rows()} rowHeight={24} class="grow" role="tree" label="Tests">
              {(r) =>
                r.result ? (
                  <button
                    type="button"
                    role="treeitem"
                    aria-level={2}
                    aria-selected={chosen() === r.result}
                    class="row tests-row"
                    classList={{ on: chosen() === r.result }}
                    onClick={() => setShownTest(r.key)}
                    onDblClick={() => r.result && void open(r.result)}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      const t = r.result;
                      if (!t) return;
                      setShownTest(r.key);
                      openContextMenu(e.clientX, e.clientY, [
                        { label: "Run", run: () => again(t, false) },
                        { label: "Debug", run: () => again(t, true) },
                        { label: "Run with coverage", run: () => cover(t) },
                        { label: "Go to the test", run: () => void open(t) },
                        "-",
                        {
                          label: "Copy its name",
                          run: () => void copyText(`${t.class}#${t.method}`, "Name copied"),
                        },
                        {
                          label: "Copy what it says",
                          disabled: !t.trace && !t.message,
                          run: () => void copyText(t.trace ?? t.message ?? "", "Copied"),
                        },
                        ...askEntry(ASK, () => aboutTest(t, root())),
                      ]);
                    }}
                  >
                    <Mark outcome={r.result.outcome} />
                    <span class="truncate grow">{r.result.name}</span>
                    <span class="meta num">{took(r.ms)}</span>
                  </button>
                ) : (
                  <button
                    type="button"
                    role="treeitem"
                    aria-level={1}
                    aria-expanded={r.open}
                    class="row spring-group"
                    title={r.cls}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      const cls = r.cls ?? "";
                      openContextMenu(e.clientX, e.clientY, [
                        { label: "Run the class", run: () => again({ class: cls }, false) },
                        { label: "Debug the class", run: () => again({ class: cls }, true) },
                        {
                          label: "Run the class with coverage",
                          run: () => cover({ class: cls }),
                        },
                      ]);
                    }}
                    onClick={() =>
                      setClosed((s) => {
                        const n = new Set(s);
                        if (!n.delete(r.cls ?? "")) n.add(r.cls ?? "");
                        return n;
                      })
                    }
                  >
                    <Icon name="chevron" size={12} class={r.open ? "" : "rot"} />
                    <span class="truncate" classList={{ bad: r.bad }}>
                      {short(r.cls ?? "")}
                    </span>
                    <span class="meta grow">{r.count}</span>
                    <span class="meta num">{took(r.ms)}</span>
                  </button>
                )
              }
            </VirtualList>
          </div>
          <Show
            when={chosen()}
            fallback={
              <div class="tests-out">
                <For each={testRun()?.problems}>
                  {(p) => <p class="tests-message selectable">{p}</p>}
                </For>
                <out.Lines />
                <For each={testRun()?.notes}>{(n) => <p class="meta tests-note">{n}</p>}</For>
              </div>
            }
          >
            {(r) => <Result result={r()} root={root()} open={() => void open(r())} again={again} />}
          </Show>
        </div>
      </Show>
    </div>
  );
}

const ASK = "Ask an agent";
const aboutTest = (t: TestResult, root: string) => ({
  root,
  text: /fail|error/i.test(t.outcome) ? "Find why this test fails and repair it." : "",
  piece: {
    title: `Test ${t.class.split(".").pop()}.${t.name}`,
    text: [`${t.class}#${t.method}: ${t.outcome}`, t.message, t.trace, t.output]
      .filter(Boolean)
      .join("\n\n"),
  },
});

/** One test: what was expected and what came, where, and what it wrote. */
function Result(props: {
  result: TestResult;
  root: string;
  open: () => void;
  again: (r: TestResult, debug: boolean) => void;
}) {
  const r = () => props.result;
  const pair = () => compared(r().message ?? r().trace?.split(/\n\s+at /)[0] ?? "");
  const lines = createMemo<OutLine[]>(() =>
    [r().trace, r().output]
      .filter(Boolean)
      .join("\n\n")
      .split("\n")
      .map((text, n) => ({ n, text })),
  );
  const out = createOutput(lines, () => props.root);
  // A failure is read from its top.
  out.setFollow(false);
  return (
    <div class="tests-out">
      <div class="tests-title">
        <Mark outcome={r().outcome} />
        <strong class="truncate grow selectable">{r().name}</strong>
        <button type="button" class="btn sm" onClick={() => props.again(r(), false)}>
          <Icon name="play" size={12} class="go" /> Run
        </button>
        <button type="button" class="btn sm" onClick={() => props.again(r(), true)}>
          <Icon name="bug" size={12} class="go" /> Debug
        </button>
        <Show when={/fail|error/i.test(r().outcome) && isOn("agents")}>
          <button
            type="button"
            class="btn sm"
            title="A session with the message and the stack trace"
            onClick={() => askNow(aboutTest(r(), props.root))}
          >
            {ASK}
          </button>
        </Show>
        <button type="button" class="btn ghost sm" onClick={props.open}>
          Go to the test
        </button>
      </div>
      <Show
        when={pair()}
        fallback={
          <Show when={r().message ?? r().exception}>
            {(m) => <p class="tests-message selectable">{m()}</p>}
          </Show>
        }
      >
        {(p) => {
          const d = () => differs(p().expected, p().actual);
          const part = (t: string, end: number) => (
            <pre class="selectable">
              {t.slice(0, d().start)}
              <mark>{t.slice(d().start, end)}</mark>
              {t.slice(end)}
            </pre>
          );
          return (
            <div class="tests-pair">
              <span class="meta">Expected</span>
              <div class="add">{part(p().expected, d().endA)}</div>
              <span class="meta">Actual</span>
              <div class="del">{part(p().actual, d().endB)}</div>
            </div>
          );
        }}
      </Show>
      <Show
        when={r().trace || r().output}
        fallback={
          <p class="meta tests-note">
            {r().outcome === "passed" ? `Passed in ${took(r().time_ms)}.` : "It said nothing more."}{" "}
            What it wrote is in the output of the whole run.
          </p>
        }
      >
        <out.Lines />
      </Show>
    </div>
  );
}

function Mark(props: { outcome: TestResult["outcome"] }) {
  const bad = () => props.outcome === "failed" || props.outcome === "error";
  return (
    <span
      class="run-mark"
      classList={{ bad: bad(), good: props.outcome === "passed" }}
      title={props.outcome}
    >
      <Icon name={bad() ? "error" : props.outcome === "passed" ? "check" : "mute"} size={13} />
    </span>
  );
}
