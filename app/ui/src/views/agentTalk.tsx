/** Where one talks to a session: its questions, what waits, the words, and its choices. */
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  on,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
import { agentPrefs } from "../core/agentPrefs";
import {
  type Account,
  accountFor,
  accounts,
  accountsFor,
  answer,
  choose,
  draftOf,
  fileHere,
  folderHere,
  send,
  setDraft,
  stop,
  talkTick,
  unqueue,
} from "../core/agents";
import { type Asked, type Choice, type Session, valuesOf } from "../core/agentText";
import { openSettings } from "../core/commands";
import { dropTarget } from "../core/drag";
import { isMac } from "../core/keymap";
import { ws } from "../core/layout";
import { openContextMenu } from "../core/menu";
import { openPicker } from "../core/palette";
import { here } from "../core/places";
import { activeSurface } from "../editor/state";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";

/** What the agent wants to do, and the answers it takes. */
export function Question(props: { q: Asked }) {
  const [sent, setSent] = createSignal(false);
  const good = () =>
    props.q.options.find((o) => o.kind === "allow_once") ??
    props.q.options.find((o) => o.kind?.startsWith("allow")) ??
    (props.q.options.some((o) => o.kind) ? undefined : props.q.options[0]);
  return (
    <fieldset class="agent-ask" aria-label="The agent asks">
      <p class="agent-ask-what selectable">{props.q.title}</p>
      <div class="agent-ask-foot">
        <For each={props.q.options}>
          {(o) => (
            <button
              type="button"
              class="btn sm"
              classList={{ primary: o === good() }}
              disabled={sent()}
              onClick={() => {
                setSent(true);
                void answer(props.q, o.optionId).then(() => setSent(false));
              }}
            >
              {o.name}
            </button>
          )}
        </For>
      </div>
    </fieldset>
  );
}

