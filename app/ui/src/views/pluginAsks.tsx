/** The values that a plugin asks for: kept here, secrets in the keychain. */
import { createSignal, For, Show } from "solid-js";
import { notify } from "../core/notify";
import { pickFile, pickFolder } from "../core/os";
import { type Answer, type Asked, answer, type Plugin, refresh, saidOf } from "../core/plugins";
import { Check, Row } from "../kit/FormRow";
import { Select } from "../kit/Select";

const word = (v: Answer | undefined) => (Array.isArray(v) ? v.join(", ") : String(v ?? ""));

export function PluginAsks(props: { p: Plugin }) {
  const [form, setForm] = createSignal<Record<string, Answer>>({});
  const [busy, setBusy] = createSignal(false);
  const now = (a: Asked) => {
    const f = form();
    if (a.key in f) return f[a.key];
    return a.secret ? "" : (props.p.values?.[a.key] ?? a.usual);
  };
  const put = (a: Asked, v: Answer) => setForm({ ...form(), [a.key]: v });
  const has = (a: Asked) => !!props.p.secrets?.includes(a.key);
  const keep = async () => {
    setBusy(true);
    const values: Record<string, Answer> = {};
    for (const [key, v] of Object.entries(form())) {
      const a = props.p.asks?.find((x) => x.key === key);
      if (!a) continue;
      if (a.kind === "number") values[key] = word(v).trim() ? Number(word(v)) : null;
      else if (Array.isArray(a.usual))
        values[key] = word(v)
          .split(",")
          .map((x) => x.trim())
          .filter(Boolean);
      else values[key] = v;
    }
    try {
      const r = await answer(props.p.name, values);
      setForm({});
      await refresh();
      if (r.missed.length)
        notify({
          kind: "info",
          text: `Kept. Not added: ${r.missed.map((m) => `${m.what} (${m.why})`).join("; ")}`,
        });
    } catch (e) {
      notify({ kind: "error", text: saidOf(e) });
    }
    setBusy(false);
  };
  const field = (a: Asked) => {
    const label = `${a.title}${a.required ? " *" : ""}`;
    if (a.kind === "boolean")
      return (
        <Check
          label={a.title}
          hint={a.about}
          on={now(a) === true || now(a) === "true"}
          set={(on) => put(a, on)}
        />
      );
    return (
      <Row
        label={label}
        hint={[a.about, a.secret && "It lies in the keychain and is not shown again."]
          .filter(Boolean)
          .join(" ")}
      >
        <Show
          when={!a.options?.length}
          fallback={
            <Select
              label={a.title}
              value={word(now(a))}
              options={[
                { value: "", label: "Not set" },
                ...(a.options ?? []).map((o) => ({ value: o, label: o })),
              ]}
              onChange={(v) => put(a, v || null)}
            />
          }
        >
          <div class="skills-line">
            <input
              class="input grow"
              aria-label={a.title}
              type={a.secret ? "password" : "text"}
              inputmode={a.kind === "number" ? "decimal" : undefined}
              autocomplete="off"
              spellcheck={false}
              placeholder={a.secret && has(a) ? "Given; type to change it" : ""}
              value={word(now(a))}
              onInput={(e) => put(a, e.currentTarget.value)}
            />
            <Show when={a.kind === "directory" || a.kind === "file"}>
              <button
                type="button"
                class="btn sm"
                onClick={() =>
                  void (a.kind === "file" ? pickFile() : pickFolder()).then((v) => v && put(a, v))
                }
              >
                Choose…
              </button>
            </Show>
            <Show when={a.secret && has(a) && !(a.key in form())}>
              <button type="button" class="btn ghost sm" onClick={() => put(a, null)}>
                Take it back
              </button>
            </Show>
          </div>
        </Show>
      </Row>
    );
  };
  return (
    <Show when={props.p.asks?.length}>
      <form
        class="plugin-asks plugin-form"
        aria-label={`Values for ${props.p.title}`}
        onSubmit={(e) => {
          e.preventDefault();
          void keep();
        }}
      >
        <h4>What it asks for</h4>
        <Show when={props.p.needs?.length}>
          <p class="s-warn">Nothing of it counts before it has: {props.p.needs?.join(", ")}.</p>
        </Show>
        <For each={props.p.asks}>{field}</For>
        <Show when={Object.keys(form()).length}>
          <div class="skills-line">
            <button type="submit" class="btn primary sm" disabled={busy()}>
              Keep them
            </button>
            <button type="button" class="btn ghost sm" onClick={() => setForm({})}>
              Cancel
            </button>
          </div>
        </Show>
      </form>
    </Show>
  );
}
