/** Beside the list of containers: the log of one or of a whole project, and what a thing is. */

import {
  createEffect,
  createMemo,
  createSignal,
  For,
  type JSX,
  on,
  onCleanup,
  Show,
  untrack,
} from "solid-js";
import { openAddress } from "../core/address";
import { type Container, doors, lives, running, sayState, type Use } from "../core/boxes";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { message } from "../core/running";
import { bytes } from "../core/units";
import { levelIn, plain } from "../editor/logPaint";
import { Icon } from "../kit/icons";
import { createOutput, type OutLine } from "../kit/Output";

const KEPT = 20_000;
/** So much of the past is read, less of each when several are read together. */
const PAST = 5000;
/** Colours that tell several apart, none of which means good or bad. */
const TONES = ["ansi-cyan", "ansi-magenta", "ansi-blue", "ansi-yellow"];

interface Said {
  line: string;
  stamp: string;
}

/** Reads the logs of `boxes` from where it stopped; lines of several in the order of their time. */
function follow(
  boxes: () => Container[],
  add: (lines: (Said & { of: Container })[]) => void,
  fail: (text: string) => void,
  seen: () => boolean,
) {
  const last = new Map<string, string>();
  let gone = false;
  let wait = 0;
  const read = async () => {
    // Out of sight it asks nothing; what was said meanwhile is read after.
    if (last.size && !seen()) {
      wait = window.setTimeout(read, 500);
      return;
    }
    const all = boxes();
    const parts = await Promise.all(
      all.map(async (c) => {
        const after = last.get(c.id);
        // One that ended says no more.
        if (after !== undefined && !lives(c)) return [];
        try {
          const { lines } = await call<{ lines: Said[] }>(
            "containers.logs",
            {
              container: c.container,
              stamps: true,
              ...(after
                ? { after, since: Math.floor(Date.parse(after) / 1000), tail: 10_000 }
                : { tail: Math.ceil(PAST / all.length) }),
            },
            30_000,
          );
          last.set(c.id, lines[lines.length - 1]?.stamp ?? after ?? "");
          return lines.map((l) => ({ ...l, of: c }));
        } catch (e) {
          if (all.length === 1 && after === undefined) fail(message(e));
          return [];
        }
      }),
    );
    if (gone) return;
    const lines = parts.flat();
    if (parts.length > 1)
      lines.sort((a, b) => (a.stamp < b.stamp ? -1 : a.stamp > b.stamp ? 1 : 0));
    if (lines.length) add(lines);
    wait = window.setTimeout(read, lines.length ? 400 : 1000);
  };
  void read();
  onCleanup(() => {
    gone = true;
    clearTimeout(wait);
  });
}

function createLog(boxes: () => Container[], root: () => string, seen: () => boolean) {
  const [lines, setLines] = createSignal<OutLine[]>([]);
  const [why, setWhy] = createSignal("");
  const out = createOutput(lines, root, {
    clear: () => setLines([]),
    name: () => boxes().map(name).slice(0, 3).join(" ") || "container",
  });
  let n = 0;
  // A container made anew under its name is another one.
  const which = createMemo(() =>
    boxes()
      .map((c) => c.id)
      .sort()
      .join(" "),
  );
  createEffect(
    on(which, () => {
      setLines([]);
      setWhy("");
      out.setFollow(true);
      const level = new Map<string, string | undefined>();
      const all = untrack(() => [...boxes()].sort((a, b) => name(a).localeCompare(name(b))));
      const wide = Math.max(0, ...all.map((c) => name(c).length));
      const tone = new Map(all.map((c, i) => [c.id, TONES[i % TONES.length]]));
      follow(
        boxes,
        (more) => {
          const next = more.map((l): OutLine => {
            const own = levelIn(plain(l.line), level.get(l.of.id));
            level.set(l.of.id, own);
            return {
              n: ++n,
              text: l.line,
              level: own,
              at_ms: Date.parse(l.stamp) || undefined,
              ...(all.length > 1
                ? { from: { text: name(l.of).padEnd(wide), cls: tone.get(l.of.id) } }
                : {}),
            };
          });
          // While one reads further up, nothing is taken away under the eyes.
          setLines((was) => [...was, ...next].slice(out.follow() ? -KEPT : -2 * KEPT));
        },
        setWhy,
        seen,
      );
    }),
  );
  return { ...out, empty: () => why() || (lines().length ? "" : "It has printed nothing.") };
}
const name = (c: Container) => c.service || c.container;

