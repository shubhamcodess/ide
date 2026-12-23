/**
 * My work (U4f): the update of a day from what was done and noted, and the
 * timeline of all days, by repository and ticket.
 */
import { createMemo, createSignal, For, onCleanup, onMount, Show } from "solid-js";
import { failed } from "../core/access";
import { setSettingsAt } from "../core/commands";
import { openView } from "../core/layout";
import { notify } from "../core/notify";
import { copyToClipboard } from "../core/os";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import {
  byDay,
  dayName,
  dayOf,
  type Entry,
  type Note,
  type NoteKind,
  offsetOf,
  shift,
} from "../core/work";
import { gitTick } from "../editor/state";
import { Icon } from "../kit/icons";
import { Choice } from "./Choice";

interface Daily {
  date: string;
  text: string;
  done: { repo: string | null; items: string[] }[];
  notes: Note[];
  next: Note[];
  blockers: Note[];
}
const KIND: Record<NoteKind, string> = { note: "Note", next: "Next step", blocker: "Blocker" };
const STEP = 200;
const clock = (ts: string) =>
  new Date(ts).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

export function Work() {
  const [tab, setTab] = createSignal<"day" | "all">("day");
  /** Work done and notes written elsewhere show when the window is looked at again. */
  const [tick, setTick] = createSignal(0);
  const again = () => setTick(tick() + 1);
  onMount(() => {
    window.addEventListener("focus", again);
    onCleanup(() => window.removeEventListener("focus", again));
  });
  return (
    <div class="home work">
      <div class="work-bar">
        <div class="segmented">
          <button
            type="button"
            class="btn sm"
            classList={{ on: tab() === "day" }}
            aria-pressed={tab() === "day"}
            onClick={() => setTab("day")}
          >
            Daily update
          </button>
          <button
            type="button"
            class="btn sm"
            classList={{ on: tab() === "all" }}
            aria-pressed={tab() === "all"}
            onClick={() => setTab("all")}
          >
            Timeline
          </button>
        </div>
      </div>
      <Show when={tab() === "day"} fallback={<All tick={tick()} />}>
        <Day tick={tick()} changed={again} />
      </Show>
    </div>
  );
}

function Day(props: { tick: number; changed: () => void }) {
  const [day, setDay] = createSignal(dayOf(new Date()));
  const [read] = createRead(
    () => ({ day: day(), tick: props.tick, git: gitTick() }),
    (q) => call<Daily>("history.daily", { date: q.day, utc_offset_minutes: offsetOf(q.day) }),
  );
  const data = () => (read.error ? undefined : read.latest);
  const [kind, setKind] = createSignal<NoteKind>("note");
  const [body, setBody] = createSignal("");
  const today = () => day() === dayOf(new Date());
  const add = async () => {
    const words = body().trim();
    if (!words) return;
    try {
      await call("history.note.add", { body: words, kind: kind() });
      setBody("");
      // A note belongs to the day it is written on.
      setDay(dayOf(new Date()));
      props.changed();
    } catch (e) {
      failed(e);
    }
  };
  const drop = async (n: Note) => {
    try {
      await call("history.note.delete", { id: n.id });
      props.changed();
    } catch (e) {
      failed(e);
    }
  };
  const copy = async () => {
    try {
      await copyToClipboard(data()?.text ?? "");
      notify({
        kind: "success",
        text: `The update for ${dayName(day()).toLowerCase()} is copied.`,
      });
    } catch (e) {
      failed(e);
    }
  };
  const Notes = (p: { title: string; list?: Note[] }) => (
    <Show when={p.list?.length}>
      <section>
        <h4>{p.title}</h4>
        <For each={p.list}>
          {(n) => (
            <div class="work-row">
              <span class="grow work-words">{n.body}</span>
              <button
                type="button"
                class="fbox-btn"
                aria-label={`Delete “${n.body}”`}
                title="Delete"
                onClick={() => void drop(n)}
              >
                <Icon name="close" size={12} />
              </button>
            </div>
          )}
        </For>
      </section>
    </Show>
  );
  return (
    <>
      <div class="work-bar">
        <button
          type="button"
          class="btn ghost sm"
          aria-label="The day before"
          title="The day before"
          onClick={() => setDay(shift(day(), -1))}
        >
          <Icon name="chevron" size={14} class="work-prev" />
        </button>
        <span class="strong work-day">{dayName(day())}</span>
        <button
          type="button"
          class="btn ghost sm"
          aria-label="The day after"
          title="The day after"
          disabled={today()}
          onClick={() => setDay(shift(day(), 1))}
        >
          <Icon name="chevron" size={14} class="work-next" />
        </button>
        <Show when={!today()}>
          <button type="button" class="btn ghost sm" onClick={() => setDay(dayOf(new Date()))}>
            Today
          </button>
        </Show>
        <span class="grow" />
        <button
          type="button"
          class="btn ghost sm"
          onClick={() => {
            setSettingsAt("Git");
            openView("settings", { singleton: true });
          }}
        >
          Change its layout…
        </button>
        <button
          type="button"
          class="btn primary sm"
          disabled={!data() || read.loading}
          onClick={() => void copy()}
        >
          Copy update
        </button>
      </div>
      <form
        class="work-bar"
        onSubmit={(e) => {
          e.preventDefault();
          void add();
        }}
      >
        <Choice
          label="Kind"
          value={kind()}
          options={(Object.keys(KIND) as NoteKind[]).map((k) => ({ value: k, label: KIND[k] }))}
          choose={(k) => setKind(k as NoteKind)}
        />
        <input
          class="input grow"
          aria-label="Add to today"
          placeholder="Add something for today"
          value={body()}
          onInput={(e) => setBody(e.currentTarget.value)}
        />
        <button type="submit" class="btn sm" disabled={!body().trim()}>
          Add
        </button>
      </form>
      <Show when={read.error}>
        <div class="prefs-empty">The day could not be read: {String(read.error?.message)}</div>
      </Show>
      <Show when={data()}>
        {(d) => (
          <div class="work-day-split">
            <div class="scroll work-col">
              <section>
                <h4>Done</h4>
                <For
                  each={d().done}
                  fallback={
                    <div class="prefs-empty">
                      Nothing yet. Commits, pushes, branches and runs made in this app show here;
                      those made in a terminal do not.
                    </div>
                  }
                >
                  {(g) => (
                    <div class="work-group">
                      <div class="fg2">{g.repo ?? "Other"}</div>
                      <For each={g.items}>{(t) => <div class="work-row">{t}</div>}</For>
                    </div>
                  )}
                </For>
              </section>
              <Notes title="Notes" list={d().notes} />
              <Notes title="Next steps" list={d().next} />
              <Notes title="Blockers" list={d().blockers} />
            </div>
            <div class="scroll work-col">
              <h4>The update</h4>
              <pre class="work-text">{d().text}</pre>
            </div>
          </div>
        )}
      </Show>
    </>
  );
}

