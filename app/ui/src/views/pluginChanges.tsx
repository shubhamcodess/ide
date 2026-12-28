/** What an update of a plugin changes, before one says yes to it. */
import { For, Show } from "solid-js";
import { type How, type Plugin, partsChanged } from "../core/plugins";
import { call } from "../core/rpc";
import { diffLines } from "../editor/lineDiff";
import { loaded } from "../kit/loaded";

const WORD: Record<How, string> = { new: "New", changed: "Changed", gone: "Gone" };
const COLOR: Record<How, string> = { new: "n-add", changed: "s-warn", gone: "n-del" };

export function PluginChanges(props: { p: Plugin }) {
  const c = () => props.p.changes;
  const of = (how: string) => (c()?.files ?? []).filter((f) => f.how === how).length;
  const files = () =>
    [
      [of("new"), "new"],
      [of("changed"), "changed"],
      [of("gone"), "gone"],
    ]
      .filter(([n]) => n)
      .map(([n, w]) => `${n} ${w}`)
      .join(", ");
  return (
    <Show when={c()}>
      {(ch) => (
        <section class="plugin-changes" aria-label="What changes">
          <h4>
            What changes
            <Show when={ch().version !== props.p.version}>
              <span class="meta">
                {" "}
                {ch().version || "no version"} to {props.p.version || "no version"}
              </span>
            </Show>
          </h4>
          <ul>
            <For
              each={partsChanged(props.p)}
              fallback={<li class="meta">None of its parts, only files beside them.</li>}
            >
              {(x) => (
                <li>
                  <span class={COLOR[x.how]}>{WORD[x.how]}</span>
                  <span class="meta">{x.kind}</span>
                  <span class="selectable">{x.name}</span>
                </li>
              )}
            </For>
          </ul>
          <p class="meta">
            Files: {files()}. Those that changed show their old and new lines below.
          </p>
        </section>
      )}
    </Show>
  );
}

interface Seen {
  lines: { mark: "+" | "-" | " " | "…"; text: string }[];
}
const ROOM = 3;

/** The old and the new lines, with a few around them. */
export function between(was: string, now: string): Seen["lines"] {
  const split = (t: string) => (t ? t.replace(/\r?\n$/, "").split(/\r?\n/) : []);
  const [a, b] = [split(was), split(now)];
  const out: Seen["lines"] = [];
  let at = 0;
  const same = (from: number, to: number) => {
    for (const text of b.slice(from, to)) out.push({ mark: " ", text });
  };
  for (const e of diffLines(a, b)) {
    const [from, to] = e.b;
    if (from - at > 2 * ROOM) {
      if (at > 0) same(at, at + ROOM);
      out.push({ mark: "…", text: "" });
      same(from - ROOM, from);
    } else same(at, from);
    for (const text of a.slice(e.a[0], e.a[1])) out.push({ mark: "-", text });
    for (const text of b.slice(from, to)) out.push({ mark: "+", text });
    at = to;
  }
  if (out.length) {
    same(at, Math.min(b.length, at + ROOM));
    if (b.length > at + ROOM) out.push({ mark: "…", text: "" });
  }
  return out;
}

/** A file that is another than the one that is there. */
export function FileChange(props: { p: Plugin; file: string }) {
  const how = () => props.p.changes?.files.find((f) => f.file === props.file)?.how;
  const read = (dir: string | undefined) =>
    call<{ text: string }>("ai.plugins.read", { dir, file: props.file }).then((r) => r.text);
  const lines = loaded(
    () => `${props.p.sum}\n${props.file}`,
    () =>
      how() === "changed"
        ? Promise.all([read(props.p.changes?.dir), read(props.p.dir)]).then(
            ([was, now]) => between(was, now),
            () => [],
          )
        : Promise.resolve([]),
  );
  return (
    <Show when={lines()?.length}>
      <pre class="mcp-log selectable plugin-diff">
        <For each={lines()}>
          {(l) => (
            <div classList={{ "n-add": l.mark === "+", "n-del": l.mark === "-" }}>
              {l.mark} {l.text}
            </div>
          )}
        </For>
      </pre>
    </Show>
  );
}
