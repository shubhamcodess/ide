/** The shape of a Streams application as a drawing, and where topics stand in the code. */
import { createEffect, createMemo, createSignal, For, on, onMount, Show } from "solid-js";
import { count, current, many, message, openTopic, place, plainly } from "../core/kafka";
import {
  findLinks,
  links,
  linksError,
  looking,
  type Row,
  rowsOf,
  type Site,
  showSite,
} from "../core/kafkaLinks";
import { openContextMenu } from "../core/menu";
import { lastPart } from "../core/places";
import { call } from "../core/rpc";
import { alive, refreshRuns, runs } from "../core/running";
import { cut, draw, type Topology } from "../core/topology";
import { copyText } from "../editor/fileActions";
import { CodeBox } from "../kit/CodeBox";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { revealRow, VirtualList } from "../kit/VirtualList";
import { Trouble } from "./kafka";

type From = "run" | "url" | "text";
interface Read {
  topology: Topology;
  mermaid: string;
}
// It is kept while one looks at something else in the window.
const [from, setFrom] = createSignal<From>("run");
const [run, setRun] = createSignal("");
const [url, setUrl] = createSignal("");
const [text, setText] = createSignal("");
const [shown, setShown] = createSignal<Read | null>(null);
const [zoom, setZoom] = createSignal(1);

