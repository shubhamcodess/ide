/** Settings of the code itself: its style, what Java and Kotlin say about it, and how it runs. */
import { createMemo, For, Show } from "solid-js";
import { codePref, setCodePref } from "../core/codePrefs";
import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { trusted, untrust } from "../core/trust";
import { has } from "../core/wild";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { Group, Line, OnOff } from "./agentParts";
import { type Bindings, linked } from "./buildParts";
import { KOTLIN_WARNINGS, WARNINGS, type Warned } from "./codeWarnings";

/** What the language servers read when they start. */
function useFields(props: Bindings, afterSave?: () => void) {
  const s = linked(props);
  const save = async (at: string, v: unknown) => {
    if (await s.save(at, v)) afterSave?.();
  };
  const Num = (p: {
    at: string;
    title: string;
    says: string;
    usual: string;
    low: number;
    high: number;
    unit?: string;
  }) => (
    <Line title={p.title} says={p.says} locked={s.locked(p.at)}>
      <input
        class="input mono build-pref"
        type="number"
        min={p.low}
        max={p.high}
        value={typeof props.read(p.at) === "number" ? String(props.read(p.at)) : ""}
        placeholder={p.usual}
        aria-label={p.title}
        disabled={s.locked(p.at)}
        onChange={(e) => {
          const raw = e.currentTarget.value.trim();
          const n = Number(raw);
          if (raw && !(Number.isInteger(n) && n >= p.low && n <= p.high)) {
            notify({ kind: "error", text: `${p.title}: a number from ${p.low} to ${p.high}.` });
            const now = props.read(p.at);
            e.currentTarget.value = typeof now === "number" ? String(now) : "";
            return;
          }
          void save(p.at, raw ? n : null);
        }}
      />
      <Show when={p.unit}>
        <span class="meta">{p.unit}</span>
      </Show>
    </Line>
  );
  const Words = (p: { at: string; title: string; says: string; hint: string }) => (
    <Line title={p.title} says={p.says} locked={s.locked(p.at)}>
      <input
        class="input mono build-pref wide"
        value={((props.read(p.at) as string[] | undefined) ?? []).join(", ")}
        placeholder={p.hint}
        aria-label={p.title}
        spellcheck={false}
        disabled={s.locked(p.at)}
        onChange={(e) =>
          void save(
            p.at,
            e.currentTarget.value
              .split(",")
              .map((x) => x.trim())
              .filter(Boolean),
          )
        }
      />
    </Line>
  );
  const Switch = (p: { at: string; title: string; says: string; usual?: boolean }) => (
    <Line title={p.title} says={p.says} locked={s.locked(p.at)}>
      <OnOff
        label={p.title}
        on={((props.read(p.at) as boolean | undefined) ?? p.usual) === true}
        off={s.locked(p.at)}
        set={(v) => void save(p.at, v)}
      />
    </Line>
  );
  return { s, save, Num, Words, Switch };
}

let told = false;
/** The Java server takes these when it starts: once per round of changes that is offered. */
function offerRestart() {
  if (told) return;
  told = true;
  notify({
    kind: "info",
    text: "The Java and Kotlin services use this from their next start.",
    actions: [
      {
        label: "Restart them now",
        run: () => {
          told = false;
          void import("../editor/lsp").then((m) => m.restartAll()).catch(() => undefined);
        },
      },
    ],
  });
  // Later changes are said again.
  setTimeout(() => {
    told = false;
  }, 60_000);
}

