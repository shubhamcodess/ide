/** A folder, an archive or an address; what is in it is shown, nothing is used yet. */
import { createSignal, Show } from "solid-js";
import { pickFile, pickFolder } from "../core/os";
import { Icon } from "../kit/icons";
import "./skills.css";

export function Bring(props: {
  label: string;
  example: string;
  /** What one looks for. */
  says?: string;
  /** Throws with why it cannot be looked at. */
  look: (source: string) => Promise<void>;
  close: () => void;
}) {
  const [from, setFrom] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [why, setWhy] = createSignal("");
  const look = async (source: string) => {
    if (!source.trim() || busy()) return;
    setFrom(source);
    setBusy(true);
    setWhy("");
    try {
      await props.look(source.trim());
    } catch (e) {
      setWhy(e instanceof Error ? e.message : String(e));
    }
    setBusy(false);
  };
  const pick = async (what: typeof pickFile) => {
    const p = await what();
    if (p) void look(p);
  };
  return (
    <form
      class="skills-bring"
      aria-label={props.label}
      onSubmit={(e) => {
        e.preventDefault();
        void look(from());
      }}
    >
      <div class="skills-line">
        <input
          class="input grow"
          aria-label="Address or path"
          placeholder={`${props.example}, or a path`}
          spellcheck={false}
          autofocus
          value={from()}
          onInput={(e) => setFrom(e.currentTarget.value)}
        />
        <button type="submit" class="btn primary" disabled={busy() || !from().trim()}>
          {busy() ? "Looking…" : "Look"}
        </button>
        <button type="button" class="btn" disabled={busy()} onClick={() => void pick(pickFolder)}>
          Folder…
        </button>
        <button type="button" class="btn" disabled={busy()} onClick={() => void pick(pickFile)}>
          Archive…
        </button>
        <button
          type="button"
          class="icon-btn"
          aria-label="Close"
          title="Close"
          onClick={props.close}
        >
          <Icon name="close" size={14} />
        </button>
      </div>
      <Show
        when={why()}
        fallback={<p class="meta">{props.says} You see what is in it before anything is used.</p>}
      >
        <p class="s-danger selectable">{why()}</p>
      </Show>
    </form>
  );
}
