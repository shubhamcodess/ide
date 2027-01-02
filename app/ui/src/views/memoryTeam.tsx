/**
 * A note for the team (D-460): the person sees how the file of the project would
 * be, changes the line, and puts it in. It stays a change of the working copy.
 */
import { createEffect, createSignal, on, onCleanup, Show } from "solid-js";
import { type Note, type Share, shareNote, teamsFor } from "../core/memory";
import { notify } from "../core/notify";
import { lastPart } from "../core/places";
import { compareWithHead } from "../editor/compare";
import { Select } from "../kit/Select";
import { Change } from "./oneChange";

const saidOf = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function ForTeam(props: { of: Note; done: () => void }) {
  const open = teamsFor(props.of);
  const [root, setRoot] = createSignal(open[0]?.root ?? "");
  const [heading, setHeading] = createSignal<string>();
  const [line, setLine] = createSignal<string>();
  const [seen, setSeen] = createSignal<Share>();
  const [why, setWhy] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  let turn = 0;
  const look = async () => {
    const mine = ++turn;
    try {
      const s = await shareNote({
        ...{ id: props.of.id, root: root() },
        ...{ heading: heading(), line: line() },
      });
      if (mine !== turn) return;
      setSeen(s);
      setWhy("");
    } catch (e) {
      if (mine !== turn) return;
      setSeen(undefined);
      setWhy(saidOf(e));
    }
  };
  let soon: ReturnType<typeof setTimeout> | undefined;
  createEffect(
    on([root, heading, line], () => {
      clearTimeout(soon);
      soon = setTimeout(() => void look(), line() === undefined ? 0 : 150);
    }),
  );
  onCleanup(() => {
    turn++;
    clearTimeout(soon);
  });
  const sections = () => {
    const s = seen();
    const all = s?.headings ?? [];
    const more = [s?.new, heading() ?? s?.heading].filter((h): h is string => !!h);
    return [
      ...all.map((h) => ({ value: h, label: h })),
      ...[...new Set(more)]
        .filter((h) => !all.some((x) => x.toLowerCase() === h.toLowerCase()))
        .map((h) => ({ value: h, label: `New: ${h}` })),
    ];
  };
  // What is written is what one saw, not what one types meanwhile.
  const ready = () => {
    const typed = line()?.trim().split(/\s+/).join(" ");
    return !busy() && !!seen() && (typed === undefined || typed === seen()?.line);
  };
  const put = async () => {
    const s = seen();
    if (!s || !ready()) return;
    setBusy(true);
    try {
      const at = root();
      await shareNote({
        ...{ id: props.of.id, root: at },
        ...{ heading: s.heading, line: s.line, was: s.before },
      });
      props.done();
      notify({
        kind: "success",
        text: `It is in ${s.name} now, as a change that is not committed.`,
        actions: [{ label: "Show the change", run: () => compareWithHead(at, s.name) }],
      });
    } catch (e) {
      setWhy(saidOf(e));
      void look();
    } finally {
      setBusy(false);
    }
  };
  return (
    <form
      class="skills-edit memory-edit"
      aria-label="Put a note into the project"
      onSubmit={(e) => {
        e.preventDefault();
        void put();
      }}
      onKeyDown={(e) => {
        if (e.key !== "Escape") return;
        e.stopPropagation();
        props.done();
      }}
    >
      <p class="meta">
        All who work on the project see it, and all their agents are told it. You commit it like any
        other change.
      </p>
      <textarea
        class="input"
        rows={2}
        aria-label="The line"
        value={line() ?? seen()?.line ?? props.of.text}
        onInput={(e) => setLine(e.currentTarget.value)}
      />
      <div class="skills-line">
        <Show when={open.length > 1}>
          <Select
            label="Project"
            value={root()}
            options={open.map((p) => ({ value: p.root, label: p.name }))}
            onChange={(v) => {
              setHeading(undefined);
              setRoot(v);
            }}
          />
        </Show>
        <Select
          label="Below which heading"
          value={heading() ?? seen()?.heading ?? ""}
          options={sections()}
          onChange={setHeading}
        />
        <Show when={seen()}>
          {(s) => (
            <span class="meta truncate" title={s().path}>
              {lastPart(s().path)}
            </span>
          )}
        </Show>
      </div>
      <Show when={seen()}>
        {(s) => <Change d={{ path: s().name, old: s().before, new: s().after }} line={1} />}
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
        <button type="submit" class="btn primary" disabled={!ready()}>
          Put it into {seen()?.name ?? "the project"}
        </button>
      </div>
    </form>
  );
}