export function StylePage(props: Bindings) {
  const { s, Num, Words } = useFields(props, offerRestart);
  return (
    <>
      <Group
        title="Layout"
        says="A repository's own rules come first: its .editorconfig, then its formatter file. This is for those without."
      >
        <Line
          title="Indentation"
          says="Files that are there already keep the one they have."
          locked={s.locked("code.indent")}
        >
          <Select
            label="Indentation"
            value={codePref("code.indent")}
            options={[
              { value: "2", label: "2 spaces" },
              { value: "4", label: "4 spaces" },
              { value: "8", label: "8 spaces" },
              { value: "tab", label: "Tabs" },
            ]}
            onChange={(v) =>
              void setCodePref("code.indent", v).then((ok) => {
                props.again();
                if (ok) offerRestart();
              })
            }
          />
        </Line>
        <Num
          at="code.width"
          title="Longest line"
          says="Reformatting Java breaks lines that are longer."
          usual="120"
          low={40}
          high={400}
          unit="columns"
        />
        <Line
          title="Formatter file for Java"
          says="An Eclipse formatter profile, from the root of a repository. A Spotless one is found by itself."
          locked={s.locked("lsp.java.format_profile")}
        >
          <input
            class="input mono build-pref wide"
            value={s.text("lsp.java.format_profile")}
            placeholder="config/formatter.xml"
            aria-label="Formatter file for Java"
            spellcheck={false}
            disabled={s.locked("lsp.java.format_profile")}
            onChange={async (e) => {
              const v = e.currentTarget.value.trim();
              if (await s.save("lsp.java.format_profile", v || null)) offerRestart();
            }}
          />
        </Line>
      </Group>
      <Group title="Imports in Java" says="Used by Organise imports and when a class is completed.">
        <Num
          at="code.java.star_imports"
          title="One import with * from"
          says="So many classes of one package become import package.*"
          usual="99"
          low={1}
          high={999}
          unit="classes"
        />
        <Num
          at="code.java.star_static"
          title="One static import with * from"
          says="The same for static members of one class."
          usual="99"
          low={1}
          high={999}
          unit="members"
        />
        <Words
          at="code.java.import_order"
          title="Order of the groups"
          says="Beginnings of packages; # stands for static imports. An empty line goes between two groups."
          hint="java, javax, org, com"
        />
      </Group>
      <Group title="On ⌘S or Ctrl+S" says="Not when a file is saved by itself while you type.">
        <For
          each={
            [
              [
                "editor.save.imports",
                "Organise imports",
                "Takes unused ones away and sorts the others.",
              ],
              ["editor.save.format", "Reformat the file", "By the rules above."],
              [
                "editor.save.trim",
                "Take away blanks at the end of lines",
                "The line you are in is left alone.",
              ],
              ["editor.save.newline", "End the file with a new line", "As most tools expect it."],
            ] as const
          }
        >
          {([at, title, says]) => (
            <Line title={title} says={says} locked={s.locked(at)}>
              <OnOff
                label={title}
                on={codePref(at)}
                off={s.locked(at)}
                set={(v) => void setCodePref(at, v).then(() => props.again())}
              />
            </Line>
          )}
        </For>
      </Group>
    </>
  );
}