function All(props: { tick: number }) {
  const [repo, setRepo] = createSignal("");
  const [ticket, setTicket] = createSignal("");
  const [limit, setLimit] = createSignal(STEP);
  const narrow = (r: string, t: string) => {
    setRepo(r);
    setTicket(t);
    setLimit(STEP);
  };
  const [read] = createRead(
    () => ({
      repo: repo() || undefined,
      ticket: ticket() || undefined,
      limit: limit(),
      tick: props.tick,
      git: gitTick(),
    }),
    ({ repo, ticket, limit }) =>
      call<{ entries: Entry[]; notes: Note[] }>("history.timeline", { repo, ticket, limit }),
  );
  type Line = Entry & { note?: NoteKind };
  const data = () => (read.error ? undefined : read.latest);
  const more = () => (data()?.entries.length ?? 0) >= limit();
  const days = createMemo(() => {
    const d = data();
    if (!d) return [];
    // Notes older than the last line that was read wait for it.
    const oldest = more() ? (d.entries[d.entries.length - 1]?.ts ?? "") : "";
    const notes: Line[] = d.notes
      .filter((n) => n.ts >= oldest)
      .map((n) => ({ ...n, seq: n.id, type: "", branch: null, summary: n.body, note: n.kind }));
    return byDay<Line>(
      [...d.entries, ...notes].sort((a, b) => b.ts.localeCompare(a.ts) || b.seq - a.seq),
    );
  });
  return (
    <>
      <Show when={repo() || ticket()}>
        <div class="work-bar">
          <span class="fg2">Only</span>
          <span class="strong truncate">{[repo(), ticket()].filter(Boolean).join(" · ")}</span>
          <button type="button" class="btn ghost sm" onClick={() => narrow("", "")}>
            Show all
          </button>
        </div>
      </Show>
      <div class="scroll grow work-col">
        <Show when={read.error}>
          <div class="prefs-empty">
            The timeline could not be read: {String(read.error?.message)}
          </div>
        </Show>
        <For
          each={days()}
          fallback={
            <Show when={data()}>
              <div class="prefs-empty">
                Nothing yet. What you do in this app (commits, pushes, branches, runs) shows here.
              </div>
            </Show>
          }
        >
          {(d) => (
            <section>
              <h4>{dayName(d.day)}</h4>
              <For each={d.rows}>
                {(e) => (
                  <div class="work-row">
                    <span class="meta num work-time">{clock(e.ts)}</span>
                    <span class="grow work-words">
                      <Show when={e.note}>{(k) => <span class="fg2">{KIND[k()]}: </span>}</Show>
                      {e.summary}
                    </span>
                    <Show when={e.ticket}>
                      {(t) => (
                        <button
                          type="button"
                          class="log-ref"
                          title={`Only ${t()}`}
                          onClick={() => narrow(repo(), t())}
                        >
                          {t()}
                        </button>
                      )}
                    </Show>
                    <Show when={e.repo}>
                      {(r) => (
                        <button
                          type="button"
                          class="log-ref"
                          title={`Only ${r()}`}
                          onClick={() => narrow(r(), ticket())}
                        >
                          {r()}
                        </button>
                      )}
                    </Show>
                  </div>
                )}
              </For>
            </section>
          )}
        </For>
        <Show when={more() && limit() < 5000}>
          <button
            type="button"
            class="btn ghost sm"
            disabled={read.loading}
            onClick={() => setLimit(Math.min(limit() * 4, 5000))}
          >
            Show older
          </button>
        </Show>
      </div>
    </>
  );
}
