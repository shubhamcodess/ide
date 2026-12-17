/** The agent as a pair programmer: its session (conversation) and its trail. */
import { createSignal, For, Show } from "solid-js";
import { createStore } from "solid-js/store";
import { openView } from "../core/layout";
import { GATEWAY } from "../core/mock";
import { Icon } from "../kit/icons";

const STEPS = [
  { t: "Read RefundService and the failed-refund listener", s: "done" },
  { t: "Cap attempts at 5 and dead-letter the rest", s: "now" },
  { t: "Add jitter to the backoff", s: "now" },
  { t: "Update RefundRetryPolicyTest", s: "next" },
];
const MARK: Record<string, string> = { done: "done", now: "now", next: "next" };

type Decision = "pending" | "accepted" | "rejected";

/** The session's changed files, decided one by one or all at once. */
function Changes() {
  const files = TRAIL.filter((t) => t.add || t.del);
  const [d, setD] = createStore<Record<string, Decision>>(
    Object.fromEntries(files.map((f) => [f.f, f.s === "accepted" ? "accepted" : "pending"])),
  );
  const pending = () => files.filter((f) => d[f.f] === "pending");
  const sum = (k: "add" | "del") => pending().reduce((n, f) => n + f[k], 0);
  const all = (to: Decision) => {
    for (const f of pending()) setD(f.f, to);
  };
  return (
    <div class="changes">
      <div class="changes-head">
        <span class="grow">
          <span class="strong">{pending().length} files to review</span>{" "}
          <span class="meta mono num">
            <span class="s-ok">+{sum("add")}</span> <span class="s-danger">-{sum("del")}</span>
          </span>
        </span>
        <button
          type="button"
          class="btn sm ghost"
          disabled={!pending().length}
          onClick={() => all("rejected")}
        >
          Reject all
        </button>
        <button
          type="button"
          class="btn sm primary"
          disabled={!pending().length}
          onClick={() => all("accepted")}
        >
          Accept all
        </button>
      </div>
      <For each={files}>
        {(f) => (
          <div class="change-row">
            <button
              type="button"
              class="change-file mono truncate"
              onClick={() => openView("editor", { props: { path: `${GATEWAY}/${f.f}` } })}
            >
              {f.f}
            </button>
            <span class="meta mono num">
              <span class="s-ok">+{f.add}</span> <span class="s-danger">-{f.del}</span>
            </span>
            <Show
              when={d[f.f] === "pending"}
              fallback={
                <span class={`meta w-decided ${d[f.f] === "accepted" ? "s-ok" : "fg3"}`}>
                  {d[f.f]}
                </span>
              }
            >
              <span class="change-actions">
                <button
                  type="button"
                  class="icon-btn"
                  aria-label={`Reject ${f.f}`}
                  title="Reject"
                  onClick={() => setD(f.f, "rejected")}
                >
                  <Icon name="close" size={13} />
                </button>
                <button
                  type="button"
                  class="icon-btn"
                  aria-label={`Accept ${f.f}`}
                  title="Accept"
                  onClick={() => setD(f.f, "accepted")}
                >
                  <Icon name="check" size={13} />
                </button>
              </span>
            </Show>
          </div>
        )}
      </For>
    </div>
  );
}

export function AgentSession() {
  return (
    <div class="agent">
      <div class="view-head">
        <div class="grow">
          <div class="strong truncate">Refund retry backoff</div>
          <div class="meta truncate">agent:copilot · payment-gateway · feat/refund-retry</div>
        </div>
        <span class="meta s-agent">editing</span>
      </div>
      <div class="agent-body scroll">
        <div class="turn">
          <div class="meta">You</div>
          <p>
            Failed refunds retry forever. Cap it at 5 with exponential backoff and jitter, then
            dead-letter. Keep the listener as is.
          </p>
        </div>
        <div class="turn">
          <div class="meta">Plan · 1 of 4 done</div>
          <For each={STEPS}>
            {(s) => (
              <div class={`step step-${s.s}`}>
                <span class="step-state">{MARK[s.s]}</span>
                <span>{s.t}</span>
              </div>
            )}
          </For>
        </div>
        <div class="tool mono">
          <span class="fg3">search</span> moveToDeadLetter <span class="fg3">2 hits</span>
        </div>
        <div class="tool mono">
          <span class="fg3">edit</span> RefundRetryPolicy.java <span class="s-ok">+7</span>{" "}
          <span class="s-danger">-2</span>
        </div>
        <div class="ask">
          <div>Run the tests for this class?</div>
          <code class="mono">./gradlew test --tests "*RefundRetryPolicy*"</code>
          <div class="ask-actions">
            <button type="button" class="btn sm primary">
              Allow once
            </button>
            <button type="button" class="btn sm">
              Always in this worktree
            </button>
            <button type="button" class="btn sm ghost">
              Deny
            </button>
          </div>
        </div>
      </div>
      <Changes />
      <div class="composer">
        <input class="input grow" placeholder="Reply to the agent (@file, /command)" />
        <button type="button" class="btn" aria-label="Send">
          <Icon name="send" size={14} />
        </button>
      </div>
    </div>
  );
}

const TRAIL = [
  { f: "RefundRetryPolicy.java", s: "editing", tone: "s-agent", add: 7, del: 2 },
  { f: "RefundService.java", s: "waiting for you", tone: "s-warn", add: 6, del: 2 },
  { f: "application.yml", s: "accepted", tone: "s-ok", add: 3, del: 0 },
  { f: "RefundRetryPolicyTest.java", s: "planned", tone: "fg3", add: 0, del: 0 },
];

export function Trail() {
  const [follow, setFollow] = createSignal(true);
  return (
    <div class="trail">
      <div class="view-head">
        <span class="section-label grow">Files the agent touched</span>
        <button
          type="button"
          class="btn sm"
          classList={{ on: follow() }}
          onClick={() => setFollow(!follow())}
          title="Your editor follows the agent"
        >
          <Icon name="follow" size={13} /> Follow
        </button>
      </div>
      <div class="list scroll">
        <For each={TRAIL}>
          {(t) => (
            <button
              type="button"
              class="row"
              onClick={() => openView("editor", { props: { path: `${GATEWAY}/${t.f}` } })}
            >
              <span class="grow two-line">
                <span class="mono truncate">{t.f}</span>
                <span class={`meta ${t.tone}`}>{t.s}</span>
              </span>
              <span class="meta mono num">
                {t.add ? <span class="s-ok">+{t.add}</span> : null}{" "}
                {t.del ? <span class="s-danger">-{t.del}</span> : null}
              </span>
            </button>
          )}
        </For>
      </div>
      <div class="foot">
        <button type="button" class="btn sm">
          Review all
        </button>
        <button type="button" class="btn sm primary">
          Accept ready changes
        </button>
      </div>
    </div>
  );
}
