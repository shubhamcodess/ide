/** Memory where one works: the question beside a session, and its part in the session panel. */
import { createSignal, For, onMount, Show } from "solid-js";
import { openPage } from "../core/agents";
import type { Session } from "../core/agentText";
import { askConfirm } from "../core/confirm";
import {
  type Ask,
  answerAsk,
  backTo,
  dropNotes,
  fromWord,
  type Note,
  notes,
  notForTeam,
  placeWord,
  putNote,
  quietly,
  setMemory,
  stands,
  watchMemory,
} from "../core/memory";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { Icon } from "../kit/icons";
import { OnOff } from "./agentParts";
import "./memory.css";

/** One question with its answers. Nothing waits for it. */
export function MemoryAsk(props: { q: Ask }) {
  const [sent, setSent] = createSignal(false);
  const q = () => props.q;
  const ways = (): [string, string][] =>
    q().about === "account"
      ? [
          ["yes", "Give it"],
          ["no", "No"],
        ]
      : [
          ["project", `Only ${q().project}`],
          ...(q().organisation
            ? [["organisation", `All of ${q().organisation}`] as [string, string]]
            : []),
          ["everywhere", "Everywhere"],
          ["drop", "Don't keep"],
        ];
  return (
    <fieldset class="memory-ask" aria-label="Where a note holds">
      <p>
        <Show
          when={q().about === "place"}
          fallback={
            <>
              May <span class="strong">{q().account}</span> get the notes of{" "}
              <span class="strong">{q().organisation}</span>? It has a sign-in of its own.
            </>
          }
        >
          Noted for {q().project}: <span class="strong">{q().text}</span>{" "}
          {q().notes.length > 1 ? "You said the same in another project. " : ""}Does it hold
          elsewhere, too?
        </Show>
      </p>
      <div class="memory-ask-ways">
        <For each={ways()}>
          {([id, title]) => (
            <button
              type="button"
              class="btn sm"
              disabled={sent()}
              onClick={() => {
                setSent(true);
                void quietly(answerAsk(q().id, id)).finally(() => setSent(false));
              }}
            >
              {title}
            </button>
          )}
        </For>
      </div>
    </fieldset>
  );
}

/** What came up in this session, one at a time. The others wait on the page. */
export function AsksHere(props: { chat: string }) {
  onMount(watchMemory);
  const first = () => stands()?.asks.find((a) => a.chat === props.chat && a.shown);
  return (
    <Show when={first()} keyed>
      {(q) => <MemoryAsk q={q} />}
    </Show>
  );
}

export async function forget(list: Note[]) {
  const one = list.length === 1 ? list[0] : undefined;
  const yes = await askConfirm({
    title: one ? "Forget this note?" : `Forget ${list.length} notes?`,
    body: `${one ? `“${one.text}” ` : "They "}${one ? "is" : "are"} deleted from this computer, with the words of before. What was said in sessions stays there.`,
    action: "Forget",
  });
  if (yes) await quietly(dropNotes(list.map((n) => n.id)));
}

/** What one can do with a note, on the page and in the panel. */
export const noteMenu = (n: Note, change: () => void): MenuEntry[] => [
  { label: "Change it…", icon: "edit", run: change },
  ...(n.state === "on"
    ? []
    : [
        {
          label: "Keep it",
          icon: "check" as const,
          run: () => void quietly(putNote({ id: n.id, state: "on" })),
        },
      ]),
  ...(n.before
    ? [
        {
          label: "Bring back the words before",
          icon: "back" as const,
          run: () => void quietly(backTo(n.id)),
        },
      ]
    : []),
  ...(n.holds || n.gone?.length
    ? [
        {
          label: "It holds, whatever the code has",
          about: "It is not looked up in the code any more",
          checked: !!n.holds,
          run: () => void quietly(putNote({ id: n.id, holds: !n.holds })),
        },
      ]
    : []),
  {
    label: "Put it into the project, for the team…",
    icon: "team",
    about: "A line in its AGENTS.md, as a change you review",
    disabled: !!notForTeam(n),
    reason: notForTeam(n),
    run: () => shareWithTeam(n.id),
  },
  {
    label: "Only for models on this computer",
    checked: n.local,
    run: () => void quietly(putNote({ id: n.id, local: !n.local })),
  },
  {
    label: "It is wrong",
    about: "No agent is told it, and none notes it again",
    checked: n.state === "wrong",
    run: () => void quietly(putNote({ id: n.id, state: n.state === "wrong" ? "on" : "wrong" })),
  },
  "-",
  { label: "Forget…", danger: true, run: () => void forget([n]) },
];
/** The note that the page opens next. */
export const [toChange, setToChange] = createSignal<string>();
/** The note that the page shows as a line for the team next. */
export const [toShare, setToShare] = createSignal<string>();
const shareWithTeam = (id: string) => {
  setToShare(id);
  openPage("memory");
};
/** The page begins with bringing notes along. */
export const [toBring, setToBring] = createSignal(false);
export const bringNotes = () => {
  setToBring(true);
  openPage("memory");
};
export const changeNote = (id: string) => {
  setToChange(id);
  openPage("memory");
};

const notesOf = (ids: readonly string[]) =>
  ids.flatMap((id) => notes()?.find((n) => n.id === id) ?? []);

/** The part of the session panel: what went to it, and what came of it. */
export function MemoryPart(props: { s: Session }) {
  onMount(watchMemory);
  const m = () => props.s.memory;
  const used = () => notesOf((m()?.used ?? []).filter((id) => !(m()?.learned ?? []).includes(id)));
  const list = (title: string, all: () => Note[]) => (
    <Show when={all().length}>
      <p class="sp-row meta">{title}</p>
      <For each={all()}>
        {(n) => (
          <div class="sp-note">
            <p title={`${placeWord(n)}, ${fromWord(n)}`}>
              {n.text}
              <Show when={n.state !== "on"}>
                <span class="meta"> {n.state === "unsure" ? "Not sure yet" : n.state}</span>
              </Show>
            </p>
            <button
              type="button"
              class="icon-btn"
              title="Wrong, change, forget"
              aria-label={`More for ${n.text}`}
              aria-haspopup="menu"
              onClick={(e) => {
                const r = e.currentTarget.getBoundingClientRect();
                openContextMenu(
                  r.right,
                  r.bottom + 3,
                  noteMenu(n, () => changeNote(n.id)),
                  { back: e.currentTarget },
                );
              }}
            >
              <Icon name="more" size={14} />
            </button>
          </div>
        )}
      </For>
    </Show>
  );
  return (
    <>
      {list("Learned here", () => notesOf(m()?.learned ?? []))}
      {list("Told to the agent", used)}
      <div class="sp-row">
        <span class="grow">Memory in this session</span>
        <OnOff
          label="Memory in this session"
          on={!m()?.off}
          set={(on) => void setMemory(props.s.chat, on)}
        />
      </div>
      <div class="sp-acts">
        <button type="button" class="btn ghost sm" onClick={() => openPage("memory")}>
          All notes…
        </button>
      </div>
    </>
  );
}
