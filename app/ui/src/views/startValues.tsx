/** Every variable and property an application starts with, and where each is set. */
import { createMemo, createSignal, For, Show } from "solid-js";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { alive, type Config, groups, message, openGroups, runningOf, start } from "../core/running";
import { placeOf, type Row, rowsOf, type StartValues, type Value } from "../core/startValues";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";

const NOW = "now";
const ALONE = "alone";

export function StartValuesOf(props: {
  config: Config;
  /** Seen as a start of this group. */
  group?: string;
  /** Changes when something was saved. */
  version: number;
  editSetting: () => void;
  editFolder: (folder: string) => void;
}) {
  const [find, setFind] = createSignal("");
  const [picked, setPicked] = createSignal<string | null>(
    props.group ? `group:${props.group}` : null,
  );
  const live = () => alive(runningOf(props.config));
  const mine = createMemo(() =>
    groups()
      .filter((g) => g.runs.some((r) => r.run === props.config.run))
      .map((g) => g.name),
  );
  const as = () => {
    const p = picked();
    if (p === null || (p === NOW && !live())) return live() ? NOW : ALONE;
    return p;
  };
  const [all] = createRead(
    () =>
      [props.config.run, as(), props.version, runningOf(props.config)?.pid ?? "", live()].join(
        "\n",
      ),
    async (key) => {
      const [run, how = ""] = key.split("\n");
      const group = how.startsWith("group:")
        ? { group: how.slice(6) }
        : // Alone, though it runs for a group now.
          how === ALONE && live()
          ? { group: "" }
          : {};
      try {
        return { values: await call<StartValues>("run.env", { run, ...group }) };
      } catch (e) {
        return { error: message(e) };
      }
    },
  );
  const values = () => all()?.values;
  const spring = () => props.config.kind === "spring_boot";
  const open = (v: Value) => {
    if (v.layer === "folder") props.editFolder(v.from ?? "");
    else if (v.layer === "group") openGroups(`group:${v.from}`);
    else props.editSetting();
  };
  const Place = (p: { of: Value }) => (
    <Show
      when={!["managed", "instance", "workspace"].includes(p.of.layer)}
      fallback={<span class="sv-place truncate">{placeOf(p.of)}</span>}
    >
      <button
        type="button"
        class="sv-place truncate"
        title={p.of.layer === "folder" ? p.of.from : "Change it there"}
        onClick={() => open(p.of)}
      >
        {placeOf(p.of)}
      </button>
    </Show>
  );
  const Said = (p: { of: Value }) => (
    <Show
      when={p.of.secret}
      fallback={
        <span class="mono sv-said selectable">
          {p.of.layer === "managed" && p.of.value === "auto"
            ? "any free port"
            : p.of.value || <span class="meta">empty</span>}
        </span>
      }
    >
      <span class="sv-said" classList={{ bad: p.of.missing, meta: !p.of.missing }}>
        <Icon name="key" size={12} />{" "}
        {p.of.missing ? "Not in the keychain: set its value" : "In the keychain"}
      </span>
    </Show>
  );
  const One = (p: { row: Row }) => (
    <div class="sv-one">
      <div class="sv-row">
        <span class="mono sv-name selectable">{p.row.name}</span>
        <Said of={p.row} />
        <Place of={p.row} />
      </div>
      <Show when={p.row.changed}>
        <p class="meta sv-note">It runs with another value</p>
      </Show>
      <Show when={p.row.beaten}>
        <p class="meta sv-note">
          Spring takes the property <span class="mono">{p.row.beaten}</span> instead
        </p>
      </Show>
      <For each={p.row.was}>
        {(v) => (
          <div class="sv-row sv-was">
            <span class="sv-name meta">instead of</span>
            <Said of={v} />
            <Place of={v} />
          </div>
        )}
      </For>
    </div>
  );
  const Part = (p: { title: string; kind: "env" | "props" }) => {
    const rows = createMemo(() => {
      const v = values();
      return v ? rowsOf(v, p.kind, spring(), find()) : [];
    });
    return (
      <>
        <h3>
          {p.title} <span class="meta num">{rows().length}</span>
        </h3>
        <For
          each={rows()}
          fallback={<p class="meta sv-none">{find() ? "Nothing fits." : "None."}</p>}
        >
          {(row) => <One row={row} />}
        </For>
      </>
    );
  };
  return (
    <div class="start-values">
      <div class="sv-tools">
        <input
          class="input grow"
          type="search"
          placeholder="Find a name, a value or where it is set"
          aria-label="Find a value"
          value={find()}
          onInput={(e) => setFind(e.currentTarget.value)}
        />
        <Show when={live() || mine().length}>
          <Select
            label="Seen as"
            value={as()}
            options={[
              ...(live() ? [{ value: NOW, label: "As it runs now" }] : []),
              { value: ALONE, label: "Started alone" },
              ...mine().map((g) => ({ value: `group:${g}`, label: `Started with ${g}` })),
            ]}
            onChange={setPicked}
          />
        </Show>
      </div>
      <Show when={all()?.error}>
        <pre class="run-failure selectable">{all()?.error}</pre>
      </Show>
      <Show when={values()?.running?.changed.length}>
        <div class="sv-stale" role="status">
          <span class="grow">
            {values()?.running?.changed.length === 1
              ? "One value is"
              : `${values()?.running?.changed.length} values are`}{" "}
            not what it was started with.
          </span>
          <button type="button" class="btn sm" onClick={() => void start(props.config)}>
            Run again
          </button>
        </div>
      </Show>
      <Show when={values()}>
        <Part title="Environment" kind="env" />
        <Part title="Properties" kind="props" />
      </Show>
    </div>
  );
}
