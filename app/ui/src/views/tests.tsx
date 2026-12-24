/** The Tests window: results by class as they come, and what a failed one says. */
import { createMemo, createSignal, For, Show } from "solid-js";
import { openContextMenu } from "../core/menu";
import { call } from "../core/rpc";
import { repoName, type TestResult, testRun } from "../core/running";
import { copyText } from "../editor/gitActions";
import { goTo } from "../editor/goto";
import { relative } from "../editor/navigate";
import { failed, rerun, rerunFailed, runTests, stopTests } from "../editor/testing";
import { Icon } from "../kit/icons";
import { VirtualList } from "../kit/VirtualList";

interface Row {
  key: string;
  cls?: string;
  count?: string;
  open?: boolean;
  bad?: boolean;
  result?: TestResult;
}
const short = (c: string) => c.split(".").pop() ?? c;
const took = (ms: number) => (ms >= 1000 ? `${(ms / 1000).toFixed(1)} s` : `${Math.round(ms)} ms`);

export function TestsView() {
  const [only, setOnly] = createSignal(false);
  const [closed, setClosed] = createSignal<ReadonlySet<string>>(new Set());
  const [at, setAt] = createSignal("");
  const results = () => testRun()?.results ?? [];
  const running = () => testRun()?.state === "running";

  const rows = createMemo<Row[]>(() => {
    const by = new Map<string, TestResult[]>();
    for (const r of results()) by.set(r.class, [...(by.get(r.class) ?? []), r]);
    const out: Row[] = [];
    // Classes with a failure come first.
    const order = [...by].sort((a, b) => Number(b[1].some(failed)) - Number(a[1].some(failed)));
    for (const [cls, list] of order) {
      const bad = list.filter(failed).length;
      if (only() && !bad) continue;
      const open = !closed().has(cls);
      out.push({
        key: cls,
        cls,
        open,
        bad: !!bad,
        count: bad ? `${bad} of ${list.length} failed` : `${list.length}`,
      });
      if (open)
        list.forEach((r, i) => {
          if (!only() || failed(r)) out.push({ key: `${cls}#${r.name}#${i}`, result: r });
        });
    }
    return out;
  });
  const chosen = () =>
    rows().find((r) => r.key === at())?.result ?? results().find(failed) ?? undefined;
  const head = () => {
    const t = testRun();
    if (!t) return "";
    const c = t.counts;
    const bad = c.failed + c.errors;
    const said: Record<string, string> = {
      running: "Running",
      build_failed: "The code does not compile",
      timed_out: "Took too long",
      stopped: "Stopped",
      error: "The tests could not run",
    };
    return [
      said[t.state],
      c.total ? `${c.passed} passed` : "",
      bad ? `${bad} failed` : "",
      c.skipped ? `${c.skipped} skipped` : "",
      t.elapsed_ms ? took(t.elapsed_ms) : "",
    ]
      .filter(Boolean)
      .join(", ");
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
  const again = (r: TestResult, debug: boolean) => {
    const t = testRun();
    if (t) void runTests(t.root, [{ class: r.class, method: r.method }], debug);
  };

  return (
    <div class="tests-view">
      <div class="hier-head">
        <button
          type="button"
          class="icon-btn run-go"
          title="Run the same tests again"
          aria-label="Run the same tests again"
          disabled={!testRun()}
          onClick={() => rerun()}
        >
          <Icon name="play" size={14} />
        </button>
        <button
          type="button"
          class="icon-btn run-go"
          title="Debug the same tests"
          aria-label="Debug the same tests"
          disabled={!testRun()}
          onClick={() => rerun(true)}
        >
          <Icon name="bug" size={14} />
        </button>
        <button
          type="button"
          class="icon-btn"
          title="Run only the failed ones"
          aria-label="Run only the failed ones"
          disabled={running() || !results().some(failed)}
          onClick={() => rerunFailed()}
        >
          <Icon name="reload" size={14} />
        </button>
        <button
          type="button"
          class="icon-btn run-stop"
          title="Stop"
          aria-label="Stop"
          disabled={!running()}
          onClick={() => void stopTests()}
        >
          <Icon name="stop" size={14} />
        </button>
        <button
          type="button"
          class="find-toggle"
          classList={{ on: only() }}
          aria-pressed={only()}
          onClick={() => setOnly(!only())}
        >
          Failed only
        </button>
        <span class="truncate grow tests-head" aria-live="polite">
          {head()}
        </span>
        <span class="meta truncate">{testRun() ? repoName(testRun()?.root ?? "") : ""}</span>
      </div>
      <Show
        when={testRun()}
        fallback={
          <div class="view-empty">
            No tests ran yet. Use Run above a test, or on a folder in the tree.
          </div>
        }
      >
        <div class="tests-body">
          <VirtualList items={rows()} rowHeight={24} class="tests-list" role="tree" label="Tests">
            {(r) =>
              r.result ? (
                <button
                  type="button"
                  role="treeitem"
                  aria-level={2}
                  aria-selected={chosen() === r.result}
                  class="row tests-row"
                  classList={{ on: chosen() === r.result }}
                  onClick={() => setAt(r.key)}
                  onDblClick={() => r.result && void open(r.result)}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    const t = r.result;
                    if (!t) return;
                    setAt(r.key);
                    openContextMenu(e.clientX, e.clientY, [
                      { label: "Run", run: () => again(t, false) },
                      { label: "Debug", run: () => again(t, true) },
                      { label: "Go to the test", run: () => void open(t) },
                      "-",
                      {
                        label: "Copy what it says",
                        disabled: !t.trace && !t.message,
                        run: () => void copyText(t.trace ?? t.message ?? "", "Copied"),
                      },
                    ]);
                  }}
                >
                  <Mark outcome={r.result.outcome} />
                  <span class="truncate grow">{r.result.name}</span>
                  <span class="meta num">{took(r.result.time_ms)}</span>
                </button>
              ) : (
                <button
                  type="button"
                  role="treeitem"
                  aria-level={1}
                  aria-expanded={r.open}
                  class="row spring-group"
                  title={r.cls}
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
                  <span class="meta">{r.count}</span>
                </button>
              )
            }
          </VirtualList>
          <div class="tests-says selectable">
            <Show
              when={chosen()}
              fallback={
                <Show when={testRun()?.problems?.length || testRun()?.output?.length}>
                  <pre>{(testRun()?.output ?? testRun()?.problems ?? []).join("\n")}</pre>
                </Show>
              }
            >
              {(r) => (
                <>
                  <div class="tests-title">
                    <Mark outcome={r().outcome} />
                    <span class="grow">{r().name}</span>
                    <button type="button" class="btn ghost sm" onClick={() => void open(r())}>
                      Go to the test
                    </button>
                  </div>
                  <Show when={r().exception || r().message}>
                    <p class="tests-message">{r().message ?? r().exception}</p>
                  </Show>
                  <Show when={r().trace} fallback={<p class="meta">It said nothing.</p>}>
                    <pre>{r().trace}</pre>
                  </Show>
                </>
              )}
            </Show>
            <For each={testRun()?.notes}>{(n) => <p class="meta">{n}</p>}</For>
          </div>
        </div>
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