/** Grows with what is written; Enter sends, or as the settings say. */
export function WordsField(props: {
  value: string;
  set: (v: string) => void;
  send: () => void;
  place: string;
  label: string;
  cancel?: () => void;
  slash?: () => void;
  ref?: (el: HTMLTextAreaElement) => void;
}) {
  let el: HTMLTextAreaElement | undefined;
  const stretch = () => {
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(280, el.scrollHeight + 2)}px`;
  };
  createEffect(
    on(
      () => props.value,
      (v) => {
        // What is typed is there already; only a change from outside is put in.
        if (el && el.value !== v) el.value = v;
        stretch();
      },
    ),
  );
  onMount(stretch);
  return (
    <textarea
      ref={(x) => {
        el = x;
        props.ref?.(x);
      }}
      class="input agent-field"
      rows={1}
      placeholder={props.place}
      aria-label={props.label}
      onInput={(e) => props.set(e.currentTarget.value)}
      onKeyDown={(e) => {
        e.stopPropagation();
        const mod = e.metaKey || e.ctrlKey;
        if (e.key === "Enter" && !e.isComposing) {
          const sends = agentPrefs().send === "enter" ? !e.shiftKey : mod;
          if (!sends) return;
          e.preventDefault();
          props.send();
        } else if (e.key === "/" && !e.currentTarget.value && props.slash) {
          e.preventDefault();
          props.slash();
        } else if (e.key === "Escape") {
          e.preventDefault();
          if (props.cancel) props.cancel();
          else e.currentTarget.blur();
        }
      }}
    />
  );
}

/** Model, mode and what else an agent offers. */
export function Choices(props: { list: Choice[]; change: (id: string, value: unknown) => void }) {
  const some = () => props.list.filter((c) => valuesOf(c).length > 1);
  return (
    <For each={some()}>
      {(c) => (
        <Select
          label={c.name}
          class="agent-choice"
          value={String(c.currentValue ?? "")}
          options={valuesOf(c).map((v) => ({ value: v.value, label: v.name }))}
          onChange={(v) => props.change(c.id, v)}
        />
      )}
    </For>
  );
}

export function Talk(props: { s?: Session }) {
  let field: HTMLTextAreaElement | undefined;
  let box: HTMLDivElement | undefined;
  const id = () => props.s?.chat ?? "";
  const draft = () => draftOf(id());
  const [sending, setSending] = createSignal(false);
  const root = () => props.s?.root ?? draft().root ?? folderHere();
  const agent = (): Account | undefined =>
    accountsFor(root()).find((a) => a.id === draft().agent) ?? accountFor(root());
  const nobody = () => !props.s && !!accounts() && !agent();
  createEffect(
    on(talkTick, (n) => {
      if (n) requestAnimationFrame(() => field?.focus({ preventScroll: true }));
    }),
  );
  const go = async () => {
    if (sending() || !draft().text.trim() || nobody()) return;
    setSending(true);
    if (!props.s) setDraft("", { root: root(), agent: agent()?.id });
    await send();
    setSending(false);
    field?.focus();
  };
  const attach = (title: string, text: string) =>
    setDraft(id(), {
      pieces: [...draft().pieces.filter((p) => p.title !== title), { title, text }],
    });
  const say = (more: string) =>
    setDraft(id(), {
      text: `${draft().text}${draft().text && !/\s$/.test(draft().text) ? " " : ""}${more} `,
    });
  const below = (path: string) =>
    path.startsWith(`${root()}/`) ? path.slice(root().length + 1) : path;
  onMount(() => {
    if (!box) return;
    onCleanup(
      dropTarget(box, {
        hint: (d) => (d.all && d.all.length > 1 ? `Name ${d.all.length} files` : `Name ${d.name}`),
        drop: (d) => {
          say((d.all?.length ? d.all : [d.path]).map(below).join(" "));
          field?.focus();
        },
      }),
    );
  });
  const commands = () => {
    const list = props.s?.commands ?? [];
    if (!list.length) return say("/");
    openPicker({
      title: "Commands of the agent",
      placeholder: "Name of a command",
      items: () =>
        list.map((c) => ({
          id: c.name,
          label: `/${c.name}`,
          description: c.description,
          run: () => {
            setDraft(id(), { text: `/${c.name} ` });
            requestAnimationFrame(() => field?.focus());
          },
        })),
      onCancel: () => field?.focus(),
    });
  };
  const add = (e: MouseEvent & { currentTarget: HTMLElement }) => {
    const r = e.currentTarget.getBoundingClientRect();
    const f = fileHere();
    const s = activeSurface();
    const chosenText = s?.selectedText() ?? "";
    openContextMenu(
      r.left,
      r.bottom + 3,
      [
        {
          label: "The open file",
          meta: f?.path.split("/").pop(),
          disabled: !f,
          reason: "No file is open",
          run: () => f && say(below(`${f.root}/${f.path}`)),
        },
        {
          label: "The selected code",
          disabled: !f || !chosenText,
          reason: "Select some code first",
          run: () => {
            const at = s?.selection();
            if (f && at)
              attach(
                `${below(`${f.root}/${f.path}`)}, lines ${at.start.line + 1} to ${at.end.line + 1}`,
                chosenText,
              );
          },
        },
        {
          label: "Command of the agent…",
          disabled: !props.s?.commands.length,
          reason: "The agent told of none yet",
          run: commands,
        },
      ],
      { back: e.currentTarget },
    );
  };
  const folders = createMemo(() => {
    const list = (here()?.projects ?? []).map((p) => p.path);
    return [...new Set([folderHere(), ws()?.root ?? "", ...list])].filter(Boolean);
  });
  return (
    <div class="agent-talk" ref={box}>
      <For each={props.s?.asks ?? []}>{(q) => <Question q={q} />}</For>
      <For each={props.s?.queue ?? []}>
        {(q, i) => (
          <div class="agent-next">
            <span class="meta">Next</span>
            <span class="grow truncate">{q}</span>
            <button
              type="button"
              class="icon-btn"
              title="Do not say it"
              aria-label="Do not say it"
              onClick={() => void unqueue(id(), i())}
            >
              <Icon name="close" size={12} />
            </button>
          </div>
        )}
      </For>
      <Show when={nobody()}>
        <div class="agent-none">
          <p>
            {accounts()?.some((a) => a.allowed && a.program)
              ? "No account may work in this folder."
              : "Set up Claude, Codex or Copilot first. You sign in with your own account."}
          </p>
          <button type="button" class="btn primary sm" onClick={() => openSettings("Agents")}>
            Set up an agent
          </button>
        </div>
      </Show>
      <Show when={props.s?.ended === "sign_in"}>
        <div class="agent-none">
          <p>This account is not signed in.</p>
          <button type="button" class="btn sm" onClick={() => openSettings("Agents")}>
            Sign in
          </button>
        </div>
      </Show>
      <Show when={draft().pieces.length}>
        <div class="agent-pieces">
          <For each={draft().pieces}>
            {(p) => (
              <span class="chip" title={p.text.slice(0, 1500)}>
                <span class="truncate">{p.title}</span>
                <button
                  type="button"
                  aria-label={`Leave out ${p.title}`}
                  title="Leave it out"
                  onClick={() => setDraft(id(), { pieces: draft().pieces.filter((x) => x !== p) })}
                >
                  <Icon name="close" size={10} />
                </button>
              </span>
            )}
          </For>
        </div>
      </Show>
      <WordsField
        ref={(el) => {
          field = el;
        }}
        value={draft().text}
        set={(text) => setDraft(id(), { text })}
        send={() => void go()}
        slash={props.s?.commands.length ? commands : undefined}
        label={props.s ? "Tell this session" : "What a new session is to do"}
        place={
          !props.s
            ? "What is to be done? Drop files here"
            : props.s.running
              ? "Say what comes next"
              : "Tell this session"
        }
      />
      <div class="agent-foot">
        <button
          type="button"
          class="icon-btn"
          title="Add a file or code"
          aria-label="Add a file or code"
          onClick={add}
        >
          <Icon name="plus" size={14} />
        </button>
        <Show
          when={props.s}
          fallback={
            <>
              <Select
                label="Account"
                class="agent-choice"
                empty="No agent"
                value={agent()?.id ?? ""}
                options={accountsFor(root()).map((a) => ({ value: a.id, label: a.name }))}
                onChange={(v) => setDraft("", { agent: v })}
              />
              <Show when={folders().length > 1}>
                <Select
                  label="Folder"
                  class="agent-choice"
                  value={root()}
                  options={folders().map((f) => ({
                    value: f,
                    label: f.split(/[\\/]/).pop() ?? f,
                    meta: f === ws()?.root ? "the open folder" : undefined,
                  }))}
                  onChange={(v) => setDraft("", { root: v })}
                />
              </Show>
            </>
          }
        >
          {(s) => (
            <Choices
              list={s().options}
              change={(option, value) => void choose(s().chat, option, value)}
            />
          )}
        </Show>
        <span class="grow" />
        <Show when={props.s?.running}>
          <button
            type="button"
            class="btn sm"
            title="Stop what it does now"
            onClick={() => void stop(id())}
          >
            <Icon name="stop" size={12} /> Stop
          </button>
        </Show>
        <button
          type="button"
          class="btn sm primary"
          disabled={!draft().text.trim() || sending() || nobody()}
          title={agentPrefs().send === "enter" ? "Enter" : isMac ? "⌘ Enter" : "Ctrl Enter"}
          onClick={() => void go()}
        >
          {props.s?.running ? "Say next" : props.s ? "Send" : "Start"}
        </button>
      </div>
    </div>
  );
}
