/**
 * Ask Git (U7d): one says or picks what is to happen, sees each step with its
 * Git command, and nothing runs before a yes.
 */
import { createEffect, createSignal, For, on, Show } from "solid-js";
import { gitAgent, used } from "../core/agentPrefs";
import { NOBODY, type Writer } from "../core/commitAgent";
import {
  canRepair,
  drop,
  type Goal,
  goOn,
  look,
  plan as makePlan,
  markOf,
  type Plan,
  pause,
  readersFor,
  repairStop,
  run,
  type Step,
  type Stop,
  setWords,
  stopText,
  stopThinking,
  workOf,
} from "../core/gitAgent";
import { notify } from "../core/notify";
import { openPicker } from "../core/palette";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { type Branches, reposByOrg, said } from "../editor/branches";
import { openUndoList, savedFirst } from "../editor/gitActions";
import { openConflicts } from "../editor/replay";
import { activeFile, gitTick } from "../editor/state";
import { Icon } from "../kit/icons";
import { Choice } from "./Choice";
import type { ViewProps } from "./registry";
import "./gitAsk.css";

const SHOWN = 6;
const capital = (t: string) => t.charAt(0).toUpperCase() + t.slice(1);

function StepRow(props: { step: Step; n: number; running: boolean }) {
  const [all, setAll] = createSignal(false);
  const about = () => (all() ? props.step.about : props.step.about.slice(0, SHOWN));
  const more = () => props.step.about.length - about().length;
  const status = () => (props.running ? "running" : props.step.status);
  return (
    <li
      class="gitask-step"
      data-status={status()}
      aria-current={props.running ? "step" : undefined}
    >
      <span class="gitask-n" role="img" aria-label={`Step ${props.n}, ${status()}`}>
        <Show when={status() === "done"} fallback={props.n}>
          <Icon name="check" size={12} />
        </Show>
      </span>
      <div class="grow">
        <div class="gitask-title">
          <span class="grow">{props.step.title}</span>
          <Show when={props.running}>
            <span class="meta">Running…</span>
          </Show>
          <Show when={!props.running && status() !== "done" && markOf(props.step)}>
            {(m) => <span class="chip warn">{m()}</span>}
          </Show>
        </div>
        <Show when={props.step.about.length}>
          <ul class="gitask-about">
            <For each={about()}>{(a) => <li>{a}</li>}</For>
            <Show when={more() > 0}>
              <li>
                <button type="button" class="btn ghost sm" onClick={() => setAll(true)}>
                  {more()} more
                </button>
              </li>
            </Show>
          </ul>
        </Show>
        <For each={props.step.shown}>{(c) => <code class="gitask-command">{c}</code>}</For>
      </div>
    </li>
  );
}

function Stopped(props: { root: string; stop: Stop; again: (goals: Goal[]) => void }) {
  const t = () => stopText(props.stop);
  const kind = () => props.stop.kind;
  const clash = () => kind() === "conflicts" || kind() === "clashes";
  const on = (confirm = false) => savedFirst(props.root) && goOn(props.root, confirm);
  return (
    <div
      class="gitask-stop"
      role="alert"
      ref={(el) => queueMicrotask(() => el.scrollIntoView({ block: "nearest" }))}
    >
      <p>{t().text}</p>
      <Show when={t().lost.length}>
        <ul class="gitask-about">
          <For each={t().lost.slice(0, 20)}>{(l) => <li>{l}</li>}</For>
          <Show when={t().lost.length > 20}>
            <li>and {t().lost.length - 20} more</li>
          </Show>
        </ul>
      </Show>
      <div class="gitask-row">
        <Show when={clash()}>
          <button type="button" class="btn primary sm" onClick={() => openConflicts(props.root)}>
            Solve
          </button>
          <button type="button" class="btn sm" onClick={() => on()}>
            Go on
          </button>
        </Show>
        <Show when={kind() === "confirm_required"}>
          <button type="button" class="btn danger sm" onClick={() => on(true)}>
            {props.stop.details?.protected ? "Do it" : "Lose them and go on"}
          </button>
        </Show>
        <Show when={kind() === "rejected"}>
          <button
            type="button"
            class="btn primary sm"
            onClick={() => props.again([{ goal: "sync" }, { goal: "push" }])}
          >
            Plan to sync, then push
          </button>
        </Show>
        <Show when={canRepair(props.stop)}>
          <button type="button" class="btn primary sm" onClick={() => repairStop(props.root)}>
            Repair…
          </button>
        </Show>
        <Show when={["rejected", "blocked", "failed"].includes(kind())}>
          <button type="button" class="btn sm" onClick={() => on()}>
            Try again
          </button>
        </Show>
        <button
          type="button"
          class="btn ghost sm"
          onClick={() => savedFirst(props.root) && void drop(props.root)}
        >
          Cancel the plan
        </button>
      </div>
    </div>
  );
}

