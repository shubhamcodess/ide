/** The bar of the voice (northstar U7m, a trial): that it listens, what it heard, and what it did. */
import { For, onCleanup, onMount, Show } from "solid-js";
import { paletteOpen } from "../core/palette";
import {
  byKey,
  canUndo,
  choices,
  did,
  drop,
  end,
  heard,
  pick,
  STEER,
  undoLast,
  writes,
} from "../core/steer";
import { lastPart } from "../core/steerRules";
import { offered, talking } from "../core/voice";
import { Icon } from "../kit/icons";
import { keyWords } from "../shell/RunPanel";
import "./agents.css";
import "./steerBar.css";
import { Listening, VoiceOffer } from "./voice";

export function SteerBar() {
  const hears = () => talking() !== undefined;
  onMount(() => {
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || paletteOpen()) return;
      e.preventDefault();
      e.stopPropagation();
      if (choices().length) drop();
      else end();
    };
    window.addEventListener("keydown", key, true);
    onCleanup(() => window.removeEventListener("keydown", key, true));
  });
  return (
    <section class="steer" aria-label="Steering by voice">
      <Show when={choices().length}>
        <fieldset class="steer-pick" aria-label="Which one? Say its number">
          <span class="meta">Which one? Say its number</span>
          <For each={choices()}>
            {(s, i) => (
              <button type="button" class="steer-one" title={s.path} onClick={() => void pick(s)}>
                <span class="num strong">{i() + 1}</span>
                <span>{lastPart(s.path)}</span>
                <span class="meta truncate">{s.path.slice(0, -lastPart(s.path).length - 1)}</span>
              </button>
            )}
          </For>
        </fieldset>
      </Show>
      <Show when={offered()?.at === STEER}>
        <VoiceOffer chat={STEER} />
      </Show>
      <div class="steer-row">
        <button
          type="button"
          class="icon-btn"
          title={hears() ? "End listening" : `Listen${keyWords("voice.steer")}`}
          aria-label={hears() ? "End listening" : "Listen"}
          onClick={() => byKey()}
        >
          <Icon name={hears() ? "stop" : "mic"} size={14} />
        </button>
        <span class="strong steer-state">
          {!hears() ? "Not listening" : writes() ? "Writing" : "Steering"}
        </span>
        <span class="steer-wave">
          <Show when={hears()}>
            <Listening />
          </Show>
        </span>
        <span class="steer-heard truncate" title={heard()}>
          {heard() || (hears() ? (writes() ? "Say stop or send alone" : "Say what to do") : "")}
        </span>
        <span class="steer-did truncate" role="status" aria-live="polite">
          <For each={did()}>
            {(d, i) => (
              <>
                {i() ? ", " : ""}
                <span classList={{ "fg-danger": d.bad }}>{d.text}</span>
              </>
            )}
          </For>
        </span>
        <Show when={canUndo() && !writes()}>
          <button type="button" class="btn sm" onClick={() => void undoLast()}>
            Undo that
          </button>
        </Show>
        <button type="button" class="icon-btn" title="Close" aria-label="Close" onClick={end}>
          <Icon name="close" size={12} />
        </button>
      </div>
    </section>
  );
}
