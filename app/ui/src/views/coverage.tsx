/** The Coverage window: how much of the code tests or an application run, worst first, and of one's own changes. */
import { createEffect, createMemo, createResource, createSignal, For, on, Show } from "solid-js";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { fileManager, inShell, openFile, pickFolder, showFile } from "../core/os";
import { openPicker } from "../core/palette";
import { call } from "../core/rpc";
import { configs, message, repoName, startCovered, testRun } from "../core/running";
import {
  type Count,
  type Coverage,
  type CoverMethod,
  clearCoverage,
  coverage,
  coverFile,
  marksOn,
  percent,
  runCovered,
  setMarksOn,
  spans,
} from "../editor/coverage";
import { goTo } from "../editor/goto";
import { relative } from "../editor/navigate";
import { savedAt, withWork } from "../editor/state";
import { Icon } from "../kit/icons";
import { VirtualList } from "../kit/VirtualList";

type Sort = "name" | "lines" | "branches";
type Since = "uncommitted" | "branch";
interface Row {
  key: string;
  level: 1 | 2 | 3;
  name: string;
  meta?: string;
  title: string;
  lines: Count;
  branches: Count;
  open?: boolean;
  file?: string;
  line?: number;
}
interface Changed {
  lines: Count;
  branches: Count;
  files: { file: string; lines: Count; branches: Count; missed: number[] }[];
  newer: string[];
}

const share = ([some, all]: Count) => (all ? some / all : 2);
/** Worst first; of two as bad, the one with more to do. */
export const worse =
  (by: Sort) =>
  (a: { name: string; lines: Count; branches: Count }, b: typeof a): number =>
    by === "name"
      ? a.name.localeCompare(b.name)
      : share(a[by]) - share(b[by]) ||
        b[by][1] - b[by][0] - (a[by][1] - a[by][0]) ||
        a.name.localeCompare(b.name);

/** Packages, and the classes and methods of those that are open. */
export function rowsOf(
  c: Coverage,
  o: {
    sort: Sort;
    touched: boolean;
    find: string;
    open: ReadonlySet<string>;
    methods: Record<string, CoverMethod[]>;
  },
): Row[] {
  const find = o.find.trim().toLowerCase();
  const out: Row[] = [];
  const add = (a: Count, b: Count) => {
    a[0] += b[0];
    a[1] += b[1];
  };
  const groups = c.packages.flatMap((p) => {
    const classes = p.classes.filter(
      (k) => (!o.touched || k.lines[0] > 0) && (!find || k.name.toLowerCase().includes(find)),
    );
    if (!classes.length) return [];
    const lines: Count = [0, 0];
    const branches: Count = [0, 0];
    for (const k of classes) {
      add(lines, k.lines);
      add(branches, k.branches);
    }
    return [{ ...p, classes, lines, branches }];
  });
  for (const p of groups.sort(worse(o.sort))) {
    const key = `${p.module ?? ""}:${p.name}`;
    // What one looks for, and the only package, need no click.
    const open = !!find || groups.length === 1 || o.open.has(key);
    out.push({
      key,
      level: 1,
      name: p.name || "No package",
      meta: p.module ?? undefined,
      title: p.name,
      lines: p.lines,
      branches: p.branches,
      open,
    });
    if (!open) continue;
    for (const k of [...p.classes].sort(worse(o.sort))) {
      const shown = o.open.has(k.name);
      out.push({
        key: k.name,
        level: 2,
        name: (p.name ? k.name.slice(p.name.length + 1) : k.name).replaceAll("$", " › "),
        title: k.name,
        lines: k.lines,
        branches: k.branches,
        open: shown,
        file: k.file,
        line: k.line,
      });
      if (!shown) continue;
      for (const m of [...(o.methods[k.name] ?? [])].sort(worse(o.sort)))
        out.push({
          key: `${k.name}#${m.name}#${m.line}`,
          level: 3,
          name: m.name,
          title: `${k.name}.${m.name}`,
          lines: m.lines,
          branches: m.branches,
          file: k.file,
          line: m.line,
        });
    }
  }
  return out;
}

const ago = (ms: number) =>
  new Date(ms).toLocaleString(undefined, {
    day: "numeric",
    month: "short",
    hour: "2-digit",
    minute: "2-digit",
  });

