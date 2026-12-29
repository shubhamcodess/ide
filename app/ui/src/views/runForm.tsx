/** The fields of a run setting: an application, tests, or goals of the build tool. */
import { createSignal, For, type JSX, Show } from "solid-js";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { call } from "../core/rpc";
import { type Candidate, configs, type Profile, repoName } from "../core/running";
import {
  type FieldId,
  isOn,
  optionsFor,
  type RunOption,
  type SwitchId,
  sortOf,
  switched,
  USUAL,
} from "../core/runOptions";
import type { Var } from "../editor/envText";
import { line, words } from "../editor/words";
import { Icon } from "../kit/icons";
import { Combo, type Option, Select } from "../kit/Select";
import { EnvEditor } from "./envEditor";

export interface Form {
  /** The name it is kept under; empty for a new one. */
  was: string;
  run: string;
  /** What new settings of this kind begin with, instead of a setting. */
  template: boolean;
  profile: Profile;
  args: string;
  vm: string;
  goals: string;
  /** One line for each step. */
  before: string;
  vars: Var[];
  active: string;
  port: string;
  after: string;
  cover: string;
}
export type EditForm = <K extends keyof Form>(key: K, value: Form[K]) => void;

/** Options people look up again and again. */
const OPTIONS: [string, string][] = [
  ["-Xmx1g", "At most 1 GB of heap"],
  ["-Duser.timezone=UTC", "Time zone"],
  ["-Dfile.encoding=UTF-8", "Text encoding (before Java 18)"],
  ["-ea", "Assertions on"],
  ["-XX:+UseZGC", "Collector with very short pauses"],
  ["-Xlog:gc", "Tell of every garbage collection"],
  ["-XX:+HeapDumpOnOutOfMemoryError", "Heap dump when memory runs out"],
  ["-Djavax.net.debug=ssl:handshake", "Show TLS handshakes"],
  ["-Djava.net.preferIPv4Stack=true", "IPv4 only"],
  ["-Ddebug=true", "Why Spring Boot configured what it did"],
];
const PLACES: [string, string][] = [
  ["$PROJECT_DIR$", "Folder of the repository"],
  ["$MODULE_DIR$", "Folder of the module"],
  ["$USER_HOME$", "Home folder"],
];
const under = (e: MouseEvent, items: MenuEntry[]) => {
  const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
  openContextMenu(r.left, r.bottom + 3, items, { back: e.currentTarget as HTMLElement });
};

const Field = (p: { label: string; says?: string; children: JSX.Element }) => (
  <div class="rs-field">
    <span class="rs-label">{p.label}</span>
    <div class="rs-value">
      {p.children}
      <Show when={p.says}>
        <p class="meta">{p.says}</p>
      </Show>
    </div>
  </div>
);

