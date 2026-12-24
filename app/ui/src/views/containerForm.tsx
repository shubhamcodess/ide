/** A container kept as a setting: a database, a cache or a broker that groups start. */
import { createSignal, type JSX, Show } from "solid-js";
import { createStore } from "solid-js/store";
import { call } from "../core/rpc";
import { message } from "../core/running";
import {
  type Form,
  formFrom,
  formOf,
  type Spec,
  specOf,
  TEMPLATES,
} from "../editor/savedContainer";
import { Select } from "../kit/Select";
import { EnvEditor } from "./envEditor";

const Row = (p: { label: string; hint?: string; children: JSX.Element }) => (
  <div class="signin-row">
    <span class="fg2 signin-label">{p.label}</span>
    <div class="grow">
      {p.children}
      <Show when={p.hint}>
        <p class="meta">{p.hint}</p>
      </Show>
    </div>
  </div>
);

export function ContainerForm(props: {
  /** The one that is changed; nothing for a new one. */
  spec?: Spec;
  taken: string[];
  done: (saved?: { name: string; before: string }) => void;
}) {
  const taken = (name: string) => props.taken.includes(name);
  const [kind, setKind] = createSignal("postgres");
  const [form, setForm] = createStore<Form>(
    props.spec ? formFrom(props.spec) : formOf(TEMPLATES[0], taken),
  );
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const choose = (id: string) => {
    setKind(id);
    setError("");
    setForm(
      formOf(
        TEMPLATES.find((t) => t.id === id),
        taken,
      ),
    );
  };
  const save = async () => {
    const made = specOf(form);
    if (typeof made === "string") return setError(made);
    const { name } = made.spec;
    if (name !== form.before && taken(name))
      return setError(`There is a container named ${name} already.`);
    setBusy(true);
    try {
      for (const [key, value] of made.secrets) await call("containers.secret.set", { key, value });
      await call("containers.profile.save", { profile: made.spec });
      if (form.before && form.before !== name)
        await call("containers.profile.remove", { name: form.before });
      props.done({ name, before: form.before });
    } catch (e) {
      setError(message(e));
      setBusy(false);
    }
  };
  const Text = (p: {
    label: string;
    key: "name" | "image" | "ports" | "data" | "memory";
    hint?: string;
  }) => (
    <Row label={p.label} hint={p.hint}>
      <input
        class="input mono"
        value={form[p.key]}
        aria-label={p.label}
        spellcheck={false}
        onInput={(e) => setForm(p.key, e.currentTarget.value)}
      />
    </Row>
  );
  return (
    <form
      class="run-form"
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <div class="scroll org-form">
        <h3>{props.spec ? props.spec.name : "New container"}</h3>
        <Show when={!props.spec}>
          <Row label="What">
            <Select
              label="What"
              value={kind()}
              options={[
                ...TEMPLATES.map((t) => ({ value: t.id, label: t.label, meta: t.image })),
                { value: "", label: "Another image" },
              ]}
              onChange={choose}
            />
          </Row>
        </Show>
        <Text label="Name" key="name" />
        <Text
          label="Image"
          key="image"
          hint="It is downloaded with the first start, when it is not here yet."
        />
        <Text
          label="Ports"
          key="ports"
          hint="5433:5432 opens its port 5432 as 5433 on this computer."
        />
        <Text
          label="Data"
          key="data"
          hint="What it keeps in this folder is still there after it was made again. Empty: nothing is kept."
        />
        <Text label="Memory, MB" key="memory" />
        <h3>Variables</h3>
        <EnvEditor
          vars={form.vars}
          root=""
          files={[]}
          secrets
          set={(vars) => setForm("vars", vars)}
          change={(at, c) => setForm("vars", at, c)}
        />
        <p class="meta">Passwords go to the keychain and are not shown again.</p>
      </div>
      <Show when={error()}>
        <p class="group-bad" role="alert">
          {error()}
        </p>
      </Show>
      <footer class="run-form-end">
        <button type="submit" class="btn primary" disabled={busy()}>
          {props.spec ? "Save" : "Save and add"}
        </button>
        <button type="button" class="btn" disabled={busy()} onClick={() => props.done()}>
          Cancel
        </button>
      </footer>
    </form>
  );
}
