/** Memory: what the agents know of the person and the projects, and from where (ADR-0144). */
import { createEffect, createMemo, createSignal, For, on, onMount, Show } from "solid-js";
import { askConfirm } from "../core/confirm";
import {
  checkNotes,
  dropNotes,
  forgetAll,
  fromWord,
  goneWord,
  here,
  KINDS,
  type Kind,
  kindWord,
  many,
  NEW,
  type Note,
  notes,
  odd,
  placeKey,
  places,
  placeWord,
  putNote,
  quietly,
  refresh,
  renewed,
  rootsHere,
  type State,
  stands,
  trouble,
  watchMemory,
} from "../core/memory";
import { openContextMenu } from "../core/menu";
import { showFile } from "../core/os";
import { lastPart } from "../core/places";
import { globsOf } from "../core/rules";
import { has } from "../core/wild";
import { Icon } from "../kit/icons";
import { Rows } from "../kit/Rows";
import { Select } from "../kit/Select";
import { OnOff } from "./agentParts";
import { Bring, TakeOut } from "./memoryBring";
import {
  forget,
  MemoryAsk,
  noteMenu,
  setToBring,
  setToChange,
  setToShare,
  toBring,
  toChange,
  toShare,
} from "./memoryParts";
import { ForTeam } from "./memoryTeam";
import { Thing, ThingGroup, Things } from "./things";
import "./agents.css";
import "./toolsPage.css";
import "./skills.css";
import "./memory.css";

const ANY = "";
type Group = State | "aside";
const GROUPS: [Group, string, string][] = [
  ["on", "Notes", "Agents are told those that fit. The nearer one counts: a project before all."],
  [
    "unsure",
    "Not sure yet",
    "Found by an agent or read from a session. Told to nobody until they come up again, or you keep them.",
  ],
  [
    "aside",
    "Set aside",
    "What they are about is gone from the code. Told to nobody there; they come back by themselves when it does.",
  ],
  ["asleep", "Asleep", "Not used for 90 days, or put aside. Found when an agent looks for them."],
  ["wrong", "Wrong", "Never told, and never noted again."],
];
type Shown =
  | { way: "list" }
  | { way: "note"; note: Note }
  | { way: "bring" }
  | { way: "out" }
  | { way: "team"; note: Note };

