/** The bar for what is half way: on the Git page, in Changes and in the conflict editor. */

import { Match, onCleanup, Show, Switch } from "solid-js";
import { createRead } from "../core/read";
import { reviewOf } from "../core/review";
import { newBranch, openLog, switchBranch } from "../editor/branches";
import { takeBack } from "../editor/gitActions";
import {
  type Bisect,
  bisectByTest,
  goOn,
  markBisect,
  noticeOutside,
  openConflicts,
  type RepoState,
  type StateAt,
  skipCommit,
  splitCommit,
  stateAt,
  stateOf,
  stopBisect,
} from "../editor/replay";
import { gitTick, setGitTick } from "../editor/state";
import { Icon } from "../kit/icons";

const files = (n: number) => `${n} ${n === 1 ? "file clashes" : "files clash"}`;
/** Lines of a rebase list that stand for a commit. */
const commitsIn = (list: string[]) => list.filter((l) => !/^(exec|x|label|reset) /.test(l)).length;

function Stopped(props: { root: string; at: RepoState; solving?: boolean }) {
  const verb = () => props.at.state ?? "";
  const clashes = () => props.at.conflicts.length;
  const place = () => {
    const done = commitsIn(props.at.done);
    const all = done + commitsIn(props.at.todo);
    return verb() === "rebase" && all ? `, commit ${done} of ${all}` : "";
  };
  return (
    <div class="log-note" role="status">
      <span class="grow">
        <span class="strong">
          {verb()[0]?.toUpperCase()}
          {verb().slice(1)} half way{place()}
        </span>
        {props.at.stopped_subject ? `, at “${props.at.stopped_subject}”` : ""}
        {clashes()
          ? `: ${files(clashes())}.`
          : props.at.can_split
            ? ": change or split it, then go on."
            : ": go on when you are ready."}
      </span>
      <Show when={clashes() && !props.solving}>
        <button type="button" class="btn sm" onClick={() => openConflicts(props.root)}>
          Solve
        </button>
      </Show>
      <Show when={props.at.can_split}>
        <button
          type="button"
          class="btn ghost sm"
          title="Its changes are loose again, to commit in parts"
          onClick={() => splitCommit(props.root)}
        >
          Split this commit
        </button>
      </Show>
      <Show when={!clashes()}>
        <button
          type="button"
          class="btn sm"
          title={`git ${verb()} --continue`}
          onClick={() => goOn(props.root)}
        >
          Go on
        </button>
      </Show>
      <Show when={verb() !== "merge" && clashes()}>
        <button
          type="button"
          class="btn ghost sm"
          title={`git ${verb()} --skip`}
          onClick={() => skipCommit(props.root, props.at.stopped_subject ?? "This commit")}
        >
          Skip this commit
        </button>
      </Show>
      <button
        type="button"
        class="btn ghost sm"
        title={`Everything as it was before (git ${verb()} --abort)`}
        onClick={() => takeBack(props.root)}
      >
        Take it back
      </button>
      <AskGit root={props.root} />
    </div>
  );
}

