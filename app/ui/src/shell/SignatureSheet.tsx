/** The change-signature sheet over the editor (mock step 2). */
import { createEffect, For, Show } from "solid-js";
import {
  closeSignature,
  problem,
  render,
  type SigParam,
  setSig,
  sig,
  submitSignature,
} from "../editor/changeSignature";
import { Keys } from "../kit/Keys";

const VISIBILITY = [
  { value: "public", label: "public" },
  { value: "protected", label: "protected" },
  { value: "", label: "package-private" },
  { value: "private", label: "private" },
];

export function SignatureSheet() {
  let box: HTMLDivElement | undefined;
  createEffect(() => {
    if (sig()) queueMicrotask(() => box?.querySelector<HTMLInputElement>("input")?.focus());
  });

  const move = (by: number) => {
    const s = sig();
    if (!s) return;
    const i = s.selected;
    const j = i + by;
    if (j < 0 || j >= s.params.length) return;
    const list = [...s.params];
    [list[i], list[j]] = [list[j] as SigParam, list[i] as SigParam];
    setSig("s", { params: list, selected: j });
  };
  const add = () => {
    const s = sig();
    if (!s) return;
    const at = Math.min(s.selected + 1, s.params.length);
    const list = [...s.params];
    list.splice(at, 0, { type: "", name: "", value: "", original: null });
    setSig("s", { params: list, selected: at });
    queueMicrotask(() =>
      box?.querySelectorAll<HTMLInputElement>(".sig-row")[at]?.querySelector("input")?.focus(),
    );
  };
  const remove = () => {
    const s = sig();
    if (!s || !s.params.length) return;
    const list = s.params.filter((_, i) => i !== s.selected);
    setSig("s", { params: list, selected: Math.max(0, Math.min(s.selected, list.length - 1)) });
  };

  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape") closeSignature();
    else if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) void submitSignature(false);
    else if (e.altKey && e.key === "ArrowUp") move(-1);
    else if (e.altKey && e.key === "ArrowDown") move(1);
    else return;
    e.preventDefault();
    e.stopPropagation();
  };

  return (
    <Show when={sig()}>
      {(s) => (
        <>
          <div class="scrim dim" onPointerDown={closeSignature} />
          {/* biome-ignore lint/a11y/noStaticElementInteractions: keys for the whole sheet */}
          <div
            class="sheet"
            role="dialog"
            aria-modal="true"
            aria-label="Change signature"
            ref={box}
            onKeyDown={onKey}
          >
            <h3 class="sheet-title">Change signature</h3>
            <div class="sig-fields">
              <label for="sig-name">Name</label>
              <input
                id="sig-name"
                class="field mono"
                value={s().name}
                onInput={(e) => setSig("s", "name", e.currentTarget.value)}
              />
              <label for="sig-vis">Visibility</label>
              <select
                id="sig-vis"
                class="field"
                value={s().modifier}
                onChange={(e) => setSig("s", "modifier", e.currentTarget.value)}
              >
                <For each={VISIBILITY}>{(v) => <option value={v.value}>{v.label}</option>}</For>
              </select>
              <label for="sig-ret">Return type</label>
              <input
                id="sig-ret"
                class="field mono"
                value={s().returnType}
                onInput={(e) => setSig("s", "returnType", e.currentTarget.value)}
              />
              <label for="sig-exc">Throws</label>
              <input
                id="sig-exc"
                class="field mono"
                placeholder="none"
                value={s().exceptions}
                onInput={(e) => setSig("s", "exceptions", e.currentTarget.value)}
              />
            </div>
            <fieldset class="sig-table" aria-label="Parameters">
              <div class="sig-head meta" aria-hidden="true">
                <span />
                <span>Type</span>
                <span>Name</span>
                <span>Value for existing callers</span>
                <span />
              </div>
              <For each={s().params}>
                {(p, i) => (
                  // A row is selected by focusing one of its fields.
                  <div
                    class="sig-row"
                    classList={{ on: s().selected === i(), new: p.original === null }}
                    onFocusIn={() => setSig("s", "selected", i())}
                  >
                    <span class="meta num">{i() + 1}</span>
                    <input
                      class="field mono"
                      aria-label={`Type of parameter ${i() + 1}`}
                      value={p.type}
                      onInput={(e) => setSig("s", "params", i(), "type", e.currentTarget.value)}
                    />
                    <input
                      class="field mono"
                      aria-label={`Name of parameter ${i() + 1}`}
                      value={p.name}
                      onInput={(e) => setSig("s", "params", i(), "name", e.currentTarget.value)}
                    />
                    <Show
                      when={p.original === null}
                      fallback={<span class="meta">from the caller</span>}
                    >
                      <input
                        class="field mono"
                        aria-label={`Value existing callers pass for parameter ${i() + 1}`}
                        placeholder="e.g. null"
                        value={p.value}
                        onInput={(e) => setSig("s", "params", i(), "value", e.currentTarget.value)}
                      />
                    </Show>
                    <span class="meta">{p.original === null ? "new" : ""}</span>
                  </div>
                )}
              </For>
              <Show when={!s().params.length}>
                <div class="sig-empty meta">No parameters</div>
              </Show>
            </fieldset>
            <div class="sig-tools">
              <button type="button" class="btn sm" onClick={add}>
                Add
              </button>
              <button type="button" class="btn sm" disabled={!s().params.length} onClick={remove}>
                Remove
              </button>
              <button
                type="button"
                class="btn sm"
                disabled={s().selected <= 0}
                onClick={() => move(-1)}
              >
                Up <Keys keys="alt+arrowup" />
              </button>
              <button
                type="button"
                class="btn sm"
                disabled={s().selected >= s().params.length - 1}
                onClick={() => move(1)}
              >
                Down <Keys keys="alt+arrowdown" />
              </button>
            </div>
            <div class="sig-preview mono">
              <span class="meta">New signature</span>
              {render(s())}
            </div>
            <label class="sig-opt">
              <input
                type="checkbox"
                checked={s().delegate}
                onChange={(e) => setSig("s", "delegate", e.currentTarget.checked)}
              />
              Keep the old method as a delegate
            </label>
            <div class="sheet-foot">
              <span class="meta sig-problem">{problem(s()) ?? ""}</span>
              <button type="button" class="btn" onClick={closeSignature}>
                Cancel
              </button>
              <button
                type="button"
                class="btn"
                disabled={s().busy || Boolean(problem(s())) || render(s()) === s().before}
                onClick={() => void submitSignature(true)}
              >
                Preview
              </button>
              <button
                type="button"
                class="btn primary"
                disabled={s().busy || Boolean(problem(s())) || render(s()) === s().before}
                onClick={() => void submitSignature(false)}
              >
                Refactor <Keys keys="mod+enter" />
              </button>
            </div>
          </div>
        </>
      )}
    </Show>
  );
}