export function Doors(props: { of: Container }) {
  return (
    <For each={running(props.of) ? doors(props.of) : []}>
      {(d) => (
        <button
          type="button"
          class="run-port"
          aria-haspopup="menu"
          title={`Open, copy or share this address\nPort ${d.inside} in the container`}
          onClick={(e) => {
            e.stopPropagation();
            void openAddress(e.currentTarget, d);
          }}
        >
          {d.port}
        </button>
      )}
    </For>
  );
}

export const sayUse = (u?: Use) =>
  u
    ? `${bytes(u.memory_bytes)}, ${u.cpu_percent < 10 ? u.cpu_percent : Math.round(u.cpu_percent)} % CPU`
    : "";

/** One container, or all of one project. */
export function Inside(props: {
  boxes: Container[];
  title: string;
  busy: boolean;
  root: string;
  use?: Use;
  start: () => void;
  stop: () => void;
  shell: () => void;
  menu: (e: MouseEvent) => void;
}) {
  const one = () => (props.boxes.length === 1 ? props.boxes[0] : undefined);
  const alive = () => props.boxes.some(lives);
  const [side, setSide] = createSignal<"log" | "about">("log");
  let view: HTMLDivElement | undefined;
  const log = createLog(
    () => props.boxes,
    () => props.root,
    () => !!view?.offsetParent && document.visibilityState === "visible",
  );
  const state = () => {
    const c = one();
    if (c) return sayState(c);
    const up = props.boxes.filter(lives).length;
    return { text: `${up} of ${props.boxes.length} run`, bad: false };
  };
  return (
    <div class="run-main box-side" ref={view}>
      <div class="hier-head">
        <button
          type="button"
          class="icon-btn run-go"
          title={alive() ? "Restart" : "Start"}
          aria-label={alive() ? "Restart" : "Start"}
          disabled={props.busy}
          onClick={() => props.start()}
        >
          <Icon name={alive() ? "reload" : "play"} size={14} />
        </button>
        <button
          type="button"
          class="icon-btn run-stop"
          title="Stop"
          aria-label="Stop"
          disabled={!alive() || props.busy}
          onClick={() => props.stop()}
        >
          <Icon name="stop" size={14} />
        </button>
        <Show when={one()}>
          {(c) => (
            <button
              type="button"
              class="icon-btn"
              title="Open a shell inside"
              aria-label="Open a shell inside"
              disabled={!running(c())}
              onClick={() => props.shell()}
            >
              <Icon name="terminal" size={14} />
            </button>
          )}
        </Show>
        <button
          type="button"
          class="icon-btn"
          title="More"
          aria-label="More"
          onClick={(e) => props.menu(e)}
        >
          <Icon name="more" size={14} />
        </button>
        <Show when={one()}>
          <button
            type="button"
            class="find-toggle"
            classList={{ on: side() === "log" }}
            aria-pressed={side() === "log"}
            onClick={() => setSide("log")}
          >
            Log
          </button>
          <button
            type="button"
            class="find-toggle"
            classList={{ on: side() === "about" }}
            aria-pressed={side() === "about"}
            onClick={() => setSide("about")}
          >
            Details
          </button>
        </Show>
        <span class="run-name truncate" title={props.title}>
          {props.title}
        </span>
        <span class="run-state truncate" classList={{ bad: state().bad }}>
          {state().text}
        </span>
        <span class="meta truncate grow">{alive() ? sayUse(props.use) : ""}</span>
        <Show when={side() === "log" || !one()}>
          <log.Tools />
        </Show>
      </div>
      <Show
        when={side() === "about" && one()}
        fallback={
          <>
            <Show when={log.empty()}>
              <p class="out-none">{log.empty()}</p>
            </Show>
            <log.Lines />
          </>
        }
      >
        {(c) => <AboutContainer of={c()} />}
      </Show>
    </div>
  );
}

type Fact = [string, string | number | null | undefined | false];
/** Names and values under a heading; what is not known has no row. */
export function Facts(props: { title: string; of: Fact[]; children?: JSX.Element }) {
  const known = () => props.of.filter(([, v]) => v !== "" && v != null && v !== false);
  return (
    <Show when={known().length}>
      <h3 class="section-label">{props.title}</h3>
      <dl class="facts selectable">
        <For each={known()}>
          {([k, v]) => (
            <>
              <dt class="meta">{k}</dt>
              <dd class="mono">{v}</dd>
            </>
          )}
        </For>
      </dl>
    </Show>
  );
}

