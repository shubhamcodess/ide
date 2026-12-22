/**
 * A terminal tab (xterm.js). Output is long-polled from the daemon by offset,
 * so a tab shown again replays what it missed; keystrokes and size go back.
 */
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { onCleanup, onMount } from "solid-js";
import { dropTarget } from "../core/drag";
import { setViewProps } from "../core/layout";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import type { ViewProps } from "./registry";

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

export function TerminalView(props: ViewProps) {
  let host!: HTMLDivElement;
  let live = true;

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
      allowProposedApi: false,
    });
    // A theme change repaints at once: the canvas cannot follow CSS variables.
    const retheme = () => {
      term.options.theme = theme(host);
    };
    window.addEventListener("themechange", retheme);
    onCleanup(() => window.removeEventListener("themechange", retheme));
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(host);
    fit.fit();

    let id = Number(props.view.props?.term) || 0;
    let since = 0;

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
        if (r.data) term.write(r.data);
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
      term.focus();
      void pump();
    };
    void start().catch((e) =>
      term.write(`Could not start a terminal: ${e instanceof Error ? e.message : e}\r\n`),
    );

    // A folder dropped here moves the shell there; a file is typed as its path.
    onCleanup(
      dropTarget(host, {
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

    const input = term.onData((data) => {
      if (id) void call("terminal.write", { id, data }).catch(() => {});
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
      input.dispose();
      sized.dispose();
      term.dispose();
    });
  });

  return <div class="terminal-host" ref={host} />;
}
