/** The files of a skill, each to be read: on its page, and in the question of an agent that adds one. */
import { createSignal, For, Show } from "solid-js";
import { folderHere } from "../core/agents";
import { openWeb } from "../core/os";
import { call } from "../core/rpc";
import { saidOf } from "../core/skills";
import { Icon } from "../kit/icons";
import { loaded } from "../kit/loaded";
import { Markdown } from "../kit/Markdown";
import "./mcp.css";
import "./skills.css";

/** The words of a skill, without its head. */
export const bodyOf = (text: string) =>
  text.replace(/^\uFEFF?---\r?\n[\s\S]*?\r?\n---[ \t]*(\r?\n|$)/, "");

export function SkillFiles(props: {
  dir: string;
  files: string[];
  programs: string[];
  sum?: string;
}) {
  const [file, setFile] = createSignal("SKILL.md");
  const text = loaded(
    () => `${props.dir}\n${file()}\n${props.sum ?? ""}`,
    () =>
      call<{ text: string }>("ai.skills.read", {
        roots: [folderHere()].filter(Boolean),
        dir: props.dir,
        file: file(),
      }).then(
        (r) => ({ text: r.text, why: "" }),
        (e) => ({ text: "", why: saidOf(e) }),
      ),
  );
  /** What can be run stands first: that is what one has to read. */
  const list = () => [
    "SKILL.md",
    ...props.programs.filter((f) => props.files.includes(f)),
    ...props.files.filter((f) => !props.programs.includes(f)),
  ];
  return (
    <>
      <Show when={props.files.length}>
        <div class="mcp-links skills-files scroll">
          <For each={list()}>
            {(f) => (
              <button
                type="button"
                class="btn ghost sm"
                classList={{ on: file() === f }}
                aria-pressed={file() === f}
                onClick={() => setFile(f)}
              >
                <Icon name={props.programs.includes(f) ? "terminal" : "page"} size={12} />
                <span class="truncate">{f}</span>
              </button>
            )}
          </For>
        </div>
      </Show>
      <Show when={text()}>
        {(t) => (
          <Show when={!t().why} fallback={<p class="meta">{t().why}</p>}>
            <Show
              when={/\.(md|markdown)$/i.test(file())}
              fallback={<pre class="mcp-log selectable">{t().text}</pre>}
            >
              <div class="skills-text selectable">
                <Markdown
                  text={file() === "SKILL.md" ? bodyOf(t().text) : t().text}
                  open={(u) => void openWeb(u)}
                  code
                />
              </div>
            </Show>
          </Show>
        )}
      </Show>
    </>
  );
}
