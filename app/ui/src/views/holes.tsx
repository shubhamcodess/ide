/** Libraries with known security holes: which, how bad, and the version that closes them (ADR-0089). */

import { createEffect, createMemo, createSignal, For, on, Show } from "solid-js";
import { allow, asking, check, type Holed, holes, look } from "../core/holes";
import { openWeb } from "../core/os";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { repoName } from "../core/running";
import { has } from "../core/wild";
import { reposHere } from "../editor/branches";
import { lookAtBuild } from "../editor/build";
import { copyText } from "../editor/fileActions";
import { goTo } from "../editor/goto";
import { activeFile } from "../editor/state";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import type { ViewProps } from "./registry";
import "./holes.css";

const say = (e: unknown) => (e instanceof Error ? e.message : String(e));
const WORDS: Record<string, string> = {
  critical: "Critical",
  high: "High",
  moderate: "Moderate",
  low: "Low",
};

/** Folders here with a Maven or Gradle build. */
const projectRoots = async (root: string) => {
  const all = await reposHere().catch(() => []);
  const paths = [...new Set([...all, root])];
  const r = await call<{ projects: { root: string }[] }>("build.links", { paths }, 60_000);
  return r.projects.map((p) => p.root).sort((a, b) => a.localeCompare(b));
};

