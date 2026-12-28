/** Settings, Hooks: which count, and what they may do (ADR-0131). */
import { onMount, Show } from "solid-js";
import { openPage } from "../core/agents";
import { refresh, trouble, watchHooks } from "../core/hooks";
import { savePref } from "../core/prefs";
import { Group, Line, OnOff } from "./agentParts";
import { FromIde } from "./ready";
import "./toolsPage.css";
import "./agentsPage.css";

export function HooksPage(props: {
  locked: (key: string) => boolean;
  read: (key: string) => unknown;
  again: () => void;
}) {
  onMount(watchHooks);
  const save = async (key: string, value: unknown) => {
    if (await savePref(key, value)) props.again();
    await refresh();
  };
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
  const number = (
    key: string,
    title: string,
    says: string,
    usual: number,
    least: number,
    most: number,
  ) => (
    <Line title={title} says={says} locked={props.locked(key)}>
      <input
        class="input num agents-number"
        type="number"
        min={least}
        max={most}
        aria-label={title}
        disabled={props.locked(key)}
        value={Number(props.read(key) ?? usual)}
        onChange={(e) => {
          const n = Math.round(Number(e.currentTarget.value));
          if (Number.isFinite(n) && n >= least && n <= most) void save(key, n);
          else e.currentTarget.value = String(props.read(key) ?? usual);
        }}
      />
    </Line>
  );
  return (
    <div class="tools-page">
      <div class="tools-top">
        <p class="pref-desc grow">
          A hook does something by itself at a moment of an agent's work: refuse a command, check
          changed files, tell someone. Set once, it holds for every agent.
        </p>
        <button type="button" class="btn sm" onClick={() => openPage("hooks")}>
          All hooks…
        </button>
      </div>
      <Show when={trouble()}>
        <p class="s-danger">{trouble()}</p>
      </Show>
      <Group title="Which count">
        {flag(
          "ai.hooking.on",
          "Hooks",
          "Off: none of yours or of the IDE runs or refuses anything. Those of your organisation always count.",
        )}
        <FromIde of="hooks" page={() => openPage("hooks")} />
        {flag(
          "ai.hooking.projects",
          "Hooks of projects",
          "From .ide/hooks.json, and only after you looked at them and said yes.",
        )}
      </Group>
      <Group title="What they may do">
        {flag(
          "ai.hooking.addresses",
          "Call addresses on this computer",
          "They are sent what happened. Others cannot be called at all.",
        )}
        {number(
          "ai.hooking.seconds",
          "Seconds a hook may take",
          "Then it is stopped, unless the hook says another time.",
          60,
          1,
          3600,
        )}
        {number(
          "ai.hooking.off_after",
          "Switch off after failures in a row",
          "0 for never. A hook that guards a step stays on and asks you instead.",
          3,
          0,
          100,
        )}
      </Group>
      <Group
        title="How far they reach"
        says="Claude Code and Copilot are asked before every step. For steps they take without a question, a new rule holds from the next session."
      >
        <Line
          title="Codex, IBM Bob and others"
          says="Rules hold where these agents ask the app, and for the tools of this app. What they do without asking they do under their own settings; changed files can still be undone."
        >
          <span />
        </Line>
      </Group>
    </div>
  );
}