export function Streams() {
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  let pane: HTMLDivElement | undefined;
  onMount(() => void refreshRuns().catch(() => undefined));
  const living = () => runs().filter((r) => alive(r) || r.exit !== undefined);
  const which = () => living().find((r) => r.run === run())?.run ?? living()[0]?.run ?? "";
  const drawing = createMemo(() => {
    const s = shown();
    return s ? draw(s.topology) : null;
  });
  const showAll = () => {
    const d = drawing();
    if (!d || !pane) return;
    const z = Math.min((pane.clientWidth - 2) / d.width, (pane.clientHeight - 2) / d.height, 1);
    setZoom(Math.max(0.2, Math.floor(z * 100) / 100));
  };
  const read = async () => {
    setError("");
    const params =
      from() === "run"
        ? { run: which() }
        : from() === "url"
          ? { url: url().trim() }
          : { text: text() };
    if (!Object.values(params)[0])
      return setError(
        from() === "run"
          ? "No service runs. Start one, or paste the description."
          : from() === "url"
            ? "Type the address where the service gives its description."
            : "Paste what topology.describe() prints.",
      );
    setBusy(true);
    try {
      setShown(await call<Read>("kafka.topology", params, 30_000));
      // At first all of it, but never so small that nothing can be read.
      queueMicrotask(() => {
        showAll();
        if (zoom() < 0.6) setZoom(0.6);
      });
    } catch (e) {
      setShown(null);
      setError(message(e));
    } finally {
      setBusy(false);
    }
  };
  const step = (by: number) =>
    setZoom(Math.round(Math.max(0.2, Math.min(2, zoom() * by)) * 100) / 100);
  return (
    <>
      <form
        class="hier-head kafka-ask-line"
        onSubmit={(e) => {
          e.preventDefault();
          void read();
        }}
      >
        <Select
          label="Where the description comes from"
          value={from()}
          options={[
            { value: "run", label: "Output of a service" },
            { value: "url", label: "An address" },
            { value: "text", label: "Pasted text" },
          ]}
          onChange={(v) => {
            setFrom(v as From);
            setError("");
            if (v === "text") setShown(null);
          }}
        />
        <Show when={from() === "run"}>
          <Select
            label="Service"
            value={which()}
            options={
              living().length
                ? living().map((r) => ({ value: r.run, label: r.name }))
                : [{ value: "", label: "Nothing runs" }]
            }
            onChange={setRun}
          />
        </Show>
        <Show when={from() === "url"}>
          <input
            class="input mono grow"
            aria-label="Address of the description"
            placeholder="http://localhost:8080/topology"
            spellcheck={false}
            value={url()}
            onInput={(e) => setUrl(e.currentTarget.value)}
          />
        </Show>
        <button type="submit" class={`btn ${shown() ? "" : "primary"}`} disabled={busy()}>
          {busy() ? "Drawing…" : "Draw"}
        </button>
        <span class="grow" />
        <Show when={drawing()}>
          <button
            type="button"
            class="icon-btn"
            title="Smaller"
            aria-label="Smaller"
            onClick={() => step(1 / 1.25)}
          >
            <Icon name="minimize" size={14} />
          </button>
          <button
            type="button"
            class="find-toggle num"
            title="All of it"
            aria-label={`${Math.round(zoom() * 100)} percent, show all of it`}
            onClick={showAll}
          >
            {`${Math.round(zoom() * 100)}%`}
          </button>
          <button
            type="button"
            class="icon-btn"
            title="Larger"
            aria-label="Larger"
            onClick={() => step(1.25)}
          >
            <Icon name="plus" size={14} />
          </button>
          <button
            type="button"
            class="btn ghost sm"
            onClick={() => void copyText(shown()?.mermaid ?? "", "Copied as Mermaid")}
          >
            Copy as Mermaid
          </button>
        </Show>
      </form>
      <Show when={error()}>
        <Trouble of={error()} />
      </Show>
      <Show
        when={drawing()}
        fallback={
          from() === "text" ? (
            <CodeBox
              label="Description of the topology"
              kind="text"
              value={text()}
              onInput={setText}
            />
          ) : (
            <Show when={!error() || /has not logged/.test(error())}>
              <div class="view-empty">
                <p>
                  A Streams application is drawn from its own description. It is found in the output
                  when the service prints it once at the start, in Java or Kotlin:
                </p>
                <p class="mono selectable">System.out.println(topology.describe())</p>
              </div>
            </Show>
          )
        }
      >
        {(d) => (
          <div class="kafka-draw" ref={pane}>
            {/* biome-ignore lint/a11y/useSemanticElements: a drawing has no other element for a group */}
            <svg
              role="group"
              aria-label={`Topology with ${many(d().boxes.length, "part")}`}
              width={d().width * zoom()}
              height={d().height * zoom()}
              viewBox={`0 0 ${d().width} ${d().height}`}
            >
              <defs>
                <marker
                  id="kafka-arrow"
                  viewBox="0 0 8 8"
                  refX="8"
                  refY="4"
                  markerWidth="7"
                  markerHeight="7"
                  orient="auto"
                >
                  <path d="M0 0L8 4L0 8z" />
                </marker>
              </defs>
              <For each={d().lines}>
                {(l) => (
                  <path
                    class="kafka-edge"
                    classList={{ back: l.back }}
                    d={l.d}
                    marker-end="url(#kafka-arrow)"
                  />
                )}
              </For>
              <For each={d().boxes}>
                {(b) => {
                  const opens = () => b.kind === "topic" && !b.pattern && !!current();
                  return (
                    // biome-ignore lint/a11y/noStaticElementInteractions: a button when it opens a topic
                    <g
                      class={`kafka-box ${b.kind}`}
                      classList={{ opens: opens() }}
                      transform={`translate(${b.x} ${b.y})`}
                      role={opens() ? "button" : undefined}
                      tabindex={opens() ? 0 : undefined}
                      aria-label={opens() ? `Topic ${b.label}` : undefined}
                      onClick={() => opens() && openTopic(b.label)}
                      onKeyDown={(e) => {
                        if (!opens() || (e.key !== "Enter" && e.key !== " ")) return;
                        e.preventDefault();
                        openTopic(b.label);
                      }}
                    >
                      <title>
                        {b.kind === "topic"
                          ? `Topic ${b.label}`
                          : `${b.id}\nPart ${b.sub} of the application${
                              b.stores.length ? `\nKeeps ${b.stores.join(", ")}` : ""
                            }`}
                      </title>
                      <rect width={b.w} height={b.h} />
                      <text x="10" y="16">
                        {cut(b.label)}
                      </text>
                      <For each={b.stores}>
                        {(s, i) => (
                          <text class="store" x="10" y={32 + i() * 15}>
                            {cut(s)}
                          </text>
                        )}
                      </For>
                    </g>
                  );
                }}
              </For>
            </svg>
          </div>
        )}
      </Show>
    </>
  );
}

