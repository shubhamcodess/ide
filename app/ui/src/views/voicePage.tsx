/** Settings, Voice: which models, whose, what is done with the words, and how it reads. */
import { createSignal, For, onMount, Show } from "solid-js";
import { hush, readAloud, reading } from "../core/aloud";
import { askConfirm } from "../core/confirm";
import { openWeb, pickFile, pickFolder } from "../core/os";
import { savePref } from "../core/prefs";
import { drop, get, halt, look, type Pack, packOf, progress, voiceState } from "../core/voice";
import { size } from "../core/voiceText";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { Group, Line, OnOff } from "./agentParts";
import "./toolsPage.css";
import "./agentsPage.css";
import "./voice.css";

/** The languages the model for several knows best, by their codes. */
const LANGUAGES: [string, string][] = [
  ["auto", "Find out by itself"],
  ["en-US", "English"],
  ["hi-IN", "Hindi"],
  ["de-DE", "German"],
  ["fr-FR", "French"],
  ["es-US", "Spanish"],
  ["pt-BR", "Portuguese"],
  ["it-IT", "Italian"],
  ["ja-JP", "Japanese"],
  ["ko-KR", "Korean"],
  ["zh-CN", "Chinese"],
  ["ar-AR", "Arabic"],
  ["ru-RU", "Russian"],
];
const TRY = "The tests of `OrderService.java` pass now. It took 340 ms, e.g. for the slowest one.";

