/** The voice where one meets it: the microphone in the box, the row that offers a model, and reading aloud. */
import { createEffect, createSignal, on, onCleanup, onMount, Show, untrack } from "solid-js";
import { voiceSet } from "../core/agentPrefs";
import { chosen } from "../core/agents";
import { hush, readAloud, reading } from "../core/aloud";
import { openSettings } from "../core/commands";
import { openWeb } from "../core/os";
import {
  begin,
  beginning,
  boxes,
  cancel,
  finish,
  get,
  halt,
  type Into,
  keyTick,
  level,
  offered,
  packOf,
  progress,
  setOffered,
  since,
  talking,
  voiceState,
} from "../core/voice";
import { size } from "../core/voiceText";
import { Icon } from "../kit/icons";
import { keyWords } from "../shell/RunPanel";
import "./voice.css";

export function MicButton(props: { into: () => Into; chat: string }) {
  /** Kept: when this goes away, the session may be gone already. */
  let was: string | undefined;
  const here = () => talking() === props.chat;
  const flip = () => (here() ? void finish() : void begin(props.into()));
  createEffect(() => {
    const id = props.chat;
    const into = props.into;
    boxes.set(id, into);
    onCleanup(() => boxes.get(id) === into && boxes.delete(id));
  });
  createEffect(
    on(keyTick, (n) => {
      if (n && props.chat === chosen() && !talking()) void begin(props.into());
    }),
  );
  onMount(() => {
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || !here()) return;
      e.preventDefault();
      e.stopPropagation();
      cancel();
    };
    window.addEventListener("keydown", key, true);
    onCleanup(() => {
      window.removeEventListener("keydown", key, true);
      if (was !== undefined && talking() === was) cancel();
    });
  });
  // One looks at another session: the microphone is never open without its sign.
  createEffect(
    on(
      () => props.chat,
      (now) => {
        if (was !== undefined && was !== now && talking() === was) void finish();
        was = now;
      },
    ),
  );
  return (
    <Show when={voiceSet().on}>
      <button
        type="button"
        class="icon-btn say-mic"
        classList={{ on: here() }}
        aria-pressed={here()}
        disabled={beginning() && !here()}
        title={
          here()
            ? "Listening. Click to end it; Escape stops"
            : `Talk instead of typing${keyWords("agents.talk")}`
        }
        aria-label={here() ? "End talking" : "Talk instead of typing"}
        onClick={flip}
      >
        <Icon name={here() ? "stop" : "mic"} size={here() ? 13 : 16} />
      </button>
    </Show>
  );
}

const BAR = 2;
const STEP = 6;
/** Below this it is silence: a row of dots. */
const QUIET = 0.06;
/** In place of the choices while one talks: a row that stands still and rises with the voice, and how long. */
export function Listening() {
  let box: HTMLCanvasElement | undefined;
  let frame = 0;
  let shown = 0;
  let wants = 0;
  const [now, setNow] = createSignal(Date.now());
  const draw = () => {
    const c = box?.getContext("2d");
    if (!box || !c) return;
    const { clientWidth: w, clientHeight: h } = box;
    const dots = window.devicePixelRatio || 1;
    if (box.width !== Math.round(w * dots)) box.width = Math.round(w * dots);
    if (box.height !== Math.round(h * dots)) box.height = Math.round(h * dots);
    c.setTransform(dots, 0, 0, dots, 0, 0);
    c.clearRect(0, 0, w, h);
    c.fillStyle = getComputedStyle(box).color;
    const n = Math.floor(w / STEP);
    for (let i = 0; i < n; i++) {
      // The ends stay low, so that the row begins and ends softly.
      const end = Math.min(1, (Math.min(i, n - 1 - i) + 1) / 4);
      const tall = BAR + shown * end * (h - BAR);
      c.beginPath();
      c.roundRect(i * STEP + (STEP - BAR) / 2, (h - tall) / 2, BAR, tall, BAR / 2);
      c.fill();
    }
  };
  // Up at once, down gently; nothing is drawn while nothing changes.
  const step = () => {
    frame = 0;
    shown += (wants - shown) * (wants > shown ? 0.45 : 0.16);
    if (Math.abs(wants - shown) < 0.01) shown = wants;
    draw();
    if (shown !== wants) frame = requestAnimationFrame(step);
  };
  onMount(() => {
    const watch = new ResizeObserver(draw);
    if (box) watch.observe(box);
    const clock = setInterval(() => setNow(Date.now()), 500);
    onCleanup(() => {
      watch.disconnect();
      clearInterval(clock);
      cancelAnimationFrame(frame);
    });
  });
  createEffect(
    on(level, (l) => {
      wants = l > QUIET ? l : 0;
      if (!frame && wants !== shown) frame = requestAnimationFrame(step);
    }),
  );
  const time = () => {
    const s = Math.max(0, Math.floor((now() - (since() ?? now())) / 1000));
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
  };
  return (
    <>
      <canvas class="say-wave" ref={box} role="img" aria-label="The microphone is open" />
      <span class="meta num say-time">{time()}</span>
    </>
  );
}

