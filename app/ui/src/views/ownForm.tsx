/**
 * Copilot with a key or a model of one's own (ADR-0148): the kind, the address,
 * the key, its models, and a test that says in plain words what it found.
 */
import { createSignal, For, type JSX, onMount, Show } from "solid-js";
import { text } from "../core/access";
import { accounts } from "../core/agents";
import {
  connectionOf,
  type Found,
  findHere,
  loadOwn,
  lookModels,
  own,
  saveOwn,
  tryIt,
} from "../core/own";
import {
  type Connection,
  draftFrom,
  emptyDraft,
  findModels,
  lacks,
  lacksToAsk,
  modelSays,
  type OwnDraft,
  type OwnModel,
  sayNumber,
  type Tried,
  withKind,
} from "../core/ownText";
import { Check, Row } from "../kit/FormRow";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { idFor, listOf } from "./agentParts";
import "./own.css";

/** So many rows are drawn; typing finds the others. */
const MOST = 40;

export function OwnForm(props: {
  /** The account that is changed. */
  account?: string;
  /** One that the organisation gives, for a new account. */
  given?: Connection;
  /** What is set under a name now. */
  read: (key: string) => unknown;
  /** Rows above its own: which agent, and how. */
  children?: JSX.Element;
  done: (account?: string) => void;
}) {
  const account = () => accounts()?.find((a) => a.id === props.account);
  const was = () => props.given ?? connectionOf(account());
  const kinds = () => own()?.kinds ?? [];
  const start = (): OwnDraft => {
    const c = was();
    if (c) return draftFrom(c, account());
    const a = account();
    // Its connection was taken out by hand: it is filled in anew, for the same account.
    return {
      ...emptyDraft(kinds()),
      ...(a
        ? {
            account: a.id,
            connection: a.connection?.id,
            name: a.name,
            only: a.only_in.join("\n"),
          }
        : {}),
    };
  };
  const [d, setD] = createSignal<OwnDraft>(start());
  const put = (p: Partial<OwnDraft>) => setD({ ...d(), ...p });
  const [found, setFound] = createSignal<Found[]>([]);
  const [listed, setListed] = createSignal<OwnModel[] | null>(null);
  const [words, setWords] = createSignal("");
  const [looking, setLooking] = createSignal(false);
  const [testing, setTesting] = createSignal(false);
  const [saving, setSaving] = createSignal(false);
  const [wrong, setWrong] = createSignal("");
  /** What came of a test, and of what: of another form it says nothing. */
  const [tried, setTried] = createSignal<{ of: string; said: Tried }>();
  const mark = () => JSON.stringify([d().kind, d().address, d().version, d().key, first()]);
  const first = () => d().usual || d().models[0]?.id || "";
  const kind = () => kinds().find((k) => k.id === d().kind);
  /** A program that is usually on this computer: nothing to pay there, and no key. */
  const local = () => d().kind === "ollama" || d().kind === "lmstudio";
  const rows = () => findModels(listed() ?? [], words(), d().models);
  /** What was typed is no model that is known: it can be added by its name. */
  const unknown = () => {
    const w = words().trim();
    const all = [...(listed() ?? []), ...d().models];
    return w && !all.some((m) => m.id === w) ? w : "";
  };

  let form: HTMLFormElement | undefined;
  onMount(() => {
    form?.scrollIntoView({ block: "nearest" });
    if (!own()) void loadOwn().then(() => !was() && setD(emptyDraft(kinds())));
    if (!props.account && !props.given)
      void findHere()
        .then(setFound)
        .catch(() => undefined);
  });

  const take = (f: Found) => {
    setD({
      ...withKind(d(), f.kind, kinds()),
      address: f.address,
      name: d().name || `Copilot with ${f.title}`,
      models: f.models.length === 1 ? f.models : [],
    });
    setListed(f.models);
  };
  const look = async () => {
    setLooking(true);
    setWrong("");
    try {
      setListed((await lookModels(d())).models);
    } catch (e) {
      setWrong(text(e));
    }
    setLooking(false);
  };
  const tick = (m: OwnModel, on: boolean) => {
    const models = on ? [...d().models, m] : d().models.filter((x) => x.id !== m.id);
    put({ models, usual: models.some((x) => x.id === d().usual) ? d().usual : "" });
  };
  const change = (id: string, p: Partial<OwnModel>) =>
    put({ models: d().models.map((m) => (m.id === id ? { ...m, ...p } : m)) });
  const addByName = () => {
    const w = unknown();
    if (!w) return;
    tick({ id: w }, true);
    setWords("");
  };
  const test = async () => {
    const of = mark();
    const model = first();
    setTesting(true);
    setWrong("");
    setTried(undefined);
    try {
      const said = await tryIt(d(), model);
      setTried({ of, said });
      // What was learnt of it is kept with it.
      const { tools, reads, pictures, elsewhere } = said.model;
      if (said.ok && d().models.some((m) => m.id === model) && !d().given)
        change(model, { tools, reads, pictures, elsewhere });
    } catch (e) {
      setWrong(text(e));
    }
    setTesting(false);
  };
  const save = async () => {
    const no = lacks(d(), kinds(), was());
    if (no) return setWrong(no);
    setSaving(true);
    setWrong("");
    try {
      const all = [
        // The makers' own names stay theirs, also while one is switched off.
        ...["claude", "codex", "copilot", "bob", "other"],
        ...(accounts() ?? []).map((a) => a.id),
        ...(own()?.connections ?? []).map((c) => c.id),
      ];
      const id = await saveOwn(
        d(),
        () => idFor(d().name, all),
        listOf(d().only),
        (a) => props.read(`ai.agents.${a}`),
      );
      if (id) return props.done(id);
    } catch (e) {
      setWrong(text(e));
    }
    setSaving(false);
  };
  const cannotAsk = () => lacksToAsk(d(), kinds(), was());

  return (
    <form
      ref={(el) => {
        form = el;
      }}
      class="run-form agents-form own-form"
      aria-label="Copilot with my own key or model"
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
      onKeyDown={(e) => {
        if (e.key !== "Escape" || e.defaultPrevented) return;
        e.stopPropagation();
        props.done();
      }}
    >
      {props.children}
      <p class="meta own-about">
        GitHub Copilot's program, asking a model you choose, without a sign-in at GitHub. Not there
        without one: GitHub's own MCP server, its code search and its cloud agent. This app's tools
        for GitHub work.
      </p>
      <For each={found()}>
        {(f) => (
          <div class="own-found">
            <span class="grow">
              {f.title} runs on this computer with {f.models.length}{" "}
              {f.models.length === 1 ? "model" : "models"}
            </span>
            <button type="button" class="btn sm" onClick={() => take(f)}>
              Use {f.title}
            </button>
          </div>
        )}
      </For>
      <Show
        when={!d().given}
        fallback={
          <Row label="Connection">
            <p class="own-fixed">
              {was()?.name}, {was()?.host}. Set by your organisation.
            </p>
          </Row>
        }
      >
        <Row label="Kind">
          <Select
            label="Kind"
            value={d().kind}
            options={kinds()
              .filter((k) => k.allowed || k.id === d().kind)
              .map((k) => ({ value: k.id, label: k.title }))}
            onChange={(k) => {
              setD(withKind(d(), k, kinds()));
              setListed(null);
            }}
          />
        </Row>
      </Show>
      <Row label="Name">
        <input
          class="input"
          aria-label="Name"
          placeholder="Copilot, my key"
          value={d().name}
          onInput={(e) => put({ name: e.currentTarget.value })}
        />
      </Row>
      <Show when={!d().given}>
        <Row
          label="Address"
          hint="What you say to it, and the code it reads, goes there. http:// only for this computer."
        >
          <input
            class="input"
            aria-label="Address"
            spellcheck={false}
            placeholder={
              d().kind === "azure" ? "https://my-resource.openai.azure.com" : "https://…/v1"
            }
            value={d().address}
            onInput={(e) => put({ address: e.currentTarget.value })}
          />
        </Row>
      </Show>
      <Show when={d().kind === "azure" && !d().given}>
        <Row
          label="Version"
          hint="Of Azure's older API, such as 2024-10-21. Leave it empty for the one of today."
        >
          <input
            class="input"
            aria-label="Version"
            spellcheck={false}
            value={d().version}
            onInput={(e) => put({ version: e.currentTarget.value })}
          />
        </Row>
      </Show>
      <Row
        label="Key"
        hint="It goes to your keychain and to this address, never to the agent or a file."
      >
        <input
          class="input"
          type="password"
          autocomplete="off"
          aria-label="Key"
          placeholder={
            was()?.has_key
              ? "Kept in your keychain"
              : kind()?.needs_key
                ? ""
                : local()
                  ? "Not needed"
                  : "If it wants one"
          }
          value={d().key}
          onInput={(e) => put({ key: e.currentTarget.value })}
        />
      </Row>
      <Show when={!d().given}>
        <Row
          label="Models"
          hint={
            kind()?.lists === false
              ? "With Azure, the names of your deployments."
              : "Tick those you want to choose from."
          }
        >
          <div class="own-find">
            <input
              class="input grow"
              aria-label="Find or add a model"
              placeholder={listed() ? "Find a model, or type its name" : "Name of a model"}
              spellcheck={false}
              value={words()}
              onInput={(e) => setWords(e.currentTarget.value)}
              onKeyDown={(e) => {
                if (e.key !== "Enter") return;
                e.preventDefault();
                const [one, two] = rows();
                if (one && !two) {
                  tick(one, true);
                  setWords("");
                } else addByName();
              }}
            />
            <Show when={unknown()}>
              <button type="button" class="btn sm" onClick={addByName}>
                Add it
              </button>
            </Show>
            <Show when={kind()?.lists !== false}>
              <button
                type="button"
                class="btn sm"
                disabled={looking() || !!cannotAsk()}
                title={cannotAsk() || "Asks the server; no tokens are used"}
                onClick={() => void look()}
              >
                {looking() ? "Asking…" : "Show its models"}
              </button>
            </Show>
          </div>
          <Show when={d().models.length || listed()}>
            <ul class="own-models" aria-label="Models">
              <For each={d().models.map((m) => m.id)}>
                {(id) => {
                  const m = () => d().models.find((x) => x.id === id) ?? { id };
                  return (
                    <li class="on">
                      <label class="run-check grow" title={id}>
                        <input
                          type="checkbox"
                          checked
                          aria-label={id}
                          onChange={() => tick(m(), false)}
                        />
                        <span class="truncate">{m().name || id}</span>
                        <span class="meta truncate">{modelSays({ ...m(), reads: null })}</span>
                      </label>
                      <input
                        class="input num own-reads"
                        inputmode="numeric"
                        aria-label={`Tokens that ${id} reads at once`}
                        title="Tokens it reads at once, its answer included"
                        placeholder="not known"
                        value={m().reads ? sayNumber(m().reads ?? 0) : ""}
                        onChange={(e) => {
                          const n = Number(e.currentTarget.value.replace(/\D/g, ""));
                          change(id, { reads: n >= 1000 ? n : null });
                          e.currentTarget.value = n >= 1000 ? sayNumber(n) : "";
                        }}
                      />
                      <span class="meta">tokens</span>
                    </li>
                  );
                }}
              </For>
              <For each={rows().slice(0, MOST)}>
                {(m) => (
                  <li>
                    <label class="run-check grow" title={m.id}>
                      <input
                        type="checkbox"
                        checked={false}
                        disabled={m.allowed === false}
                        aria-label={m.id}
                        onChange={() => tick(m, true)}
                      />
                      <span class="truncate">{m.name || m.id}</span>
                      <span class="meta truncate">{modelSays(m)}</span>
                    </label>
                  </li>
                )}
              </For>
            </ul>
            <Show when={rows().length > MOST}>
              <p class="meta">{rows().length - MOST} more. Type a part of the name.</p>
            </Show>
            <Show when={listed()?.length === 0}>
              <p class="meta">It has no model yet.</p>
            </Show>
          </Show>
        </Row>
        <Show when={d().models.length > 1}>
          <Row
            label="Usual model"
            hint="New sessions begin with it. It is never changed by itself."
          >
            <Select
              label="Usual model"
              value={first()}
              options={d().models.map((m) => ({ value: m.id, label: m.name || m.id }))}
              onChange={(usual) => put({ usual })}
            />
          </Row>
        </Show>
      </Show>
      <Row
        label="Only in"
        hint="Folders, or names of organisations on the Git server; a line each. It is not offered for other projects."
      >
        <textarea
          class="input"
          rows={2}
          aria-label="Only in"
          spellcheck={false}
          placeholder="everywhere"
          value={d().only}
          onInput={(e) => put({ only: e.currentTarget.value })}
        />
      </Row>
      <Show when={!d().given && (!local() || d().limit || d().price_in)}>
        <Row
          label="Tokens a day"
          hint="The next question waits until tomorrow when it is reached; one that runs is finished."
        >
          <input
            class="input num own-number"
            inputmode="numeric"
            aria-label="Tokens a day"
            placeholder="no limit"
            value={d().limit}
            onInput={(e) => put({ limit: e.currentTarget.value })}
          />
        </Row>
        <Row
          label="Price"
          hint="For a million tokens, as your provider's page says. Left empty, no money is shown: nobody guesses it."
        >
          <div class="own-find">
            <input
              class="input num own-number"
              inputmode="decimal"
              aria-label="Price of a million tokens read"
              placeholder="read"
              value={d().price_in}
              onInput={(e) => put({ price_in: e.currentTarget.value })}
            />
            <input
              class="input num own-number"
              inputmode="decimal"
              aria-label="Price of a million tokens written"
              placeholder="written"
              value={d().price_out}
              onInput={(e) => put({ price_out: e.currentTarget.value })}
            />
            <input
              class="input own-money"
              aria-label="Currency"
              placeholder="USD"
              maxlength={8}
              value={d().currency}
              onInput={(e) => put({ currency: e.currentTarget.value })}
            />
          </div>
        </Row>
      </Show>
      <Show when={!d().given}>
        <Check
          label="On this computer only"
          hint="An address elsewhere is refused then, also when somebody changes it in a file."
          on={d().here_only}
          set={(here_only) => put({ here_only })}
        />
      </Show>
      <Show when={tried()?.of === mark() && tried()?.said}>
        {(t) => (
          <ul class="own-tried" role="status" aria-label="What the test found">
            <For each={t().steps}>
              {(s) => (
                <li classList={{ "s-warn": s.ok === false }}>
                  <Icon name={s.ok ? "check" : s.ok === false ? "warning" : "info"} size={13} />
                  <span class="selectable">{s.text}</span>
                </li>
              )}
            </For>
            <li class="meta">It used {sayNumber(t().tokens)} tokens.</li>
          </ul>
        )}
      </Show>
      <Show when={wrong()}>
        <p class="s-warn selectable" role="alert">
          {wrong()}
        </p>
      </Show>
      <div class="agents-form-end">
        <span class="meta grow">
          {testing() && local() ? "A large model is loaded first; that may take a minute." : ""}
        </span>
        <button type="button" class="btn ghost sm" onClick={() => props.done()}>
          Cancel
        </button>
        <button
          type="button"
          class="btn sm"
          disabled={testing() || !!cannotAsk() || !first()}
          title={
            cannotAsk() ||
            (first()
              ? `Asks ${first()} one or two short questions, which uses some tokens`
              : "Tick a model first")
          }
          onClick={() => void test()}
        >
          {testing() ? "Testing…" : "Test"}
        </button>
        <button type="submit" class="btn primary sm" disabled={saving()}>
          {saving() ? "Saving…" : props.account ? "Save" : "Add"}
        </button>
      </div>
    </form>
  );
}