const ROW = 24;
function SiteRow(props: { site: Site; does: string }) {
  return (
    <>
      <span class="kafka-does meta">{props.does}</span>
      <span class="truncate kafka-where">{`${lastPart(props.site.path)}:${props.site.line}`}</span>
      <span class="meta truncate grow">{props.site.path.split("/").slice(0, -1).join("/")}</span>
      <span class="meta mono truncate kafka-how">{props.site.how}</span>
    </>
  );
}
function Sites(props: { rows: Row[]; label: string }) {
  let list: HTMLDivElement | undefined;
  const [at, setAt] = createSignal(-1);
  createEffect(
    on(
      () => props.rows,
      () => setAt(-1),
      { defer: true },
    ),
  );
  const open = (r: Row | undefined) => {
    if (r?.kind === "site") showSite(r.site);
    else if (r && current()) openTopic(r.topic);
  };
  const go = (to: number) => {
    setAt(Math.max(0, Math.min(props.rows.length - 1, to)));
    revealRow(list, at(), ROW);
  };
  return (
    <VirtualList
      items={props.rows}
      rowHeight={ROW}
      class="grow"
      role="listbox"
      label={props.label}
      ref={(el) => {
        list = el;
      }}
      activeId={at() >= 0 ? `kafka-site-${at()}` : undefined}
      onKeyDown={(e) => {
        if (e.key === "ArrowDown") go(at() + 1);
        else if (e.key === "ArrowUp") go(at() - 1);
        else if (e.key === "Home") go(0);
        else if (e.key === "End") go(props.rows.length - 1);
        else if (e.key === "Enter") open(props.rows[at()]);
        else return;
        e.preventDefault();
      }}
    >
      {(r, i) => (
        // biome-ignore lint/a11y/useFocusableInteractive lint/a11y/useKeyWithClickEvents: the list has the keyboard
        <div
          id={`kafka-site-${i}`}
          role="option"
          aria-selected={at() === i}
          class="row kafka-site"
          classList={{ on: at() === i, head: r.kind === "topic" }}
          title={
            r.kind === "site"
              ? `${r.site.path}:${r.site.line}${r.site.expr ? `\n${r.site.expr}` : ""}`
              : current()
                ? "Show the topic"
                : undefined
          }
          onClick={() => {
            setAt(i);
            open(r);
          }}
          onContextMenu={(e) => {
            e.preventDefault();
            openContextMenu(
              e.clientX,
              e.clientY,
              r.kind === "topic"
                ? [
                    { label: "Show the topic", disabled: !current(), run: () => open(r) },
                    { label: "Copy name", run: () => void copyText(r.topic, "Name copied") },
                  ]
                : [
                    { label: "Open", run: () => open(r) },
                    {
                      label: "Copy path and line",
                      run: () => void copyText(`${r.site.path}:${r.site.line}`, "Path copied"),
                    },
                  ],
            );
          }}
        >
          {r.kind === "topic" ? (
            <>
              <strong class="truncate grow">{r.topic}</strong>
              <span class="meta num">{r.sites}</span>
            </>
          ) : (
            <SiteRow site={r.site} does={r.does} />
          )}
        </div>
      )}
    </VirtualList>
  );
}

/** Every topic the code names. */
export function Links() {
  const [words, setWords] = createSignal("");
  const [open, setOpen] = createSignal(false);
  createEffect(on(place, () => void findLinks()));
  const rows = createMemo((): Row[] => {
    const l = links();
    if (!l) return [];
    return open()
      ? l.unresolved.map((site) => ({
          kind: "site",
          site,
          does: site.role === "produces" ? "sends" : site.role === "consumes" ? "reads" : "names",
        }))
      : rowsOf(l, words());
  });
  return (
    <Show
      when={place()}
      fallback={<div class="view-empty">Open a project to see where its code uses topics.</div>}
    >
      <div class="hier-head">
        <input
          class="input grow"
          value={words()}
          disabled={open()}
          placeholder={links() ? `Find in ${many(links()?.topics.length ?? 0, "topic")}` : "Find"}
          aria-label="Find a topic or a file"
          onInput={(e) => setWords(e.currentTarget.value)}
        />
        <Show when={links()?.unresolved.length}>
          <button
            type="button"
            class="find-toggle"
            classList={{ on: open() }}
            aria-pressed={open()}
            title="The topic is put together while the service runs, so its name is not in the code"
            onClick={() => setOpen(!open())}
          >
            {`${count(links()?.unresolved.length ?? 0)} without a name`}
          </button>
        </Show>
        <button
          type="button"
          class="icon-btn"
          title="Look again"
          aria-label="Look through the code again"
          onClick={() => void findLinks(true)}
        >
          <Icon name="reload" size={14} />
        </button>
      </div>
      <Show when={linksError()}>
        <Trouble of={linksError()} again={() => void findLinks(true)} />
      </Show>
      <Show
        when={rows().length}
        fallback={
          <div class="view-empty">
            {looking() && !links()
              ? "Looking through the code…"
              : words()
                ? "Nothing fits."
                : links()
                  ? `No topics in ${many(links()?.files_scanned ?? 0, "file")}. Listeners, templates, Streams and the settings of Spring are looked at.`
                  : ""}
          </div>
        }
      >
        <Sites rows={rows()} label="Topics in the code" />
      </Show>
    </Show>
  );
}

/** Where one topic stands. */
export function LinksOf(props: { topic: string }) {
  createEffect(on(place, () => void findLinks()));
  const rows = createMemo(() => {
    const l = links();
    return l ? rowsOf(l, "", props.topic) : [];
  });
  return (
    <Show
      when={rows().length}
      fallback={
        <div class="view-empty">
          {linksError()
            ? plainly(linksError()).text
            : !place()
              ? "Open a project to see where its code uses the topic."
              : links()
                ? "The code of this folder does not name this topic."
                : "Looking through the code…"}
        </div>
      }
    >
      <Sites rows={rows()} label={`Where ${props.topic} is used`} />
    </Show>
  );
}
