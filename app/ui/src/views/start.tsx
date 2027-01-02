/** First run: keys, theme and Java on one page; opening code comes after it. */

import { createSignal, For, onMount, Show } from "solid-js";
import { runCommand, setPage } from "../core/commands";
import { overrides, PRESET_NAMES, type PresetId, preset, setKeymap } from "../core/keymap";
import { saveAppearancePref, savePref } from "../core/prefs";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { applyTheme, loadAppearance, type Mode, saveAppearance } from "../kit/theme";
import { bringNotes } from "./memoryParts";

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
  const [jdks] = createRead(() =>
    call<{ jdks: Jdk[] }>("jdk.list", {}).catch(() => ({ jdks: [] })),
  );
  const [memory] = createRead(async () => {
    const r = await call<{ governor?: { physical_mb: number; economy: boolean } }>("run.list", {});
    return r.governor;
  });
  const [economy, setEconomy] = createSignal(false);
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
        <div class="start-row">
          <span class="start-label">Agents</span>
          <span class="fg2">
            What Claude Code, Codex or Copilot noted here, all agents can know.{" "}
            <button
              type="button"
              class="hc-link"
              onClick={() => {
                finishStart();
                bringNotes();
              }}
            >
              Bring notes along
            </button>
          </span>
        </div>
        <div class="start-foot">
          <button type="button" class="btn primary" onClick={finishStart}>
            Next: open your code
          </button>
        </div>
      </div>
    </div>
  );
}