function Search(props: { root: string; at: Bisect }) {
  // A test in the terminal moves it on: look again while it runs.
  const timer = setInterval(() => {
    if (!props.at.first_bad && document.visibilityState === "visible") void look();
  }, 2500);
  onCleanup(() => clearInterval(timer));
  const look = async () => {
    const now = await stateOf(props.root).catch(() => null);
    if (now && JSON.stringify(now.bisect) !== JSON.stringify(props.at)) setGitTick(gitTick() + 1);
  };
  const end = () => (props.at.from && !/^[0-9a-f]{40}$/.test(props.at.from) ? props.at.from : "");
  return (
    <div class="log-note" role="status">
      <Switch
        fallback={
          <>
            <span class="grow">
              <span class="strong">Finding what broke it.</span> Does it work at “{props.at.at}”?
              <span class="fg3">
                {" "}
                {props.at.left ?? "Some"} {props.at.left === 1 ? "commit" : "commits"} left
                {props.at.steps ? `, about ${props.at.steps} more` : ""}
              </span>
            </span>
            <button type="button" class="btn sm" onClick={() => markBisect(props.root, "good")}>
              It works
            </button>
            <button type="button" class="btn sm" onClick={() => markBisect(props.root, "bad")}>
              It is broken
            </button>
            <button
              type="button"
              class="btn ghost sm"
              title="This one cannot be judged, for example it does not build"
              onClick={() => markBisect(props.root, "skip")}
            >
              Can’t tell
            </button>
            <button
              type="button"
              class="btn ghost sm"
              title="Run a command on each commit until it is found"
              onClick={() => bisectByTest(props.root)}
            >
              Let a test decide…
            </button>
          </>
        }
      >
        <Match when={props.at.first_bad}>
          {(c) => (
            <>
              <span class="grow">
                <span class="strong">Found:</span> it broke in{" "}
                <span class="mono">{c().sha.slice(0, 8)}</span> “{c().subject}”.
              </span>
              <button type="button" class="btn sm" onClick={() => openLog(props.root, c().sha)}>
                Show it
              </button>
            </>
          )}
        </Match>
        <Match when={props.at.possible.length}>
          <span
            class="grow"
            title={props.at.possible.map((c) => `${c.sha.slice(0, 8)} ${c.subject}`).join("\n")}
          >
            <span class="strong">Nearly found:</span> it is one of {props.at.possible.length}{" "}
            commits, the rest could not be judged.
          </span>
          <button
            type="button"
            class="btn sm"
            onClick={() => openLog(props.root, props.at.possible[0]?.sha)}
          >
            Show them
          </button>
        </Match>
      </Switch>
      <button type="button" class="btn ghost sm" onClick={() => stopBisect(props.root)}>
        {end() ? `Back to ${end()}` : "Stop"}
      </button>
    </div>
  );
}

/** Said while no branch is checked out. */
function Detached(props: { root: string; at: RepoState }) {
  const lone = () => props.at.detached_only.length;
  return (
    <div class="log-note" role="status">
      <span class="grow">
        You are looking at commit <span class="mono">{props.at.head?.slice(0, 8)}</span>, on no
        branch (detached HEAD).{" "}
        {lone()
          ? `${lone()} ${lone() === 1 ? "commit" : "commits"} made here would be lost: make a branch to keep them.`
          : "Commits made here belong to no branch."}
      </span>
      <button type="button" class="btn sm" onClick={() => newBranch(props.root)}>
        Make a branch here
      </button>
      <Show when={props.at.previous_branch}>
        {(b) => (
          <button
            type="button"
            class="btn ghost sm"
            title={`git switch ${b()}`}
            onClick={() => switchBranch(props.root, b())}
          >
            Go back to {b()}
          </button>
        )}
      </Show>
    </div>
  );
}

export function HalfDone(props: { root: string; at: RepoState; solving?: boolean }) {
  return (
    <Switch>
      <Match when={props.at.state}>
        <Stopped root={props.root} at={props.at} solving={props.solving} />
      </Match>
      <Match when={props.at.bisect}>{(b) => <Search root={props.root} at={b()} />}</Match>
      {/* A pull request opened to read is on no branch on purpose. */}
      <Match
        when={!props.at.branch && props.at.head && reviewOf(props.root)?.head !== props.at.head}
      >
        <Detached root={props.root} at={props.at} />
      </Match>
    </Switch>
  );
}

/** The way out for who is stuck: the agent one talks with, made ready for Git. */
export function AskGit(props: { root?: string }) {
  return (
    <button
      type="button"
      class="btn ghost sm"
      title="Ask the agent of your session to do it. It knows the Git tools of this app and shows a plan before it changes anything."
      onClick={() => void import("../core/skills").then((s) => s.askGit(props.root))}
    >
      <Icon name="agent" size={13} />
      Ask Git
    </button>
  );
}

/** The same bar where the state is not at hand. */
export function HalfDoneAt(props: { root: string }) {
  const [at] = createRead(
    () => ({ root: props.root, tick: gitTick() }),
    (q): Promise<StateAt | undefined> => stateAt(q.root).catch(() => undefined),
  );
  noticeOutside(() => at.latest);
  return (
    <Show when={at.latest?.root === props.root ? at.latest : undefined}>
      {(s) => <HalfDone root={props.root} at={s().at} />}
    </Show>
  );
}
