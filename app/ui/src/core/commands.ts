/**
 * Command registry. Every action is a command with a stable id; buttons,
 * menus, the palette and keys all call commands. Keymap presets (IntelliJ,
 * VS Code) arrive in U1 and map onto these ids. Titles show in the palette as
 * "Category: Title".
 */
import {
  type Appearance,
  applyTheme,
  type Density,
  loadAppearance,
  type Mode,
  SEEDS,
  saveAppearance,
} from "../kit/theme";
import { VIEW_TYPES } from "../views/registry";
import {
  focusedView,
  moveView,
  openView,
  resetLayouts,
  setLens,
  splitView,
  state,
  switchWorkspace,
  toggleStack,
} from "./layout";
import { openPalette, openPicker, type PickItem } from "./palette";

export interface Command {
  id: string;
  title: string;
  category: string;
  keys?: string; // "mod+k", "mod+shift+l"
  run: () => void;
}

const moveTo = (where: string) => () => {
  const v = focusedView();
  if (v) moveView(v.id, where);
};

/** Apply an appearance for preview; `commit` saves it. */
function setAppearance(patch: Partial<Appearance>, commit: boolean) {
  const next = { ...loadAppearance(), ...patch };
  applyTheme(next);
  if (commit) saveAppearance(next);
}
const restore = () => applyTheme(loadAppearance());

const MODE_NAME: Record<Mode, string> = { dark: "Dark", light: "Light", system: "Match system" };

function themePicker() {
  const current = loadAppearance();
  openPicker({
    title: "Colour theme",
    placeholder: "Pick a theme (arrow keys preview it)",
    onCancel: restore,
    items: () => {
      const out: PickItem[] = [];
      for (const mode of ["dark", "light"] as const) {
        for (const s of SEEDS) {
          out.push({
            id: `${mode}:${s.hex}`,
            label: `${MODE_NAME[mode]} · ${s.name}`,
            description: current.mode === mode && current.seed === s.hex ? "current" : undefined,
            group: MODE_NAME[mode],
            preview: () => setAppearance({ mode, seed: s.hex }, false),
            run: () => setAppearance({ mode, seed: s.hex }, true),
          });
        }
      }
      out.push({
        id: "system",
        label: `${MODE_NAME.system} · keep accent`,
        group: "Other",
        preview: () => setAppearance({ mode: "system" }, false),
        run: () => setAppearance({ mode: "system" }, true),
      });
      out.push({
        id: "custom",
        label: "Custom accent colour…",
        group: "Other",
        run: () => queueMicrotask(accentPicker),
      });
      return out;
    },
  });
}

