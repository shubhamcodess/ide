/** The lists of plugins: what they name, read when one asks for it. */

import { createSignal, For, Show } from "solid-js";
import { ago } from "../core/estate";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { lastPart, tidy } from "../core/places";
import { type Entry, LISTS, type ListOf, lists, readLists, saidOf } from "../core/plugins";
import { locked, savePref } from "../core/prefs";
import { has } from "../core/wild";
import { Icon } from "../kit/icons";
import { Bring } from "./bring";
import { Thing, ThingGroup } from "./things";

const FIRST = 6;
export const isLocked = () => locked().some((l) => l === LISTS || LISTS.startsWith(`${l}.`));

export function PluginLists(props: {
  words: string;
  /** Fetches one to look at it. */
  look: (list: string, e: Entry) => Promise<void>;
  /** The one that is looked at, as `list name`. */
  shown: string;
}) {
  const [adding, setAdding] = createSignal(false);
  const [busy, setBusy] = createSignal("");
  const [open, setOpen] = createSignal<string[]>([]);
  const save = async (to: string[]) => {
    if (await savePref(LISTS, to)) await readLists();
  };
  const named = () => lists().map((l) => l.source);
  const doing = async (what: string, work: () => Promise<unknown>) => {
    setBusy(what);
    try {
      await work();
    } catch (e) {
      notify({ kind: "error", text: saidOf(e) });
    }
    setBusy("");
  };
  const fits = (e: Entry) => {
    const all = `${e.name} ${e.title} ${e.about} ${e.category} ${e.author}`.toLowerCase();
    return props.words
      .toLowerCase()
      .split(/\s+/)
      .every((w) => has(all, w));
  };
  const some = (l: ListOf) => l.plugins.filter(fits);
  const all = (l: ListOf) => open().includes(l.source);
  const seen = (l: ListOf) => (all(l) ? some(l) : some(l).slice(0, FIRST));
  return (
    <>
      <Show when={adding()}>
        <Bring
          label="Add a list"
          example="https://github.com/team/plugins"
          says="A list is a repository or folder with a file marketplace.json."
          look={async (from) => {
            if (!named().includes(from)) {
              await readLists(from);
              await save([...named().filter((s) => s !== from), from]);
            }
            setAdding(false);
          }}
          close={() => setAdding(false)}
        />
      </Show>
      <For each={named()}>
        {(source) => {
          const l = () =>
            lists().find((x) => x.source === source) ?? { source, read: null, plugins: [] };
          return (
            <Show when={!props.words || some(l()).length}>
              <ThingGroup
                title={l().name || lastPart(source) || source}
                says={
                  l().read
                    ? [l().about?.replace(/\.?$/, "."), `Read ${ago((l().read ?? 0) / 1000)}.`]
                        .filter((x) => x && x !== ".")
                        .join(" ")
                    : "Not read yet. It is fetched when you ask for it."
                }
                sign={<Icon name="list" size={14} />}
                count={l().plugins.length}
                end={
                  <button
                    type="button"
                    class="icon-btn"
                    aria-label={`More for the list ${l().name || source}`}
                    title={tidy(source)}
                    aria-haspopup="menu"
                    disabled={!!busy()}
                    onClick={(e) => {
                      const b = e.currentTarget.getBoundingClientRect();
                      openContextMenu(
                        b.right,
                        b.bottom,
                        [
                          {
                            label: "Read it again",
                            icon: "reload",
                            run: () => void doing(source, () => readLists(source)),
                          },
                          {
                            label: "Remove the list",
                            danger: true,
                            disabled: isLocked(),
                            run: () => void save(named().filter((s) => s !== source)),
                          },
                        ],
                        { back: e.currentTarget },
                      );
                    }}
                  >
                    <Icon name="more" size={14} />
                  </button>
                }
              >
                <Show when={!l().read}>
                  <p class="thing-none">
                    <button
                      type="button"
                      class="btn sm"
                      disabled={!!busy()}
                      onClick={() => void doing(source, () => readLists(source))}
                    >
                      {busy() === source ? "Reading…" : "Read it"}
                    </button>
                  </p>
                </Show>
                <For each={seen(l())}>
                  {(e) => {
                    const id = `${source} ${e.name}`;
                    return (
                      <Thing
                        name={e.title}
                        kind={[e.version, e.category].filter(Boolean).join(", ")}
                        sign={<Icon name="plugin" size={14} />}
                        says={e.cannot ? `Not here: ${e.cannot}` : e.about}
                        hint={[e.about, e.author && `By ${e.author}`].filter(Boolean).join("\n")}
                        dim={!!e.cannot}
                        chosen={props.shown === id}
                      >
                        <Show when={!e.cannot}>
                          <button
                            type="button"
                            class="btn sm"
                            aria-label={`Look at ${e.title} of the list`}
                            disabled={!!busy()}
                            onClick={() => void doing(id, () => props.look(source, e))}
                          >
                            {busy() === id ? "Fetching…" : e.had ? "You have it" : "Look…"}
                          </button>
                        </Show>
                      </Thing>
                    );
                  }}
                </For>
                <Show when={some(l()).length > FIRST}>
                  <p class="thing-none">
                    <button
                      type="button"
                      class="link"
                      onClick={() =>
                        setOpen(all(l()) ? open().filter((s) => s !== source) : [...open(), source])
                      }
                    >
                      {all(l()) ? "Show fewer" : `Show all ${some(l()).length}`}
                    </button>
                  </p>
                </Show>
              </ThingGroup>
            </Show>
          );
        }}
      </For>
      <Show when={!props.words && !isLocked()}>
        <p class="plugin-more">
          <button type="button" class="btn sm" onClick={() => setAdding(true)}>
            <Icon name="plus" size={13} />
            Add a list of plugins
          </button>
        </p>
      </Show>
    </>
  );
}
