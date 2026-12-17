/**
 * Editor mock for the look only. The real editor is CodeMirror 6 behind
 * EditorSurface, coloured from the daemon's tree-sitter tokens (U0).
 */
import { For, Show } from "solid-js";
import { AGENT_LINES, SAMPLE_CODE } from "../core/mock";
import type { ViewProps } from "./registry";

const TOKEN =
  /(\/\/.*$|\/\*\*?|\*\/|^\s*\*.*$)|("(?:[^"\\]|\\.)*")|(@\w+)|\b(\d[\dL_.]*)\b|\b(package|import|public|private|protected|final|static|class|record|interface|return|if|else|new|void|long|int|this|throws|throw|try|catch|for|var)\b|\b([A-Z]\w*)\b|(\w+)(?=\()/g;
const KIND = ["", "comment", "string", "annot", "number", "keyword", "type", "fn"];

function highlight(line: string) {
  const out: { t: string; k?: string }[] = [];
  let last = 0;
  for (const m of line.matchAll(TOKEN)) {
    const i = m.index ?? 0;
    if (i > last) out.push({ t: line.slice(last, i) });
    const g = m.findIndex((x, n) => n > 0 && x !== undefined);
    out.push({ t: m[0], k: KIND[g] });
    last = i + m[0].length;
  }
  if (last < line.length) out.push({ t: line.slice(last) });
  return out;
}

export function Editor(props: ViewProps) {
  const path = () => props.view.props?.path ?? "";
  const isMain = () => path().endsWith("RefundRetryPolicy.java");
  const lines = () =>
    isMain() ? SAMPLE_CODE.split("\n") : SAMPLE_CODE.split("\n").slice(0, 21).concat("}");
  const crumbs = () =>
    path()
      .split("/")
      .filter((p) => !["src", "main", "java", "com", "example"].includes(p));
  const pending = (n: number) => isMain() && n >= AGENT_LINES.from && n <= AGENT_LINES.to;

  return (
    <div class="editor">
      <div class="crumbs">
        <For each={crumbs()}>
          {(c, i) => (
            <>
              <Show when={i() > 0}>
                <span class="fg3">/</span>
              </Show>
              <span classList={{ last: i() === crumbs().length - 1 }}>{c}</span>
            </>
          )}
        </For>
      </div>
      <div class="code scroll mono">
        <For each={lines()}>
          {(line, i) => {
            const n = i() + 1;
            return (
              <>
                <Show when={isMain() && n === AGENT_LINES.from}>
                  <div class="proposal">
                    <span class="s-agent">agent:copilot</span>
                    <span class="truncate grow">
                      proposes 7 lines: cap attempts, dead-letter the rest, add jitter
                    </span>
                    <button type="button" class="btn sm primary">
                      Accept
                    </button>
                    <button type="button" class="btn sm">
                      Reject
                    </button>
                  </div>
                </Show>
                <div class="line" classList={{ pending: pending(n) }}>
                  <span class="ln num">{n}</span>
                  <span class="gm" classList={{ changed: !isMain() && n === 18 }} />
                  <span class="lc">
                    <For each={highlight(line)}>
                      {(tok) => <span class={tok.k ? `t-${tok.k}` : undefined}>{tok.t}</span>}
                    </For>
                    <Show when={isMain() && n === AGENT_LINES.cursor}>
                      <span class="caret-agent">
                        <span class="caret-tag">agent</span>
                      </span>
                    </Show>
                  </span>
                </div>
              </>
            );
          }}
        </For>
      </div>
    </div>
  );
}

const SYMBOLS = [
  { k: "class", n: "RefundRetryPolicy", d: 0 },
  { k: "field", n: "MAX_ATTEMPTS", d: 1 },
  { k: "field", n: "refunds", d: 1 },
  { k: "method", n: "nextDelay(RefundEvent)", d: 1 },
  { k: "method", n: "onFailed(RefundEvent)", d: 1 },
];

export function Outline() {
  return (
    <div class="list scroll">
      <For each={SYMBOLS}>
        {(s) => (
          <button type="button" class="row" style={{ "padding-left": `${10 + s.d * 16}px` }}>
            <span class="meta w-kind">{s.k}</span>
            <span class="mono truncate">{s.n}</span>
          </button>
        )}
      </For>
    </div>
  );
}