/** A line of words: grows to one on each line, and takes places by name. */
function Words(p: {
  label: string;
  value: string;
  set: (v: string) => void;
  place?: string;
  /** Each word is a line of its own when opened. */
  options?: boolean;
  /** One value, not a list of words. */
  single?: boolean;
}) {
  const [open, setOpen] = createSignal(p.value.includes("\n"));
  let box: HTMLTextAreaElement | HTMLInputElement | undefined;
  const apart = (v: string) =>
    words(v)
      .map((w) => line([w]))
      .join("\n");
  const add = (text: string) => {
    const at = box?.selectionStart ?? p.value.length;
    const v = box?.value ?? p.value;
    p.set(v.slice(0, at) + text + v.slice(box?.selectionEnd ?? at));
    box?.focus();
  };
  const placeItems = (): MenuEntry[] => [
    { label: "Insert a place", heading: true },
    ...PLACES.map(([name, what]) => ({ label: what, meta: name, run: () => add(name) })),
  ];
  const optionItems = (): MenuEntry[] => {
    const have = words(p.value);
    return [
      { label: "Common options", heading: true },
      ...OPTIONS.map(([o, what]) => ({
        label: what,
        meta: o,
        checked: have.includes(o),
        run: () => {
          const next = have.includes(o) ? have.filter((x) => x !== o) : [...have, o];
          p.set(next.map((x) => line([x])).join(open() ? "\n" : " "));
        },
      })),
      "-",
    ];
  };
  return (
    <div class="rs-words" classList={{ open: open() }}>
      <Show
        when={open()}
        fallback={
          <input
            ref={(e) => {
              box = e;
            }}
            class="input mono"
            aria-label={p.label}
            spellcheck={false}
            placeholder={p.place}
            value={p.value.replaceAll("\n", " ")}
            onInput={(e) => p.set(e.currentTarget.value)}
          />
        }
      >
        <textarea
          ref={(e) => {
            box = e;
          }}
          class="input mono"
          aria-label={p.label}
          spellcheck={false}
          placeholder={p.place}
          rows={Math.min(12, Math.max(3, words(p.value).length + 1))}
          value={
            // Read again from what is kept it comes on one line.
            p.value.includes("\n") || document.activeElement === box ? p.value : apart(p.value)
          }
          onInput={(e) => p.set(e.currentTarget.value)}
        />
      </Show>
      <span class="rs-in">
        <button
          type="button"
          class="icon-btn"
          title={p.options ? "Common options and places" : "Insert a place"}
          aria-label={`${p.options ? "Common options and places" : "Insert a place"}: ${p.label}`}
          onClick={(e) => under(e, [...(p.options ? optionItems() : []), ...placeItems()])}
        >
          <Icon name="plus" size={12} />
        </button>
        <Show when={!p.single}>
          <button
            type="button"
            class="icon-btn"
            title={open() ? "On one line" : "One on each line"}
            aria-label={`${open() ? "On one line" : "One on each line"}: ${p.label}`}
            aria-pressed={open()}
            onClick={() => {
              p.set(open() ? line(words(p.value)) : apart(p.value));
              setOpen(!open());
            }}
          >
            <Icon name={open() ? "fold" : "unfold"} size={12} />
          </button>
        </Show>
      </span>
    </div>
  );
}

/** Fields with something in them, or asked for, are shown. */
const filled = (f: Form, id: FieldId): boolean => {
  const p = f.profile;
  if (id === "vm") return !!f.vm.trim();
  if (id === "active") return !!f.active.trim();
  if (id === "port") return !!f.port.trim();
  if (id === "env") return f.vars.length > 0;
  if (id === "before") return !!f.before.trim();
  if (id === "cover") return !!f.cover.trim();
  return !!p[id];
};

export interface Around {
  candidates: Candidate[];
  profiles: string[];
  env_files: string[];
}