export function JavaPage(props: Bindings) {
  const { s, save, Num, Words, Switch } = useFields(props, offerRestart);
  const Levels = (p: { at: string; of: string; list: Warned[] }) => {
    const chosen = createMemo(() => (props.read(p.at) as Record<string, string> | undefined) ?? {});
    const setLevel = (id: string, level: string) => {
      const next = { ...chosen() };
      if (level) next[id] = level;
      else delete next[id];
      void save(p.at, next);
    };
    return (
      <For each={p.list}>
        {(w) => (
          <Line title={w.title} says={w.says} locked={s.locked(p.at)}>
            <Select
              label={`${w.title} (${p.of})`}
              value={chosen()[w.id] ?? ""}
              options={[
                { value: "", label: `As usual (${w.usual})` },
                { value: "ignore", label: "Not shown" },
                { value: "info", label: "Hint" },
                { value: "warning", label: "Warning" },
                { value: "error", label: "Error" },
              ]}
              onChange={(v) => setLevel(w.id, v)}
            />
          </Line>
        )}
      </For>
    );
  };
  return (
    <>
      <Group title="Suggestions in Java">
        <Switch
          at="code.java.match_case"
          usual
          title="First letter counts as typed"
          says="“str” does not bring String then."
        />
        <Words
          at="code.java.favourites"
          title="Static members to offer"
          says="Offered without an import, which is added."
          hint="org.junit.jupiter.api.Assertions.*, java.util.stream.Collectors.*"
        />
        <Words
          at="code.java.hidden"
          title="Classes never to offer"
          says="For names that are always the wrong one."
          hint="java.awt.*, com.sun.*, sun.*"
        />
      </Group>
      <Group title="What Java code is warned about" says="Errors of the compiler are always shown.">
        <Levels at="code.java.warnings" of="Java" list={WARNINGS} />
      </Group>
      <Group
        title="What Kotlin code is warned about"
        says="What else its compiler finds is shown as it says it."
      >
        <Levels at="code.kotlin.warnings" of="Kotlin" list={KOTLIN_WARNINGS} />
      </Group>
      <Group
        title="Services that understand the code"
        says="One for each open repository and language. They start with the first file and stop when they are not needed."
      >
        <Num
          at="lsp.java.heap_mb"
          title="Memory for Java"
          says="Empty: by the size of this computer. More helps very large repositories."
          usual="by itself"
          low={256}
          high={32768}
          unit="MB"
        />
        <Num
          at="lsp.kotlin.heap_mb"
          title="Memory for Kotlin"
          says="Empty: by the size of this computer."
          usual="by itself"
          low={256}
          high={32768}
          unit="MB"
        />
        <Num
          at="lsp.idle_minutes"
          title="Stop one that is not used after"
          says="It starts again with the next file."
          usual="by itself"
          low={1}
          high={1440}
          unit="minutes"
        />
        <Num
          at="lsp.max_servers"
          title="At most at the same time"
          says="The one that was not used for longest stops first."
          usual="by itself"
          low={1}
          high={20}
        />
      </Group>
    </>
  );
}

export function RunningPage(props: Bindings) {
  const { s, Num, Switch } = useFields(props);
  const names = () => trusted() ?? [];
  return (
    <>
      <Group title="Applications" says="What one run setting says counts more.">
        <Switch
          at="run.cds"
          usual
          title="Start faster from the second time on"
          says="Java keeps an archive of the classes that an application loads."
        />
        <Switch
          at="run.crac"
          usual
          title="Freeze and go on, where the JDK can"
          says="Needs a JDK with CRaC; others are not changed."
        />
      </Group>
      <Group title="Memory">
        <Num
          at="resources.memory_budget_mb"
          title="For everything that is started here"
          says="Before one more would go over it, you are asked. Empty: by the size of this computer."
          usual="by itself"
          low={512}
          high={1048576}
          unit="MB"
        />
        <Switch
          at="resources.economy"
          title="Economy"
          says="For a small computer: one service for code at a time, less memory for each, sooner stopped."
        />
      </Group>
      <Group
        title="Trusted folders"
        says="Only in them does the app run a repository's own Maven or Gradle build by itself."
        end={
          <Show when={names().length > 8}>
            <button
              type="button"
              class="btn ghost sm"
              onClick={() =>
                openPicker({
                  title: "Take trust back",
                  placeholder: "Folder",
                  items: (q) =>
                    names()
                      .filter((f) => has(f.toLowerCase(), q.toLowerCase()))
                      .map((f) => ({ id: f, label: f, run: () => void untrust(f) })),
                })
              }
            >
              Find…
            </button>
          </Show>
        }
      >
        <For
          each={names()}
          fallback={<p class="meta cp-none">None yet. You are asked when a project is opened.</p>}
        >
          {(f) => (
            <div class="tools-row agents-line">
              <Icon name="folder" size={13} />
              <span class="mono grow truncate" title={f}>
                {f}
              </span>
              <button
                type="button"
                class="btn ghost sm"
                disabled={s.locked("trust.folders")}
                onClick={() => void untrust(f)}
              >
                Take back
              </button>
            </div>
          )}
        </For>
      </Group>
    </>
  );
}
