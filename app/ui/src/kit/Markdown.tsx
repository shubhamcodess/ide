/**
 * Light Markdown for language-server text (hover, docs): paragraphs, fenced code
 * blocks and inline code. Text only: nothing from the server becomes HTML.
 */
import { For, Match, Switch } from "solid-js";

type Block = { kind: "code"; text: string } | { kind: "para"; text: string };

function blocks(md: string): Block[] {
  const out: Block[] = [];
  const parts = md.split(/```[a-zA-Z0-9_-]*\n?/);
  parts.forEach((part, i) => {
    const text = part.replace(/\n+$/, "");
    if (!text.trim()) return;
    if (i % 2 === 1) out.push({ kind: "code", text });
    else
      for (const p of text.split(/\n{2,}/))
        if (p.trim()) out.push({ kind: "para", text: p.trim() });
  });
  return out;
}

function Inline(props: { text: string }) {
  // `code` spans; [label](url) shows the label; *emphasis* markers dropped.
  const plain = () =>
    props.text
      .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
      .replace(/(\*\*|__|\*|_)(\S[^*_]*?)\1/g, "$2");
  return (
    <For each={plain().split(/(`[^`]+`)/)}>
      {(seg) => (seg.startsWith("`") && seg.endsWith("`") ? <code>{seg.slice(1, -1)}</code> : seg)}
    </For>
  );
}

export function Markdown(props: { text: string }) {
  return (
    <div class="md">
      <For each={blocks(props.text)}>
        {(b) => (
          <Switch>
            <Match when={b.kind === "code"}>
              <pre class="md-code">{b.text}</pre>
            </Match>
            <Match when={b.kind === "para"}>
              <p>
                <Inline text={b.text} />
              </p>
            </Match>
          </Switch>
        )}
      </For>
    </div>
  );
}
