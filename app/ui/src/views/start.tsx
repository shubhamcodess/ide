/** First run: keys, theme, where the code is, and Java, on one page. */

import { createSignal, For, onMount, Show } from "solid-js";
import { runCommand, setPage } from "../core/commands";
import { openSpace, type Source } from "../core/estate";
import { overrides, PRESET_NAMES, type PresetId, preset, setKeymap } from "../core/keymap";
import { saveAppearancePref, savePref } from "../core/prefs";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { applyTheme, loadAppearance, type Mode, saveAppearance } from "../kit/theme";
import { Catalog } from "./catalog";

const MODES: [Mode, string][] = [
  ["system", "Like the system"],
  ["light", "Light"],
  ["dark", "Dark"],
  ["contrast", "High contrast"],
];

interface Jdk {
  major: number;
  vendor: string;
}

/** Remembered, so the page comes once. */
export const finishStart = () => {
  localStorage.setItem("ui.started", "1");
  setPage(null);
};

export function Start() {
  const [mode, setMode] = createSignal(loadAppearance().mode);
  const [step, setStep] = createSignal<"look" | "code">("look");
  const [jdks] = createRead(() =>
    call<{ jdks: Jdk[] }>("jdk.list", {}).catch(() => ({ jdks: [] })),
  );
  const [memory] = createRead(async () => {
    const r = await call<{ governor?: { physical_mb: number; economy: boolean } }>("run.list", {});
    return r.governor;
  });
  const [economy, setEconomy] = createSignal(false);
  const [sources] = createRead(() =>
    call<{ sources: Source[] }>("catalog.source.list", {}).catch(() => ({ sources: [] })),
  );
  onMount(() => setMode(loadAppearance().mode));

  const look = (m: Mode) => {
    const next = { ...loadAppearance(), mode: m };
    setMode(m);
    applyTheme(next);
    saveAppearance(next);
    saveAppearancePref(next);
  };
  const keys = (p: PresetId) => {
    setKeymap(p, overrides());
    void savePref("editor.keymap", p);
  };
  const majors = () => [...new Set((jdks()?.jdks ?? []).map((j) => j.major))].sort((a, b) => b - a);

  return (
    <Show
      when={step() === "look"}
      fallback={
        <div class="home">
          <div class="prefs-bar">
            <button type="button" class="btn ghost sm" onClick={() => setStep("look")}>
              Back
            </button>
            <span class="grow fg2">
              {sources()?.sources.length
                ? "Tick the repositories you work on, then Open."
                : "Connect GitHub, or open a folder you already have."}
            </span>
            <button
              type="button"
              class="btn sm"
              onClick={() => {
                finishStart();
                runCommand("workspace.openFolder");
              }}
            >
              Open a folder instead
            </button>
          </div>
          <Catalog
            onOpened={(s) => {
              finishStart();
              openSpace(s);
            }}
          />
        </div>
      }
    >
      <div class="home">
        <div class="home-narrow">
          <h2 class="home-title">Set up</h2>
          <div class="start-row">
            <span class="start-label">Keys</span>
            <div class="segmented">
              <For each={Object.entries(PRESET_NAMES) as [PresetId, string][]}>
                {([id, name]) => (
                  <button
                    type="button"
                    class="btn sm"
                    classList={{ on: preset() === id }}
                    aria-pressed={preset() === id}
                    onClick={() => keys(id)}
                  >
                    {name}
                  </button>
                )}
              </For>
            </div>
          </div>
          <div class="start-row">
            <span class="start-label">Theme</span>
            <div class="segmented">
              <For each={MODES}>
                {([m, name]) => (
                  <button
                    type="button"
                    class="btn sm"
                    classList={{ on: mode() === m }}
                    aria-pressed={mode() === m}
                    onClick={() => look(m)}
                  >
                    {name}
                  </button>
                )}
              </For>
            </div>
            <button type="button" class="hc-link" onClick={() => runCommand("ui.theme.pick")}>
              Accent colours
            </button>
          </div>
          <div class="start-row">
            <span class="start-label">Java</span>
            <span class="fg2">
              <Show when={!jdks.loading} fallback="Looking for installed JDKs…">
                <Show
                  when={majors().length}
                  fallback="No JDK found. One can be installed from Settings when a project needs it."
                >
                  Found Java {majors().join(", ")}. Each project uses the one it asks for.
                </Show>
              </Show>
            </span>
          </div>
          <Show when={(memory()?.physical_mb ?? Number.POSITIVE_INFINITY) <= 8192}>
            <div class="start-row">
              <span class="start-label">Memory</span>
              <label class="fg2">
                <input
                  type="checkbox"
                  checked={economy()}
                  onChange={(e) => {
                    setEconomy(e.currentTarget.checked);
                    void savePref("resources.economy", e.currentTarget.checked);
                  }}
                />{" "}
                Use less memory: one language server at a time, stopped sooner
              </label>
            </div>
          </Show>
          <div class="start-foot">
            <button type="button" class="btn ghost" onClick={finishStart}>
              Skip
            </button>
            <button type="button" class="btn primary" onClick={() => setStep("code")}>
              Next: your code
            </button>
          </div>
        </div>
      </div>
    </Show>
  );
}