function PlanCard(props: { root: string; plan: Plan; again: (goals: Goal[]) => void }) {
  const w = () => workOf(props.root);
  const running = () => w().busy === "running";
  const waits = () => ["proposed", "confirmed"].includes(props.plan.state);
  const start = (toEnd: boolean) => savedFirst(props.root) && void run(props.root, toEnd);
  return (
    <section class="gitask-plan" aria-label="Plan">
      <h3>{props.plan.summary}</h3>
      <Show when={props.plan.note}>
        <p class="meta">{props.plan.note}</p>
      </Show>
      <ol>
        <For each={props.plan.steps}>
          {(s, i) => (
            <StepRow step={s} n={i() + 1} running={running() && props.plan.next === i()} />
          )}
        </For>
      </ol>
      <Show when={!running() && props.plan.stop}>
        {(s) => <Stopped root={props.root} stop={s()} again={props.again} />}
      </Show>
      <Show when={running()}>
        <div class="gitask-row">
          <button
            type="button"
            class="btn sm"
            disabled={w().halt || !w().toEnd}
            onClick={() => pause(props.root)}
          >
            {w().halt ? "Pausing after this step…" : "Pause after this step"}
          </button>
        </div>
      </Show>
      <Show when={!running() && waits()}>
        <div class="gitask-row">
          <button type="button" class="btn primary sm" onClick={() => start(true)}>
            {props.plan.state === "proposed" ? "Run" : "Run the rest"}
          </button>
          <Show when={props.plan.steps.length - props.plan.next > 1}>
            <button type="button" class="btn sm" onClick={() => start(false)}>
              {props.plan.state === "proposed" ? "Step by step" : "Next step"}
            </button>
          </Show>
          <button type="button" class="btn ghost sm" onClick={() => void drop(props.root)}>
            Cancel
          </button>
        </div>
      </Show>
      <Show when={["done", "cancelled"].includes(props.plan.state)}>
        <div class="gitask-row">
          <span class="grow" role="status">
            {props.plan.state === "done"
              ? "Done."
              : props.plan.steps.some((s) => s.status === "done")
                ? "Cancelled. The steps with a mark did run."
                : "Cancelled. Nothing was changed."}
          </span>
          <button type="button" class="btn sm" onClick={() => void openUndoList(props.root)}>
            Undo…
          </button>
          <button type="button" class="btn ghost sm" onClick={() => void drop(props.root)}>
            Close
          </button>
        </div>
      </Show>
    </section>
  );
}