export function AgentMemory() {
  const [shown, setShown] = createSignal<Shown>({ way: "list" });
  const [words, setWords] = createSignal("");
  const [kind, setKind] = createSignal<Kind | "">(ANY);
  const [place, setPlace] = createSignal(ANY);
  onMount(() => {
    watchMemory();
    void checkNotes();
  });
  createEffect(
    on(
      [() => rootsHere().join("\n")],
      () => {
        void refresh();
        void checkNotes();
      },
      { defer: true },
    ),
  );
  createEffect(() => {
    const n = notes()?.find((x) => x.id === toChange());
    if (!n) return;
    setToChange(undefined);
    setShown({ way: "note", note: n });
  });
  createEffect(() => {
    const n = notes()?.find((x) => x.id === toShare());
    if (!n) return;
    setToShare(undefined);
    setShown({ way: "team", note: n });
  });
  createEffect(() => {
    if (!toBring()) return;
    setToBring(false);
    setShown({ way: "bring" });
  });
  const list = () => setShown({ way: "list" });
  const all = createMemo(() =>
    (notes() ?? [])
      .filter(
        (n) =>
          (!kind() || n.kind === kind()) &&
          (!place() || placeKey(n) === place()) &&
          (!words().trim() ||
            has(
              `${n.text} ${placeWord(n)} ${n.languages.join(" ")} ${n.files.join(" ")}`.toLowerCase(),
              words().trim().toLowerCase(),
            )),
      )
      .sort((a, b) => b.last.localeCompare(a.last) || a.id.localeCompare(b.id)),
  );
  const of = (s: Group) =>
    all().filter((n) =>
      s === "aside" ? n.state === "on" && n.aside : n.state === s && !(s === "on" && n.aside),
    );
  const anew = (by: HTMLElement) => {
    const r = by.getBoundingClientRect();
    const p = here()?.projects[0];
    openContextMenu(
      r.left,
      r.bottom + 3,
      [
        {
          label: "Write one",
          icon: "edit",
          run: () =>
            setShown({
              way: "note",
              note: {
                ...NEW,
                scope: p ? "project" : "everywhere",
                project: p?.key ?? "",
                organisation: p?.org?.key ?? "",
              },
            }),
        },
        {
          label: "Bring notes along…",
          icon: "dock",
          about: "From other agents here, another assistant, or a file",
          run: () => setShown({ way: "bring" }),
        },
      ],
      { back: by },
    );
  };
  const row = (n: () => Note) => (
    <Thing
      name={n().text}
      sign={<Icon name={n().scope === "project" ? "folder" : "layers"} size={14} />}
      says={[
        goneWord(n()),
        placeWord(n()),
        n().files.length ? `for ${n().files.join(", ")}` : "",
        kindWord(n().kind),
        fromWord(n()),
        n().local ? "only models on this computer" : "",
        ...(n().shared ?? []).map((x) => `in ${x.name} of ${lastPart(x.root)}`),
        n().used ? `used ${n().used}` : "",
      ]
        .filter(Boolean)
        .join(", ")}
      hint={`${n().text}\n${n().project || n().organisation}\nSeen in ${n().seen} ${n().seen === 1 ? "session" : "sessions"}, first ${n().first}, last ${n().last}${goneWord(n()) ? `\n${goneWord(n())}, since ${n().gone?.[0]?.since}` : ""}`}
      dim={n().state !== "on" || n().aside || stands()?.on === false}
      open={() => setShown({ way: "note", note: n() })}
      remove={() => void forget([n()])}
      menu={(x, y, by) =>
        openContextMenu(
          x,
          y,
          noteMenu(n(), () => setShown({ way: "note", note: n() })),
          by ? { back: by } : undefined,
        )
      }
    >
      <Show when={n().state === "unsure"}>
        <button
          type="button"
          class="btn sm"
          aria-label={`Keep ${n().text}`}
          onClick={() => void quietly(putNote({ id: n().id, state: "on" }))}
        >
          Keep
        </button>
        <button
          type="button"
          class="btn ghost sm"
          aria-label={`Don't keep ${n().text}`}
          onClick={() => void quietly(dropNotes([n().id]))}
        >
          Don't keep
        </button>
      </Show>
      <Show when={n().state === "on" && renewed(n())}>
        {(text) => (
          <button
            type="button"
            class="btn sm"
            title={text()}
            aria-label={`Use the new name in ${n().text}`}
            onClick={() => void quietly(putNote({ id: n().id, text: text() }))}
          >
            Use the new name
          </button>
        )}
      </Show>
      <Show when={n().state === "on" && n().aside}>
        <button
          type="button"
          class="btn sm"
          aria-label={`${n().text} still holds`}
          onClick={() => void quietly(putNote({ id: n().id, holds: true }))}
        >
          It still holds
        </button>
      </Show>
    </Thing>
  );
  const everything = async () => {
    const yes = await askConfirm({
      title: "Forget everything?",
      body: `All ${many(notes()?.length ?? 0)}, their words of before and what was learned on the way are deleted from this computer. This cannot be taken back.`,
      action: "Forget all",
    });
    if (yes) await quietly(forgetAll());
  };
  return (
    <Show
      when={shown().way === "list"}
      fallback={
        <div class="scroll">
          <Show when={shown()} keyed>
            {(s) =>
              s.way === "note" ? (
                <Edit of={s.note} done={list} />
              ) : s.way === "team" ? (
                <ForTeam of={s.note} done={list} />
              ) : s.way === "bring" ? (
                <Bring done={list} />
              ) : (
                <TakeOut notes={all()} all={notes() ?? []} done={list} />
              )
            }
          </Show>
        </div>
      }
    >
      <div class="scroll">
        <div class="things-page">
          <Show when={trouble()}>
            <p class="s-danger">{trouble()}</p>
          </Show>
          <Show when={stands()?.on === false}>
            <p class="view-empty">
              Memory is off: agents are told none of this and keep nothing. It is switched on in
              Settings, Memory.
            </p>
          </Show>
          <div class="skills-search">
            <Icon name="search" size={14} />
            <input
              aria-label="Search the notes"
              placeholder="Search the notes"
              spellcheck={false}
              value={words()}
              onInput={(e) => setWords(e.currentTarget.value)}
            />
            <div class="memory-filter">
              <Select
                label="Where they hold"
                value={place()}
                quiet
                options={[
                  { value: ANY, label: "Any place" },
                  ...[...places()].map(([value, p]) => ({ value, label: placeWord(p) })),
                ]}
                onChange={setPlace}
              />
              <Select
                label="What they are about"
                value={kind()}
                quiet
                options={[
                  { value: ANY, label: "All kinds" },
                  ...KINDS.map(([value, label]) => ({ value, label })),
                ]}
                onChange={(v) => setKind(v as Kind)}
              />
            </div>
          </div>
          <Things label="Memory">
            <Show when={stands()?.asks.length}>
              <ThingGroup
                title="For you to say"
                says="Until you do, each holds only in its project. At most three a day are asked beside a session."
                count={stands()?.asks.length}
              >
                <For each={stands()?.asks}>{(q) => <MemoryAsk q={q} />}</For>
              </ThingGroup>
            </Show>
            <For each={GROUPS}>
              {([state, title, says]) => (
                <Show when={state === "on" || of(state).length}>
                  <ThingGroup
                    title={title}
                    says={says}
                    count={of(state).length}
                    add={state === "on" ? { label: "New note", run: anew, menu: true } : undefined}
                    end={
                      <Show when={state === "on" && notes()?.length}>
                        <button
                          type="button"
                          class="btn ghost sm"
                          onClick={() => setShown({ way: "out" })}
                        >
                          Take out…
                        </button>
                      </Show>
                    }
                  >
                    <Show
                      when={of(state).length}
                      fallback={
                        <Show when={notes()}>
                          <p class="thing-none">
                            {notes()?.length
                              ? "None like that."
                              : "None yet. Say “Remember that tests use AssertJ” to any agent, and all of them know it. What you correct twice is noted by itself."}
                          </p>
                        </Show>
                      }
                    >
                      <div class="memory-note">
                        <Rows each={of(state)} by={(n) => n.id}>
                          {(n) => row(n)}
                        </Rows>
                      </div>
                    </Show>
                  </ThingGroup>
                </Show>
              )}
            </For>
          </Things>
          <For each={odd()}>
            {(f) => <p class="s-warn">{f} in the folder of the notes cannot be read as one.</p>}
          </For>
          <Show when={notes()?.length}>
            <div class="skills-line">
              <span class="meta grow">
                Files on this computer. The few that fit go to the maker of the agent with your
                message, as all of it does.
              </span>
              <Show when={stands()?.folder}>
                {(f) => (
                  <button type="button" class="btn ghost sm" onClick={() => void showFile(f())}>
                    Show the files
                  </button>
                )}
              </Show>
              <button type="button" class="btn ghost sm" onClick={() => void everything()}>
                Forget all…
              </button>
            </div>
          </Show>
        </div>
      </div>
    </Show>
  );
}

