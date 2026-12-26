/** What every agent here is told: the merged instructions, where each part comes from, and what is locked. */
import { createMemo, createSignal, For, Show } from "solid-js";
import { current, draftOf, folderHere } from "../core/agents";
import { rootsOf } from "../core/agentText";
import { ws } from "../core/layout";
import { openWeb } from "../core/os";
import { lastPart, tidy } from "../core/places";
import { call } from "../core/rpc";
import { goTo } from "../editor/goto";
import { relative } from "../editor/navigate";
import { Icon } from "../kit/icons";
import { loaded } from "../kit/loaded";
import { Markdown } from "../kit/Markdown";
import { Select } from "../kit/Select";

type Level = "org" | "workspace" | "repo" | "session";
interface Merged {
  sections: { heading: string; body: string; level: Level; locked: boolean }[];
  sources: { level: Level; path: string | null }[];
  refused: { heading: string; level: Level; path: string | null }[];
}
const FROM: Record<Level, string> = {
  org: "Your organisation",
  workspace: "All projects here",
  repo: "This project",
  session: "This session",
};

export function AgentRules() {
  const [tick, setTick] = createSignal(0);
  /** A session over several projects, a new one too, is told what each of them says. */
  const roots = createMemo(() => {
    const s = current();
    if (s) return rootsOf(s);
    const d = draftOf("");
    return [d.root ?? folderHere(), ...(d.also ?? [])].filter(Boolean);
  });
  const [root, setRoot] = createSignal("");
  const repo = () => (roots().includes(root()) ? root() : roots()[0]);
  const place = createMemo(() => ({ repo: repo(), workspace: ws()?.root }));
  const all = loaded(
    () => `${place().repo ?? ""}\n${place().workspace ?? ""}\n${tick()}`,
    () => call<Merged>("ai.instructions", place()),
  );
  const fileOf = (l: Level) => all()?.sources.find((s) => s.level === l)?.path ?? "";
  const open = (path: string) => {
    const at = relative(path);
    if (at) goTo(at.root, at.path, 1);
  };
  return (
    <div class="scroll rules">
      <div class="rules-head">
        <p class="meta grow">
          Each agent gets this when a session starts. The project adds AGENTS.md or .ide/agent.md,
          all projects here .ide/instructions.md. A heading of a nearer file goes before the same
          one of a farther file, unless it is locked.
        </p>
        <Show when={roots().length > 1}>
          <Select
            label="Project"
            value={repo() ?? ""}
            options={roots().map((r) => ({ value: r, label: lastPart(r) }))}
            onChange={setRoot}
          />
        </Show>
        <button type="button" class="btn sm" onClick={() => setTick(tick() + 1)}>
          Read again
        </button>
      </div>
      <Show when={all()?.sources.length}>
        <div class="rules-files">
          <For each={all()?.sources.filter((s) => s.path)}>
            {(s) => (
              <button
                type="button"
                class="btn ghost sm"
                disabled={!relative(s.path ?? "")}
                title={s.path ?? ""}
                onClick={() => open(s.path ?? "")}
              >
                <Icon name="page" size={12} />
                {FROM[s.level]}: {tidy(s.path ?? "")}
              </button>
            )}
          </For>
        </div>
      </Show>
      <For each={all()?.refused}>
        {(r) => (
          <p class="s-danger">
            {r.heading} of {FROM[r.level].toLowerCase()} is not used: your organisation has locked
            this heading.
          </p>
        )}
      </For>
      <Show
        when={all()?.sections.length}
        fallback={
          <p class="view-empty">
            {all()
              ? "No instructions yet. Write what every agent should know about this project into AGENTS.md."
              : "Reading…"}
          </p>
        }
      >
        <For each={all()?.sections.filter((s) => s.heading || s.body)}>
          {(s) => (
            <section class="rules-part">
              <header>
                <h3 class="grow">{s.heading || "At the beginning"}</h3>
                <Show when={s.locked}>
                  <span class="meta">
                    <Icon name="lock" size={12} /> Locked
                  </span>
                </Show>
                <span class="meta" title={fileOf(s.level)}>
                  {FROM[s.level]}
                </span>
              </header>
              <Markdown text={s.body} open={(url) => void openWeb(url)} />
            </section>
          )}
        </For>
      </Show>
    </div>
  );
}