export function RunForm(props: {
  form: Form;
  root: string;
  javas: Option[];
  around: Around | undefined;
  lookAgain: () => unknown;
  /** Fields the person asked for in this setting. */
  asked: string[];
  ask: (id: string, on: boolean) => void;
  edit: EditForm;
  field: <K extends keyof Profile>(key: K, value: Profile[K]) => void;
  changeVar: (at: number, change: Partial<Var>) => void;
}) {
  const f = () => props.form;
  const p = () => f().profile;
  const sort = () => sortOf(p().kind);
  const app = () => sort() === "main" || sort() === "spring_boot";
  const shown = (id: FieldId) =>
    optionsFor(p().kind).some((o) => o.id === id) &&
    (props.asked.includes(id) || USUAL[sort()].includes(id) || filled(f(), id));
  const clear = (id: FieldId) => {
    if (id === "env") props.edit("vars", []);
    else if (id === "vm" || id === "active" || id === "port" || id === "before" || id === "cover")
      props.edit(id, "");
    else props.field(id, null);
  };
  const flip = (id: SwitchId, on: boolean) => {
    for (const [k, v] of Object.entries(switched(id, on))) props.field(k, v);
  };
  const options = (e: MouseEvent) => {
    const list = optionsFor(p().kind).filter((o) => !f().template || o.id !== "method");
    const parts = [...new Set(list.map((o) => o.part))];
    under(
      e,
      parts.flatMap((part): MenuEntry[] => [
        "-",
        { label: part, heading: true },
        ...list
          .filter((o) => o.part === part)
          .map((o: RunOption) => {
            const on = o.as === "switch" ? isOn(p(), o.id as SwitchId) : shown(o.id as FieldId);
            const usual = o.as === "field" && USUAL[sort()].includes(o.id as FieldId);
            return {
              label: o.label,
              about: o.about,
              checked: on,
              disabled: usual,
              reason: "Always shown",
              run: () => {
                if (o.as === "switch") return flip(o.id as SwitchId, !on);
                if (on) clear(o.id as FieldId);
                props.ask(o.id, !on);
              },
            };
          }),
      ]),
    );
  };
  const chips = () =>
    optionsFor(p().kind).filter((o) => o.as === "switch" && isOn(p(), o.id as SwitchId));
  const modules = () => [
    ...new Set((props.around?.candidates ?? []).flatMap((c) => (c.module ? [c.module] : []))),
  ];
  const Module = () => (
    <Combo
      label={app() ? "Class path of module" : "Module"}
      value={p().module ?? ""}
      place={sort() === "build" ? "The whole repository" : "The module of the class"}
      onInput={(v) => props.field("module", v)}
      options={() => modules().map((m) => ({ value: m, label: m }))}
    />
  );
  const Java = () => (
    <Select
      label="Java"
      value={p().runtime ?? ""}
      options={props.javas}
      onChange={(v) => props.field("runtime", v || null)}
    />
  );
  const classes = async (): Promise<Option[]> => {
    const asOption = (id: string) => ({
      value: id,
      label: id.split(".").pop() ?? id,
      meta: id.split(".").slice(0, -1).join("."),
    });
    if (app()) {
      await props.lookAgain();
      return (props.around?.candidates ?? []).map((c) => asOption(c.main));
    }
    const d = await call<{ modules: { classes: { id: string }[] }[] }>(
      "test.discover",
      { path: props.root },
      120_000,
    ).catch(() => null);
    return (d?.modules ?? []).flatMap((m) => m.classes).map((c) => asOption(c.id));
  };

  return (
    <>
      <div class="rs-head">
        <h3>{sort() === "tests" ? "Tests" : sort() === "build" ? "Build" : "Build and run"}</h3>
        <button type="button" class="btn ghost sm" data-modify onClick={options}>
          Modify options
          <Icon name="chevron" size={11} />
        </button>
      </div>

      <Show when={sort() === "build"}>
        <Show when={!f().template}>
          <Field
            label="Goals or tasks"
            says="As on the command line, such as clean install -DskipTests"
          >
            <Words
              label="Goals or tasks"
              value={f().goals}
              set={(v) => props.edit("goals", v)}
              place="clean install"
            />
          </Field>
          <Field label="Module">
            <Module />
          </Field>
        </Show>
      </Show>

      <Show when={!f().template && sort() !== "build"}>
        <Field label={app() ? "Main class" : "Test class"}>
          <Combo
            label={app() ? "Main class" : "Test class"}
            value={p().main ?? ""}
            place={app() ? "com.example.Application" : "Empty: every test"}
            onInput={(v) => {
              props.field("main", v);
              const c = props.around?.candidates.find((x) => x.main === v);
              if (c?.module && app()) props.field("module", c.module);
            }}
            options={classes}
          />
        </Field>
        <Show when={shown("method")}>
          <Field label="Method">
            <input
              class="input mono"
              aria-label="Method"
              spellcheck={false}
              value={p().method ?? ""}
              placeholder="Empty: the whole class"
              onInput={(e) => props.field("method", e.currentTarget.value)}
            />
          </Field>
        </Show>
        <Field label={app() ? "Class path of" : "Module"}>
          <Module />
        </Field>
      </Show>

      <Show when={sort() !== "tests"}>
        <Field label="Java">
          <Java />
        </Field>
      </Show>
      <Show when={shown("vm")}>
        <Field label="VM options">
          <Words
            label="VM options"
            options
            value={f().vm}
            set={(v) => props.edit("vm", v)}
            place="-Xmx1g -Dname=value"
          />
        </Field>
      </Show>
      <Show when={app()}>
        <Field label="Arguments">
          <Words
            label="Arguments"
            value={f().args}
            set={(v) => props.edit("args", v)}
            place="--name=value other"
          />
        </Field>
      </Show>
      <Show when={shown("active")}>
        <Field label="Active profiles">
          <Combo
            label="Active profiles"
            many
            value={f().active}
            place="local,dev"
            onInput={(v) => props.edit("active", v)}
            options={() => (props.around?.profiles ?? []).map((x) => ({ value: x, label: x }))}
          />
        </Field>
      </Show>
      <Show when={shown("port")}>
        <Field label="Port">
          <input
            class="input mono rs-short"
            aria-label="Port"
            inputmode="numeric"
            value={f().port}
            placeholder="As it says"
            onInput={(e) => props.edit("port", e.currentTarget.value)}
          />
        </Field>
      </Show>
      <Show when={shown("cwd")}>
        <Field label="Working directory">
          <Words
            label="Working directory"
            single
            value={p().cwd ?? ""}
            set={(v) => props.field("cwd", v)}
            place="The module's folder"
          />
        </Field>
      </Show>
      <Show when={shown("folder")}>
        <Field label="Folder in the list">
          <Combo
            label="Folder in the list"
            value={p().folder ?? ""}
            place="None"
            onInput={(v) => props.field("folder", v)}
            options={() =>
              [...new Set(configs().flatMap((c) => (c.folder ? [c.folder] : [])))].map((x) => ({
                value: x,
                label: x,
              }))
            }
          />
        </Field>
      </Show>
      <Show when={chips().length}>
        <Field label="Options">
          <div class="rs-chips">
            <For each={chips()}>
              {(o) => (
                <span class="rs-chip" title={o.about}>
                  {o.chip}
                  <button
                    type="button"
                    aria-label={`Switch off: ${o.chip}`}
                    onClick={() => flip(o.id as SwitchId, false)}
                  >
                    <Icon name="close" size={10} />
                  </button>
                </span>
              )}
            </For>
          </div>
        </Field>
      </Show>

      <Show when={shown("env")}>
        <div class="rs-head">
          <h3>Environment</h3>
        </div>
        <EnvEditor
          vars={f().vars}
          root={props.root}
          files={props.around?.env_files ?? []}
          secrets={app() && !f().template}
          set={(v) => props.edit("vars", v)}
          change={props.changeVar}
        />
        <Show when={app() && !f().template && f().vars.length}>
          <p class="meta">
            With the key on, a value goes to this computer's keychain and is not shown again.
          </p>
        </Show>
      </Show>

      <Show when={app()}>
        <div class="rs-head">
          <h3>Before it starts</h3>
        </div>
        <Show when={!f().template}>
          <Field label="Start first">
            <Combo
              label="Start first"
              many
              value={f().after}
              place="Other run settings that must be up"
              onInput={(v) => props.edit("after", v)}
              options={() =>
                configs()
                  .filter((c) => c.name !== p().name && c.kind !== "tests" && c.kind !== "build")
                  .map((c) => ({ value: c.name, label: c.name, meta: repoName(c.root) }))
              }
            />
          </Field>
        </Show>
        <Show when={shown("before")}>
          <Field
            label="Steps before it"
            says="One on each line, from top to bottom: goals or tasks, or another program after $."
          >
            <textarea
              class="input mono"
              aria-label="Steps before it"
              spellcheck={false}
              rows={Math.min(8, Math.max(2, f().before.split("\n").length))}
              placeholder={"generate-sources\n$ ./seed.sh local"}
              value={f().before}
              onInput={(e) => props.edit("before", e.currentTarget.value)}
            />
          </Field>
        </Show>
        <Field label="Build">
          <label class="run-check">
            <input
              type="checkbox"
              checked={p().compile}
              disabled={p().launch === "build_tool"}
              onChange={(e) => props.field("compile", e.currentTarget.checked)}
            />
            <span>Compile what changed</span>
          </label>
        </Field>
      </Show>

      <Show when={shown("cover")}>
        <div class="rs-head">
          <h3>Coverage</h3>
        </div>
        <Field
          label="Look only at"
          says="Packages such as com.shop.* or single classes, with commas."
        >
          <input
            class="input mono"
            aria-label="Coverage only of"
            spellcheck={false}
            value={f().cover}
            placeholder="Everything the tests reach"
            onInput={(e) => props.edit("cover", e.currentTarget.value)}
          />
        </Field>
      </Show>
    </>
  );
}
