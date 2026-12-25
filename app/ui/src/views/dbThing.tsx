/** A routine, sequence, trigger or type: what it takes, what is known of it, its statement. */
import { createEffect, createSignal, For, on, Show } from "solid-js";
import { type Conn, infos, lookAt, looksOf, type Thing, thingKey } from "../core/db";
import { toQuery } from "../core/dbDraft";
import { callOf } from "../core/dbSql";
import { copyText } from "../editor/fileActions";
import { Icon } from "../kit/icons";
import { Trouble } from "./dbResult";
import { SqlBox } from "./sqlBox";

export function ThingView(props: { c: Conn; of: Thing; back: () => void }) {
  const [failed, setFailed] = createSignal<unknown>(null);
  const look = () => looksOf()[`${props.c.id}\n${thingKey(props.of)}`];
  const read = () => {
    setFailed(null);
    lookAt(props.c.id, props.of).catch(setFailed);
  };
  // Also when all was read anew.
  createEffect(on(look, (l) => !l && !failed() && read()));
  const call = () => callOf(props.of, props.c.engine, infos()[props.c.id]?.quote ?? '"', look());
  const empty = () => {
    const l = look();
    return !!l && !l.parameters?.length && !l.facts.length && !l.made;
  };
  return (
    <div class="db-page">
      <div class="hier-head">
        <button
          type="button"
          class="icon-btn db-back"
          aria-label="Back to the tree"
          title="Back to the tree"
          onClick={() => props.back()}
        >
          <Icon name="chevron" size={13} class="turn" />
        </button>
        <strong class="truncate db-title">{props.of.name}</strong>
        <span class="meta truncate">
          {[props.of.kind, props.of.schema ? `in ${props.of.schema}` : ""]
            .filter(Boolean)
            .join(" ")}
        </span>
        <span class="grow" />
        <Show when={call()}>
          <button type="button" class="btn sm" onClick={() => toQuery(props.c, call())}>
            {props.of.kind === "sequence" ? "Next value…" : "Call it…"}
          </button>
        </Show>
        <Show when={look()?.made}>
          {(m) => (
            <button
              type="button"
              class="btn ghost sm"
              onClick={() => void copyText(m(), "Statement copied")}
            >
              Copy
            </button>
          )}
        </Show>
      </div>
      <Show when={failed()}>
        <Trouble of={failed()} again={read} />
      </Show>
      <Show when={look()} fallback={<div class="view-empty">{failed() ? "" : "Reading…"}</div>}>
        {(l) => (
          <>
            <Show when={l().facts.length || l().parameters?.length || props.of.note}>
              <div class="scroll db-columns db-facts" classList={{ alone: !l().made }}>
                <Show when={l().parameters?.length}>
                  <table>
                    <thead>
                      <tr>
                        <th scope="col">{props.of.kind === "type" ? "Part" : "Parameter"}</th>
                        <th scope="col">Type</th>
                        <Show when={props.of.kind !== "type"}>
                          <th scope="col">Way</th>
                          <th scope="col">Default</th>
                        </Show>
                      </tr>
                    </thead>
                    <tbody>
                      <For each={l().parameters}>
                        {(p, i) => (
                          <tr>
                            <td class="mono selectable">{p.name || `$${i() + 1}`}</td>
                            <td class="mono selectable">{p.type}</td>
                            <Show when={props.of.kind !== "type"}>
                              <td class="quiet">{p.way}</td>
                              <td class="mono selectable">{p.default}</td>
                            </Show>
                          </tr>
                        )}
                      </For>
                    </tbody>
                  </table>
                </Show>
                <Show when={l().facts.length}>
                  <dl class="db-fact-list">
                    <For each={l().facts}>
                      {([name, value]) => (
                        <div>
                          <dt>{name}</dt>
                          <dd class="selectable">{value}</dd>
                        </div>
                      )}
                    </For>
                  </dl>
                </Show>
                <Show when={!l().facts.length && !l().parameters?.length && !l().made}>
                  <p class="db-said selectable">{props.of.note}</p>
                </Show>
              </div>
            </Show>
            <Show when={l().made}>
              {(m) => <SqlBox label={`Statement of ${props.of.name}`} value={m()} />}
            </Show>
            <Show when={empty() && !props.of.note}>
              <div class="view-empty">The database says nothing more about it.</div>
            </Show>
          </>
        )}
      </Show>
    </div>
  );
}