function accentPicker() {
  openPicker({
    title: "Accent colour",
    placeholder: "Type a hex colour, for example #4fa7a0",
    onCancel: restore,
    items: (q) => {
      const hex = q.trim().replace(/^#?/, "#").toLowerCase();
      if (!/^#[0-9a-f]{6}$/.test(hex)) {
        return [
          {
            id: "hint",
            label: "Type six hex digits",
            description: "the whole theme is built from this colour",
            disabled: true,
            run: () => {},
          },
        ];
      }
      return [
        {
          id: hex,
          label: `Use ${hex}`,
          description: "applies to dark and light",
          preview: () => setAppearance({ seed: hex }, false),
          run: () => setAppearance({ seed: hex }, true),
        },
      ];
    },
  });
}

function densityPicker() {
  const opts: [Density, string, string][] = [
    ["compact", "Compact", "26 px rows"],
    ["cozy", "Cozy", "30 px rows"],
  ];
  openPicker({
    title: "Density",
    placeholder: "Pick a density",
    onCancel: restore,
    items: () =>
      opts.map(([d, label, description]) => ({
        id: d,
        label,
        description,
        preview: () => setAppearance({ density: d }, false),
        run: () => setAppearance({ density: d }, true),
      })),
  });
}

export function commands(): Command[] {
  const list: Command[] = [
    {
      id: "ui.palette.files",
      title: "Go to file",
      category: "Go",
      keys: "mod+p",
      run: () => openPalette(""),
    },
    {
      id: "ui.palette.commands",
      title: "Show all commands",
      category: "View",
      keys: "mod+shift+p",
      run: () => openPalette(">"),
    },
    {
      id: "ui.palette.symbols",
      title: "Go to symbol in file",
      category: "Go",
      keys: "mod+shift+o",
      run: () => openPalette("@"),
    },
    {
      id: "ui.palette.workspaceSymbols",
      title: "Go to symbol in workspace",
      category: "Go",
      keys: "mod+t",
      run: () => openPalette("#"),
    },
    {
      id: "ui.palette.line",
      title: "Go to line",
      category: "Go",
      keys: isMac ? "ctrl+g" : "mod+g",
      run: () => openPalette(":"),
    },
    {
      id: "ui.palette.open",
      title: "Search everything",
      category: "Go",
      keys: "mod+k",
      run: () => openPalette(""),
    },
    {
      id: "ui.lens.toggle",
      title: "Lens: keep only what this task needs",
      category: "View",
      keys: "mod+shift+l",
      run: () => setLens(),
    },
    {
      id: "ui.stack.left.toggle",
      title: "Show or hide left stack",
      category: "View",
      keys: "mod+b",
      run: () => toggleStack("left"),
    },
    {
      id: "ui.stack.right.toggle",
      title: "Show or hide right stack",
      category: "View",
      keys: "mod+alt+b",
      run: () => toggleStack("right"),
    },
    {
      id: "ui.stack.bottom.toggle",
      title: "Show or hide tray",
      category: "View",
      keys: "mod+j",
      run: () => toggleStack("bottom"),
    },
    {
      id: "ui.view.toMain",
      title: "Move focused view to the centre",
      category: "View",
      keys: "mod+shift+m",
      run: moveTo("main"),
    },
    {
      id: "ui.view.toLeft",
      title: "Move focused view left",
      category: "View",
      run: moveTo("left"),
    },
    {
      id: "ui.view.toRight",
      title: "Move focused view right",
      category: "View",
      run: moveTo("right"),
    },
    {
      id: "ui.view.toBottom",
      title: "Move focused view to the tray",
      category: "View",
      run: moveTo("bottom"),
    },
    {
      id: "ui.view.splitRight",
      title: "Split focused view right",
      category: "View",
      keys: "mod+\\",
      run: () => {
        const v = focusedView();
        if (v) splitView(v.id, "row");
      },
    },
    { id: "ui.layout.reset", title: "Reset all arrangements", category: "View", run: resetLayouts },
    { id: "ui.theme.pick", title: "Colour theme", category: "Preferences", run: themePicker },
    {
      id: "ui.theme.accent",
      title: "Accent colour from hex",
      category: "Preferences",
      run: accentPicker,
    },
    { id: "ui.density.pick", title: "Density", category: "Preferences", run: densityPicker },
    {
      id: "terminal.new",
      title: "New terminal",
      category: "Terminal",
      keys: "mod+shift+t",
      run: () => openView("terminal", { where: "bottom", props: { title: "zsh" } }),
    },
  ];
  for (const [type, t] of Object.entries(VIEW_TYPES)) {
    if (!t.singleton) continue;
    list.push({
      id: `ui.open.${type}`,
      title: `Open ${t.title.toLowerCase()}`,
      category: "View",
      run: () => openView(type, { singleton: true }),
    });
  }
  state.workspaces.forEach((w, i) => {
    list.push({
      id: `workspace.switch.${w.id}`,
      title: `Switch to ${w.name}`,
      category: "Workspace",
      keys: `mod+alt+${i + 1}`,
      run: () => switchWorkspace(w.id),
    });
  });
  return list;
}

const isMac = /Mac|iPhone|iPad/.test(navigator.platform);

export function comboOf(e: KeyboardEvent): string {
  const parts: string[] = [];
  if (isMac ? e.metaKey : e.ctrlKey) parts.push("mod");
  if (isMac && e.ctrlKey) parts.push("ctrl");
  if (e.altKey) parts.push("alt");
  if (e.shiftKey) parts.push("shift");
  const key = e.code.startsWith("Digit")
    ? e.code.slice(5)
    : e.code.startsWith("Key")
      ? e.code.slice(3).toLowerCase()
      : e.key.toLowerCase();
  parts.push(key);
  return parts.join("+");
}

const KEY_NAME: Record<string, [string, string]> = {
  mod: ["⌘", "Ctrl"],
  ctrl: ["⌃", "Ctrl"],
  alt: ["⌥", "Alt"],
  shift: ["⇧", "Shift"],
};

export function prettyKeys(keys: string): string[] {
  return keys.split("+").map((k) => {
    const named = KEY_NAME[k];
    return named ? (isMac ? named[0] : named[1]) : k.toUpperCase();
  });
}

export function handleKey(e: KeyboardEvent): boolean {
  const combo = comboOf(e);
  const cmd = commands().find((c) => c.keys === combo);
  if (!cmd) return false;
  e.preventDefault();
  cmd.run();
  return true;
}