export interface About {
  id: string;
  image: string;
  state: string;
  health?: string | null;
  exit_code: number;
  error?: string | null;
  out_of_memory?: boolean | null;
  started_at: string;
  finished_at?: string | null;
  restart_count: number;
  restart_policy?: string | null;
  command: string;
  memory_bytes?: number | null;
  nano_cpus?: number | null;
  ports: { container: string; host_port?: number | null; connect?: string }[];
  env: { name: string; value: string }[];
  mounts: { Type: string; Name?: string; Source: string; Destination: string; RW?: boolean }[];
  networks?: string[];
}
const when = (t?: string | null) =>
  t && !t.startsWith("0001") ? new Date(t).toLocaleString() : "";

function AboutContainer(props: { of: Container }) {
  const [about] = createRead(
    // Asked anew when it starts or ends.
    () => `${props.of.container}\n${props.of.state}\n${props.of.health ?? ""}`,
    (key) => call<About>("containers.inspect", { container: key.split("\n")[0] }),
  );
  return (
    <Show
      when={about()}
      fallback={<div class="view-empty">{about.error ? message(about.error) : "Looking…"}</div>}
    >
      {(a) => (
        <div class="box-about">
          <Facts
            title="Container"
            of={[
              ["Image", a().image],
              ["Program", a().command],
              ["Id", a().id],
              ["Started", when(a().started_at)],
              ["Ended", !lives(props.of) && when(a().finished_at)],
              ["Exit code", !lives(props.of) && a().exit_code],
              ["Why", a().out_of_memory ? "It used more memory than it may have" : a().error],
              ["Health", a().health],
              ["Restarts", a().restart_count || ""],
              ["Starts again", a().restart_policy !== "no" && a().restart_policy],
              ["Memory cap", a().memory_bytes ? bytes(a().memory_bytes) : ""],
              ["Processor cap", a().nano_cpus ? `${(a().nano_cpus ?? 0) / 1e9} cores` : ""],
              ["Networks", a().networks?.join(", ")],
            ]}
          />
          <Facts
            title="Ports"
            of={a().ports.map((p) => [
              p.container,
              p.host_port
                ? `${p.connect ?? "localhost"}:${p.host_port}`
                : "not open on this computer",
            ])}
          />
          <Facts
            title="Volumes and folders"
            of={a().mounts.map((m) => [
              m.Destination,
              `${m.Type === "volume" ? `volume ${m.Name ?? ""}` : m.Source}${m.RW === false ? ", read only" : ""}`,
            ])}
          />
          <Facts title="Environment" of={a().env.map((e) => [e.name, e.value || "(empty)"])} />
        </div>
      )}
    </Show>
  );
}

interface ImageInfo {
  id: string;
  tags?: string[] | null;
  created?: string;
  size_bytes?: number;
  platform: string;
  command: string;
  folder?: string | null;
  user?: string | null;
  ports: string[];
  volumes: string[];
  env: { name: string; value: string }[];
  steps: { step?: string | null; size_bytes?: number | null }[];
}
/** What is run in the shell needs no words saying so. */
const step = (s?: string | null) =>
  (s ?? "")
    .replace(/^\/bin\/sh -c #\(nop\)\s*/, "")
    .replace(/^(?:RUN )?\/bin\/sh -c /, "RUN ")
    .replace(/\s*# buildkit$/, "")
    .replace(/\s+/g, " ");

export function AboutImage(props: { image: string; used: string[] }) {
  const [about] = createRead(
    () => props.image,
    (image) => call<ImageInfo>("containers.image.inspect", { image }),
  );
  return (
    <Show
      when={about()}
      fallback={<div class="view-empty">{about.error ? message(about.error) : "Looking…"}</div>}
    >
      {(i) => (
        <div class="box-about">
          <Facts
            title="Image"
            of={[
              ["Names", i().tags?.join(", ")],
              ["Id", i().id],
              ["Made", when(i().created)],
              ["Size", bytes(i().size_bytes)],
              ["For", i().platform],
              ["Program", i().command],
              ["Folder", i().folder],
              ["User", i().user],
              ["Ports", i().ports.join(", ")],
              ["Volumes", i().volumes.join(", ")],
              ["Used by", props.used.join(", ")],
            ]}
          />
          <Facts title="Environment" of={i().env.map((e) => [e.name, e.value || "(empty)"])} />
          <Facts
            title="Built in these steps, the last first"
            of={i().steps.map((s) => [s.size_bytes ? bytes(s.size_bytes) : "0 B", step(s.step)])}
          />
        </div>
      )}
    </Show>
  );
}
