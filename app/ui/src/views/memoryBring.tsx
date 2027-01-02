/** Bringing notes along, and taking them out (ADR-0144, part 2). */
import { createMemo, createSignal, For, Show } from "solid-js";
import {
  found,
  type Item,
  kindWord,
  look,
  many,
  type Note,
  nameOfPlace,
  PROMPT,
  placeKey,
  places,
  placeWord,
  type Source,
  take,
  takeOut,
} from "../core/memory";
import { notify } from "../core/notify";
import { copyToClipboard } from "../core/os";
import { tidy } from "../core/places";
import { Icon } from "../kit/icons";
import { loaded } from "../kit/loaded";
import { Select } from "../kit/Select";
import { Group } from "./agentParts";

const saidOf = (e: unknown) => (e instanceof Error ? e.message : String(e));
const WORD: Record<Item["is"], string> = {
  new: "",
  known: "Known already",
  like: "Like",
  clash: "Says the opposite of",
  no: "Not taken",
};
const CHOOSE = "";

export function Bring(props: { done: () => void }) {
  const [items, setItems] = createSignal<Item[]>();
  const [why, setWhy] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const read = async (q: Parameters<typeof look>[0]) => {
    setBusy(true);
    setWhy("");
    try {
      const all = await look(q);
      if (all.length) setItems(all);
      else setWhy("There is nothing in it that could be a note.");
    } catch (e) {
      setWhy(saidOf(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div class="things-page">
      <Show when={why()}>
        <p class="s-danger" role="alert">
          {why()}
        </p>
      </Show>
      <Show when={items()} fallback={<Ways read={read} busy={busy()} done={props.done} />} keyed>
        {(all) => <Ticks items={all} back={() => setItems(undefined)} done={props.done} />}
      </Show>
    </div>
  );
}

function Ways(props: {
  read: (q: Parameters<typeof look>[0]) => void;
  busy: boolean;
  done: () => void;
}) {
  const sources = loaded(() => ({}), found);
  const [on, setOn] = createSignal<readonly string[]>([]);
  const [text, setText] = createSignal("");
  const [file, setFile] = createSignal<{ name: string; data: string }>();
  const [password, setPassword] = createSignal("");
  let picker: HTMLInputElement | undefined;
  const whose = (s: Source) =>
    s.project ? nameOfPlace(s.project) : s.other ? `a project that is not open (${s.other})` : "";
  const open = async (f: File | undefined) => {
    if (!f) return;
    const bytes = new Uint8Array(await f.arrayBuffer());
    let all = "";
    for (let i = 0; i < bytes.length; i += 0x8000)
      all += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    setFile({ name: f.name, data: btoa(all) });
  };
  return (
    <div class="tools-page things">
      <Group
        title="From agents on this computer"
        says="Only what you tick is read. Their own files are never changed."
      >
        <Show
          when={sources()?.length}
          fallback={<p class="thing-none">{sources() ? "None was found." : "Looking…"}</p>}
        >
          <For each={sources()}>
            {(s) => (
              <div class="memory-tick">
                <label>
                  <input
                    type="checkbox"
                    checked={on().includes(s.path)}
                    onChange={(e) =>
                      setOn(
                        e.currentTarget.checked
                          ? [...on(), s.path]
                          : on().filter((p) => p !== s.path),
                      )
                    }
                  />
                  <span>
                    {[s.app, whose(s)].filter(Boolean).join(", ")}
                    <span class="meta"> {tidy(s.path)}</span>
                  </span>
                </label>
                <span class="meta num">{s.notes}</span>
              </div>
            )}
          </For>
          <div class="memory-way">
            <div class="skills-line">
              <button
                type="button"
                class="btn"
                disabled={!on().length || props.busy}
                onClick={() => props.read({ files: [...on()] })}
              >
                Look at what is ticked
              </button>
            </div>
          </div>
        </Show>
      </Group>
      <Group
        title="From another assistant"
        says="Copy this, paste it there, and bring its answer back. Any other text is cut by its points and paragraphs."
      >
        <div class="memory-way">
          <pre class="memory-prompt selectable">{PROMPT}</pre>
          <div class="skills-line">
            <button
              type="button"
              class="btn sm"
              onClick={() =>
                void copyToClipboard(PROMPT).then(() =>
                  notify({ kind: "success", text: "Copied." }),
                )
              }
            >
              <Icon name="copy" size={13} />
              Copy
            </button>
          </div>
          <textarea
            class="input"
            aria-label="Its answer"
            placeholder="Paste its answer here"
            value={text()}
            onInput={(e) => setText(e.currentTarget.value)}
          />
          <div class="skills-line">
            <button
              type="button"
              class="btn"
              disabled={!text().trim() || props.busy}
              onClick={() => props.read({ text: text() })}
            >
              Look at the answer
            </button>
          </div>
        </div>
      </Group>
      <Group title="From a file" says="One that was taken out here, or a text.">
        <div class="memory-way">
          <div class="skills-line">
            <button type="button" class="btn sm" onClick={() => picker?.click()}>
              {file()?.name ?? "Choose a file…"}
            </button>
            <input
              type="file"
              aria-label="A file with notes"
              accept=".zip,.locked,.md,.txt"
              hidden
              ref={(el) => {
                picker = el;
              }}
              onChange={(e) => void open(e.currentTarget.files?.[0])}
            />
            <input
              class="input"
              type="password"
              aria-label="Password of the file"
              placeholder="Password, if it has one"
              autocomplete="off"
              value={password()}
              onInput={(e) => setPassword(e.currentTarget.value)}
            />
            <button
              type="button"
              class="btn"
              disabled={!file() || props.busy}
              onClick={() => props.read({ data: file()?.data, password: password() })}
            >
              Look at the file
            </button>
          </div>
        </div>
      </Group>
      <div class="skills-line">
        <span class="grow" />
        <button type="button" class="btn" onClick={props.done}>
          Back to the notes
        </button>
      </div>
    </div>
  );
}

/** What was found, to be ticked. Nothing is kept before. */
function Ticks(props: { items: Item[]; back: () => void; done: () => void }) {
  const [on, setOn] = createSignal<readonly number[]>(
    props.items.flatMap((i, n) => (i.is === "new" && !i.place ? [n] : [])),
  );
  const [at, setAt] = createSignal<Record<number, string>>({});
  const [why, setWhy] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const all = createMemo(() => {
    const m = places();
    for (const i of props.items) if (!i.place) m.set(placeKey(i.note), i.note);
    return m;
  });
  const placeOf = (i: Item, n: number) => at()[n] ?? (i.place ? CHOOSE : placeKey(i.note));
  const ready = () => on().every((n) => placeOf(props.items[n] as Item, n) !== CHOOSE);
  const tick = (n: number, is: boolean) => setOn(is ? [...on(), n] : on().filter((x) => x !== n));
  const save = async () => {
    setBusy(true);
    try {
      const list = on().map((n) => {
        const i = props.items[n] as Item;
        const p = all().get(placeOf(i, n));
        const { scope, project, organisation } = p ?? i.note;
        return {
          note: {
            ...i.note,
            scope,
            project: project || i.note.project,
            organisation: organisation || i.note.organisation,
          },
          // The newer words take the place of the opposite ones.
          instead: i.is === "clash" ? i.like?.id : undefined,
        };
      });
      const r = await take(list);
      notify({
        kind: r.left.length ? "info" : "success",
        text: `${many(r.ids.length)} kept.${r.left.length ? ` ${r.left.length} not: ${r.left[0]?.why}.` : ""}`,
      });
      props.done();
    } catch (e) {
      setWhy(saidOf(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div class="tools-page things">
      <Group
        title="What was found"
        says="Ticked ones become notes that count at once. Nothing else is kept."
        count={props.items.length}
      >
        <For each={props.items}>
          {(i, n) => (
            <div class="memory-tick">
              <label>
                <input
                  type="checkbox"
                  disabled={i.is === "no"}
                  checked={on().includes(n())}
                  onChange={(e) => tick(n(), e.currentTarget.checked)}
                />
                <span>
                  {i.note.text || "A text that is not shown"}
                  <span class="meta">
                    {" "}
                    {[kindWord(i.note.kind), i.from, i.named ? `for ${i.named}` : ""]
                      .filter(Boolean)
                      .join(", ")}
                  </span>
                  <Show when={WORD[i.is]}>
                    <p classList={{ "s-warn": i.is === "clash" || i.is === "no", meta: true }}>
                      {WORD[i.is]}
                      {i.is === "no" ? `: ${i.why}` : ""}
                      {i.is === "like" || i.is === "clash" ? ` “${i.like?.text}”` : ""}
                    </p>
                  </Show>
                </span>
              </label>
              <Show when={i.is !== "no"}>
                <Select
                  label={`Where it holds: ${i.note.text}`}
                  value={placeOf(i, n())}
                  empty="Where?"
                  options={[...all()].map(([value, p]) => ({ value, label: placeWord(p) }))}
                  onChange={(v) => {
                    setAt({ ...at(), [n()]: v });
                    if (!on().includes(n())) tick(n(), true);
                  }}
                />
              </Show>
            </div>
          )}
        </For>
      </Group>
      <Show when={why()}>
        <p class="s-danger" role="alert">
          {why()}
        </p>
      </Show>
      <div class="skills-line">
        <span class="meta grow">{ready() ? "" : "Say where each ticked one holds."}</span>
        <button type="button" class="btn" onClick={props.back}>
          Back
        </button>
        <button
          type="button"
          class="btn primary"
          disabled={!on().length || !ready() || busy()}
          onClick={() => void save()}
        >
          Keep {many(on().length)}
        </button>
      </div>
    </div>
  );
}

export function TakeOut(props: { notes: Note[]; all: Note[]; done: () => void }) {
  const some = () => props.notes.length < props.all.length;
  const [which, setWhich] = createSignal(some() ? "shown" : "all");
  const [way, setWay] = createSignal<"zip" | "text">("zip");
  const [password, setPassword] = createSignal("");
  const [why, setWhy] = createSignal("");
  const list = () => (which() === "shown" ? props.notes : props.all);
  const go = async () => {
    setWhy("");
    try {
      if (await takeOut({ ids: list().map((n) => n.id), way: way(), password: password() }))
        props.done();
    } catch (e) {
      setWhy(saidOf(e));
    }
  };
  return (
    <form
      class="skills-edit memory-edit"
      aria-label="Take notes out"
      onSubmit={(e) => {
        e.preventDefault();
        void go();
      }}
    >
      <div class="skills-line">
        <Show when={some()}>
          <Select
            label="Which notes"
            value={which()}
            options={[
              { value: "shown", label: `Those the search shows, ${props.notes.length}` },
              { value: "all", label: `All ${props.all.length}` },
            ]}
            onChange={setWhich}
          />
        </Show>
        <Select
          label="As what"
          value={way()}
          options={[
            { value: "zip", label: "A file", about: "A ZIP of the same Markdown files" },
            { value: "text", label: "A text", about: "Copied, to paste into another assistant" },
          ]}
          onChange={(v) => setWay(v as "zip" | "text")}
        />
        <Show when={way() === "zip"}>
          <input
            class="input grow"
            type="password"
            aria-label="Password"
            placeholder="Password, if you want one"
            autocomplete="new-password"
            value={password()}
            onInput={(e) => setPassword(e.currentTarget.value)}
          />
        </Show>
      </div>
      <Show when={way() === "zip" && password()}>
        <p class="s-warn">
          Without this password nobody can open it, and it cannot be found again.
        </p>
      </Show>
      <Show when={why()}>
        <p class="s-danger" role="alert">
          {why()}
        </p>
      </Show>
      <div class="skills-line">
        <span class="grow" />
        <button type="button" class="btn" onClick={props.done}>
          Cancel
        </button>
        <button type="submit" class="btn primary" disabled={!list().length}>
          {way() === "zip" ? "Save" : "Copy"} {many(list().length)}
        </button>
      </div>
    </form>
  );
}
