/**
 * Settings, Agents: what counts for all keys and models of one's own, what they
 * used, and what the organisation set (ADR-0148).
 */
import { createEffect, createSignal, For, on, Show } from "solid-js";
import { failed } from "../core/access";
import { loadOwn, own, usedDays } from "../core/own";
import { type Connection, type Spent, sayNumber, spentSays, wholeOf } from "../core/ownText";
import { call } from "../core/rpc";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { Group, Line, listOf } from "./agentParts";
import "./own.css";

const A_DAY = "ai.own.tokens_a_day";
const HERE = "ai.here_only";

export function OwnRules(props: {
  read: (key: string) => unknown;
  locked: (key: string) => boolean;
  save: (key: string, value: unknown) => Promise<boolean>;
  again: () => void;
}) {
  const rules = () => own()?.rules;
  const names = () => own()?.connections ?? [];
  const set = async (key: string, value: unknown) => {
    try {
      // Nothing is not a value: then it is as if it was never set.
      if (value === undefined) await call("settings.reset", { key });
      else if (!(await props.save(key, value))) return;
      props.again();
      await loadOwn();
    } catch (e) {
      failed(e);
    }
  };
  const places = () => {
    const v = props.read(HERE);
    return Array.isArray(v) ? v.map(String) : typeof v === "string" ? [v] : undefined;
  };
  /** Places were asked for, and none is typed in yet. */
  const [typing, setTyping] = createSignal(false);
  const where = () => {
    if (places()?.length || typing()) return "some";
    const v = props.read(HERE);
    return !v || (Array.isArray(v) && !v.length) ? "no" : "all";
  };
  const kinds = () =>
    rules()
      ?.kinds?.map((k) => own()?.kinds.find((x) => x.id === k)?.title ?? k)
      .join(", ");
  /** What the organisation says, in a line each. */
  const told = (): string[] => {
    const r = rules();
    if (!r) return [];
    if (r.refused) return ["Your organisation names the accounts that may be used."];
    if (r.closed) return ["Keys and models of your own are not allowed."];
    return [
      r.kinds && `Only these kinds: ${kinds() || "none"}.`,
      r.addresses && `Only these addresses: ${r.addresses.join(", ") || "none"}.`,
      r.models && `Only these models: ${r.models.join(", ") || "none"}.`,
    ].filter((x): x is string => !!x);
  };
  return (
    <Group title="Own keys and models">
      <For each={names().filter((c) => !c.why || c.today?.asked)}>{(c) => <Used c={c} />}</For>
      <Line
        title="Tokens a day, for all keys of your own"
        says={`The next question waits until tomorrow when it is reached. Models on this computer do not count.${
          rules()?.today ? ` Today: ${sayNumber(rules()?.today ?? 0)}.` : ""
        }`}
        locked={props.locked(A_DAY)}
      >
        <input
          class="input num agents-number own-wide"
          inputmode="numeric"
          aria-label="Tokens a day, for all keys of your own"
          placeholder="no limit"
          disabled={props.locked(A_DAY)}
          value={rules()?.tokens_a_day ? sayNumber(rules()?.tokens_a_day ?? 0) : ""}
          onChange={(e) => {
            const n = wholeOf(e.currentTarget.value);
            const now = rules()?.tokens_a_day;
            if (Number.isNaN(n ?? 0)) e.currentTarget.value = now ? sayNumber(now) : "";
            else void set(A_DAY, n ?? undefined);
          }}
        />
      </Line>
      <Line
        title="Work that stays on this computer"
        says="There only accounts whose model runs here may work. All others are refused, also GitHub's own suggestions."
        locked={props.locked(HERE)}
      >
        <Select
          label="Work that stays on this computer"
          off={props.locked(HERE)}
          value={where()}
          options={[
            { value: "no", label: "None" },
            { value: "some", label: "Some projects" },
            { value: "all", label: "All" },
          ]}
          onChange={(v) => {
            setTyping(v === "some");
            if (v === "all") void set(HERE, true);
            else if (v === "no") void set(HERE, undefined);
          }}
        />
      </Line>
      <Show when={where() === "some"}>
        <div class="own-places">
          <textarea
            class="input"
            rows={2}
            aria-label="Projects and organisations whose work stays here"
            placeholder="Folders, or names of organisations on the Git server; a line each"
            spellcheck={false}
            disabled={props.locked(HERE)}
            value={places()?.join("\n") ?? ""}
            onChange={(e) => {
              const list = listOf(e.currentTarget.value);
              setTyping(!list.length);
              void set(HERE, list.length ? list : undefined);
            }}
          />
        </div>
      </Show>
      <For each={told()}>
        {(t) => (
          <div class="tools-row agents-line">
            <span class="grow">{t}</span>
            <span class="pref-lock" title="Set by your organisation">
              <Icon name="lock" size={12} /> Set by your organisation
            </span>
          </div>
        )}
      </For>
    </Group>
  );
}

/** What one used, today and in the last thirty days. */
function Used(props: { c: Connection }) {
  const [month, setMonth] = createSignal<Spent>();
  createEffect(
    on(
      () => props.c.today?.asked,
      () =>
        void usedDays(props.c.id)
          .then((days) => {
            const sum: Spent = { input: 0, output: 0, asked: 0, guessed: 0 };
            for (const d of days.filter((x) => x.ago < 30)) {
              sum.input += d.input;
              sum.output += d.output;
              sum.asked += d.asked;
              sum.guessed = (sum.guessed ?? 0) + (d.guessed ?? 0);
            }
            setMonth(sum);
          })
          .catch(() => undefined),
    ),
  );
  const line = (s?: Spent) => spentSays(s, props.c.price) || "nothing";
  return (
    <Show when={month()?.asked}>
      <div class="tools-row agents-line">
        <div class="grow">
          <div>{props.c.name}</div>
          <div class="meta">
            Today {line(props.c.today)}. In thirty days {line(month())}
          </div>
        </div>
      </div>
    </Show>
  );
}
