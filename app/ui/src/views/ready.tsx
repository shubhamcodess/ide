/** What the IDE brings for agents, on the page of its kind (ADR-0133). */
import { createSignal, Show } from "solid-js";
import { notify } from "../core/notify";
import { openWeb } from "../core/os";
import { locked } from "../core/prefs";
import { choose, KEY, type Kind, type Ready, ready } from "../core/ready";
import { call } from "../core/rpc";
import { aboutTokens, rootsHere } from "../core/rules";
import { Icon } from "../kit/icons";
import { loaded } from "../kit/loaded";
import { Markdown } from "../kit/Markdown";
import { Rows } from "../kit/Rows";
import { Line, OnOff } from "./agentParts";
import { Thing, ThingGroup } from "./things";
import { inWords, Whom } from "./whom";
import "./ready.css";

const ON = (kind: Kind) => ready(kind).filter((r) => r.on).length;

/** What an instruction says here, also when it is off. */
function Words(props: { r: Ready; copy: (title: string, text: string) => void }) {
  const text = loaded(
    () => ({ id: props.r.id, roots: rootsHere() }),
    async (q) =>
      props.r.text ??
      (await call<{ ready: Ready[] }>("ai.rules.list", { roots: q.roots, texts: true })).ready.find(
        (r) => r.id === q.id,
      )?.text ??
      "",
  );
  return (
    <Show
      when={text()}
      fallback={
        <p class="meta">
          {text() === "" ? "It has nothing to say here, so nothing is told." : "Reading…"}
        </p>
      }
    >
      {(t) => (
        <>
          <div class="ready-words">
            <Markdown text={t()} open={(url) => void openWeb(url)} />
          </div>
          <div class="ready-foot">
            <span class="meta num grow" title="Reckoned at four letters a token">
              Told once a session, {aboutTokens(t().length)}
            </span>
            <button type="button" class="btn sm" onClick={() => props.copy(props.r.title, t())}>
              Write my own from it
            </button>
          </div>
        </>
      )}
    </Show>
  );
}

export function ReadyGroup(props: {
  of: Kind;
  /** False: all of them are switched off in the settings. */
  counts: boolean;
  again: () => Promise<void>;
  /** Switches one on that was switched off after failures. */
  anew?: (id: string) => Promise<void>;
  copy?: (title: string, text: string) => void;
}) {
  const [open, setOpen] = createSignal("");
  const fixed = () => locked().includes(KEY[props.of]);
  const off = () => fixed() || !props.counts;
  const set = async (r: Ready, more: Parameters<typeof choose>[2]) => {
    try {
      if (more.on && r.off_since) await props.anew?.(r.id);
      await choose(props.of, r.id, more);
      await props.again();
    } catch (e) {
      notify({ kind: "error", text: e instanceof Error ? e.message : String(e) });
    }
  };
  return (
    <ThingGroup
      title="From the IDE"
      says={
        fixed()
          ? "Set by your organisation."
          : "Ready to use. Switch on what you want, for the agents and projects you want."
      }
      count={ready(props.of).length}
    >
      <Rows each={ready(props.of)} by={(r) => r.id}>
        {(r) => (
          <>
            <Thing
              name={r().title}
              sign={<Icon name={props.of === "hooks" ? "bolt" : "page"} size={14} />}
              says={
                <Show when={r().off_since} fallback={r().says}>
                  <span class="mcp-word bad">Switched off after failures: {r().why}</span>
                </Show>
              }
              hint={r().says}
              dim={!r().on || !!r().off_since || (!props.counts && !fixed())}
              chosen={open() === r().id}
              open={() => setOpen(open() === r().id ? "" : r().id)}
            >
              <Show when={inWords(r())}>
                {(w) => (
                  <span class="meta truncate skills-for" title={w()}>
                    {w()}
                  </span>
                )}
              </Show>
              <OnOff
                label={r().title}
                on={r().on && !r().off_since}
                off={off()}
                set={(on) => void set(r(), { on })}
              />
            </Thing>
            <Show when={open() === r().id}>
              <section class="ready-more" aria-label={`About ${r().title}`}>
                <p>{r().says}</p>
                <Show when={r().costs}>
                  <p class="meta">Cost: {r().costs}</p>
                </Show>
                <Show when={props.copy}>{(copy) => <Words r={r()} copy={copy()} />}</Show>
                <Whom at={r()} off={off()} set={(w) => void set(r(), w)} />
              </section>
            </Show>
          </>
        )}
      </Rows>
    </ThingGroup>
  );
}

/** The line in the settings that leads there. */
export function FromIde(props: { of: Kind; page: () => void }) {
  return (
    <Line
      title="From the IDE"
      says={`${ON(props.of)} of ${ready(props.of).length} are on.`}
      locked={locked().includes(KEY[props.of])}
    >
      <button type="button" class="btn sm" onClick={props.page}>
        Choose…
      </button>
    </Line>
  );
}
