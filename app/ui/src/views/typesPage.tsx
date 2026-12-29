/** Settings, File types: what a file is read as by its name, and what is not shown. */
import { createMemo, createSignal, For } from "solid-js";
import { setFilesTick } from "../editor/state";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { Group, Line } from "./agentParts";
import { type Bindings, linked } from "./buildParts";

/** What the editor can read; each is also the ending of a name that has it. */
const TYPES: [string, string][] = [
  ["java", "Java"],
  ["kt", "Kotlin"],
  ["xml", "XML"],
  ["json", "JSON"],
  ["jsonl", "JSON, one on each line"],
  ["yaml", "YAML"],
  ["properties", "Properties"],
  ["toml", "TOML"],
  ["ini", "INI"],
  ["sql", "SQL"],
  ["gradle", "Groovy"],
  ["html", "HTML"],
  ["css", "CSS"],
  ["js", "JavaScript"],
  ["proto", "Protocol Buffers"],
  ["graphql", "GraphQL"],
  ["dockerfile", "Dockerfile"],
  ["sh", "Shell"],
  ["py", "Python"],
  ["go", "Go"],
  ["md", "Markdown"],
  ["csv", "Table (CSV)"],
  ["text", "Plain text"],
];
const options = TYPES.map(([value, label]) => ({ value, label }));

export function TypesPage(props: Bindings) {
  const s = linked(props);
  const at = "files.types";
  const kept = createMemo(() => (props.read(at) as Record<string, string> | undefined) ?? {});
  const [pattern, setPattern] = createSignal("");
  const [kind, setKind] = createSignal("yaml");
  const add = async () => {
    const p = pattern().trim();
    if (p && (await s.save(at, { ...kept(), [p]: kind() }))) setPattern("");
  };
  const without = (p: string) =>
    Object.fromEntries(Object.entries(kept()).filter(([k]) => k !== p));
  return (
    <>
      <Group
        title="Read as"
        says="Colours, folding and checks for names the editor does not know. For files opened from now on."
      >
        <For each={Object.keys(kept())}>
          {(p) => (
            <div class="tools-row agents-line">
              <span class="mono grow truncate">{p}</span>
              <Select
                label={`${p} is read as`}
                value={kept()[p] ?? "text"}
                options={options}
                onChange={(v) => void s.save(at, { ...kept(), [p]: v })}
              />
              <button
                type="button"
                class="icon-btn"
                title="Remove"
                aria-label={`Remove ${p}`}
                disabled={s.locked(at)}
                onClick={() => void s.save(at, without(p))}
              >
                <Icon name="close" size={12} />
              </button>
            </div>
          )}
        </For>
        <form
          class="tools-row agents-line"
          onSubmit={(e) => {
            e.preventDefault();
            void add();
          }}
        >
          <input
            class="input mono grow"
            placeholder="*.tpl or config/*.conf"
            aria-label="Names, with * for any text"
            spellcheck={false}
            value={pattern()}
            disabled={s.locked(at)}
            onInput={(e) => setPattern(e.currentTarget.value)}
          />
          <Select label="Read as" value={kind()} options={options} onChange={setKind} />
          <button type="submit" class="btn sm" disabled={s.locked(at) || !pattern().trim()}>
            Add
          </button>
        </form>
      </Group>
      <Group title="Not shown">
        <Line
          title="Files and folders"
          says="Left out of the Files tree. Git and builds still see them."
          locked={s.locked("files.hidden")}
        >
          <input
            class="input mono build-pref wide"
            value={((props.read("files.hidden") as string[] | undefined) ?? []).join(", ")}
            placeholder=".DS_Store, *.iml, .idea"
            aria-label="Files and folders that are not shown"
            spellcheck={false}
            disabled={s.locked("files.hidden")}
            onChange={async (e) => {
              const list = e.currentTarget.value
                .split(",")
                .map((x) => x.trim())
                .filter(Boolean);
              if (await s.save("files.hidden", list)) setFilesTick((n) => n + 1);
            }}
          />
        </Line>
      </Group>
    </>
  );
}