function Meter(props: { of: Count; what: string }) {
  return (
    <span
      class="cover-cell num"
      title={props.of[1] ? `${props.of[0]} of ${props.of[1]} ${props.what}` : `No ${props.what}`}
    >
      <Show when={props.of[1]} fallback={<span class="meta">–</span>}>
        <span class="cover-meter" aria-hidden="true">
          <span style={{ width: `${(props.of[0] / props.of[1]) * 100}%` }} />
        </span>
        <span class="cover-share">{percent(props.of)}</span>
        <span class="meta cover-of">
          {props.of[0]}/{props.of[1]}
        </span>
      </Show>
    </span>
  );
}

export function CoverageView() {
  const [sort, setSort] = createSignal<Sort>("lines");
  const [find, setFind] = createSignal("");
  const [open, setOpen] = createSignal<ReadonlySet<string>>(new Set());
  const [methods, setMethods] = createSignal<Record<string, CoverMethod[]>>({});
  const [mine, setMine] = createSignal<Since | "">("");
  // Some tests alone say nothing about the rest of the code.
  const some = () => !!coverage()?.tests.some((t) => t.class);
  const what = () => (coverage()?.app ? "the application" : "the same tests");
  const again = () => `Run ${what()} with coverage again`;
  const runAgain = (c: Coverage) => {
    if (!c.app) return runCovered(root(), c.tests);
    const at = configs().find((x) => x.name === c.app && x.root === root());
    return at
      ? startCovered(at)
      : notify({ kind: "info", text: `There is no run setting named ${c.app} any more.` });
  };
  const [touched, setTouched] = createSignal(some());
  createEffect(
    on(
      () => coverage()?.at_ms,
      () => {
        setTouched(some());
        setMethods({});
        setOpen((s) => new Set([...s].filter((k) => k.includes(":"))));
      },
      { defer: true },
    ),
  );
  const root = () => coverage()?.root ?? "";
  const running = () => testRun()?.state === "running";
  const rows = createMemo(() => {
    const c = coverage();
    return c
      ? rowsOf(c, {
          sort: sort(),
          touched: touched(),
          find: find(),
          open: open(),
          methods: methods(),
        })
      : [];
  });
  /** What the numbers at the top are of: all that is shown. */
  const total = createMemo<{ lines: Count; branches: Count }>(() => {
    const lines: Count = [0, 0];
    const branches: Count = [0, 0];
    for (const r of rows()) {
      if (r.level !== 1) continue;
      lines[0] += r.lines[0];
      lines[1] += r.lines[1];
      branches[0] += r.branches[0];
      branches[1] += r.branches[1];
    }
    return { lines, branches };
  });
  const [changed] = createResource(
    () =>
      mine() && root()
        ? { since: mine(), path: root(), at: coverage()?.at_ms, saved: savedAt() }
        : (false as const),
    ({ since, path }) => call<Changed | null>("test.coverage.changed", { path, since }, 60_000),
  );

  const go = (file: string, line: number) => {
    const place = relative(`${root()}/${file}`) ?? { root: root(), path: file };
    goTo(place.root, place.path, line);
  };
  const toggle = async (r: Row) => {
    const was = open().has(r.key);
    setOpen((s) => {
      const n = new Set(s);
      if (!n.delete(r.key)) n.add(r.key);
      return n;
    });
    if (was || r.level !== 2 || !r.file || methods()[r.key]) return;
    const f = await coverFile(root(), r.file).catch(() => null);
    setMethods((m) => ({
      ...m,
      ...Object.fromEntries((f?.classes ?? []).map((c) => [c.name, c.methods])),
    }));
  };

  const save = async (format: "html" | "xml") => {
    const name = `coverage-${repoName(root())}`;
    const write = async (folder: string) => {
      const at = `${folder.replace(/[\\/]+$/, "")}/${name}${format === "xml" ? ".xml" : ""}`;
      try {
        const r = await withWork(
          "Writing the report…",
          call<{ file: string }>("test.coverage.export", { path: root(), format, to: at }, 300_000),
        );
        if (!r) return;
        notify({
          kind: "success",
          text: `The report is in ${at}`,
          actions: inShell()
            ? [
                ...(format === "html" ? [{ label: "Open", run: () => void openFile(r.file) }] : []),
                { label: `Show in ${fileManager()}`, run: () => void showFile(at) },
              ]
            : undefined,
        });
      } catch (e) {
        notify({ kind: "error", text: `The report was not written: ${message(e)}` });
      }
    };
    const picked = await pickFolder();
    if (picked) return write(picked);
    if (picked === null) return;
    openPicker({
      title: "Folder for the report",
      placeholder: "Full path of a folder",
      items: (q) => {
        const path = q.trim();
        return path.startsWith("/") || /^[a-zA-Z]:[\\/]/.test(path)
          ? [{ id: path, label: `Save in ${path}`, run: () => void write(path) }]
          : [{ id: "hint", label: "Type a full path", disabled: true, run: () => {} }];
      },
    });
  };
  const more = (e: MouseEvent) => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    openContextMenu(r.left, r.bottom + 3, [
      { label: "Save as a web page…", run: () => void save("html") },
      { label: "Save as XML, for other tools…", run: () => void save("xml") },
      "-",
      {
        label: "Forget this coverage",
        run: () => void clearCoverage().catch((x) => notify({ kind: "error", text: message(x) })),
      },
    ]);
  };

  const Head = (p: { by: Sort; label: string; class?: string }) => (
    <button
      type="button"
      class={`cover-by ${p.class ?? ""}`}
      classList={{ on: sort() === p.by }}
      title={p.by === "name" ? "Sort by name" : "Least first"}
      aria-pressed={sort() === p.by}
      onClick={() => setSort(p.by)}
    >
      {p.label}
      <Show when={sort() === p.by}>
        <Icon name="chevron" size={10} />
      </Show>
    </button>
  );

  return (
    <div class="tests-view cover-view">
      <Show
        when={coverage()}
        fallback={
          <div class="view-empty">
            Nothing ran with coverage yet. Use Run with coverage in the menu beside a test or an
            application, or on a folder in the tree.
          </div>
        }
      >
        {(c) => (
          <>
            <div class="hier-head">
              <button
                type="button"
                class="icon-btn run-go"
                title={again()}
                aria-label={again()}
                disabled={running()}
                onClick={() => void runAgain(c())}
              >
                <Icon name="reload" size={14} />
              </button>
              <button
                type="button"
                class="icon-btn"
                classList={{ on: marksOn() }}
                aria-pressed={marksOn()}
                title="Show it in the code"
                aria-label="Show it in the code"
                onClick={() => setMarksOn(!marksOn())}
              >
                <Icon name="follow" size={14} />
              </button>
              <span class="tool-gap" />
              <fieldset class="segmented" aria-label="What to look at">
                <For
                  each={
                    [
                      ["", "All code"],
                      ["uncommitted", "Not committed"],
                      ["branch", "This branch"],
                    ] as const
                  }
                >
                  {([id, label]) => (
                    <button
                      type="button"
                      class="btn sm"
                      classList={{ on: mine() === id }}
                      aria-pressed={mine() === id}
                      onClick={() => setMine(id)}
                    >
                      {label}
                    </button>
                  )}
                </For>
              </fieldset>
              <Show when={!mine()}>
                <input
                  class="input run-filter"
                  type="search"
                  placeholder="Find a class"
                  aria-label="Find a class"
                  value={find()}
                  onInput={(e) => setFind(e.currentTarget.value)}
                />
                <label class="run-check">
                  <input
                    type="checkbox"
                    checked={touched()}
                    onChange={(e) => setTouched(e.currentTarget.checked)}
                  />
                  Only classes it reaches
                </label>
              </Show>
              <span class="truncate grow" />
              <span class="meta truncate" title={c().notes.join("\n")}>
                {repoName(root())}, {ago(c().at_ms)}
              </span>
              <button type="button" class="btn sm" onClick={more}>
                Report <Icon name="chevron" size={11} />
              </button>
            </div>
            <Show
              when={!mine()}
              fallback={
                <Show
                  when={!changed.error}
                  fallback={<p class="tests-message">{message(changed.error)}</p>}
                >
                  <Show
                    when={changed()}
                    fallback={<p class="meta tests-note">Comparing with git…</p>}
                  >
                    {(m) => <Mine of={m()} since={mine() as Since} go={go} />}
                  </Show>
                </Show>
              }
            >
              <div class="cover-heads">
                <Head by="name" label="Name" class="grow" />
                <Head by="lines" label="Lines" class="cover-cell" />
                <Head by="branches" label="Branches" class="cover-cell" />
              </div>
              <div class="row cover-total">
                <span class="grow">{touched() ? "What it reaches" : "Everything"}</span>
                <Meter of={total().lines} what="lines" />
                <Meter of={total().branches} what="branches" />
              </div>
              <Show
                when={rows().length}
                fallback={
                  <p class="meta tests-note">
                    {find().trim()
                      ? "No class is called that."
                      : "None of the project's own code ran."}
                  </p>
                }
              >
                <VirtualList
                  items={rows()}
                  rowHeight={24}
                  class="grow"
                  role="tree"
                  label="Coverage"
                >
                  {(r) => (
                    <div
                      role="treeitem"
                      aria-level={r.level}
                      aria-expanded={r.level < 3 ? !!r.open : undefined}
                      tabIndex={0}
                      class="row cover-row"
                      style={{ "padding-left": `${(r.level - 1) * 16 + 8}px` }}
                      title={r.title}
                      onClick={() =>
                        r.level === 1 || !r.file ? void toggle(r) : go(r.file, r.line ?? 1)
                      }
                      onKeyDown={(e) => {
                        const wants =
                          (e.key === "ArrowRight" && !r.open) || (e.key === "ArrowLeft" && r.open);
                        if (wants && r.level < 3) void toggle(r);
                        else if (e.key === "Enter")
                          r.file ? go(r.file, r.line ?? 1) : void toggle(r);
                        else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
                          const el = e.currentTarget;
                          const to =
                            e.key === "ArrowDown"
                              ? el.nextElementSibling
                              : el.previousElementSibling;
                          (to as HTMLElement | null)?.focus();
                        } else return;
                        e.preventDefault();
                      }}
                    >
                      <Show when={r.level < 3} fallback={<span class="cover-twist" />}>
                        <button
                          type="button"
                          class="cover-twist"
                          tabIndex={-1}
                          aria-label={r.open ? "Close" : "Open"}
                          onClick={(e) => {
                            e.stopPropagation();
                            void toggle(r);
                          }}
                        >
                          <Icon name="chevron" size={12} class={r.open ? "" : "rot"} />
                        </button>
                      </Show>
                      <span class="truncate" classList={{ mono: r.level === 3 }}>
                        {r.name}
                      </span>
                      <span class="meta truncate grow">{r.meta}</span>
                      <Meter of={r.lines} what="lines" />
                      <Meter of={r.branches} what="branches" />
                    </div>
                  )}
                </VirtualList>
              </Show>
            </Show>
          </>
        )}
      </Show>
    </div>
  );
}

