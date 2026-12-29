/**
 * Settings and the keymap editor (U1b, northstar §24.3 item 18). Both are
 * ordinary views. Values come from the daemon's layered settings; a value the
 * organisation set is shown with a lock and cannot be changed here.
 */

import { createEffect, createMemo, createSignal, For, type JSX, Show } from "solid-js";
import { keysAsk } from "../core/access";
import { commands, setSettingsAt, settingsAt } from "../core/commands";
import {
  MINUTES,
  MINUTES_KEY,
  minutes,
  saveMinutes,
  saveWay,
  WAY_KEY,
  type Way,
  way,
} from "../core/gitNews";
import {
  type Binding,
  bindings,
  conflicts,
  isMac,
  normalizeKey,
  overrides,
  PRESET_NAMES,
  type PresetId,
  preset,
  presetBindings,
  setRecording,
  strokeOf,
} from "../core/keymap";
import { notify } from "../core/notify";
import {
  locked,
  readSettings,
  saveAppearancePref,
  saveAutoSave,
  saveMarks,
  saveOverrides,
  savePref,
  savePreset,
} from "../core/prefs";
import { createRead } from "../core/read";
import { status } from "../core/rpc";
import { BAR_KEY, barShows, PART_IDS, PARTS, saveBar, showPart } from "../core/statusBar";
import { has } from "../core/wild";
import {
  autoSave,
  guideLines,
  inlaysOn,
  issueWords,
  issueWordsFrom,
  readComments,
  readPages,
  setGuideLines,
  setInlaysOn,
  setIssueWords,
  setReadComments,
  setReadPages,
  setStickyLines,
  setTermTints,
  setTreeLines,
  setUsageCounts,
  setWhoAbove,
  setWhoAtLine,
  setWrapLines,
  stickyLinesOn,
  termTints,
  treeLines,
  usageCounts,
  whoAbove,
  whoAtLine,
  wrapLines,
} from "../editor/state";
import { marks, marksFrom } from "../editor/todos";
import { ticketPage } from "../editor/whoText";
import { Icon } from "../kit/icons";
import { Keys } from "../kit/Keys";
import { Select } from "../kit/Select";
import {
  type Appearance,
  applyTheme,
  DEFAULT_APPEARANCE,
  INTELLIJ,
  loadAppearance,
  SEEDS,
  saveAppearance,
} from "../kit/theme";
import { McpPage } from "./agentMcp";
import { AgentsPage } from "./agentsPage";
import { BuildPage } from "./buildPrefs";
import { HooksPage } from "./hooksPage";
import { KeysPage } from "./keys";
import { PluginsPage } from "./pluginsPage";
import { RulesPage } from "./rulesPage";
import { SkillsPage } from "./skillsPage";
import { TemplatesPage } from "./templatesPage";
import { ToolsPage } from "./toolsPage";
import { VoicePage } from "./voicePage";

type Tree = Record<string, unknown>;

function flatten(tree: Tree, prefix = "", out: [string, unknown][] = []): [string, unknown][] {
  for (const [k, v] of Object.entries(tree)) {
    const key = prefix ? `${prefix}.${k}` : k;
    if (v && typeof v === "object" && !Array.isArray(v)) flatten(v as Tree, key, out);
    else out.push([key, v]);
  }
  return out;
}

function Choice<T extends string>(props: {
  value: T;
  options: [T, string][];
  disabled?: boolean;
  onPick: (v: T) => void;
}) {
  return (
    <div class="segmented">
      <For each={props.options}>
        {([v, label]) => (
          <button
            type="button"
            class="btn sm"
            aria-pressed={props.value === v}
            classList={{ on: props.value === v }}
            disabled={props.disabled}
            onClick={() => props.onPick(v)}
          >
            {label}
          </button>
        )}
      </For>
    </div>
  );
}

function OnOff(props: { value: boolean; disabled?: boolean; onPick: (on: boolean) => void }) {
  return (
    <Choice
      value={props.value ? "on" : "off"}
      disabled={props.disabled}
      options={[
        ["on", "On"],
        ["off", "Off"],
      ]}
      onPick={(v) => props.onPick(v === "on")}
    />
  );
}

interface Row {
  key: string;
  section: string;
  title: string;
  description: string;
  control: () => JSX.Element;
}

const SECTIONS = [
  "Appearance",
  "Tools",
  "Agents",
  "Voice",
  "Skills",
  "Instructions",
  "Hooks",
  "Agent plugins",
  "MCP servers",
  "Editor",
  "Templates",
  "Keymap",
  "Accounts",
  "Git",
  "Build tools",
  "HTTP requests",
  "Security",
  "Advanced",
  "Company policy",
] as const;

