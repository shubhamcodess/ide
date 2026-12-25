// biome-ignore-all lint/suspicious/noTemplateCurlyInString: how a place to fill in is written.
/** Settings → Templates: the person's own, and what is built in to look at or to change. */
import { createMemo, createSignal, For, Show } from "solid-js";
import { notify } from "../core/notify";
import { saveTemplates } from "../core/prefs";
import { BUILT_IN, type CodeLang, type Own, own, ownWrong } from "../editor/templates";
import { Icon } from "../kit/icons";
import { Choice } from "./Choice";

const NAMES: Record<Own["lang"], string> = { all: "Every file", java: "Java", kotlin: "Kotlin" };
const LANGS = Object.keys(NAMES) as Own["lang"][];
interface Draft extends Own {
  /** The one it replaces. */
  was?: Own;
}

export function TemplatesPage(props: { locked: boolean }) {
  const [draft, setDraft] = createSignal<Draft | null>(null);
  const [lang, setLang] = createSignal<CodeLang>("java");
  const mine = createMemo(() =>
    [...own()].sort((a, b) => a.word.localeCompare(b.word) || a.lang.localeCompare(b.lang)),
  );
  const wrong = () => {
    const d = draft();
    return (
      d &&
      ownWrong(
        d,
        own().filter((o) => o !== d.was),
      )
    );
  };
  const change = (patch: Partial<Draft>) => setDraft((d) => d && { ...d, ...patch });
  const save = async () => {
    const d = draft();
    if (!d || wrong()) return;
    const { was, ...one } = d;
    if (await saveTemplates([...own().filter((o) => o !== was), one])) setDraft(null);
  };
  const drop = async (o: Own) => {
    const before = own();
    if (await saveTemplates(before.filter((x) => x !== o)))
      notify({
        kind: "info",
        text: `${o.word} was removed.`,
        actions: [{ label: "Undo", run: () => void saveTemplates(before) }],
      });
  };
  return (
    <div class="tpl">
      <div class="tpl-head">
        <h3 class="strong">Your own</h3>
        <button
          type="button"
          class="btn sm"
          disabled={props.locked || !!draft()}
          onClick={() => setDraft({ word: "", says: "", text: "", lang: "all" })}
        >
          <Icon name="plus" size={12} /> New template
        </button>
      </div>
      <Show when={draft()}>
        {(d) => (
          <form
            class="tpl-form"
            onSubmit={(e) => {
              e.preventDefault();
              void save();
            }}
          >
            <div class="tpl-line">
              <input
                class="input mono"
                placeholder="Word"
                aria-label="Word"
                spellcheck={false}
                value={d().word}
                ref={(el) => queueMicrotask(() => el.focus())}
                onInput={(e) => change({ word: e.currentTarget.value.trim() })}
              />
              <input
                class="input grow"
                placeholder="What it does"
                aria-label="What it does"
                value={d().says}
                onInput={(e) => change({ says: e.currentTarget.value })}
              />
              <Choice
                label="Where it works"
                value={d().lang}
                options={LANGS.map((l) => ({ value: l, label: NAMES[l] }))}
                choose={(l) => change({ lang: l as Own["lang"] })}
              />
            </div>
            <textarea
              class="input mono"
              aria-label="Text"
              spellcheck={false}
              rows={Math.min(16, Math.max(5, d().text.split("\n").length + 1))}
              value={d().text}
              onInput={(e) => change({ text: e.currentTarget.value })}
              onKeyDown={(e) => {
                if (e.key !== "Tab" || e.shiftKey || e.altKey || e.ctrlKey || e.metaKey) return;
                e.preventDefault();
                const t = e.currentTarget;
                t.setRangeText("\t", t.selectionStart, t.selectionEnd, "end");
                change({ text: t.value });
              }}
            />
            <p class="meta">
              <code>{"${name}"}</code> is a place to fill in, <code>{"${}"}</code> where the cursor
              ends. <code>$CLASS$</code> and <code>$METHOD$</code> are known from the code. With{" "}
              <code>$SELECTION$</code> it is offered by Surround with.
            </p>
            <div class="tpl-line">
              <button type="submit" class="btn primary sm" disabled={!!wrong()}>
                Save
              </button>
              <button type="button" class="btn ghost sm" onClick={() => setDraft(null)}>
                Cancel
              </button>
              <Show when={d().word && d().text && wrong()}>
                <span class="meta bad">{wrong()}</span>
              </Show>
            </div>
          </form>
        )}
      </Show>
      <For
        each={mine()}
        fallback={
          <Show when={!draft()}>
            <p class="meta">None yet. Type the word in a file and press Tab.</p>
          </Show>
        }
      >
        {(o) => (
          <div class="tpl-row">
            <span class="mono tpl-word">{o.word}</span>
            <span class="truncate grow" title={o.text}>
              {o.says || o.text}
            </span>
            <span class="meta">{NAMES[o.lang]}</span>
            <button
              type="button"
              class="icon-btn"
              title="Change"
              aria-label={`Change ${o.word}`}
              disabled={props.locked}
              onClick={() => setDraft({ ...o, was: o })}
            >
              <Icon name="edit" size={13} />
            </button>
            <button
              type="button"
              class="icon-btn"
              title="Remove"
              aria-label={`Remove ${o.word}`}
              disabled={props.locked}
              onClick={() => void drop(o)}
            >
              <Icon name="close" size={12} />
            </button>
          </div>
        )}
      </For>
      <div class="tpl-head">
        <h3 class="strong">Built in</h3>
        <fieldset class="segmented" aria-label="Language">
          <For each={["java", "kotlin"] as CodeLang[]}>
            {(l) => (
              <button
                type="button"
                class="btn sm"
                classList={{ on: lang() === l }}
                aria-pressed={lang() === l}
                onClick={() => setLang(l)}
              >
                {NAMES[l]}
              </button>
            )}
          </For>
        </fieldset>
      </div>
      <For each={BUILT_IN[lang()]}>
        {(t) => (
          <div class="tpl-row">
            <span class="mono tpl-word">{t.word}</span>
            <span class="truncate grow">{t.says}</span>
            <button
              type="button"
              class="icon-btn"
              title="Give it another text"
              aria-label={`Give ${t.word} another text`}
              disabled={props.locked || !!draft()}
              onClick={(e) => {
                setDraft({ word: t.word, says: t.says, text: t.text, lang: lang() });
                e.currentTarget.closest(".prefs-list")?.scrollTo({ top: 0 });
              }}
            >
              <Icon name="edit" size={13} />
            </button>
          </div>
        )}
      </For>
    </div>
  );
}
