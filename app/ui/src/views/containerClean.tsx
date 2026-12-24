/** What the engine keeps that nothing uses, to be ticked and taken away. */
import { createEffect, createMemo, createSignal, For, Show } from "solid-js";
import { type Container, lives, sayState } from "../core/boxes";
import { askConfirm } from "../core/confirm";
import { notify } from "../core/notify";
import { settle } from "../core/read";
import { call } from "../core/rpc";
import { message } from "../core/running";
import { bytes } from "../core/units";

export interface Image {
  id: string;
  short: string;
  tags: string[];
  size_bytes: number;
  used_by?: string[] | null;
}
export interface Kept {
  name: string;
  driver: string;
  created?: string | null;
  project?: string | null;
  built_in?: boolean;
  used_by?: string[] | null;
}
export interface Stock {
  images: Image[];
  volumes: Kept[];
  networks: Kept[];
  build_cache_bytes?: number | null;
}
interface Waste {
  id: string;
  name: string;
  note: string;
  size?: number;
  command: string;
  params: object;
}
/** Everything nothing uses, a tick each: what goes is seen before it goes. */
export function CleanUp(props: {
  stock: Stock;
  boxes: Container[];
  done: (removed: boolean) => Promise<void>;
}) {
  const kinds = createMemo<{ title: string; of: Waste[] }[]>((was) => {
    const unused = props.stock.images.filter((i) => !i.used_by?.length);
    const image = (i: Image): Waste => ({
      id: i.id,
      name: i.tags.join(", ") || `no name (${i.short})`,
      note: bytes(i.size_bytes),
      size: i.size_bytes,
      command: "containers.image.remove",
      params: { image: i.id, force: i.tags.length > 1 },
    });
    return settle(
      was,
      [
        {
          title: "Stopped containers",
          of: props.boxes
            .filter((c) => !lives(c))
            .map((c) => ({
              id: c.id,
              name: c.container,
              note: sayState(c).text,
              command: "containers.remove",
              params: { container: c.container },
            })),
        },
        {
          title: "Images without a name, left over from builds",
          of: unused.filter((i) => !i.tags.length).map(image),
        },
        {
          title: "Images no container uses",
          of: unused.filter((i) => i.tags.length).map(image),
        },
        {
          title: "Networks no container uses",
          of: props.stock.networks
            .filter((n) => !n.built_in && !n.used_by?.length)
            .map((n) => ({
              id: `network ${n.name}`,
              name: n.name,
              note: n.project ?? "",
              command: "containers.network.remove",
              params: { name: n.name },
            })),
        },
        {
          title: "What builds keep to be faster",
          of: props.stock.build_cache_bytes
            ? [
                {
                  id: "cache",
                  name: "Build cache",
                  note: bytes(props.stock.build_cache_bytes),
                  size: props.stock.build_cache_bytes,
                  command: "containers.cache.clear",
                  params: {},
                },
              ]
            : [],
        },
      ].filter((k) => k.of.length),
    );
  });
  const [ticked, setTicked] = createSignal<ReadonlySet<string>>(new Set());
  const [gone, setGone] = createSignal<number | null>(null);
  const picked = () => kinds().flatMap((k) => k.of.filter((w) => ticked().has(w.id)));
  const size = () => picked().reduce((n, w) => n + (w.size ?? 0), 0);
  const tick = (ids: string[], on: boolean) =>
    setTicked((s) => {
      const next = new Set(s);
      for (const id of ids) on ? next.add(id) : next.delete(id);
      return next;
    });
  const things = (n: number) => `${n} ${n === 1 ? "thing" : "things"}`;
  const go = async () => {
    const all = picked();
    if (
      !(await askConfirm({
        title: `Remove ${things(all.length)}?`,
        body: `${all
          .slice(0, 8)
          .map((w) => w.name)
          .join(", ")}${all.length > 8 ? ` and ${all.length - 8} more` : ""}`,
        action: "Remove",
      }))
    )
      return;
    const failed: string[] = [];
    // Containers first: what they hold can only go after them.
    for (const [i, w] of all.entries()) {
      setGone(i);
      await call(w.command, w.params, 300_000).catch((e) =>
        failed.push(`${w.name}: ${message(e)}`),
      );
    }
    setGone(null);
    setTicked(new Set<string>());
    notify(
      failed.length
        ? { kind: "error", text: `${failed.length} of ${all.length} stayed. ${failed[0]}` }
        : { kind: "success", text: `${things(all.length)} removed.` },
    );
    await props.done(!failed.length);
  };
  return (
    <Show
      when={kinds().length}
      fallback={<div class="view-empty">There is nothing to clean up.</div>}
    >
      <div class="box-clean">
        <For each={kinds()}>
          {(k) => {
            const on = () => k.of.filter((w) => ticked().has(w.id)).length;
            return (
              <>
                <label class="box-kind">
                  <input
                    type="checkbox"
                    checked={on() === k.of.length}
                    ref={(el) =>
                      createEffect(() => {
                        el.indeterminate = on() > 0 && on() < k.of.length;
                      })
                    }
                    onChange={(e) =>
                      tick(
                        k.of.map((w) => w.id),
                        e.currentTarget.checked,
                      )
                    }
                  />
                  <span class="grow">{k.title}</span>
                  <span class="meta num">
                    {k.of.some((w) => w.size)
                      ? `up to ${bytes(k.of.reduce((n, w) => n + (w.size ?? 0), 0))}`
                      : k.of.length}
                  </span>
                </label>
                <For each={k.of}>
                  {(w) => (
                    <label class="box-waste">
                      <input
                        type="checkbox"
                        checked={ticked().has(w.id)}
                        onChange={(e) => tick([w.id], e.currentTarget.checked)}
                      />
                      <span class="truncate grow" title={w.name}>
                        {w.name}
                      </span>
                      <span class="meta num">{w.note}</span>
                    </label>
                  )}
                </For>
              </>
            );
          }}
        </For>
      </div>
      <div class="box-foot">
        <button
          type="button"
          class="btn primary"
          disabled={!picked().length || gone() !== null}
          onClick={() => void go()}
        >
          {gone() !== null
            ? `Removing ${(gone() ?? 0) + 1} of ${picked().length}…`
            : `Remove${picked().length ? ` ${things(picked().length)}` : ""}…`}
        </button>
        <span class="meta">
          {size() ? `Frees up to ${bytes(size())}; images share parts. ` : ""}Volumes are never
          listed here: they hold data.
        </span>
      </div>
    </Show>
  );
}
