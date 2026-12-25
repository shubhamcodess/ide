/** Environment variables of a run setting: as a table, or as text to paste and edit in one go. */
import { createSignal, For, Show } from "solid-js";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import {
  asText,
  doubled,
  fromText,
  joined,
  KEPT,
  pastedVars,
  SECRET,
  type Var,
} from "../editor/envText";
import { Icon } from "../kit/icons";

export function EnvEditor(props: {
  vars: Var[];
  /** What they are called, when they are not variables. */
  noun?: "variables" | "properties";
  root: string;
  /** Files with variables in the repository. */
  files: string[];
  /** Values can be kept in the keychain. */
  secrets: boolean;
  set: (vars: Var[]) => void;
  change: (at: number, change: Partial<Var>) => void;
}) {
  const noun = () => props.noun ?? "variables";
  const count = (n: number) => (n === 1 ? `1 ${one().toLowerCase()}` : `${n || "No"} ${noun()}`);
  const one = () => (noun() === "variables" ? "Variable" : "Property");
  const [text, setText] = createSignal<string | null>(null);
  const add = (list: [string, string][]) => {
    props.set(joined(props.vars, list, props.secrets));
    const kept = props.secrets ? list.filter(([n]) => SECRET.test(n)).length : 0;
    notify({
      kind: "success",
      text: `${count(list.length)} ${list.length === 1 ? "was" : "were"} taken over${kept ? `, ${kept} of them for the keychain` : ""}.`,
    });
  };
  /** Several at once from anywhere in the table; one only where its name goes. */
  const paste = (e: ClipboardEvent, inName: boolean) => {
    const list = pastedVars(e.clipboardData?.getData("text") ?? "");
    if (list.length < (inName ? 1 : 2)) return;
    e.preventDefault();
    add(list);
  };
  const fromFile = async (path: string) => {
    try {
      const f = await call<{ text: string }>("file.read", { root: props.root, path });
      const list = pastedVars(f.text);
      if (list.length) add(list);
      else notify({ kind: "info", text: `${path} has no ${noun()}.` });
    } catch (e) {
      notify({ kind: "error", text: e instanceof Error ? e.message : String(e) });
    }
  };
  const row = () => props.set([...props.vars, { name: "", value: "", secret: false, kept: "" }]);

  return (
    <div class="env">
      <div class="env-tools">
        <fieldset class="segmented" aria-label="How to edit">
          <button
            type="button"
            class="btn sm"
            classList={{ on: text() === null }}
            aria-pressed={text() === null}
            onClick={() => setText(null)}
          >
            Table
          </button>
          <button
            type="button"
            class="btn sm"
            classList={{ on: text() !== null }}
            aria-pressed={text() !== null}
            onClick={() => text() === null && setText(asText(props.vars))}
          >
            Text
          </button>
        </fieldset>
        <span class="meta grow">
          {count(props.vars.filter((v) => v.name).length)}
          <Show when={doubled(props.vars).length}>
            <span class="bad">, {doubled(props.vars).join(", ")} twice</span>
          </Show>
        </span>
        <Show when={props.files.length}>
          <button
            type="button"
            class="btn ghost sm"
            onClick={(e) => {
              const r = e.currentTarget.getBoundingClientRect();
              openContextMenu(
                r.left,
                r.bottom + 3,
                props.files.map((f) => ({ label: f, run: () => void fromFile(f) })),
              );
            }}
          >
            From a file…
          </button>
        </Show>
        <Show when={text() === null}>
          <button type="button" class="btn ghost sm" onClick={row}>
            <Icon name="plus" size={12} /> Add
          </button>
        </Show>
      </div>
      <Show
        when={text() === null}
        fallback={
          <>
            <textarea
              class="input mono env-text"
              aria-label={`${one() === "Variable" ? "Variables" : "Properties"} as text`}
              spellcheck={false}
              rows={Math.min(16, Math.max(5, (text() ?? "").split("\n").length + 1))}
              placeholder={
                noun() === "variables" ? "NAME=value\nOTHER=value" : "some.name=value\nother=value"
              }
              value={text() ?? ""}
              onInput={(e) => {
                setText(e.currentTarget.value);
                props.set(fromText(e.currentTarget.value, props.vars, props.secrets));
              }}
            />
            <p class="meta">
              Lines, commas, semicolons, export, docker -e, JSON and YAML are all understood.
              <Show when={props.vars.some((v) => v.secret)}>
                {" "}
                “{KEPT}” stands for a value that is not shown.
              </Show>
            </p>
          </>
        }
      >
        <Show
          when={props.vars.length}
          fallback={
            // biome-ignore lint/a11y/noNoninteractiveTabindex: it takes a paste, as the table does
            <div class="env-none" tabIndex={0} onPaste={(e) => paste(e, true)}>
              Paste many at once here ({noun() === "variables" ? "A=1,B=2" : "a.b=1,c.d=2"}), or add
              one.
            </div>
          }
        >
          <div class="env-table">
            <For each={props.vars}>
              {(v, i) => (
                <div class="env-row">
                  <input
                    class="mono"
                    value={v.name}
                    placeholder={noun() === "variables" ? "NAME" : "some.name"}
                    aria-label={`${one()} name`}
                    spellcheck={false}
                    ref={(el) => !v.name && queueMicrotask(() => el.focus())}
                    onInput={(e) => props.change(i(), { name: e.currentTarget.value })}
                    onChange={(e) => {
                      if (props.secrets && SECRET.test(e.currentTarget.value))
                        props.change(i(), { secret: true });
                    }}
                    onPaste={(e) => paste(e, true)}
                  />
                  <input
                    class="mono"
                    type={v.secret ? "password" : "text"}
                    autocomplete="off"
                    value={v.value}
                    placeholder={v.kept ? "In the keychain" : "Value"}
                    aria-label={`Value of ${v.name}`}
                    spellcheck={false}
                    onInput={(e) => props.change(i(), { value: e.currentTarget.value })}
                    onPaste={(e) => paste(e, false)}
                    onKeyDown={(e) => {
                      if (e.key !== "Enter" || i() !== props.vars.length - 1) return;
                      e.preventDefault();
                      row();
                    }}
                  />
                  <Show when={props.secrets}>
                    <button
                      type="button"
                      class="icon-btn"
                      classList={{ on: v.secret }}
                      aria-pressed={v.secret}
                      title={v.secret ? "Kept in the keychain" : "Keep in the keychain"}
                      aria-label="Keep in the keychain"
                      onClick={() => props.change(i(), { secret: !v.secret, kept: "" })}
                    >
                      <Icon name="key" size={13} />
                    </button>
                  </Show>
                  <button
                    type="button"
                    class="icon-btn"
                    title="Remove"
                    aria-label={`Remove ${v.name}`}
                    onClick={() => props.set(props.vars.filter((_, n) => n !== i()))}
                  >
                    <Icon name="close" size={12} />
                  </button>
                </div>
              )}
            </For>
          </div>
        </Show>
      </Show>
    </div>
  );
}
