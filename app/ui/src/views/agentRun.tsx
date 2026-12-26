/** Run, on a command in an answer, and how it went below it. */
import { Match, Show, Switch } from "solid-js";
import { agentPrefs } from "../core/agentPrefs";
import {
  commandsIn,
  type Ran,
  ranOf,
  runCommands,
  type Spot,
  showRun,
  tellOutput,
  terminals,
} from "../core/agentRuns";
import { nameOf, session } from "../core/agents";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { Icon } from "../kit/icons";

const WINDOWS = /Win/.test(navigator.platform);

/** What a block of an answer gets when it is a command. */
export function runActs(chat: string, n: number, code: string, lang: string) {
  if (!agentPrefs().run) return undefined;
  const command = commandsIn(code, lang, WINDOWS);
  if (!command) return undefined;
  const at: Spot = { chat, n, command };
  return {
    head: <RunHead at={at} />,
    foot: <RunFoot at={at} />,
  };
}

function RunHead(props: { at: Spot }) {
  const busy = () => ["starts", "runs"].includes(ranOf(props.at)?.state ?? "");
  const go = (how?: Parameters<typeof runCommands>[1]) => void runCommands(props.at, how);
  const more = async (e: MouseEvent) => {
    const at = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const open = await terminals().catch(() => []);
    const agent = nameOf(session(props.at.chat)?.agent ?? "");
    const items: MenuEntry[] = [
      { label: `Run, and give ${agent} the output`, run: () => go({ tell: true }) },
      { label: "Run in a new terminal", run: () => go({ where: "new" }) },
      ...(open.length ? (["-"] as MenuEntry[]) : []),
      ...open.map((t) => ({
        label: `Run in ${t.title}`,
        disabled: t.busy,
        reason: "Something else runs in it",
        run: () => go({ where: t.id }),
      })),
    ];
    openContextMenu(at.left, at.bottom + 2, items);
  };
  return (
    <span class="md-run">
      <button
        type="button"
        class="doc-copy"
        title="Run it in a terminal of this app"
        disabled={busy()}
        onClick={() => go()}
      >
        Run
      </button>
      <button
        type="button"
        class="doc-copy md-run-more"
        title="More ways to run it"
        aria-label="More ways to run it"
        disabled={busy()}
        onClick={(e) => void more(e)}
      >
        <Icon name="chevron" size={11} />
      </button>
    </span>
  );
}

function RunFoot(props: { at: Spot }) {
  const ran = () => ranOf(props.at);
  return (
    <div class="md-ran" classList={{ none: !ran() }} role="status">
      <Show when={ran()}>{(r) => <How at={props.at} r={r()} />}</Show>
    </div>
  );
}
function How(props: { at: Spot; r: Ran }) {
  const agent = () => nameOf(session(props.at.chat)?.agent ?? "");
  return (
    <>
      <Switch>
        <Match when={props.r.state === "done"}>
          <Icon name="check" size={13} />
          <span>Ended in</span>
        </Match>
        <Match when={props.r.state === "gone"}>
          <Icon name="activity" size={13} />
          <span>The terminal was closed:</span>
        </Match>
        <Match when={true}>
          <span class="busy-ring" />
          <span>Runs in</span>
        </Match>
      </Switch>
      <button type="button" class="word-link truncate" onClick={() => showRun(props.r)}>
        {props.r.title}
      </button>
      <span class="grow" />
      <Show
        when={!props.r.told}
        fallback={<span class="meta truncate">{agent()} has the output</span>}
      >
        <Show when={props.r.state === "done" || props.r.state === "runs"}>
          <button type="button" class="btn sm" onClick={() => void tellOutput(props.at)}>
            Give {agent()} the output
          </button>
        </Show>
      </Show>
    </>
  );
}
