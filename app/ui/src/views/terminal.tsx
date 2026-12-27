/**
 * A terminal tab (xterm.js). Output is long-polled from the daemon by offset,
 * so a tab shown again replays what it missed; keystrokes and size go back.
 */
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import {
  createEffect,
  createSignal,
  For,
  getOwner,
  onCleanup,
  onMount,
  runWithOwner,
  Show,
} from "solid-js";
import { isRefusal, type Refusal, repair } from "../core/access";
import { dropTarget } from "../core/drag";
import { openView, setViewProps } from "../core/layout";
import { notify } from "../core/notify";
import { openWeb } from "../core/os";
import { showPull } from "../core/pulls";
import { call } from "../core/rpc";
import { goTo } from "../editor/goto";
import { termTints } from "../editor/state";
import { colourOutput } from "../editor/termColours";
import { linksIn, refusalIn, type TermLink } from "../editor/termLinks";
import type { Tone } from "../editor/termTint";
import { Icon } from "../kit/icons";
import { TermToAgent } from "./agentLogs";
import type { ViewProps } from "./registry";
import { type Help, termHelp } from "./termHelp";

interface ReadReply {
  data: string;
  next: number;
  dropped: boolean;
  running: boolean;
  exit_code: number | null;
}

/**
 * The shell being started for each view: a tab can mount twice before the
 * first start answers (lazy loading, a tab switch), and must not start two.
 */
const starting = new Map<string, Promise<number>>();

/** A CSS colour as hex: xterm.js does not read `oklch()`, so a canvas pixel converts it. */
let probe: CanvasRenderingContext2D | null = null;
function hex(color: string, fallback: string): string {
  if (!color) return fallback;
  probe ??= document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  if (!probe) return fallback;
  probe.clearRect(0, 0, 1, 1);
  probe.fillStyle = fallback;
  probe.fillStyle = color;
  probe.fillRect(0, 0, 1, 1);
  const [r = 0, g = 0, b = 0, a = 255] = probe.getImageData(0, 0, 1, 1).data;
  const h = (n: number) => n.toString(16).padStart(2, "0");
  return `#${h(r)}${h(g)}${h(b)}${a < 255 ? h(a) : ""}`;
}

const ANSI = ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"] as const;

/** The app's colours for the terminal, read from the theme's CSS variables. */
function theme(el: HTMLElement) {
  const css = getComputedStyle(el);
  const v = (n: string, fb = "#808080") => hex(css.getPropertyValue(n).trim(), fb);
  const colours: Record<string, string> = {};
  for (const name of ANSI) {
    const cap = name[0]?.toUpperCase() + name.slice(1);
    colours[name] = v(`--c-ansi-${name}`);
    colours[`bright${cap}`] = v(`--c-ansi-bright-${name}`);
  }
  return {
    background: v("--c-canvas"),
    foreground: v("--c-fg"),
    cursor: v("--c-accent"),
    cursorAccent: v("--c-canvas"),
    selectionBackground: v("--c-accent-soft"),
    selectionInactiveBackground: v("--c-control-hover"),
    scrollbarSliderBackground: v("--c-control"),
    scrollbarSliderHoverBackground: v("--c-control-hover"),
    scrollbarSliderActiveBackground: v("--c-control-active"),
    ...colours,
  };
}

/** The same colours for output that has none of its own. */
function tonesOf(el: HTMLElement): Record<Tone, string> {
  const css = getComputedStyle(el);
  const v = (n: string) => hex(css.getPropertyValue(`--c-${n}`).trim(), "#808080");
  return {
    good: v("ansi-green"),
    warn: v("ansi-yellow"),
    bad: v("ansi-red"),
    head: v("ansi-cyan"),
    key: v("ansi-cyan"),
    text: v("ansi-green"),
    value: v("ansi-yellow"),
    path: v("ansi-blue"),
    dim: v("fg-3"),
  };
}

