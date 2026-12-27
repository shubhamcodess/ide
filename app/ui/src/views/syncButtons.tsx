/** Pull, push and both, for one project: always in the same place, with how many commits. */
import { type JSX, Show } from "solid-js";
import { doingOf } from "../core/gitNews";
import { commits, type Doing, nextStep, pressable, STEP_ICON } from "../core/gitNext";
import { takeStep } from "../core/gitSync";
import type { Status } from "../editor/gitStatus";
import { Icon, type IconName } from "../kit/icons";

function Act(props: {
  icon: IconName;
  label: string;
  title: string;
  count?: number;
  /** This is what goes on now. */
  now: boolean;
  off: boolean;
  run: () => void;
  children?: JSX.Element;
}) {
  return (
    <button
      type="button"
      class="git-act"
      classList={{ has: !!props.count || !!props.children }}
      aria-label={props.label}
      aria-busy={props.now}
      title={props.title}
      disabled={props.off}
      onClick={() => props.run()}
    >
      <Show when={!props.now} fallback={<span class="busy-ring" aria-hidden="true" />}>
        <Icon name={props.icon} size={14} />
      </Show>
      {props.children}
      <Show when={props.count}>
        <span class="num">{props.count}</span>
      </Show>
    </button>
  );
}

export function SyncButtons(props: { at: Status; busy: boolean }) {
  const doing = () => doingOf(props.at.root);
  const off = () => !!doing() || props.busy;
  const go = (what: Doing) => () => takeStep(props.at.root, what);
  /** What has no count: a branch that is new to the server, or commits that were rewritten. */
  const other = () => {
    const s = nextStep(props.at);
    return s && (s.do === "publish" || s.do === "replace") ? s : undefined;
  };
  return (
    <Show when={pressable(props.at)}>
      {/* biome-ignore lint/a11y/useSemanticElements: a fieldset would bring its own box */}
      <div class="git-acts" role="group" aria-label="Pull and push">
        <Show
          when={!other()}
          fallback={
            <Act
              icon="arrowUp"
              label={other()?.label ?? ""}
              title={other()?.title ?? ""}
              now={!!doing()}
              off={off()}
              run={go(other()?.do ?? "push")}
            >
              <span>{other()?.label}</span>
            </Act>
          }
        >
          <Act
            icon={STEP_ICON.pull}
            label={props.at.behind ? `Pull ${props.at.behind}` : "Pull"}
            title={
              props.at.behind
                ? `Pull ${commits(props.at.behind)}`
                : "Pull: nothing new when last fetched"
            }
            count={props.at.behind}
            now={doing() === "Pulling…"}
            off={off()}
            run={go("pull")}
          />
          <Act
            icon={STEP_ICON.push}
            label={props.at.ahead ? `Push ${props.at.ahead}` : "Push"}
            title={props.at.ahead ? `Push ${commits(props.at.ahead)}` : "Nothing to push"}
            count={props.at.ahead}
            now={doing() === "Pushing…"}
            off={off() || !props.at.ahead}
            run={go("push")}
          />
          <Act
            icon={STEP_ICON.sync}
            label="Sync"
            title="Sync: pull, then push"
            now={doing() === "Syncing…"}
            off={off()}
            run={go("sync")}
          />
        </Show>
      </div>
    </Show>
  );
}