function Edit(props: { of: Note; done: () => void }) {
  const first = props.of;
  const [n, setN] = createSignal<Note>({ ...first });
  const [lang, setLang] = createSignal(first.languages.join(", "));
  const [files, setFiles] = createSignal(first.files.join(", "));
  const [why, setWhy] = createSignal("");
  const put = (more: Partial<Note>) => setN({ ...n(), ...more });
  const all = createMemo(() => {
    const p = places();
    if (!p.has(placeKey(n()))) p.set(placeKey(n()), n());
    return p;
  });
  const save = async () => {
    try {
      const { id, text, kind, scope, project, organisation, local } = n();
      const languages = lang()
        .split(/[,\s]+/)
        .filter(Boolean);
      const moved = !id || placeKey(n()) !== placeKey(first);
      await putNote({
        ...{ id, text, kind, local, languages, files: globsOf(files()) },
        ...(moved ? { scope, project, organisation } : {}),
      });
      props.done();
    } catch (e) {
      setWhy(e instanceof Error ? e.message : String(e));
    }
  };
  return (
    <form
      class="skills-edit memory-edit"
      aria-label={first.id ? "Change a note" : "New note"}
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
      onKeyDown={(e) => {
        if (e.key === "s" && (e.metaKey || e.ctrlKey)) {
          e.preventDefault();
          e.stopPropagation();
          void save();
        } else if (e.key === "Escape") {
          e.stopPropagation();
          props.done();
        }
      }}
    >
      <textarea
        class="input"
        aria-label="The note"
        placeholder="One thing in one or two sentences, with the reason. Such as: Tests use AssertJ, not Hamcrest, because it reads better in reviews."
        maxlength={600}
        ref={(el) => requestAnimationFrame(() => el.focus())}
        value={n().text}
        onInput={(e) => put({ text: e.currentTarget.value })}
      />
      <div class="skills-line">
        <Select
          label="Where it holds"
          value={placeKey(n())}
          options={[...all()].map(([value, p]) => ({
            value,
            label: placeWord(p),
            about: p.scope === "everywhere" ? "Every project" : p.project || p.organisation,
          }))}
          onChange={(v) => {
            const p = all().get(v);
            if (!p) return;
            // Where it came from is kept, so that it can be made narrower again.
            put({
              scope: p.scope,
              project: p.project || n().project,
              organisation: p.organisation || n().organisation,
            });
          }}
        />
        <Select
          label="What it is about"
          value={n().kind}
          options={KINDS.map(([value, label]) => ({ value, label }))}
          onChange={(v) => put({ kind: v as Kind })}
        />
        <input
          class="input grow"
          aria-label="Only for languages"
          placeholder="Only for languages like java, kotlin (empty: all)"
          spellcheck={false}
          value={lang()}
          onInput={(e) => setLang(e.currentTarget.value)}
        />
      </div>
      <div class="skills-line">
        <input
          class="input grow"
          aria-label="Only for files like"
          placeholder="Only for files like *Test.java, **/controller/** (empty: all)"
          spellcheck={false}
          value={files()}
          onInput={(e) => setFiles(e.currentTarget.value)}
        />
      </div>
      <div class="skills-line">
        <span class="grow">
          Only for models on this computer
          <span class="meta"> It never goes to an agent whose model runs elsewhere.</span>
        </span>
        <OnOff
          label="Only for models on this computer"
          on={n().local}
          set={(local) => put({ local })}
        />
      </div>
      <Show when={why()}>
        <p class="s-danger" role="alert">
          {why()}
        </p>
      </Show>
      <div class="skills-line">
        <Show when={first.id}>
          <button
            type="button"
            class="btn ghost"
            onClick={() => void forget([first]).then(() => props.done())}
          >
            Forget…
          </button>
        </Show>
        <span class="grow" />
        <button type="button" class="btn" onClick={props.done}>
          Cancel
        </button>
        <button type="submit" class="btn primary" disabled={!n().text.trim()}>
          Keep it
        </button>
      </div>
    </form>
  );
}