export function Holes(props: ViewProps) {
  const [picked, setPicked] = createSignal("");
  const [words, setWords] = createSignal("");
  const [withTests, setWithTests] = createSignal(false);
  const [at, setAt] = createSignal("");
  const [why, setWhy] = createSignal("");
  const [roots] = createRead(() => props.ws.root, projectRoots);
  const root = () => {
    const all = roots() ?? [];
    const f = activeFile();
    const near = f && all.find((r) => `${f.root}/${f.path}`.startsWith(`${r}/`));
    return picked() || near || all[0] || "";
  };
  const state = () => holes[root()];
  const run = async (work: () => Promise<unknown>) => {
    setWhy("");
    try {
      await work();
    } catch (e) {
      setWhy(say(e));
    }
  };
  createEffect(on(root, (r) => r && void run(() => look(r))));

  const rows = createMemo(() => {
    const want = words().trim().toLowerCase();
    return (state()?.found ?? []).filter(
      (f) =>
        (withTests() || !f.test) &&
        (!want || has(`${f.name} ${f.holes.map((h) => h.cve).join(" ")}`.toLowerCase(), want)),
    );
  });
  const tests = () => (state()?.found ?? []).filter((f) => f.test).length;
  const id = (f: Holed) => `${f.name}:${f.version}`;
  const chosen = () => rows().find((f) => id(f) === at());

  return (
    <div class="tests-view holes-view">
      <div class="hier-head">
        <Show when={(roots() ?? []).length > 1}>
          <Select
            label="Project"
            value={root()}
            options={(roots() ?? []).map((r) => ({ value: r, label: repoName(r) }))}
            onChange={setPicked}
          />
        </Show>
        <Show when={state()?.on && state()?.at_ms}>
          <span class="meta">
            {`${rows().length} of ${state()?.libraries} libraries have known holes`}
          </span>
          <Show when={tests()}>
            <button
              type="button"
              class="find-toggle"
              classList={{ on: withTests() }}
              aria-pressed={withTests()}
              onClick={() => setWithTests((x) => !x)}
            >
              {`Tests too (${tests()})`}
            </button>
          </Show>
          <span class="grow" />
          <input
            class="input holes-filter"
            placeholder="Filter by name or number"
            aria-label="Filter"
            value={words()}
            onInput={(e) => setWords(e.currentTarget.value)}
          />
          <button
            type="button"
            class="icon-btn"
            title="Ask again"
            aria-label="Ask again"
            disabled={asking[root()]}
            onClick={() => void run(() => check(root(), true))}
          >
            <Icon name="reload" size={14} />
          </button>
        </Show>
      </div>
      <Show when={why()}>
        <div class="holes-ask">
          <p class="s-danger">{why()}</p>
        </div>
      </Show>
      <Show
        when={state()}
        fallback={
          <Show when={!why()}>
            <div class="view-empty">
              {roots() && !root() ? "No Maven or Gradle project is open." : "Looking…"}
            </div>
          </Show>
        }
      >
        {(s) => (
          <Show
            when={s().on && s().at_ms}
            fallback={
              <div class="holes-ask">
                <strong>Known security holes in your libraries</strong>
                <p class="meta">
                  {s().locked && !s().on
                    ? "Your organisation does not allow asking about libraries."
                    : "Names and versions of the libraries are sent to osv.dev, the open database of known holes. Your code and the names of your projects stay here. You can switch it off in Settings."}
                </p>
                <Show when={!s().locked || s().on}>
                  <button
                    type="button"
                    class="btn primary"
                    disabled={asking[root()]}
                    onClick={() => void run(() => (s().on ? check(root()) : allow(root())))}
                  >
                    {asking[root()]
                      ? "Looking…"
                      : s().on
                        ? `Look at ${s().libraries} libraries`
                        : "Allow and look"}
                  </button>
                </Show>
              </div>
            }
          >
            <Show when={!s().resolved}>
              <p class="kafka-note meta holes-note">
                Only the libraries named in the build files are known. Load the build to see those
                they bring along.
                <button
                  type="button"
                  class="link"
                  onClick={() =>
                    void run(async () => {
                      const b = await import("../editor/build");
                      const file = `${root()}/pom.xml`;
                      if ((await lookAtBuild(file))?.tool) await b.loadBuild(file);
                      await check(root(), true);
                    })
                  }
                >
                  Load the build
                </button>
              </p>
            </Show>
            <div class="tests-body">
              <div class={chosen() ? "tests-list list scroll" : "grow list scroll"} role="listbox">
                <For
                  each={rows()}
                  fallback={
                    <div class="view-empty">
                      {words() ? "Nothing here has that in its name." : "No known holes. Good."}
                    </div>
                  }
                >
                  {(f) => (
                    <div
                      role="option"
                      tabIndex={0}
                      aria-selected={at() === id(f)}
                      class="row box-row"
                      classList={{ on: at() === id(f) }}
                      onClick={() => setAt(at() === id(f) ? "" : id(f))}
                      onKeyDown={(e) => {
                        const el = e.currentTarget;
                        const next =
                          e.key === "ArrowDown"
                            ? el.nextElementSibling
                            : e.key === "ArrowUp"
                              ? el.previousElementSibling
                              : null;
                        if (next instanceof HTMLElement) {
                          next.focus();
                          if (at()) next.click();
                        } else if (e.key === "Enter") setAt(id(f));
                        else if (e.key === "Escape") setAt("");
                        else return;
                        e.preventDefault();
                      }}
                    >
                      <span class={`holes-how ${f.severity}`}>
                        {WORDS[f.severity] ?? "Not said"}
                      </span>
                      <span class="truncate box-name box-project">{f.name}</span>
                      <span class="mono meta">{f.version}</span>
                      <span class="meta truncate grow">
                        {f.holes.length === 1
                          ? f.holes[0]?.summary
                          : `${f.holes.length} holes, ${f.holes[0]?.summary}`}
                      </span>
                      <span class="meta holes-end" hidden={!!chosen()}>
                        {f.closes ? `closed from ${f.closes} on` : "not closed yet"}
                      </span>
                    </div>
                  )}
                </For>
              </div>
              <Show when={chosen()}>
                {(f) => (
                  <section class="run-main box-side" aria-label={f().name}>
                    <div class="hier-head">
                      <span class="run-name truncate">{f().name}</span>
                      <span class="mono meta grow">{f().version}</span>
                      <button
                        type="button"
                        class="icon-btn"
                        title="Back to the list"
                        aria-label="Back to the list"
                        onClick={() => setAt("")}
                      >
                        <Icon name="close" size={13} />
                      </button>
                    </div>
                    <div class="box-about">
                      <h3 class="section-label">What to do</h3>
                      <p class="kafka-note">
                        {f().closes
                          ? `Use ${f().closes} or newer.`
                          : "No version closes all of it yet."}
                        {f().declared
                          ? ""
                          : " Another library brings it; its version can be set in your build file."}
                      </p>
                      <div class="holes-do">
                        <For each={f().at?.slice(0, 6)}>
                          {(p) => (
                            <button
                              type="button"
                              class="btn sm"
                              onClick={() => goTo(root(), p.path, p.line + 1, p.col + 1)}
                            >
                              {`Go to ${p.path}`}
                            </button>
                          )}
                        </For>
                        <Show when={f().closes}>
                          {(v) => (
                            <button
                              type="button"
                              class="btn sm"
                              onClick={() => void copyText(`${f().name}:${v()}`, "Copied")}
                            >
                              Copy with the version
                            </button>
                          )}
                        </Show>
                      </div>
                      <For each={f().holes}>
                        {(h) => (
                          <div class="holes-one">
                            <span class={`holes-how ${h.severity}`}>
                              {WORDS[h.severity] ?? "Not said"}
                            </span>
                            <button
                              type="button"
                              class="link mono"
                              title="Open osv.dev in the browser"
                              onClick={() => void openWeb(`https://osv.dev/vulnerability/${h.id}`)}
                            >
                              {h.cve}
                            </button>
                            <span class="meta">
                              {h.closed_in ? `closed in ${h.closed_in}` : "not closed yet"}
                            </span>
                            <p class="selectable">{h.summary}</p>
                          </div>
                        )}
                      </For>
                    </div>
                  </section>
                )}
              </Show>
            </div>
          </Show>
        )}
      </Show>
    </div>
  );
}