export function GitAsk(props: ViewProps) {
  const [picked, setPicked] = createSignal("");
  createEffect(
    on(
      () => props.view.props?.root,
      (r) => r && setPicked(r),
    ),
  );
  const [repos] = createRead(gitTick, reposByOrg);
  const root = () => {
    const all = repos.latest ?? [];
    const open = activeFile()?.root;
    return (
      picked() ||
      (all.find((r) => r.path === open) ?? all.find((r) => r.dirty) ?? all[0])?.path ||
      ""
    );
  };
  createEffect(() => root() && void look(root()));
  const w = () => workOf(root());
  const [readers] = createRead(
    () => ({ root: root(), set: gitAgent(), used: used() }),
    async (q) => (q.root ? await readersFor(q.root).catch((): Writer[] => []) : []),
  );
  const [by, setBy] = createSignal("");
  const agent = () => {
    const all = readers.latest ?? [];
    if (none()) return undefined;
    return all.find((a) => a.id === by()) ?? all[0];
  };
  const idle = () =>
    !!root() && !w().busy && !["stopped", "failed"].includes(w().plan?.state ?? "");
  const none = () => by() === NOBODY || (!by() && gitAgent() === NOBODY);
  const ask = async (q: { say: string } | { goals: Goal[] }) => {
    const at = root();
    // Typed before the accounts were read: they are waited for.
    const first = async () => (await readersFor(at).catch((): Writer[] => []))[0]?.id;
    void makePlan(at, q, none() ? NOBODY : (agent()?.id ?? (await first()) ?? NOBODY));
  };
  const say = () => idle() && w().words.trim() && void ask({ say: w().words.trim() });
  /** A plan that waits is dropped first; the new one takes its place. */
  const anew = async (goals: Goal[]) => {
    await drop(root());
    if (workOf(root()).plan?.state === "cancelled") void ask({ goals });
  };
  const pickBranch = async (title: string, goal: (name: string) => Goal) => {
    try {
      const b = await call<Branches>("git.branches", { root: root() });
      const names = [
        ...b.remote.map((x) => x.name),
        ...b.local.filter((x) => !x.current).map((x) => x.name),
      ];
      const main = b.default ? `origin/${b.default}` : "";
      names.sort((x, y) => Number(y === main) - Number(x === main));
      openPicker({
        title,
        placeholder: "Branch",
        items: (q) =>
          names
            .filter((n) => n.toLowerCase().includes(q.trim().toLowerCase()))
            .map((n) => ({
              id: n,
              label: n,
              icon: "branch" as const,
              run: () => void ask({ goals: [goal(n)] }),
            })),
      });
    } catch (e) {
      notify({ kind: "error", text: said(e) });
    }
  };
  return (
    <div class="gitask">
      <Show
        when={root()}
        fallback={
          <p class="view-empty">
            {repos.loading ? "Looking for repositories…" : "There is no Git repository here."}
          </p>
        }
      >
        <div class="gitask-ask">
          <Choice
            label="Repository"
            value={root()}
            choose={setPicked}
            options={(repos.latest ?? []).map((r) => ({
              value: r.path,
              label: r.name,
              meta: r.branch,
            }))}
          />
          <textarea
            class="input gitask-words"
            rows={3}
            aria-label="What Git is to do"
            placeholder="What Git is to do, such as: rebase onto main and push"
            value={w().words}
            onInput={(e) => setWords(root(), e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key !== "Enter" || e.shiftKey || e.isComposing) return;
              e.preventDefault();
              say();
            }}
          />
          <div class="gitask-row">
            <Show when={readers.latest?.length}>
              <Choice
                label="Understood by"
                value={agent()?.id ?? NOBODY}
                choose={setBy}
                options={[
                  ...(readers.latest ?? []).map((a) => ({ value: a.id, label: a.name })),
                  { value: NOBODY, label: "No agent, plain words only" },
                ]}
              />
            </Show>
            <span class="grow" />
            <Show
              when={w().busy !== "thinking"}
              fallback={
                <button type="button" class="btn sm" onClick={() => void stopThinking(root())}>
                  Stop
                </button>
              }
            >
              <button
                type="button"
                class="btn sm"
                classList={{ primary: !w().plan }}
                disabled={!idle() || !w().words.trim()}
                onClick={say}
              >
                Plan it
              </button>
            </Show>
          </div>
          <fieldset class="gitask-row" aria-label="Often wanted">
            <button
              type="button"
              class="btn ghost sm"
              disabled={!idle()}
              onClick={() => void ask({ goals: [{ goal: "sync" }] })}
            >
              Sync
            </button>
            <button
              type="button"
              class="btn ghost sm"
              disabled={!idle()}
              onClick={() => void ask({ goals: [{ goal: "push" }] })}
            >
              Push
            </button>
            <button
              type="button"
              class="btn ghost sm"
              disabled={!idle()}
              onClick={() => void pickBranch("Rebase onto", (onto) => ({ goal: "rebase", onto }))}
            >
              Rebase onto…
            </button>
            <button
              type="button"
              class="btn ghost sm"
              disabled={!idle()}
              onClick={() => void pickBranch("Merge", (branch) => ({ goal: "merge", branch }))}
            >
              Merge…
            </button>
            <button
              type="button"
              class="btn ghost sm"
              disabled={!idle() || !agent()}
              title={agent() ? "Several commits by topic from what changed" : "Needs an agent"}
              onClick={() => void ask({ goals: [{ goal: "split" }] })}
            >
              Split into commits
            </button>
          </fieldset>
        </div>
        <div class="gitask-body">
          <Show when={w().busy === "thinking"}>
            <p class="meta" role="status">
              {agent() ? `${agent()?.name} is making a plan…` : "Making a plan…"}
            </p>
          </Show>
          <Show when={w().says}>
            <p role="status">{capital(w().says)}</p>
          </Show>
          <Show when={w().fault}>
            <p class="s-danger" role="alert">
              {capital(w().fault)}
            </p>
          </Show>
          <Show when={w().plan}>
            {(p) => <PlanCard root={root()} plan={p()} again={(g) => void anew(g)} />}
          </Show>
          <Show when={!w().plan && !w().busy && !w().says && !w().fault}>
            <p class="meta">
              You see every step and its command first. Nothing runs before you say so.
            </p>
          </Show>
        </div>
      </Show>
    </div>
  );
}