export function Settings() {
  const [query, setQuery] = createSignal("");
  const [section, setSection] = createSignal<string>(
    keysAsk() ? "Accounts" : settingsAt() || "Appearance",
  );
  // Asked to sign in from somewhere else: the page turns to the keys.
  createEffect(() => {
    if (!keysAsk()) return;
    setQuery("");
    setSection("Accounts");
  });
  createEffect(() => {
    const at = settingsAt();
    if (!at) return;
    setSettingsAt("");
    setQuery("");
    setSection(at);
  });
  const [look, setLook] = createSignal<Appearance>(loadAppearance());
  const [data, { refetch }] = createRead(
    () => status() === "connected",
    () => readSettings(),
  );
  const isLocked = (k: string) => locked().some((l) => l === k || k.startsWith(`${l}.`));

  const setAppearance = (patch: Partial<Appearance>) => {
    const next = { ...look(), ...patch };
    setLook(next);
    applyTheme(next);
    saveAppearance(next);
    saveAppearancePref(next);
  };

  const effective = (key: string): unknown =>
    key
      .split(".")
      .reduce<unknown>((at, k) => (at as Tree | undefined)?.[k], data.latest?.effective);

  const known: Row[] = [
    {
      key: "ui.appearance.mode",
      section: "Appearance",
      title: "Mode",
      description: "Dark, light, high contrast, or follow the operating system.",
      control: () => (
        <Choice
          value={look().mode}
          disabled={isLocked("ui.appearance")}
          options={[
            ["dark", "Dark"],
            ["light", "Light"],
            ["contrast", "High contrast"],
            ["system", "System"],
          ]}
          onPick={(mode) => setAppearance({ mode })}
        />
      ),
    },
    {
      key: "ui.appearance.seed",
      section: "Appearance",
      title: "Colours",
      description: "IntelliJ's own, or one colour that builds the whole theme.",
      control: () => (
        <div class="swatches">
          <For each={SEEDS}>
            {(s) => (
              <button
                type="button"
                class="swatch"
                classList={{ on: look().seed === s.hex }}
                style={{
                  background:
                    s.hex === INTELLIJ
                      ? "linear-gradient(135deg, #1e1f22 50%, #548af7 50%)"
                      : s.hex,
                }}
                title={s.name}
                aria-label={s.name}
                disabled={isLocked("ui.appearance")}
                onClick={() => setAppearance({ seed: s.hex })}
              />
            )}
          </For>
          <input
            class="input mono hex"
            value={look().seed === INTELLIJ ? "" : look().seed}
            placeholder="IntelliJ"
            aria-label="Accent colour as hex"
            disabled={isLocked("ui.appearance")}
            onChange={(e) => {
              const v = e.currentTarget.value.trim().toLowerCase();
              if (/^#[0-9a-f]{6}$/.test(v)) setAppearance({ seed: v });
              else e.currentTarget.value = look().seed === INTELLIJ ? "" : look().seed;
            }}
          />
        </div>
      ),
    },
    {
      key: "ui.appearance.density",
      section: "Appearance",
      title: "Density",
      description: "Row and control height.",
      control: () => (
        <Choice
          value={look().density}
          disabled={isLocked("ui.appearance")}
          options={[
            ["compact", "Compact"],
            ["cozy", "Cozy"],
          ]}
          onPick={(density) => setAppearance({ density })}
        />
      ),
    },
    {
      key: BAR_KEY,
      section: "Appearance",
      title: "Bottom bar",
      description:
        "What it shows. Anything switched off is behind its dots, and still shows while it needs you.",
      control: () => (
        <div class="bar-parts">
          <For each={PART_IDS}>
            {(p) => (
              <label class="run-check">
                <input
                  type="checkbox"
                  checked={barShows(p)}
                  disabled={isLocked(BAR_KEY)}
                  onChange={(e) => void showPart(p, e.currentTarget.checked)}
                />
                <span>{PARTS[p].label}</span>
              </label>
            )}
          </For>
        </div>
      ),
    },
    {
      key: "editor.autosave",
      section: "Editor",
      title: "Autosave",
      description:
        "Saves a second after you stop typing, and when you leave the tab or the window. A file that changed outside is never overwritten.",
      control: () => (
        <OnOff
          value={autoSave()}
          disabled={isLocked("editor.autosave")}
          onPick={(on) => void saveAutoSave(on)}
        />
      ),
    },
    {
      key: "editor.todo_marks",
      section: "Editor",
      title: "Words that mean to do",
      description:
        "Comments with one of these words stand in the To do list. Letters count as written; apart by commas. Empty brings the usual ones back.",
      control: () => (
        <input
          class="input mono value"
          value={marks().join(", ")}
          aria-label="Words that mean to do"
          spellcheck={false}
          disabled={isLocked("editor.todo_marks")}
          onChange={async (e) => {
            const box = e.currentTarget;
            const said = box.value.split(/[\s,]+/).filter(Boolean);
            const good = marksFrom(said);
            if (good.length < new Set(said).size)
              notify({
                kind: "error",
                text: "Up to 12 words of 2 to 30 letters, digits, - or _; an @ may stand before.",
              });
            else await saveMarks(good);
            box.value = marks().join(", ");
          }}
        />
      ),
    },
    {
      key: "ui.editor.usages",
      section: "Editor",
      title: "Usage counts",
      description:
        "How often classes, methods and fields are used, beside them. Click a count to list the usages.",
      control: () => (
        <OnOff
          value={usageCounts()}
          disabled={isLocked("ui.editor.usages")}
          onPick={setUsageCounts}
        />
      ),
    },
    {
      key: "ui.editor.inlays",
      section: "Editor",
      title: "Parameter names and types in the code",
      description:
        "What a number, a text or null is for, and the type where the code leaves it out.",
      control: () => (
        <OnOff value={inlaysOn()} disabled={isLocked("ui.editor.inlays")} onPick={setInlaysOn} />
      ),
    },
    {
      key: "ui.editor.authors",
      section: "Editor",
      title: "Authors above classes and methods",
      description: "Who changed them, and when.",
      control: () => (
        <OnOff value={whoAbove()} disabled={isLocked("ui.editor.authors")} onPick={setWhoAbove} />
      ),
    },
    {
      key: "ui.editor.who",
      section: "Editor",
      title: "Author at the end of the line",
      description: "Who changed the line the cursor is on.",
      control: () => (
        <OnOff value={whoAtLine()} disabled={isLocked("ui.editor.who")} onPick={setWhoAtLine} />
      ),
    },
    {
      key: "ui.editor.wrap",
      section: "Editor",
      title: "Wrap long lines",
      description: "Off, long lines scroll sideways.",
      control: () => (
        <OnOff value={wrapLines()} disabled={isLocked("ui.editor.wrap")} onPick={setWrapLines} />
      ),
    },
    {
      key: "ui.editor.comments",
      section: "Editor",
      title: "Comments as text",
      description: "Drawn without stars and slashes; the icon beside one shows its source.",
      control: () => (
        <OnOff
          value={readComments()}
          disabled={isLocked("ui.editor.comments")}
          onPick={setReadComments}
        />
      ),
    },
    {
      key: "ui.editor.pages",
      section: "Editor",
      title: "Markdown as a page",
      description: "Read and write on the page; off, the source.",
      control: () => (
        <OnOff value={readPages()} disabled={isLocked("ui.editor.pages")} onPick={setReadPages} />
      ),
    },
    {
      key: "ui.editor.guides",
      section: "Editor",
      title: "Indent lines in the code",
      description: "A thin line down each block; stronger around the cursor.",
      control: () => (
        <OnOff
          value={guideLines()}
          disabled={isLocked("ui.editor.guides")}
          onPick={setGuideLines}
        />
      ),
    },
    {
      key: "ui.terminal.colours",
      section: "Appearance",
      title: "Colours for plain terminal output",
      description:
        "Prompts, tables, statuses and log levels. What a program colours itself stays as it is.",
      control: () => (
        <OnOff
          value={termTints()}
          disabled={isLocked("ui.terminal.colours")}
          onPick={setTermTints}
        />
      ),
    },
    {
      key: "ui.files.guides",
      section: "Editor",
      title: "Indent lines in the file tree",
      description: "A thin line down each open folder.",
      control: () => (
        <OnOff value={treeLines()} disabled={isLocked("ui.files.guides")} onPick={setTreeLines} />
      ),
    },
    {
      key: "ui.editor.sticky",
      section: "Editor",
      title: "Pin class and method lines",
      description: "The lines around the code in view stay at the top while scrolling.",
      control: () => (
        <OnOff
          value={stickyLinesOn()}
          disabled={isLocked("ui.editor.sticky")}
          onPick={setStickyLines}
        />
      ),
    },
    {
      key: "ui.editor.issue_words",
      section: "Editor",
      title: "Message of a problem",
      description:
        "For the line the cursor is on, once you stop typing. The word itself is always highlighted; hover it for everything.",
      control: () => (
        <Select
          label="Message of a problem"
          off={isLocked("ui.editor.issue_words")}
          value={issueWords()}
          options={[
            { value: "code", label: "Beside the code" },
            { value: "bar", label: "In the bottom bar" },
            { value: "off", label: "Only when I hover" },
          ]}
          onChange={(v) => setIssueWords(issueWordsFrom(v))}
        />
      ),
    },
    {
      key: MINUTES_KEY,
      section: "Git",
      title: "Look for news on the server",
      description:
        "While you work here, the app looks whether others pushed, so you know before you push. It only looks: your files stay as they are.",
      control: () => (
        <Select
          label="Look for news on the server"
          off={isLocked(MINUTES_KEY)}
          value={String(minutes())}
          options={[...new Set([...MINUTES, minutes()])]
            .sort((a, b) => a - b)
            .map((n) => ({
              value: String(n),
              label: n ? (n === 60 ? "Every hour" : `Every ${n} minutes`) : "Only when I ask",
            }))}
          onChange={(v) => void saveMinutes(Number(v))}
        />
      ),
    },
    {
      key: WAY_KEY,
      section: "Git",
      title: "When both sides have new commits",
      description: "How a sync brings them together before it pushes.",
      control: () => (
        <Select
          label="When both sides have new commits"
          off={isLocked(WAY_KEY)}
          value={way()}
          options={[
            { value: "rebase", label: "Put mine on top (rebase)" },
            { value: "merge", label: "Merge them" },
          ]}
          onChange={(v) => void saveWay(v as Way)}
        />
      ),
    },
    {
      key: "git.ticket_link",
      section: "Git",
      title: "Ticket links",
      description:
        "Where a ticket named in a commit (PAY-12) opens. Write {ticket} where its number goes.",
      control: () => (
        <input
          class="input mono value"
          placeholder="https://tickets.example.com/browse/{ticket}"
          value={String(effective("git.ticket_link") ?? "")}
          aria-label="Ticket links"
          disabled={isLocked("git.ticket_link")}
          spellcheck={false}
          onChange={async (e) => {
            const v = e.currentTarget.value.trim();
            if (v && !ticketPage(v, "PAY-12")) {
              notify({
                kind: "error",
                text: "A ticket link starts with https:// and has {ticket} in it.",
              });
              return;
            }
            if (await savePref("git.ticket_link", v)) {
              notify({
                kind: "success",
                text: v
                  ? `PAY-12 opens ${ticketPage(v, "PAY-12")}`
                  : "Tickets are plain text again.",
              });
              void refetch();
            }
          }}
        />
      ),
    },
    {
      key: "history.daily_template",
      section: "Git",
      title: "Layout of the daily update",
      description:
        "{date}, {done}, {notes}, {next} and {blockers} are filled in. Empty: the usual layout.",
      control: () => (
        <textarea
          class="input mono value daily-layout"
          rows={6}
          placeholder={"Update for {date}\n\nDone:\n{done}"}
          value={String(effective("history.daily_template") ?? "")}
          aria-label="Layout of the daily update"
          disabled={isLocked("history.daily_template")}
          spellcheck={false}
          onChange={async (e) => {
            if (await savePref("history.daily_template", e.currentTarget.value)) void refetch();
          }}
        />
      ),
    },
    {
      key: "terminal.lend_keys",
      section: "Git",
      title: "Use the keys in terminals",
      description:
        "Git typed in a new terminal signs in with the key of the repository it was opened in, on that key's server only. Off, git uses this computer's own sign-in.",
      control: () => (
        <OnOff
          value={effective("terminal.lend_keys") === true}
          disabled={isLocked("terminal.lend_keys")}
          onPick={async (on) => {
            if (await savePref("terminal.lend_keys", on)) void refetch();
          }}
        />
      ),
    },
    {
      key: "localhistory.enabled",
      section: "Local history",
      title: "Keep every version of files",
      description:
        "On this computer only, compressed, whoever changes them: this app, a terminal, Git or another program.",
      control: () => (
        <OnOff
          value={effective("localhistory.enabled") !== false}
          disabled={isLocked("localhistory.enabled")}
          onPick={async (on) => {
            if (await savePref("localhistory.enabled", on)) void refetch();
          }}
        />
      ),
    },
    ...(
      [
        [
          "localhistory.days",
          "Days with every version",
          "Older ones: the last of each hour for a month, then of each day for half a year. Labelled ones stay.",
          7,
          1,
          180,
        ],
        [
          "localhistory.max_mib",
          "Most space it may take",
          "In MB. The oldest versions go first.",
          1024,
          16,
          1048576,
        ],
      ] as const
    ).map(([key, title, description, or, min, max]) => ({
      key,
      section: "Local history",
      title,
      description,
      control: () => (
        <input
          class="input mono value"
          type="number"
          min={min}
          max={max}
          step="1"
          value={String(effective(key) ?? or)}
          aria-label={title}
          disabled={isLocked(key)}
          onChange={async (e) => {
            const v = e.currentTarget.valueAsNumber;
            const ok = Number.isInteger(v) && v >= min && v <= max;
            if (ok && (await savePref(key, v))) void refetch();
            else e.currentTarget.value = String(effective(key) ?? or);
          }}
        />
      ),
    })),
    {
      key: "requests.timeout_seconds",
      section: "HTTP requests",
      title: "Time limit for an answer",
      description:
        "Seconds to wait before a request is given up; 0 waits without end. While a program is debugged there is no limit.",
      control: () => (
        <input
          class="input mono value"
          type="number"
          min="0"
          max="86400"
          step="1"
          value={String(effective("requests.timeout_seconds") ?? 60)}
          aria-label="Time limit for an answer, in seconds"
          disabled={isLocked("requests.timeout_seconds")}
          onChange={async (e) => {
            const v = e.currentTarget.valueAsNumber;
            if (!Number.isInteger(v) || v < 0 || v > 86_400) {
              e.currentTarget.value = String(effective("requests.timeout_seconds") ?? 60);
              notify({ kind: "error", text: "Whole seconds, from 0 to 86400 (a day)." });
              return;
            }
            if (await savePref("requests.timeout_seconds", v)) void refetch();
          }}
        />
      ),
    },
    {
      key: "build.library_holes",
      section: "Security",
      title: "Look for known holes in libraries",
      description:
        "Sends the names and versions of your projects' libraries to osv.dev, the open database of known security holes, when a build is loaded and once a day. Nothing else is sent.",
      control: () => (
        <OnOff
          value={effective("build.library_holes") === true}
          disabled={isLocked("build.library_holes")}
          onPick={async (on) => {
            if (await savePref("build.library_holes", on)) void refetch();
          }}
        />
      ),
    },
    {
      key: "editor.keymap",
      section: "Keymap",
      title: "Keymap",
      description: "Shortcuts from the IDE you already know. Single keys are changed under Keymap.",
      control: () => (
        <Choice
          value={preset()}
          disabled={isLocked("editor.keymap")}
          options={(Object.keys(PRESET_NAMES) as PresetId[]).map((id) => [id, PRESET_NAMES[id]])}
          onPick={(id) => void savePreset(id)}
        />
      ),
    },
  ];

  const advanced = createMemo<Row[]>(() => {
    const eff = data()?.effective;
    if (!eff) return [];
    return (
      flatten(eff)
        // These have a page or a view of their own.
        .filter(([k]) => !/^editor\.(templates|bookmarks)\b/.test(k))
        .filter(([k]) => !k.startsWith("ui.") && !known.some((r) => r.key === k))
        .map(([key, value]) => ({
          key,
          section: isLocked(key) ? "Company policy" : "Advanced",
          title: key,
          description: "",
          control: () => (
            <input
              class="input mono value"
              value={JSON.stringify(value)}
              aria-label={key}
              disabled={isLocked(key)}
              onChange={async (e) => {
                const raw = e.currentTarget.value;
                let v: unknown = raw;
                try {
                  v = JSON.parse(raw);
                } catch {
                  // Plain text is a string value.
                }
                if (await savePref(key, v)) {
                  notify({ kind: "success", text: `${key} saved` });
                  void refetch();
                }
              }}
            />
          ),
        }))
    );
  });

  const mcp = () => section() === "MCP servers" && !query();
  const ownPage = () =>
    !query() &&
    [
      "Accounts",
      "Agent plugins",
      "Agents",
      "Build tools",
      "Hooks",
      "Instructions",
      "MCP servers",
      "Skills",
      "Templates",
      "Tools",
      "Voice",
    ].includes(section());
  const rows = createMemo(() => {
    const q = query().trim().toLowerCase();
    const all = [...known, ...advanced()];
    if (q) return all.filter((r) => has(`${r.title} ${r.key} ${r.description}`.toLowerCase(), q));
    return all.filter((r) => r.section === section());
  });

  return (
    <div class="prefs">
      <nav class="prefs-nav" aria-label="Settings sections">
        <For each={SECTIONS}>
          {(s) => (
            <button
              type="button"
              class="row"
              classList={{ on: !query() && section() === s }}
              onClick={() => {
                setQuery("");
                setSection(s);
              }}
            >
              {s}
            </button>
          )}
        </For>
      </nav>
      <Show when={section() === "Keymap" && !query()}>
        <KeymapEditor />
      </Show>
      <div class="prefs-main" hidden={section() === "Keymap" && !query()}>
        <div class="prefs-bar">
          <Icon name="search" size={14} />
          <input
            class="prefs-search"
            placeholder="Search settings"
            value={query()}
            onInput={(e) => setQuery(e.currentTarget.value)}
          />
        </div>
        <Show when={mcp()}>
          <McpPage locked={isLocked} read={effective} again={() => void refetch()} />
        </Show>
        <div class="prefs-list scroll" hidden={mcp()}>
          <Show when={section() === "Accounts" && !query()}>
            <KeysPage />
          </Show>
          <Show when={section() === "Tools" && !query()}>
            <ToolsPage locked={isLocked("ui.tools")} />
          </Show>
          <Show when={section() === "Agents" && !query()}>
            <AgentsPage locked={isLocked} read={effective} again={() => void refetch()} />
          </Show>
          <Show when={section() === "Build tools" && !query()}>
            <BuildPage locked={isLocked} read={effective} again={() => void refetch()} />
          </Show>
          <Show when={section() === "Voice" && !query()}>
            <VoicePage locked={isLocked} read={effective} again={() => void refetch()} />
          </Show>
          <Show when={section() === "Skills" && !query()}>
            <SkillsPage locked={isLocked} read={effective} again={() => void refetch()} />
          </Show>
          <Show when={section() === "Instructions" && !query()}>
            <RulesPage locked={isLocked} read={effective} again={() => void refetch()} />
          </Show>
          <Show when={section() === "Hooks" && !query()}>
            <HooksPage locked={isLocked} read={effective} again={() => void refetch()} />
          </Show>
          <Show when={section() === "Agent plugins" && !query()}>
            <PluginsPage locked={isLocked} read={effective} again={() => void refetch()} />
          </Show>
          <Show when={section() === "Templates" && !query()}>
            <TemplatesPage locked={isLocked("editor.templates")} />
          </Show>
          <For
            each={ownPage() ? [] : rows()}
            fallback={
              <div class="prefs-empty" hidden={ownPage()}>
                {section() === "Company policy" && !query()
                  ? "Your organisation has not locked any settings."
                  : "No settings match."}
              </div>
            }
          >
            {(r) => (
              <div class="pref">
                <div class="pref-text">
                  <div class="pref-title">
                    <span class={r.description ? "" : "mono"}>{r.title}</span>
                    <Show when={isLocked(r.key)}>
                      <span class="pref-lock" title="Set by your organisation">
                        <Icon name="lock" size={12} /> Set by your organisation
                      </span>
                    </Show>
                  </div>
                  <Show when={r.description}>
                    <div class="pref-desc">{r.description}</div>
                  </Show>
                </div>
                <div class="pref-control">{r.control()}</div>
                <Show
                  when={
                    (r.key === BAR_KEY || r.key.startsWith("ui.appearance.")) && !isLocked(r.key)
                  }
                >
                  <button
                    type="button"
                    class="btn ghost sm"
                    onClick={() =>
                      r.key === BAR_KEY
                        ? void saveBar({})
                        : setAppearance({
                            [r.key.split(".").pop() ?? ""]: (DEFAULT_APPEARANCE as unknown as Tree)[
                              r.key.split(".").pop() ?? ""
                            ],
                          } as Partial<Appearance>)
                    }
                  >
                    Reset
                  </button>
                </Show>
              </div>
            )}
          </For>
        </div>
      </div>
    </div>
  );
}

// ---- keymap editor --------------------------------------------------------

/** VS Code and IntelliJ action ids this product has an equivalent for. */
const VSCODE_IDS: Record<string, string> = {
  "workbench.action.quickOpen": "ui.palette.files",
  "workbench.action.showCommands": "ui.palette.commands",
  "workbench.action.gotoLine": "ui.palette.line",
  "workbench.action.toggleSidebarVisibility": "ui.stack.left.toggle",
  "workbench.action.togglePanel": "ui.stack.bottom.toggle",
  "workbench.action.toggleAuxiliaryBar": "ui.stack.right.toggle",
  "workbench.action.toggleZenMode": "ui.lens.toggle",
  "workbench.action.splitEditor": "ui.view.splitRight",
  "workbench.action.files.openFolder": "workspace.openFolder",
  "workbench.action.closeFolder": "workspace.close",
  "workbench.action.selectTheme": "ui.theme.pick",
  "workbench.action.openSettings": "ui.settings.open",
  "workbench.action.openGlobalKeybindings": "ui.keymap.open",
  "workbench.files.action.showActiveFileInExplorer": "ui.files.reveal",
};
const INTELLIJ_IDS: Record<string, string> = {
  SearchEverywhere: "ui.palette.open",
  GotoFile: "ui.palette.files",
  GotoAction: "ui.palette.commands",
  GotoLine: "ui.palette.line",
  ActivateProjectToolWindow: "ui.stack.left.toggle",
  ActivateTerminalToolWindow: "ui.stack.bottom.toggle",
  HideAllWindows: "ui.full.toggle",
  MaximizeToolWindow: "ui.full.toggle",
  QuickChangeScheme: "ui.theme.pick",
  ShowSettings: "ui.settings.open",
  SelectInProjectView: "ui.files.reveal",
};

const vscodeStroke = (k: string) =>
  k
    .split(" ")
    .map((s) => s.replace(/\bcmd\b/g, "meta").replace(/\bwin\b/g, "meta"))
    .join(" ");
const intellijStroke = (k: string) => {
  const t = k.trim().split(/\s+/);
  const key = (t.pop() ?? "").toLowerCase().replace(/^back_quote$/, "`");
  const mods = t.map((m) => (m === "control" ? "ctrl" : m.toLowerCase()));
  return [...mods, key].join("+");
};

function parseImport(name: string, text: string): { added: Binding[]; skipped: number } {
  const added: Binding[] = [];
  let skipped = 0;
  if (name.endsWith(".xml")) {
    const doc = new DOMParser().parseFromString(text, "application/xml");
    for (const action of doc.querySelectorAll("action")) {
      const id = INTELLIJ_IDS[action.getAttribute("id") ?? ""];
      for (const ks of action.querySelectorAll("keyboard-shortcut")) {
        const first = ks.getAttribute("first-keystroke");
        if (!id || !first) {
          skipped++;
          continue;
        }
        const second = ks.getAttribute("second-keystroke");
        added.push({
          key: [first, second]
            .filter(Boolean)
            .map((x) => intellijStroke(x ?? ""))
            .join(" "),
          command: id,
        });
      }
    }
  } else {
    const clean = text.replace(/^\s*\/\/.*$/gm, "");
    const list = JSON.parse(clean) as { key: string; command: string; when?: string }[];
    for (const e of list) {
      const removal = e.command.startsWith("-");
      const id = VSCODE_IDS[removal ? e.command.slice(1) : e.command];
      if (!id) {
        skipped++;
        continue;
      }
      added.push({ key: vscodeStroke(e.key), command: removal ? `-${id}` : id });
    }
  }
  return { added, skipped };
}

export function KeymapEditor() {
  const [query, setQuery] = createSignal("");
  const [onlyConflicts, setOnlyConflicts] = createSignal(false);
  const [rec, setRec] = createSignal<{ command: string; strokes: string[] } | null>(null);
  let recTimer: ReturnType<typeof setTimeout> | undefined;
  let fileInput: HTMLInputElement | undefined;

  const clashKeys = createMemo(() => new Set(conflicts().map(([k]) => k)));
  const defaults = createMemo(() => presetBindings(preset(), isMac).map((b) => b.command));
  const mine = (id: string) =>
    overrides().filter((o) => o.command === id || o.command === `-${id}`);

  const rows = createMemo(() => {
    const q = query().trim().toLowerCase();
    return commands()
      .map((c) => {
        const keys = bindings().filter((x) => x.command === c.id);
        return { id: c.id, title: `${c.category}: ${c.title}`, keys };
      })
      .filter(
        (r) =>
          !q || has(`${r.title} ${r.id} ${r.keys.map((k) => k.key).join(" ")}`.toLowerCase(), q),
      )
      .filter((r) => !onlyConflicts() || r.keys.some((k) => clashKeys().has(k.key)));
  });

  const startRecording = (command: string) => {
    setRec({ command, strokes: [] });
    setRecording(true);
  };
  const stopRecording = () => {
    clearTimeout(recTimer);
    setRec(null);
    setRecording(false);
  };
  const onRecordKey = (e: KeyboardEvent) => {
    const r = rec();
    if (!r) return;
    e.preventDefault();
    e.stopPropagation();
    if (["Shift", "Control", "Alt", "Meta"].includes(e.key)) return;
    if (e.key === "Escape") return stopRecording();
    const strokes = [...r.strokes, strokeOf(e)].slice(-2);
    setRec({ ...r, strokes });
  };
  const recordedKey = () => rec()?.strokes.join(" ") ?? "";
  const clashWith = () =>
    bindings()
      .filter((b) => b.key === normalizeKey(recordedKey()) && b.command !== rec()?.command)
      .map((b) => {
        const c = commands().find((x) => x.id === b.command);
        return c ? `${c.category}: ${c.title}` : b.command;
      });

  const saveRecorded = async () => {
    const r = rec();
    if (!r?.strokes.length) return;
    const rest = overrides().filter(
      (o) => o.command !== r.command && o.command !== `-${r.command}`,
    );
    const list = [
      ...rest,
      { key: r.strokes.join(" "), command: `-${r.command}` },
      { key: r.strokes.join(" "), command: r.command },
    ];
    stopRecording();
    await saveOverrides(list);
  };
  const removeKeys = (id: string) =>
    void saveOverrides([
      ...overrides().filter((o) => o.command !== id && o.command !== `-${id}`),
      { key: "", command: `-${id}` },
    ]);
  const reset = (id: string) =>
    void saveOverrides(overrides().filter((o) => o.command !== id && o.command !== `-${id}`));

  const importFile = async (f: File) => {
    try {
      const { added, skipped } = parseImport(f.name.toLowerCase(), await f.text());
      const ids = new Set(added.map((a) => a.command.replace(/^-/, "")));
      const keep = overrides().filter((o) => !ids.has(o.command.replace(/^-/, "")));
      const removals = [...ids].map((id) => ({ key: "", command: `-${id}` }));
      await saveOverrides([
        ...keep,
        ...removals,
        ...added.filter((a) => !a.command.startsWith("-")),
      ]);
      notify({
        kind: "success",
        text: `Imported ${added.length} bindings from ${f.name}${skipped ? `; ${skipped} have no equivalent here` : ""}.`,
      });
    } catch (e) {
      notify({
        kind: "error",
        text: `Cannot import ${f.name}: ${e instanceof Error ? e.message : e}`,
      });
    }
  };

  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: while a row records keys, the view catches the keys pressed inside it
    <div class="keymap" onKeyDown={onRecordKey}>
      <div class="prefs-bar">
        <Choice
          value={preset()}
          disabled={locked().includes("editor.keymap")}
          options={(Object.keys(PRESET_NAMES) as PresetId[]).map((id) => [id, PRESET_NAMES[id]])}
          onPick={(id) => void savePreset(id)}
        />
        <Icon name="search" size={14} />
        <input
          class="prefs-search"
          placeholder="Search commands or keys"
          value={query()}
          onInput={(e) => setQuery(e.currentTarget.value)}
        />
        <button
          type="button"
          class="btn sm"
          classList={{ on: onlyConflicts() }}
          onClick={() => setOnlyConflicts(!onlyConflicts())}
        >
          Conflicts {conflicts().length ? `(${conflicts().length})` : ""}
        </button>
        <button type="button" class="btn sm" onClick={() => fileInput?.click()}>
          Import
        </button>
        <input
          type="file"
          accept=".json,.xml"
          hidden
          ref={(el) => {
            fileInput = el;
          }}
          onChange={(e) => {
            const f = e.currentTarget.files?.[0];
            if (f) void importFile(f);
            e.currentTarget.value = "";
          }}
        />
      </div>
      <div class="km-head section-label">
        <span class="grow">Command</span>
        <span class="km-keys">Keys</span>
        <span class="km-src">Source</span>
        <span class="km-act" />
      </div>
      <div class="prefs-list scroll">
        <For each={rows()}>
          {(r) => (
            <div class="km-row" classList={{ editing: rec()?.command === r.id }}>
              <span class="grow truncate">{r.title}</span>
              <span class="km-keys">
                <Show
                  when={rec()?.command === r.id}
                  fallback={
                    <For each={r.keys} fallback={<span class="fg3">none</span>}>
                      {(k) => (
                        <span class="km-key" classList={{ clash: clashKeys().has(k.key) }}>
                          <Keys keys={k.key} />
                        </span>
                      )}
                    </For>
                  }
                >
                  <span class="km-rec" aria-live="polite">
                    {recordedKey() ? (
                      <Keys keys={recordedKey()} />
                    ) : (
                      "Press the keys, Esc to cancel"
                    )}
                  </span>
                </Show>
              </span>
              <span class="km-src fg3">
                {mine(r.id).length ? "yours" : defaults().includes(r.id) ? "preset" : ""}
              </span>
              <span class="km-act">
                <Show
                  when={rec()?.command === r.id}
                  fallback={
                    <>
                      <button
                        type="button"
                        class="btn ghost sm"
                        onClick={() => startRecording(r.id)}
                      >
                        Change
                      </button>
                      <Show when={r.keys.length}>
                        <button type="button" class="btn ghost sm" onClick={() => removeKeys(r.id)}>
                          Remove
                        </button>
                      </Show>
                      <Show when={mine(r.id).length}>
                        <button type="button" class="btn ghost sm" onClick={() => reset(r.id)}>
                          Reset
                        </button>
                      </Show>
                    </>
                  }
                >
                  <Show when={clashWith().length}>
                    <span class="s-warn km-clash">Also on: {clashWith().join(", ")}</span>
                  </Show>
                  <button
                    type="button"
                    class="btn sm primary"
                    disabled={!recordedKey()}
                    onClick={() => void saveRecorded()}
                  >
                    Save
                  </button>
                  <button type="button" class="btn ghost sm" onClick={stopRecording}>
                    Cancel
                  </button>
                </Show>
              </span>
            </div>
          )}
        </For>
      </div>
    </div>
  );
}
