/**
 * The editor's hover card: problems with their fixes, then the symbol (where it
 * lives, its signature in the theme's colours), its documentation as prose, and
 * a foot with where it comes from and where to go.
 */

import { For, type JSX, Show } from "solid-js";
import { createRead } from "../core/read";
import { Icon } from "../kit/icons";
import { Keys } from "../kit/Keys";
import { type DocBlock, type Inline, parseHover, type Signature, tokens } from "./hoverText";
import type { ShownIssue } from "./issues";
import type { Location } from "./lsp";

export interface Fix {
  title: string;
  run: () => void;
}
export interface HoverCardProps {
  issues: ShownIssue[];
  text: string | null;
  /** Fixes for the problems, fetched when the card opens. */
  fixes?: () => Promise<Fix[]>;
  /** Where the symbol is declared, for the foot. */
  origin?: () => Promise<Location | null>;
  onGo?: () => void;
  onUsages?: () => void;
  /** Keep the card open (it came from the mouse). */
  onPin?: () => void;
  /** Follow a documentation link to a file. */
  onLink?: (uri: string) => void;
}

const TONE: Record<string, string> = {
  error: "s-danger",
  warning: "s-warn",
  unresolved: "fg3",
  info: "fg3",
};

const Code = (props: { text: string }) => (
  <For each={tokens(props.text)}>
    {(t) => (t.cls ? <span class={t.cls}>{t.text}</span> : t.text)}
  </For>
);

/** Parameters go on their own lines when the whole would not fit one. */
const LONG = 64;

function Sig(props: { s: Signature }) {
  const length = () =>
    props.s.before.length +
    props.s.name.length +
    (props.s.params ?? []).reduce((n, p) => n + p.type.length + p.name.length + 3, 0);
  const tall = () => (props.s.params?.length ?? 0) > 1 && length() > LONG;
  const Param = (p: { type: string; name: string; last: boolean }): JSX.Element => (
    <span classList={{ "hc-param": tall() }}>
      <Code text={p.type} />
      {p.name ? " " : ""}
      <span class="hc-param-name">{p.name}</span>
      {p.last ? "" : tall() ? "," : ", "}
    </span>
  );
  return (
    <>
      <div class="hc-home">
        <span class="hc-word">{props.s.word}</span>
        <span class="hc-path truncate">
          <Show when={props.s.pkg}>
            <span class="fg3">
              {props.s.pkg}
              {props.s.owner ? "." : ""}
            </span>
          </Show>
          {props.s.owner}
        </span>
      </div>
      <div class="hc-sig">
        <Show when={props.s.before}>
          <Code text={props.s.before} />{" "}
        </Show>
        <Show
          when={props.s.params}
          fallback={
            <b>
              <Code text={props.s.name} />
            </b>
          }
        >
          <b class="t-fn">{props.s.name}</b>(
          <For each={props.s.params}>
            {(p, i) => (
              <Param type={p.type} name={p.name} last={i() === (props.s.params?.length ?? 0) - 1} />
            )}
          </For>
          )
        </Show>
        <Show when={props.s.after}>
          {" "}
          <Code text={props.s.after} />
        </Show>
      </div>
    </>
  );
}

function Text(props: { parts: Inline[]; onLink?: (uri: string) => void }) {
  return (
    <For each={props.parts}>
      {(p) => {
        if (p.kind === "code") return <code>{p.text}</code>;
        if (p.kind === "strong") return <b>{p.text}</b>;
        if (p.kind === "link" && /^(file|jdt):/.test(p.uri) && props.onLink)
          return (
            <button type="button" class="hc-link" onClick={() => props.onLink?.(p.uri)}>
              {p.text}
            </button>
          );
        return p.text;
      }}
    </For>
  );
}

function Block(props: { b: DocBlock; onLink?: (uri: string) => void }) {
  const b = props.b;
  if (b.kind === "code") return <pre class="hc-code">{b.text}</pre>;
  if (b.kind === "section")
    return (
      <div class="hc-tag">
        <div class="hc-tag-name">{b.title}</div>
        <dl>
          <For each={b.items}>
            {(i) => (
              <div class="hc-entry">
                <Show when={i.term}>
                  <dt>{i.term}</dt>
                </Show>
                <dd>
                  <Text parts={i.parts} onLink={props.onLink} />
                </dd>
              </div>
            )}
          </For>
        </dl>
      </div>
    );
  return (
    <p classList={{ "hc-item": b.kind === "item" }}>
      <Text parts={b.parts} onLink={props.onLink} />
    </p>
  );
}

/** The repository folder, or the library a class comes from. */
function homeOf(l: Location): string {
  if (l.path) {
    const src = l.path.search(/[\\/]src[\\/]/);
    return (src > 0 ? l.path.slice(0, src) : l.path).split(/[\\/]/).at(-1) ?? "";
  }
  const jar = l.uri.match(/^jdt:\/\/contents\/([^/]+)\//)?.[1];
  return jar ? decodeURIComponent(jar) : "";
}

export function HoverCard(props: HoverCardProps) {
  const parts = props.text ? parseHover(props.text) : null;
  const [fixes] = createRead(async () => (await props.fixes?.()) ?? []);
  const [origin] = createRead(async () => (parts ? ((await props.origin?.()) ?? null) : null));
  return (
    <>
      <Show when={props.issues.length}>
        <div class="hc-section">
          <For each={props.issues}>
            {(i) => (
              <div class="hc-issue">
                <Icon
                  name={i.severity === "error" ? "error" : "warning"}
                  size={14}
                  class={TONE[i.severity]}
                />
                <span class="hc-msg selectable">{i.message}</span>
                <span class="hc-src">{i.source}</span>
              </div>
            )}
          </For>
          <Show when={fixes()?.length}>
            <div class="hc-fixes">
              <For each={fixes()}>
                {(f, i) => (
                  <button type="button" class="hc-fix" onClick={f.run}>
                    <span class="truncate">{f.title}</span>
                    <Show when={i() === 0}>
                      <Keys command="code.actions" />
                    </Show>
                  </button>
                )}
              </For>
            </div>
          </Show>
        </div>
      </Show>
      <Show when={parts}>
        {(p) => (
          <>
            <div class="hc-body scroll selectable">
              <Show when={p().signature}>{(s) => <Sig s={s()} />}</Show>
              <Show when={p().blocks.length}>
                <div class="hc-doc" classList={{ alone: !p().signature }}>
                  <For each={p().blocks}>{(b) => <Block b={b} onLink={props.onLink} />}</For>
                </div>
              </Show>
            </div>
            <Show when={props.onGo}>
              <div class="hc-foot">
                <span class="meta truncate grow">
                  {origin.state === "ready" && origin() ? homeOf(origin() as Location) : ""}
                </span>
                <Show when={props.onPin}>
                  <button type="button" class="hc-link" onClick={() => props.onPin?.()}>
                    Keep open
                  </button>
                </Show>
                <button type="button" class="hc-link" onClick={() => props.onGo?.()}>
                  Declaration
                </button>
                <button type="button" class="hc-link" onClick={() => props.onUsages?.()}>
                  Usages
                </button>
              </div>
            </Show>
          </>
        )}
      </Show>
    </>
  );
}
