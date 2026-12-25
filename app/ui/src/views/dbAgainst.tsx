/** What an entity and its table do not have in common, and the way to a migration for it. */
import { createMemo, createResource, createSignal, For, Show } from "solid-js";
import { type Conn, detailOf, details, infos, keyOf, many, tables } from "../core/db";
import { compare, createTable, type Difference, written } from "../core/dbDiff";
import { toQuery } from "../core/dbDraft";
import { type Entity, entityAt, type Field, tableOf } from "../core/dbEntity";
import { newMigration, setFor } from "../core/dbMigrate";
import { typed } from "../core/dbSql";
import { openPlace } from "../editor/springPlaces";
import { Icon } from "../kit/icons";

export function Against(props: { c: Conn; of: Entity; open: boolean }) {
  const c = () => props.c;
  const of = () => props.of;
  const [open, setOpen] = createSignal(props.open);
  /** The keys that its relations lead to: they say the type of its own columns. */
  const [keys] = createResource(of, async (e) => {
    const out = new Map<string, Field>();
    await Promise.all(
      e.fields
        .filter((f) => f.kind === "one" && f.to && f.column)
        .map(async (f) => {
          const to = await entityAt(f.to as NonNullable<Field["to"]>).catch(() => null);
          const k = to?.fields.find((x) => x.name === f.key);
          if (k) out.set(f.name, k);
        }),
    );
    return out;
  });
  // The project may have no migrations; then the statements go to the query pane.
  const [set] = createResource(of, (e) => setFor(e.place.root, e.place.path).catch(() => null));

  const found = createMemo((): { list: Difference[]; make: string[] } | null => {
    const k = keys();
    const all = tables()[c().id];
    if (!k || !all) return null;
    const key = (f: Field) => k.get(f.name);
    const info = infos()[c().id];
    const [quote, engine] = [info?.quote ?? '"', c().engine];
    const list: Difference[] = [];
    const make: string[] = [];
    let waits = false;
    of().tables.forEach((n, i) => {
      const t = tableOf(of(), all, info?.schema ?? null, i);
      const own = t?.schema ?? of().schema?.name;
      const lead = own && own !== info?.schema ? `${typed(own, quote, engine)}.` : "";
      const db = {
        engine,
        quote,
        name: lead + (t ? typed(t.name, quote, engine) : written(n, quote)),
      };
      if (!t) {
        const sql = createTable(of(), i, db, key);
        make.push(n.name);
        list.push({ field: null, mild: false, text: `There is no table ${n.name}`, sql });
        return;
      }
      if (/view/i.test(t.kind)) return;
      const d = details()[`${c().id}\n${keyOf(t)}`];
      if (d) list.push(...compare(of(), i, d, db, key));
      else {
        waits = true;
        void detailOf(c().id, t).catch(() => {});
      }
    });
    return waits ? null : { list, make };
  });
  const sql = () =>
    (found()?.list ?? [])
      .flatMap((d) => d.sql)
      .filter((s, i, all) => all.indexOf(s) === i)
      .join("\n");
  const changes = () => /^\s*[^\s-]/m.test(sql());
  const about = () => {
    const made = found()?.make[0];
    return made ? `create ${made}` : `change ${of().tables[0]?.name ?? of().name}`;
  };
  const worst = () => !found()?.list.every((d) => d.mild);

  return (
    <Show when={found()?.list.length || (props.open && found())}>
      <section class="db-against" aria-label={`${of().name} against its table`}>
        <div class="db-against-head">
          <button
            type="button"
            class="db-trouble-more"
            aria-expanded={open()}
            onClick={() => setOpen(!open())}
          >
            <Icon name="chevron" size={11} class={open() ? "" : "db-shut"} />
            <Show when={worst()}>
              <Icon name="warning" size={13} class="db-warn" />
            </Show>
            {found()?.list.length
              ? `${many(found()?.list.length ?? 0, "difference")} between ${of().name} and its table`
              : `${of().name} and its table say the same`}
          </button>
          <span class="grow" />
          <Show when={open() && changes()}>
            <Show when={set()}>
              {(s) => (
                <button
                  type="button"
                  class="btn sm"
                  title={`A new file in ${s().dir}. Nothing runs by it.`}
                  onClick={() => void newMigration(c(), s(), about(), sql())}
                >
                  Draft a migration…
                </button>
              )}
            </Show>
            <button type="button" class="btn ghost sm" onClick={() => toQuery(c(), sql())}>
              Open as a query
            </button>
          </Show>
        </div>
        <Show when={open() && found()?.list.length}>
          <ul class="db-against-list scroll">
            <For each={found()?.list}>
              {(d) => (
                <li>
                  <Icon name="warning" size={13} class={d.mild ? "" : "db-warn"} />
                  <Show when={d.field?.source} fallback={<span class="selectable">{d.text}</span>}>
                    <button
                      type="button"
                      class="link truncate"
                      title={`Go to ${d.field?.name} in the code`}
                      onClick={() =>
                        openPlace({
                          root: of().place.root,
                          path: d.field?.source ?? "",
                          line: d.field?.line ?? 0,
                          col: 0,
                        })
                      }
                    >
                      {d.text}
                    </button>
                  </Show>
                </li>
              )}
            </For>
          </ul>
        </Show>
      </section>
    </Show>
  );
}
