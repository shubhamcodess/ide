/**
 * A terminal tab (xterm.js). Output is long-polled from the daemon by offset,
 * so a tab shown again replays what it missed; keystrokes and size go back.
 */
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { onCleanup, onMount } from "solid-js";
import { setViewProps } from "../core/layout";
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

/** The app's colours for the terminal, read from the theme's CSS variables. */
function theme(el: HTMLElement) {
  const css = getComputedStyle(el);
  const v = (n: string) => css.getPropertyValue(n).trim();
  return {
    background: v("--c-canvas"),
    foreground: v("--c-fg"),
    cursor: v("--c-accent"),
    selectionBackground: v("--c-accent-soft"),
  };
}

export function TerminalView(props: ViewProps) {
  let host!: HTMLDivElement;
  let live = true;

  onMount(() => {
    const term = new Terminal({
      fontFamily: getComputedStyle(host).getPropertyValue("--font-mono").trim() || "monospace",
      fontSize: 12,
      cursorBlink: true,
      scrollback: 5000,
      theme: theme(host),
      allowProposedApi: false,
    });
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
            cwd: root,
            cols: term.cols,
            rows: term.rows,
            title: props.view.props?.title,
          }).then((t) => {
            setViewProps(props.view.id, { term: String(t.id) });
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
