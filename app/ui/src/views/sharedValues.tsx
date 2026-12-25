/** Variables and properties that several run settings share: of a folder, or of a group. */
import { createEffect, createSignal, on, Show } from "solid-js";
import { createStore } from "solid-js/store";
import { message } from "../core/running";
import { type Shared, saveShared, sharedOf, varsOf } from "../core/startValues";
import type { Var } from "../editor/envText";
import { EnvEditor } from "./envEditor";

export function SharedValues(props: {
  scope: Shared["scope"];
  name: string;
  /** Files with variables in this folder can be read. */
  root?: string;
  files?: string[];
  dirty?: (is: boolean) => void;
  saved?: () => void;
}) {
  const [at, setAt] = createStore<{ env: Var[]; props: Var[] }>({ env: [], props: [] });
  const [ready, setReady] = createSignal(false);
  const [dirty, setDirtyHere] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const setDirty = (is: boolean) => {
    setDirtyHere(is);
    props.dirty?.(is);
  };
  const read = async () => {
    const name = props.name;
    try {
      const l = await sharedOf(props.scope, name);
      if (name !== props.name) return;
      setAt({ env: varsOf(l.env, l.secret_env), props: varsOf(l.props, l.secret_props) });
      setDirty(false);
      setError("");
      setReady(true);
    } catch (e) {
      setError(message(e));
    }
  };
  createEffect(
    on([() => props.scope, () => props.name], () => {
      setReady(false);
      void read();
    }),
  );
  const save = async () => {
    setBusy(true);
    try {
      await saveShared(props, at.env, at.props);
      await read();
      props.saved?.();
    } catch (e) {
      setError(message(e));
    } finally {
      setBusy(false);
    }
  };
  const Part = (p: { of: "env" | "props" }) => (
    <EnvEditor
      vars={at[p.of]}
      noun={p.of === "env" ? "variables" : "properties"}
      root={props.root ?? ""}
      files={p.of === "env" ? (props.files ?? []) : []}
      secrets
      set={(v) => {
        setAt(p.of, v);
        setDirty(true);
      }}
      change={(i, change) => {
        setAt(p.of, i, change);
        setDirty(true);
      }}
    />
  );
  return (
    <div class="shared-values">
      <Show when={ready()}>
        <Part of="env" />
        <Part of="props" />
      </Show>
      <Show when={error()}>
        <pre class="run-failure selectable">{error()}</pre>
      </Show>
      <Show when={dirty()}>
        <div class="shared-end">
          <button type="button" class="btn primary" disabled={busy()} onClick={() => void save()}>
            Save
          </button>
          <button type="button" class="btn" disabled={busy()} onClick={() => void read()}>
            Discard
          </button>
          <span class="meta">What runs gets them with its next start.</span>
        </div>
      </Show>
    </div>
  );
}