export function VoicePage(props: {
  locked: (key: string) => boolean;
  read: (key: string) => unknown;
  again: () => void;
}) {
  onMount(() => void look());
  const save = async (key: string, value: unknown) => {
    if (await savePref(key, value)) props.again();
    await look();
  };
  const on = () => props.read("voice.on") !== false;
  const s = voiceState;
  const flag = (key: string, title: string, says: string) => (
    <Line title={title} says={says} locked={props.locked(key)}>
      <OnOff
        label={title}
        on={props.read(key) !== false}
        off={props.locked(key)}
        set={(v) => void save(key, v)}
      />
    </Line>
  );
  const [mics, setMics] = createSignal<{ value: string; label: string }[]>([]);
  /** Their names are told only once a microphone was allowed. */
  const readMics = async () => {
    const all = (await navigator.mediaDevices?.enumerateDevices?.().catch(() => [])) ?? [];
    setMics(
      all
        .filter((d) => d.kind === "audioinput" && d.label && d.deviceId !== "default")
        .map((d) => ({ value: d.deviceId, label: d.label })),
    );
  };
  onMount(() => void readMics());

  const Models = (m: { use: "listen" | "read" }) => {
    const key = `voice.${m.use}.model`;
    const locked = () => props.locked(key);
    const chosen = () => s()?.[m.use];
    const own = async () => {
      const path = await (m.use === "listen" ? pickFile() : pickFolder());
      if (path) await save(key, path);
    };
    const remove = async (p: Pack) => {
      const ok = await askConfirm({
        title: `Delete ${p.title} from this computer?`,
        body: `${size(p.bytes)}. You can download it again.`,
        action: "Delete",
      });
      if (ok) await drop(p.id);
    };
    const Getting = (g: { id: string }) => (
      <Show when={s()?.getting?.id === g.id && s()?.getting}>
        {(now) => (
          <Show
            when={!now().over}
            fallback={
              <Show when={now().error}>
                {(e) => <span class="fg-danger">It did not arrive: {e()}</span>}
              </Show>
            }
          >
            <span class="say-voice voice-get">
              <progress max={now().total || 1} value={now().done} aria-label="Download" />
              <span class="meta num">{progress()}</span>
              <button type="button" class="btn sm" onClick={() => void halt()}>
                Cancel
              </button>
            </span>
          </Show>
        )}
      </Show>
    );
    const busy = () => !!s()?.getting && !s()?.getting?.over;
    return (
      <>
        <For each={s()?.packs.filter((p) => p.use === m.use)}>
          {(p) => (
            <div class="tools-row agents-line">
              <div class="grow">
                <div class="agents-name">
                  <span class="strong">{p.title}</span>
                  <Show when={chosen()?.id === p.id}>
                    <span class="meta">In use</span>
                  </Show>
                </div>
                <div class="meta">
                  {p.about} {size(p.bytes)}
                  {p.from ? ` from ${p.from}` : ""}.{" "}
                  <button type="button" class="link" onClick={() => void openWeb(p.licence_url)}>
                    {p.licence}
                  </button>
                </div>
              </div>
              <Getting id={p.id} />
              <Show when={p.missing > 0 && s()?.can && !busy()}>
                <button type="button" class="btn" disabled={!on()} onClick={() => void get(p.id)}>
                  Download
                </button>
              </Show>
              <Show when={chosen()?.id !== p.id && p.here}>
                <button
                  type="button"
                  class="btn"
                  disabled={locked()}
                  onClick={() => void save(key, p.id)}
                >
                  Use
                </button>
              </Show>
              <Show when={p.here && !busy()}>
                <button
                  type="button"
                  class="icon-btn"
                  title={`Delete ${p.title} from this computer`}
                  aria-label={`Delete ${p.title} from this computer`}
                  onClick={() => void remove(p)}
                >
                  <Icon name="trash" size={14} />
                </button>
              </Show>
            </div>
          )}
        </For>
        <Line
          title="A model of your own"
          says={
            m.use === "listen"
              ? "A .gguf file for transcribe.cpp, such as a Whisper or Parakeet model. It is read where it lies."
              : "A folder with a Phonon or Pocket TTS model. It is read where it lies."
          }
          locked={locked()}
        >
          <Show when={chosen()?.own}>
            <Show when={chosen()?.trouble}>{(t) => <span class="fg-danger">{t()}</span>}</Show>
            <Getting id={`engine:${m.use}`} />
            <Show when={chosen()?.trouble?.includes("engine is not") && !busy()}>
              <button type="button" class="btn" onClick={() => void get(`engine:${m.use}`)}>
                Get the engine
              </button>
            </Show>
          </Show>
          <input
            class="input voice-path"
            aria-label="Path of a model of your own"
            placeholder="Path"
            disabled={locked()}
            value={chosen()?.own ? chosen()?.id : ""}
            onChange={(e) => {
              const path = e.currentTarget.value.trim();
              if (path) void save(key, path);
              else if (chosen()?.own)
                void save(key, s()?.packs.find((p) => p.use === m.use)?.id ?? "");
            }}
          />
          <button type="button" class="btn" disabled={locked()} onClick={() => void own()}>
            Choose…
          </button>
        </Line>
      </>
    );
  };

  return (
    <div class="tools-page">
      <Group
        title="Voice"
        says="Both work on this computer. No sound and no word of it is sent to a speech service."
      >
        {flag(
          "voice.on",
          "Talk and read aloud",
          "Off, the buttons are gone and nothing of it runs.",
        )}
        {flag(
          "voice.sounds",
          "Sounds",
          "A short sound when the microphone opens or closes, and when reading aloud begins or is stopped.",
        )}
        <Show when={s() && !s()?.can}>
          <p class="meta">There is no speech engine for this computer.</p>
        </Show>
      </Group>

      <Group
        title="Talking"
        says="Click the microphone beside Send, or press its key; hold the key to talk as long as you hold it."
      >
        <Models use="listen" />
        <Show when={s()?.listen.own || packOf("listen")?.english === false}>
          <Line title="Language" says="" locked={props.locked("voice.listen.language")}>
            <Select
              label="Language"
              off={props.locked("voice.listen.language")}
              value={String(props.read("voice.listen.language") ?? "en-US")}
              options={LANGUAGES.map(([value, label]) => ({ value, label }))}
              onChange={(v) => void save("voice.listen.language", v)}
            />
          </Line>
        </Show>
        {flag(
          "voice.listen.tidy",
          "Tidy what you say",
          "Fillers go, and a slip you correct is replaced: “in the controller, no wait, in the service” becomes “in the service”.",
        )}
        {flag(
          "voice.listen.names",
          "Know the names of the project",
          "Files, classes and methods are written as they are, and the files you name go along with the message.",
        )}
        <Line
          title="Microphone"
          says={mics().length ? "" : "The names are known after you talked once."}
          locked={props.locked("voice.listen.microphone")}
        >
          <Select
            label="Microphone"
            off={props.locked("voice.listen.microphone")}
            value={String(props.read("voice.listen.microphone") ?? "")}
            options={[{ value: "", label: "The one of the system" }, ...mics()]}
            onChange={(v) => void save("voice.listen.microphone", v)}
          />
        </Line>
        <Line
          title="Send by itself"
          says="After you were silent for a while. Else you read it first and send it yourself."
          locked={props.locked("voice.listen.send_after")}
        >
          <Select
            label="Send by itself"
            off={props.locked("voice.listen.send_after")}
            value={String(props.read("voice.listen.send_after") ?? 0)}
            options={[
              { value: "0", label: "Never" },
              { value: "2", label: "After 2 seconds" },
              { value: "3", label: "After 3 seconds" },
              { value: "5", label: "After 5 seconds" },
            ]}
            onChange={(v) => void save("voice.listen.send_after", Number(v))}
          />
        </Line>
      </Group>

      <Group
        title="Reading aloud"
        says="The speaker under an answer. Code, tables and long lists are named, not read."
      >
        <Models use="read" />
        <Show when={s()?.voices.length}>
          <Line title="Voice" says="" locked={props.locked("voice.read.voice")}>
            <Select
              label="Voice"
              off={props.locked("voice.read.voice")}
              value={String(props.read("voice.read.voice") ?? "Easton")}
              options={(s()?.voices ?? []).map((v) => ({
                value: v,
                label: v,
                about: ABOUT[v],
              }))}
              onChange={(v) => void save("voice.read.voice", v)}
            />
          </Line>
        </Show>
        <Line title="Speed" says="" locked={props.locked("voice.read.speed")}>
          <Select
            label="Speed"
            off={props.locked("voice.read.speed")}
            value={String(props.read("voice.read.speed") ?? 1)}
            options={["0.8", "1", "1.15", "1.3", "1.5", "1.75"].map((v) => ({
              value: v,
              label: v === "1" ? "Normal" : `${v} times`,
            }))}
            onChange={(v) => void save("voice.read.speed", Number(v))}
          />
          <button
            type="button"
            class="btn"
            disabled={!s()?.read.ready || !on()}
            onClick={() => (reading() ? hush() : void readAloud("try", TRY, "settings"))}
          >
            <Icon name={reading() ? "stop" : "speaker"} size={13} /> {reading() ? "Stop" : "Try it"}
          </button>
        </Line>
      </Group>
    </div>
  );
}
const ABOUT: Record<string, string> = {
  Easton: "American, crisp",
  Zoey: "American, lively",
  Hugh: "British, soft",
  Imogen: "British, friendly",
};