/** Above the box: the model is not here yet; what it is, whose, and how large. */
export function VoiceOffer(props: { chat: string }) {
  const mine = () => (offered()?.at === props.chat ? offered() : undefined);
  return (
    <Show when={mine()}>
      {(o) => {
        const s = () => voiceState();
        const p = () => packOf(o().use);
        const now = () => {
          const g = s()?.getting;
          return g && !g.over ? g : undefined;
        };
        const done = () => !!s()?.[o().use].ready;
        const name = () => p()?.title ?? "the speech engine";
        return (
          <div class="say-near say-voice" role="status">
            <Icon name={o().use === "listen" ? "mic" : "speaker"} size={14} />
            <Show
              when={!done()}
              fallback={
                <span class="grow">
                  {o().use === "listen"
                    ? "Ready. Click the microphone and talk."
                    : "Ready. Click Read aloud again."}
                </span>
              }
            >
              <Show
                when={now()}
                fallback={
                  <>
                    <span class="grow truncate" title={p()?.about}>
                      <span class="strong">
                        {o().use === "listen"
                          ? "Talking needs a speech model"
                          : "Reading aloud needs a voice"}
                      </span>{" "}
                      <span class="meta">
                        {name()}, {size(p()?.missing ?? 0)}
                        {p()?.from ? ` from ${p()?.from}` : ""}. It works on this computer only.
                      </span>
                    </span>
                    <Show when={s()?.getting?.error}>
                      {(e) => (
                        <span class="fg-danger truncate" title={e()}>
                          It did not arrive
                        </span>
                      )}
                    </Show>
                    <Show when={p()}>
                      {(x) => (
                        <button
                          type="button"
                          class="link"
                          title={`Read the licence: ${x().licence}`}
                          onClick={() => void openWeb(x().licence_url)}
                        >
                          Licence
                        </button>
                      )}
                    </Show>
                    <button type="button" class="btn sm" onClick={() => openSettings("Voice")}>
                      Others…
                    </button>
                    <button
                      type="button"
                      class="btn sm primary"
                      onClick={() => void get(p()?.id ?? `engine:${o().use}`)}
                    >
                      Download
                    </button>
                  </>
                }
              >
                {(g) => (
                  <>
                    <span class="grow truncate">
                      Getting {name()} <span class="meta num">{progress()}</span>
                    </span>
                    <progress max={g().total || 1} value={g().done} aria-label="Download" />
                    <button type="button" class="btn sm" onClick={() => void halt()}>
                      Cancel
                    </button>
                  </>
                )}
              </Show>
            </Show>
            <button
              type="button"
              class="icon-btn"
              title="Close"
              aria-label="Close"
              onClick={() => setOffered(undefined)}
            >
              <Icon name="close" size={12} />
            </button>
          </div>
        );
      }}
    </Show>
  );
}

export function ReadButton(props: { name: string; words: string; chat: string }) {
  const name = untrack(() => props.name);
  const on = () => reading() === name;
  onCleanup(() => reading() === name && hush());
  return (
    <Show when={voiceSet().on}>
      <button
        type="button"
        class="icon-btn"
        classList={{ "reads-now": on() }}
        title={on() ? "Stop reading" : "Read aloud"}
        aria-label={on() ? "Stop reading" : "Read aloud"}
        aria-pressed={on()}
        onClick={() => void readAloud(name, props.words, props.chat)}
      >
        <Icon name={on() ? "stop" : "speaker"} size={13} />
      </button>
    </Show>
  );
}
