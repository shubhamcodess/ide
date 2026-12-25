/** Which migrations of the project have run in this database, and which wait. */
import { createResource, For, Show } from "solid-js";
import { type Conn, many } from "../core/db";
import {
  history,
  historyOf,
  type MigrationSet,
  newMigration,
  SAYS,
  type Step,
  setsOf,
  steps,
} from "../core/dbMigrate";
import { goTo } from "../editor/goto";
import { Icon } from "../kit/icons";
import { Trouble } from "./dbResult";

export function Migrations(props: { c: Conn }) {
  const [sets, { refetch }] = createResource(() => setsOf(props.c));
  return (
    <div class="db-columns scroll">
      <Show when={sets.error}>
        <Trouble of={sets.error} again={() => void refetch()} />
      </Show>
      <Show
        when={!sets.error && sets()}
        fallback={
          <Show when={!sets.error}>{<div class="view-empty">Reading the migrations…</div>}</Show>
        }
      >
        <For
          each={sets()}
          fallback={
            <div class="view-empty db-none">
              <p>No migrations for {props.c.name} are in the open folders.</p>
              <p class="meta">
                Flyway's are looked for in <span class="mono">db/migration</span>, Liquibase's in{" "}
                <span class="mono">db/changelog</span>, or where the settings say.
              </p>
            </div>
          }
        >
          {(s) => <One c={props.c} set={s} reload={() => void refetch()} />}
        </For>
      </Show>
    </div>
  );
}

function One(props: { c: Conn; set: MigrationSet; reload: () => void }) {
  const s = () => props.set;
  const [rows] = createResource(() => history(props.c, s()));
  const list = (): Step[] => (rows.error ? [] : steps(s(), rows() ?? null));
  const count = (state: Step["state"]) => list().filter((x) => x.state === state).length;
  const sum = () => {
    if (rows.loading) return "Reading…";
    if (!historyOf(props.c, s())) return `none has run here: there is no table ${s().table}`;
    return [
      `${count("ran") + count("gone") + count("changed")} ran`,
      ...(["waits", "failed", "changed", "late"] as const).flatMap((k) =>
        count(k) ? [`${count(k)} ${k === "waits" && count(k) > 1 ? "wait" : SAYS[k][0]}`] : [],
      ),
    ].join(", ");
  };
  const flyway = () => s().tool === "flyway";
  return (
    <>
      <div class="hier-head db-migrate-head">
        <strong>{flyway() ? "Flyway" : "Liquibase"}</strong>
        <span class="meta truncate" title={s().dir}>
          {[s().module, sum()].filter(Boolean).join(", ")}
        </span>
        <span class="grow" />
        <button
          type="button"
          class="btn ghost sm"
          onClick={() => void newMigration(props.c, s(), "change", "")}
        >
          New migration…
        </button>
        <button
          type="button"
          class="icon-btn"
          title="Read again"
          aria-label="Read again"
          onClick={() => props.reload()}
        >
          <Icon name="reload" size={14} />
        </button>
      </div>
      <Show when={rows.error}>
        <Trouble of={rows.error} />
      </Show>
      <Show
        when={list().length}
        fallback={<p class="meta db-said">{rows.loading ? "" : "There are no files yet."}</p>}
      >
        <table aria-label={`Migrations of ${flyway() ? "Flyway" : "Liquibase"}`}>
          <thead>
            <tr>
              <th>{flyway() ? "Version" : "Changeset"}</th>
              <th>{flyway() ? "What" : "By"}</th>
              <th>State</th>
              <th>Ran at</th>
              <th>File</th>
            </tr>
          </thead>
          <tbody>
            <For each={list()}>
              {(x) => (
                <tr>
                  <td class="mono">{x.version || <span class="quiet">each time</span>}</td>
                  <td>{x.name}</td>
                  <td
                    title={SAYS[x.state][1]}
                    classList={{
                      quiet: x.state === "ran" || x.state === "before",
                      "db-bad": x.state === "failed" || x.state === "changed" || x.state === "late",
                    }}
                  >
                    {SAYS[x.state][0]}
                  </td>
                  <td class="quiet">
                    {x.at ? x.at.replace("T", " ").slice(0, 16) : ""}
                    {x.ms !== null && x.ms >= 1000
                      ? `, ${many(Math.round(x.ms / 1000), "second")}`
                      : ""}
                  </td>
                  <td>
                    <Show when={x.file}>
                      {(f) => (
                        <button
                          type="button"
                          class="link"
                          title={f().path}
                          onClick={() => goTo(s().root, f().path, f().line + 1)}
                        >
                          {f().path.replace(/^.*\//, "")}
                        </button>
                      )}
                    </Show>
                  </td>
                </tr>
              )}
            </For>
          </tbody>
        </table>
      </Show>
      <Show when={list().find((x) => SAYS[x.state][1] && /failed|changed|late/.test(x.state))}>
        {(x) => <p class="meta db-said">{`${SAYS[x().state][1]}.`}</p>}
      </Show>
    </>
  );
}
