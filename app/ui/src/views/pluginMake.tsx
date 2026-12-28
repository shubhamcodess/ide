/** A plugin of one's own skills, hooks and instructions, as a folder to give to others. */
import { createMemo, createSignal, For, onMount, Show } from "solid-js";
import { own as hooks, saysOf, watchHooks } from "../core/hooks";
import { notify } from "../core/notify";
import { pickFolder, showFile } from "../core/os";
import { tidy } from "../core/places";
import { make, saidOf } from "../core/plugins";
import { rules, watchRules } from "../core/rules";
import { skills, watchSkills } from "../core/skills";
import { Check, Row } from "../kit/FormRow";

export function PluginMake(props: { close: () => void }) {
  onMount(() => {
    watchSkills();
    watchHooks();
    watchRules();
  });
  const [name, setName] = createSignal("");
  const [about, setAbout] = createSignal("");
  const [author, setAuthor] = createSignal("");
  const [version, setVersion] = createSignal("1.0.0");
  const [into, setInto] = createSignal("");
  const [picked, setPicked] = createSignal<string[]>([]);
  const [why, setWhy] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const parts = createMemo(() => [
    {
      kind: "skills" as const,
      title: "Skills",
      all: (skills() ?? [])
        .filter((s) => (s.from === "own" || s.from === "project") && !s.problem)
        .map((s) => ({ id: s.dir, name: s.name, says: s.about })),
    },
    {
      kind: "hooks" as const,
      title: "Hooks",
      all: (hooks() ?? []).map((h) => ({
        id: h.id,
        name: h.hook.name || saysOf(h.hook),
        says: h.hook.run ?? "",
      })),
    },
    {
      kind: "texts" as const,
      title: "Instructions",
      all: (rules() ?? [])
        .filter((r) => !r.problem)
        .map((r) => ({ id: r.id, name: r.title, says: "" })),
    },
  ]);
  const of = (kind: string) =>
    picked()
      .filter((p) => p.startsWith(`${kind}:`))
      .map((p) => p.slice(kind.length + 1));
  const go = async () => {
    setBusy(true);
    setWhy("");
    try {
      const r = await make({
        into: into(),
        name: name().trim(),
        about: about(),
        version: version(),
        author: author(),
        skills: of("skills"),
        hooks: of("hooks"),
        texts: of("texts"),
      });
      notify({
        kind: r.notes.length ? "info" : "success",
        text: [
          `The plugin is in ${tidy(r.dir)}.`,
          ...r.notes.map((n) => `${n.what}: ${n.why}.`),
        ].join(" "),
        actions: [{ label: "Show it", run: () => void showFile(r.dir) }],
      });
      props.close();
    } catch (e) {
      setWhy(saidOf(e));
    }
    setBusy(false);
  };
  return (
    <form
      class="skills-bring plugin-form"
      aria-label="Make a plugin"
      onSubmit={(e) => {
        e.preventDefault();
        void go();
      }}
    >
      <p class="meta plugin-make-says">
        A copy of what you choose, in a folder. Give it to others as a folder, an archive or a Git
        repository; Claude Code and Copilot read it too, but for the instructions.
      </p>
      <Row label="Name" hint="Small letters, digits and hyphens.">
        <input
          class="input"
          aria-label="Name"
          placeholder="team-kit"
          spellcheck={false}
          autofocus
          value={name()}
          onInput={(e) => setName(e.currentTarget.value)}
        />
      </Row>
      <Row label="What it is for">
        <input
          class="input"
          aria-label="What it is for"
          value={about()}
          onInput={(e) => setAbout(e.currentTarget.value)}
        />
      </Row>
      <Row label="Version">
        <input
          class="input"
          aria-label="Version"
          value={version()}
          onInput={(e) => setVersion(e.currentTarget.value)}
        />
      </Row>
      <Row label="Made by" hint="Others see it. Leave it empty if you like.">
        <input
          class="input"
          aria-label="Made by"
          value={author()}
          onInput={(e) => setAuthor(e.currentTarget.value)}
        />
      </Row>
      <Row label="Folder" hint={into() && name() ? `It becomes ${tidy(into())}/${name()}` : ""}>
        <div class="skills-line">
          <input
            class="input grow"
            aria-label="Folder"
            spellcheck={false}
            value={into()}
            onInput={(e) => setInto(e.currentTarget.value)}
          />
          <button
            type="button"
            class="btn sm"
            onClick={() => void pickFolder().then((p) => p && setInto(p))}
          >
            Choose…
          </button>
        </div>
      </Row>
      <For each={parts()}>
        {(g) => (
          <Show when={g.all.length}>
            <h4>{g.title}</h4>
            <For each={g.all}>
              {(x) => {
                const id = `${g.kind}:${x.id}`;
                return (
                  <Check
                    label={x.name}
                    hint={x.says}
                    on={picked().includes(id)}
                    set={(on) =>
                      setPicked(on ? [...picked(), id] : picked().filter((p) => p !== id))
                    }
                  />
                );
              }}
            </For>
          </Show>
        )}
      </For>
      <Show when={parts().every((g) => !g.all.length)}>
        <p class="meta">You have no skills, hooks or instructions of your own yet.</p>
      </Show>
      <Show when={why()}>
        <p class="s-danger selectable">{why()}</p>
      </Show>
      <div class="skills-line plugin-make-end">
        <button
          type="submit"
          class="btn primary"
          disabled={busy() || !name().trim() || !into().trim() || !picked().length}
        >
          Make it
        </button>
        <button type="button" class="btn" onClick={props.close}>
          Cancel
        </button>
      </div>
    </form>
  );
}
