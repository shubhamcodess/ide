/** Nothing is open: the ways to open code, each with what it does, and what was open before. */
import { createSignal, For, onMount, Show } from "solid-js";
import { runCommand } from "../core/commands";
import { ago } from "../core/estate";
import { type Before, closedBefore, forget, look, openPlace, sayLook, tidy } from "../core/places";
import { Icon } from "../kit/icons";
import { Keys } from "../kit/Keys";
import { Way } from "../shell/PlaceSheet";

/** Folders that were open before; also on Home. */
export function Earlier(props: { title: string }) {
  /** What each one is now; asked once, as a folder may have gone since. */
  const [now, setNow] = createSignal<Record<string, { says: string; gone: boolean }>>({});
  onMount(() => {
    for (const b of closedBefore())
      void look(b.root).then(
        (l) =>
          setNow((n) => ({ ...n, [b.root]: { says: sayLook(l), gone: l.kind === "missing" } })),
        () => {},
      );
  });
  return (
    <Show when={closedBefore().length}>
      <section class="earlier" aria-label={props.title}>
        <h3 class="earlier-title">{props.title}</h3>
        <For each={closedBefore()}>
          {(b: Before) => (
            <div class="earlier-row" classList={{ gone: now()[b.root]?.gone }}>
              <button
                type="button"
                class="earlier-open"
                title={b.root}
                onClick={() => void openPlace(b.root)}
              >
                <Icon name="folder" size={14} />
                <span class="strong truncate">{b.name}</span>
                <span class="meta truncate grow">{tidy(b.root)}</span>
                <span class="meta">{now()[b.root]?.says ?? ""}</span>
                <span class="meta num earlier-when">{ago(b.at / 1000)}</span>
              </button>
              <button
                type="button"
                class="icon-btn"
                aria-label={`Take ${b.name} off this list`}
                title="Take off this list; the files stay"
                onClick={() => forget(b.root)}
              >
                <Icon name="close" size={12} />
              </button>
            </div>
          )}
        </For>
      </section>
    </Show>
  );
}

const FOOT = [
  { label: "All commands", id: "ui.palette.commands" },
  { label: "Settings", id: "ui.settings.open" },
  { label: "Keys", id: "ui.keymap.open" },
  { label: "Colour theme", id: "ui.theme.pick" },
];

export function Welcome() {
  return (
    <div class="welcome-page">
      <div class="welcome-col">
        <h2 class="home-title">Open your code</h2>
        <div class="ways">
          <Way
            icon="folder"
            label="Open a folder"
            onClick={() => runCommand("workspace.openFolder")}
            keys={<Keys command="workspace.openFolder" />}
          >
            One project, or a folder with many. Nothing is copied or moved.
          </Way>
          <Way
            icon="plus"
            label="New organisation"
            onClick={() => runCommand("workspace.new")}
            keys={<Keys command="workspace.new" />}
          >
            A folder for projects that belong together. Then clone or move them in.
          </Way>
          <Way
            icon="list"
            label="Get projects from GitHub"
            onClick={() => runCommand("ui.open.catalog")}
            keys={<Keys command="ui.open.catalog" />}
          >
            Sign in, tick the repositories you work on, and choose where they go.
          </Way>
        </div>
        <Earlier title="Open again" />
        <div class="welcome-foot">
          <For each={FOOT}>
            {(f) => (
              <button type="button" class="hc-link" onClick={() => runCommand(f.id)}>
                {f.label}
              </button>
            )}
          </For>
        </div>
      </div>
    </div>
  );
}