/** The lines one changed, and which of them no test runs. */
function Mine(props: { of: Changed; since: Since; go: (file: string, line: number) => void }) {
  const m = () => props.of;
  const files = createMemo(() =>
    m()
      .files.map((f) => ({ ...f, name: f.file }))
      .sort(worse("lines")),
  );
  return (
    <>
      <div class="cover-heads">
        <span class="grow">Changed file</span>
        <span class="cover-cell">Changed lines</span>
        <span class="cover-cell">Branches</span>
      </div>
      <Show
        when={files().length}
        fallback={
          <p class="meta tests-note">
            {m().newer.length
              ? "What you changed is newer than this. Run it again to see it."
              : "None of the changed lines hold code that can run."}
          </p>
        }
      >
        <div class="row cover-total">
          <span class="grow">
            {props.since === "branch"
              ? "Changed since the main branch"
              : "Changed and not committed"}
          </span>
          <Meter of={m().lines} what="changed lines" />
          <Meter of={m().branches} what="branches" />
        </div>
        <Show when={m().newer.length}>
          <p class="meta tests-note">
            {m().newer.length === 1 ? "1 file" : `${m().newer.length} files`} changed after it ran.
            Those lines are not counted yet.
          </p>
        </Show>
        <VirtualList items={files()} rowHeight={24} class="grow" role="list" label="Changed files">
          {(f) => (
            <button
              type="button"
              class="row cover-row"
              title={f.file}
              onClick={() => props.go(f.file, f.missed[0] ?? 1)}
            >
              <span class="truncate">{f.file.split("/").pop()}</span>
              <span class="meta truncate grow">
                {f.missed.length ? `not run: ${spans(f.missed)}` : "all run"}
              </span>
              <Meter of={f.lines} what="changed lines" />
              <Meter of={f.branches} what="branches" />
            </button>
          )}
        </VirtualList>
      </Show>
    </>
  );
}
