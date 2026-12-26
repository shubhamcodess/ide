/**
 * Where one talks to a session: what it asks, what waits, and one box that holds
 * the words, what goes along with them, and the agent's choices (ADR-0096).
 */
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  type JSX,
  on,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
import { who } from "../core/accounts";
import { standing } from "../core/accountText";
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
  nameOf,
  send,
  setDraft,
  stepsOf,
  stop,
  talkTick,
  unqueue,
} from "../core/agents";
import {
  type Asked,
  type Choice,
  type Did,
  faceOf,
  type Session,
  valuesOf,
  wantsTo,
} from "../core/agentText";
import { readFiles } from "../core/attach";
import { openSettings } from "../core/commands";
import { dropTarget } from "../core/drag";
import { isMac } from "../core/keymap";
import { ws } from "../core/layout";
import { openContextMenu } from "../core/menu";
import { openPicker } from "../core/palette";
import { here } from "../core/places";
import { call } from "../core/rpc";
import { activeSurface } from "../editor/state";
import { FileIcon } from "../kit/fileIcons";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { PieceIcon } from "./agentSteps";
import { fileKind } from "./fileKinds";

/** What the agent wants to do, and the answers it takes. */
export function Question(props: { q: Asked; chat: string; agent: string }) {
  const [sent, setSent] = createSignal(false);
  const good = () =>
    props.q.options.find((o) => o.kind === "allow_once") ??
    props.q.options.find((o) => o.kind?.startsWith("allow")) ??
    (props.q.options.some((o) => o.kind) ? undefined : props.q.options[0]);
  const step = () =>
    stepsOf(props.chat)?.findLast((s): s is Did => s.kind === "did" && s.call === props.q.call);
  const what = () => {
    const c = step()?.input?.command;
    return typeof c === "string" ? c : props.q.title.replace(/^`(.*)`$/s, "$1");
  };
  /** The good answer first, then the others as the agent told them. */
  const list = () => {
    const g = good();
    return g ? [g, ...props.q.options.filter((o) => o !== g)] : props.q.options;
  };
  return (
    <fieldset class="agent-card agent-ask" aria-label="The agent asks">
      <p class="agent-card-head">
        <Icon name="shield" size={15} />
        <span>
          <span class="strong">{nameOf(props.agent)}</span> {wantsTo(step()?.tool)}
        </span>
      </p>
      <pre class="agent-ask-what selectable">{what()}</pre>
      <div class="agent-ask-foot">
        <For each={list()}>
          {(o) => (
            <button
              type="button"
              class="btn"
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
  /** After an @ that begins a word: which file. */
  name?: () => void;
  files?: (list: File[]) => void;
  ref?: (el: HTMLTextAreaElement) => void;
}) {
  let el: HTMLTextAreaElement | undefined;
  const stretch = () => {
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(300, el.scrollHeight)}px`;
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
  onMount(() => {
    if (!el) return;
    const watch = new ResizeObserver(stretch);
    if (el.parentElement) watch.observe(el.parentElement);
    onCleanup(() => watch.disconnect());
  });
  return (
    <textarea
      ref={(x) => {
        el = x;
        props.ref?.(x);
      }}
      class="agent-field"
      rows={1}
      placeholder={props.place}
      aria-label={props.label}
      onInput={(e) => props.set(e.currentTarget.value)}
      onPaste={(e) => {
        const list = [...(e.clipboardData?.files ?? [])];
        if (!list.length || !props.files) return;
        e.preventDefault();
        props.files(list);
      }}
      onKeyDown={(e) => {
        e.stopPropagation();
        const mod = e.metaKey || e.ctrlKey;
        const field = e.currentTarget;
        const before = field.value.slice(0, field.selectionStart);
        if (e.key === "Enter" && !e.isComposing) {
          const sends = agentPrefs().send === "enter" ? !e.shiftKey : mod;
          if (!sends) return;
          e.preventDefault();
          props.send();
        } else if (e.key === "/" && !field.value && props.slash) {
          e.preventDefault();
          props.slash();
        } else if (e.key === "@" && props.name && /(^|\s)$/.test(before)) {
          e.preventDefault();
          props.name();
        } else if (e.key === "Escape") {
          e.preventDefault();
          if (props.cancel) props.cancel();
          else field.blur();
        }
      }}
    />
  );
}

/** Mode first, then model and the rest, each only its value until one points at it. */
const ORDER = ["mode", "model", "thought_level"];
export function Choices(props: { list: Choice[]; change: (id: string, value: unknown) => void }) {
  const some = createMemo(() => {
    const at = (c: Choice) => (ORDER.indexOf(c.category ?? c.id) + 1 || 9) - 1;
    return props.list.filter((c) => valuesOf(c).length > 1).sort((a, b) => at(a) - at(b));
  });
  return (
    <For each={some()}>
      {(c) => (
        <Select
          quiet
          label={c.name}
          face={faceOf(c)}
          value={String(c.currentValue ?? "")}
          options={valuesOf(c).map((v) => ({
            value: v.value,
            label: v.name,
            about: v.description ?? undefined,
          }))}
          onChange={(v) => props.change(c.id, v)}
        />
      )}
    </For>
  );
}

/** The frame round the words: what goes along above, the choices and the button below. */
export function TalkBox(props: { children: JSX.Element; foot: JSX.Element; top?: JSX.Element }) {
  let box: HTMLDivElement | undefined;
  return (
    <div
      class="say-in"
      ref={box}
      onPointerDown={(e) => {
        if ((e.target as Element).closest("button, textarea, input")) return;
        e.preventDefault();
        box?.querySelector("textarea")?.focus();
      }}
    >
      {props.top}
      {props.children}
      <div class="say-foot">{props.foot}</div>
    </div>
  );
}

/** The one button at the end of the box: sends, or stops. */
export function SendButton(props: {
  label: string;
  off: boolean;
  send: () => void;
  stop?: () => void;
}) {
  const key = () => (agentPrefs().send === "enter" ? "Enter" : isMac ? "⌘ Enter" : "Ctrl Enter");
  return (
    <>
      <Show when={props.stop}>
        {(stopIt) => (
          <button
            type="button"
            class="say-send stop"
            title="Stop what it does now"
            aria-label="Stop"
            onClick={() => stopIt()()}
          >
            <Icon name="stop" size={13} />
          </button>
        )}
      </Show>
      <Show when={!props.stop || !props.off}>
        <button
          type="button"
          class="say-send"
          disabled={props.off}
          title={`${props.label} (${key()})`}
          aria-label={props.label}
          onClick={props.send}
        >
          <Icon name="arrowUp" size={16} />
        </button>
      </Show>
    </>
  );
}

const lastOf = (path: string) => path.split(/[\\/]/).pop() ?? path;

export function Talk(props: { s?: Session }) {
  let field: HTMLTextAreaElement | undefined;
  let box: HTMLDivElement | undefined;
  let input: HTMLInputElement | undefined;
  const id = () => props.s?.chat ?? "";
  const draft = () => draftOf(id());
  const [sending, setSending] = createSignal(false);
  const [over, setOver] = createSignal(false);
  const root = () => props.s?.root ?? draft().root ?? folderHere();
  const agent = (): Account | undefined =>
    accountsFor(root()).find((a) => a.id === draft().agent) ?? accountFor(root());
  const nobody = () => !props.s && !!accounts() && !agent();
  const focus = () => requestAnimationFrame(() => field?.focus({ preventScroll: true }));
  createEffect(
    on(talkTick, (n) => {
      if (n) focus();
    }),
  );
  const off = () => !draft().text.trim() || sending() || nobody();
  const go = async () => {
    if (off()) return;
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
  /** Puts words where the cursor is. */
  const say = (more: string) => {
    const t = draft().text;
    const at = field && document.activeElement === field ? field.selectionStart : t.length;
    const gap = at > 0 && !/\s$/.test(t.slice(0, at)) ? " " : "";
    setDraft(id(), { text: `${t.slice(0, at)}${gap}${more} ${t.slice(at).trimStart()}` });
    const to = at + gap.length + more.length + 1;
    requestAnimationFrame(() => {
      field?.focus({ preventScroll: true });
      field?.setSelectionRange(to, to);
    });
  };
  const below = (path: string) =>
    path.startsWith(`${root()}/`) ? path.slice(root().length + 1) : path;
  const take = async (list: File[]) => {
    const to = id();
    const had = draftOf(to).pictures.reduce((n, p) => n + p.data.length, 0);
    const r = await readFiles(list, had);
    const d = draftOf(to);
    setDraft(to, {
      pieces: [...d.pieces, ...r.pieces],
      pictures: [...d.pictures, ...r.pictures],
    });
    focus();
  };
  onMount(() => {
    if (!box) return;
    onCleanup(
      dropTarget(box, {
        hint: (d) => (d.all && d.all.length > 1 ? `Name ${d.all.length} files` : `Name ${d.name}`),
        drop: (d) => say((d.all?.length ? d.all : [d.path]).map(below).join(" ")),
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
            focus();
          },
        })),
      onCancel: focus,
    });
  };
  const nameFile = () => {
    const [found, setFound] = createSignal<string[]>([]);
    const known = fileHere();
    let asked = "\0";
    const ask = (q: string) => {
      if (q === asked) return;
      asked = q;
      call<{ files: { root: string; path: string }[] }>("search.files", {
        query: q,
        limit: 60,
        roots: [root()],
      }).then(
        (r) => q === asked && setFound(r.files.map((f) => below(`${f.root}/${f.path}`))),
        () => q === asked && setFound([]),
      );
    };
    openPicker({
      title: "Name a file",
      placeholder: "Name of a file, or a part of its path",
      asTyped: true,
      items: (q) => {
        if (q.trim()) ask(q.trim());
        const list = q.trim() ? found() : known ? [below(`${known.root}/${known.path}`)] : [];
        return list.map((f) => ({
          id: f,
          label: lastOf(f),
          description: f.split("/").slice(0, -1).join("/"),
          file: lastOf(f),
          run: () => say(`@${f}`),
        }));
      },
      onCancel: focus,
    });
  };
  const code = () => {
    const s = activeSurface();
    const f = fileHere();
    const at = s?.selection();
    const text = s?.selectedText() ?? "";
    if (f && at && text)
      attach(
        `${lastOf(f.path)}, lines ${at.start.line + 1} to ${at.end.line + 1}`,
        `// ${below(`${f.root}/${f.path}`)}\n${text}`,
      );
    focus();
  };
  const add = (e: MouseEvent & { currentTarget: HTMLElement }) => {
    const r = e.currentTarget.getBoundingClientRect();
    openContextMenu(
      r.left,
      r.bottom + 3,
      [
        { label: "Picture or file…", icon: "file", run: () => input?.click() },
        { label: "File of the project…", icon: "search", keys: "@", run: nameFile },
        {
          label: "The selected code",
          icon: "markup",
          disabled: !fileHere() || !activeSurface()?.selectedText(),
          reason: "Select some code first",
          run: code,
        },
        {
          label: "Command of the agent…",
          icon: "command",
          keys: "/",
          disabled: !props.s?.commands.length,
          reason: "The agent told of none yet",
          run: commands,
        },
      ],
      { above: r.top - 3, back: e.currentTarget },
    );
  };
  /** The open file, offered until it is named. */
  const offered = () => {
    const f = fileHere();
    if (!f) return;
    const path = below(`${f.root}/${f.path}`);
    return path.startsWith("/") || draft().text.includes(path) ? undefined : path;
  };
  const folders = createMemo(() => {
    const list = (here()?.projects ?? []).map((p) => p.path);
    return [...new Set([folderHere(), ws()?.root ?? "", ...list])].filter(Boolean);
  });
  const used = () => {
    const u = props.s?.usage;
    return u?.used && u.size ? Math.round((u.used / u.size) * 100) : null;
  };
  const whom = () => (props.s ? nameOf(props.s.agent) : agent()?.name);
  return (
    <div class="agent-talk" ref={box}>
      <For each={props.s?.asks ?? []}>
        {(q) => <Question q={q} chat={id()} agent={props.s?.agent ?? ""} />}
      </For>
      <For each={props.s?.queue ?? []}>
        {(q, i) => (
          <div class="agent-next">
            <Icon name="clock" size={13} />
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
        <div class="agent-card agent-none">
          <p>
            {accounts()?.some((a) => a.allowed && a.program)
              ? "No account may work in this folder."
              : "Set up Claude, Codex or Copilot first. You sign in with your own account."}
          </p>
          <button type="button" class="btn primary" onClick={() => openSettings("Agents")}>
            Set up an agent
          </button>
        </div>
      </Show>
      {/* biome-ignore lint/a11y/noStaticElementInteractions: takes files from other programs */}
      <div
        class="say-drop"
        classList={{ over: over() }}
        onDragOver={(e) => {
          if (!e.dataTransfer?.types.includes("Files")) return;
          e.preventDefault();
          e.stopPropagation();
          setOver(true);
        }}
        onDragLeave={() => setOver(false)}
        onDrop={(e) => {
          setOver(false);
          const list = [...(e.dataTransfer?.files ?? [])];
          if (!list.length) return;
          e.preventDefault();
          e.stopPropagation();
          void take(list);
        }}
      >
        <TalkBox
          top={
            <Show when={draft().pieces.length || draft().pictures.length || offered()}>
              <div class="say-with">
                <For each={draft().pictures}>
                  {(p) => (
                    <span class="say-pic" title={p.name}>
                      <img src={`data:${p.mime};base64,${p.data}`} alt={p.name} />
                      <button
                        type="button"
                        title="Leave it out"
                        aria-label={`Leave out ${p.name}`}
                        onClick={() =>
                          setDraft(id(), { pictures: draft().pictures.filter((x) => x !== p) })
                        }
                      >
                        <Icon name="close" size={10} />
                      </button>
                    </span>
                  )}
                </For>
                <For each={draft().pieces}>
                  {(p) => (
                    <span class="say-piece" title={p.text.slice(0, 1500)}>
                      <PieceIcon name={p.title} />
                      <span class="truncate">{p.title}</span>
                      <button
                        type="button"
                        title="Leave it out"
                        aria-label={`Leave out ${p.title}`}
                        onClick={() =>
                          setDraft(id(), { pieces: draft().pieces.filter((x) => x !== p) })
                        }
                      >
                        <Icon name="close" size={10} />
                      </button>
                    </span>
                  )}
                </For>
                <Show when={offered()}>
                  {(f) => (
                    <button
                      type="button"
                      class="say-piece offer"
                      title={`Name the open file: ${f()}`}
                      onClick={() => say(`@${f()}`)}
                    >
                      <Icon name="plus" size={12} />
                      <FileIcon kind={fileKind(lastOf(f()))} />
                      <span class="truncate">{lastOf(f())}</span>
                    </button>
                  )}
                </Show>
              </div>
            </Show>
          }
          foot={
            <>
              <button
                type="button"
                class="icon-btn"
                title="Add a picture, a file or code"
                aria-label="Add a picture, a file or code"
                aria-haspopup="menu"
                onClick={add}
              >
                <Icon name="attach" size={16} />
              </button>
              <Show
                when={props.s}
                fallback={
                  <>
                    <Select
                      quiet
                      label="Account"
                      empty="No agent"
                      value={agent()?.id ?? ""}
                      options={accountsFor(root()).map((a) => ({
                        value: a.id,
                        label: a.name,
                        about: a.sign_in ? standing(a, who()[a.id]) : undefined,
                      }))}
                      onChange={(v) => setDraft("", { agent: v })}
                    />
                    <Show when={folders().length > 1}>
                      <Select
                        quiet
                        label="Works in"
                        value={root()}
                        options={folders().map((f) => ({
                          value: f,
                          label: lastOf(f),
                          meta: f === ws()?.root ? "the open folder" : undefined,
                        }))}
                        onChange={(v) => setDraft("", { root: v })}
                      />
                    </Show>
                  </>
                }
              >
                {(s) => (
                  <span class="say-choices">
                    <Choices
                      list={s().options}
                      change={(option, value) => void choose(s().chat, option, value)}
                    />
                  </span>
                )}
              </Show>
              <span class="grow" />
              <Show when={used() !== null}>
                <span class="meta num" title="How full its memory of this session is">
                  {used()} %
                </span>
              </Show>
              <SendButton
                label={props.s?.running ? "Say it next" : props.s ? "Send" : "Start"}
                off={off()}
                send={() => void go()}
                stop={props.s?.running ? () => void stop(id()) : undefined}
              />
            </>
          }
        >
          <WordsField
            ref={(el) => {
              field = el;
            }}
            value={draft().text}
            set={(text) => setDraft(id(), { text })}
            send={() => void go()}
            slash={props.s?.commands.length ? commands : undefined}
            name={nameFile}
            files={(list) => void take(list)}
            label={props.s ? "Tell this session" : "What a new session is to do"}
            place={
              props.s?.running
                ? "Say what comes next"
                : props.s
                  ? `Reply to ${whom()}`
                  : `Tell ${whom() ?? "an agent"} what to do. @ names a file`
            }
          />
        </TalkBox>
      </div>
      <input
        ref={input}
        type="file"
        multiple
        hidden
        onChange={(e) => {
          const list = [...(e.currentTarget.files ?? [])];
          e.currentTarget.value = "";
          if (list.length) void take(list);
        }}
      />
    </div>
  );
}