export function TerminalView(props: ViewProps) {
  let host!: HTMLDivElement;
  let live = true;
  const [refusal, setRefusal] = createSignal<Refusal | null>(null);
  const [help, setHelp] = createSignal<Help | null>(null);
  /** Where the shell is now, for what its output names. */
  const cwd = () =>
    call<{ cwd: string }>("terminal.where", { id: Number(props.view.props?.term) }).then(
      (r) => r.cwd,
      () => props.view.props?.cwd || props.ws.root || "",
    );

  const problem = (e: unknown) =>
    notify({ kind: "error", text: e instanceof Error ? e.message : String(e) });
  /** Branch names of the folder, read when a line is first pointed at and kept for a while. */
  let names: { at: number; list: Promise<Set<string>> } | null = null;
  const branches = () => {
    if (!names || Date.now() - names.at > 10_000)
      names = {
        at: Date.now(),
        list: cwd()
          .then((root) => call<{ local: { name: string }[] }>("git.branches", { root }))
          .then(
            (b) => new Set(b.local.map((x) => x.name)),
            () => new Set<string>(),
          ),
      };
    return names.list;
  };
  const follow = async (l: TermLink) => {
    const root = l.kind === "web" ? "" : await cwd();
    if (l.kind === "web") await openWeb(l.url);
    else if (l.kind === "commit") {
      const c = await call<{ sha: string }>("git.show", { root, rev: l.sha, files: false }).catch(
        () => null,
      );
      if (c) openView("git", { singleton: true, props: { root, sha: c.sha } });
      else notify({ kind: "info", text: `${l.sha} is no commit of this repository.` });
    } else if (l.kind === "branch")
      openView("git", { singleton: true, props: { root, rev: l.name } });
    else if (l.kind === "pull") {
      showPull({ root, number: Number(l.number) });
    } else {
      const at = await call<{ root: string; path: string } | null>("terminal.find", {
        id: Number(props.view.props?.term),
        root: props.ws.root,
        path: l.path,
      });
      if (at) goTo(at.root, at.path, l.line ?? 1, l.col);
      else notify({ kind: "info", text: `${l.path} was not found from this folder.` });
    }
  };
  /** The last output, to see a refused sign-in that comes in pieces. */
  let tail = "";
  let asking = 0;
  const watch = (data: string) => {
    tail = (tail + data).slice(-4000);
    clearTimeout(asking);
    asking = window.setTimeout(() => {
      const said = refusalIn(tail);
      tail = "";
      if (!said) return;
      void cwd()
        .then((root) =>
          call<Refusal | { blocked: null }>("access.explain", { root, text: said, typed: true }),
        )
        .then((r) => live && isRefusal(r) && setRefusal(r))
        .catch(() => {});
    }, 300);
  };

  const owner = getOwner();
  onMount(() => {
    const term = new Terminal({
      fontFamily: getComputedStyle(host).getPropertyValue("--font-mono").trim() || "monospace",
      fontSize: 12,
      lineHeight: 1.15,
      drawBoldTextInBrightColors: true,
      minimumContrastRatio: 4.5,
      cursorBlink: true,
      scrollback: 5000,
      theme: theme(host),
      // For colours over plain output (`registerDecoration`).
      allowProposedApi: true,
    });
    // A theme change repaints at once: the canvas cannot follow CSS variables.
    let tones = tonesOf(host);
    let painted: ReturnType<typeof colourOutput> | undefined;
    createEffect(() => {
      painted?.dispose();
      painted = termTints() ? colourOutput(term, () => tones) : undefined;
    });
    onCleanup(() => painted?.dispose());
    const retheme = () => {
      term.options.theme = theme(host);
      tones = tonesOf(host);
      painted?.again();
    };
    window.addEventListener("themechange", retheme);
    onCleanup(() => window.removeEventListener("themechange", retheme));
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(host);
    fit.fit();

    let id = Number(props.view.props?.term) || 0;
    let since = 0;

    // One after the other: two on their way at once could change places.
    let typed = "";
    let sending = false;
    const send = async (data: string) => {
      typed += data;
      if (sending) return;
      sending = true;
      while (typed && id) {
        const now = typed;
        typed = "";
        await call("terminal.write", { id, data: now }).catch(() => {});
      }
      sending = false;
    };

    const pump = async () => {
      while (live && id) {
        let r: ReadReply;
        try {
          r = await call<ReadReply>("terminal.read", { id, since, wait_ms: 10_000 }, 20_000);
        } catch {
          if (!live) return;
          term.write(
            "\r\n\x1b[2m[the terminal is gone; close this tab and open a new one]\x1b[0m\r\n",
          );
          return;
        }
        if (!live) return;
        if (r.data) {
          term.write(r.data);
          // What a tab shown again replays was answered before.
          if (since) watch(r.data);
        }
        since = r.next;
        if (!r.running) {
          term.write(
            `\r\n\x1b[2m[process exited${r.exit_code != null ? ` with code ${r.exit_code}` : ""}]\x1b[0m\r\n`,
          );
          return;
        }
      }
    };

    const start = async () => {
      if (!id) {
        const root = props.ws.root;
        if (!root) {
          term.write("Open a folder to start a terminal in it.\r\n");
          return;
        }
        let pending = starting.get(props.view.id);
        if (!pending) {
          pending = call<{ id: number }>("terminal.open", {
            cwd: props.view.props?.cwd || root,
            cols: term.cols,
            rows: term.rows,
            title: props.view.props?.title,
            // Set to a cluster: which files its tools read.
            env: props.view.props?.env ? JSON.parse(props.view.props.env) : undefined,
          }).then((t) => {
            // Opened to run something: typed as the person would, so they see it. Once only.
            const run = props.view.props?.run;
            setViewProps(props.view.id, { term: String(t.id), run: "" });
            if (run) void call("terminal.write", { id: t.id, data: `${run}\r` }).catch(() => {});
            return t.id;
          });
          starting.set(props.view.id, pending);
          pending.finally(() => starting.delete(props.view.id)).catch(() => {});
        }
        id = await pending;
        if (!live) return;
      } else {
        void call("terminal.resize", { id, cols: term.cols, rows: term.rows }).catch(() => {});
      }
      if (props.view.props?.quiet) setViewProps(props.view.id, { ...props.view.props, quiet: "" });
      else term.focus();
      void pump();
      runWithOwner(owner, () =>
        setHelp(
          termHelp({
            term,
            id: () => id,
            send,
            mode: props.view.props?.agent,
            keepMode: (on) => setViewProps(props.view.id, { agent: on ? "1" : "0" }),
          }),
        ),
      );
    };
    void start().catch((e) =>
      term.write(`Could not start a terminal: ${e instanceof Error ? e.message : e}\r\n`),
    );

    // A folder dropped here moves the shell there; a file is typed as its path.
    onCleanup(
      dropTarget(host, {
        views: true,
        hint: (d) => (!id ? null : d.dir ? `Go to ${d.name}` : `Type the path of ${d.name}`),
        drop: (d) => {
          if (d.all && d.all.length > 1) {
            notify({ kind: "info", text: "Drop one at a time here." });
            return;
          }
          void call<{ moved: boolean }>("terminal.go", { id, path: d.path })
            .then((r) => {
              if (d.dir && !r.moved)
                notify({
                  kind: "info",
                  text: "Something may be running in this terminal, so the path was only typed.",
                });
              term.focus();
            })
            .catch((e) =>
              notify({ kind: "error", text: e instanceof Error ? e.message : String(e) }),
            );
        },
      }),
    );

    const linked = term.registerLinkProvider({
      provideLinks(y, done) {
        const buf = term.buffer.active;
        // A long line goes over several rows: found from its first to its last.
        let first = y - 1;
        while (first > 0 && buf.getLine(first)?.isWrapped) first--;
        let line = "";
        const at: { x: number; y: number }[] = [];
        for (let row = first; row < buf.length && row < first + 40; row++) {
          const l = buf.getLine(row);
          if (!l || (row > first && !l.isWrapped)) break;
          for (let x = 0; x < l.length; x++) {
            const cell = l.getCell(x);
            if (!cell?.getWidth()) continue;
            const chars = cell.getChars() || " ";
            for (let i = 0; i < chars.length; i++) at.push({ x: x + 1, y: row + 1 });
            line += chars;
          }
        }
        if (!line.trim()) return done(undefined);
        void branches().then((b) =>
          done(
            linksIn(line, b).flatMap((l) => {
              const start = at[l.start];
              const end = at[l.end - 1];
              if (!start || !end) return [];
              return [
                {
                  range: { start, end },
                  text: line.slice(l.start, l.end),
                  activate: () => void follow(l).catch(problem),
                },
              ];
            }),
          ),
        );
      },
    });

    const input = term.onData((data) => {
      if (data.includes("\r")) setRefusal(null);
      if (id && !help()?.taken(data)) void send(data);
    });
    const sized = term.onResize(({ cols, rows }) => {
      if (id) void call("terminal.resize", { id, cols, rows }).catch(() => {});
    });
    const ro = new ResizeObserver(() => {
      try {
        fit.fit();
      } catch {
        // Hidden: no size to fit to.
      }
    });
    ro.observe(host);

    onCleanup(() => {
      live = false;
      ro.disconnect();
      clearTimeout(asking);
      linked.dispose();
      input.dispose();
      sized.dispose();
      term.dispose();
    });
  });

  return (
    <div class="term-wrap">
      <div class="terminal-host" ref={host} />
      <Show when={help()} keyed>
        {(h) => (
          <h.Bar
            Attach={() => (
              <TermToAgent
                term={Number(props.view.props?.term)}
                name={props.view.props?.title || "Terminal"}
              />
            )}
          />
        )}
      </Show>
      <Show when={refusal()} keyed>
        {(r) => (
          <div class="term-say" role="status">
            <span class="grow truncate" title={r.message}>
              {r.message}
            </span>
            <For
              each={r.repairs.filter((x) => x.id !== "terminal" && (x.id !== "ssh_add" || r.key))}
            >
              {(x) => (
                <button
                  type="button"
                  class="btn sm"
                  onClick={() => {
                    setRefusal(null);
                    void cwd().then((root) => repair(r, x, { root }));
                  }}
                >
                  {x.label}
                </button>
              )}
            </For>
            <button
              type="button"
              class="fbox-btn"
              aria-label="Dismiss"
              onClick={() => setRefusal(null)}
            >
              <Icon name="close" size={12} />
            </button>
          </div>
        )}
      </Show>
    </div>
  );
}
