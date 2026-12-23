/** Text from a server, laid out. Only elements made here: nothing in the text becomes HTML. */
import { createMemo, For, Match, Switch } from "solid-js";
import { blocks, pieces } from "./markdownText";

export function Markdown(props: { text: string; open: (url: string) => void }) {
  const all = createMemo(() => blocks(props.text));
  const Inline = (p: { text: string }) => (
    <For each={pieces(p.text)}>
      {(x) =>
        x.kind === "code" ? (
          <code>{x.text}</code>
        ) : x.kind === "bold" ? (
          <strong>{x.text}</strong>
        ) : x.kind === "soft" ? (
          <em>{x.text}</em>
        ) : x.kind === "link" ? (
          <button type="button" class="md-link" title={x.url} onClick={() => props.open(x.url)}>
            {x.text}
          </button>
        ) : (
          x.text
        )
      }
    </For>
  );
  return (
    <div class="md">
      <For each={all()}>
        {(b) => (
          <Switch>
            <Match when={b.kind === "code" && b}>{(x) => <pre>{x().text}</pre>}</Match>
            <Match when={b.kind === "line"}>
              <hr />
            </Match>
            <Match when={b.kind === "head" && b}>
              {(x) => (
                // biome-ignore lint/a11y/useSemanticElements: the level comes from the text
                <div role="heading" aria-level={x().level + 1} class="md-head">
                  <Inline text={x().text} />
                </div>
              )}
            </Match>
            <Match when={b.kind === "item" && b}>
              {(x) => (
                <div class="md-item" style={{ "padding-left": `${x().depth * 18}px` }}>
                  <span class="fg3">
                    {x().done === undefined ? x().mark : x().done ? "☑" : "☐"}
                  </span>
                  <span>
                    <Inline text={x().text} />
                  </span>
                </div>
              )}
            </Match>
            <Match when={b.kind === "quote" && b}>
              {(x) => (
                <blockquote>
                  <Inline text={x().text} />
                </blockquote>
              )}
            </Match>
            <Match when={b.kind === "para" && b}>
              {(x) => (
                <p>
                  <Inline text={x().text} />
                </p>
              )}
            </Match>
          </Switch>
        )}
      </For>
    </div>
  );
}
