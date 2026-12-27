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
  Match,
  on,
  onCleanup,
  onMount,
  Show,
  Switch,
} from "solid-js";
import { failed } from "../core/access";
import { signIn, who } from "../core/accounts";
import { standing } from "../core/accountText";
import { attach as attachLog, followLogs, pickLog, showLog } from "../core/agentLogs";
import { isAsking, offerOf, readOffer, refused, wantIt } from "../core/agentOffers";
import {
  chosenLines,
  droppedPieces,
  filePiece,
  methodHere,
  symbolPiece,
} from "../core/agentPieces";
import { agentPrefs, logs } from "../core/agentPrefs";
import {
  type Account,
  accountFor,
  accounts,
  accountsFor,
  answer,
  choose,
  chosen,
  draftOf,
  fileHere,
  folderHere,
  nameOf,
  send,
  setDraft,
  setFolders,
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
  lastPart,
  linesOf,
  type Piece,
  rootsOf,
  type Session,
  sayProjects,
  valuesOf,
  wantsTo,
  withPieces,
} from "../core/agentText";
import { readFiles } from "../core/attach";
import { openSettings } from "../core/commands";
import { dropTarget } from "../core/drag";
import { isMac } from "../core/keymap";
import { ws } from "../core/layout";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { pickFolder } from "../core/os";
import { openPicker } from "../core/palette";
import { here } from "../core/places";
import { call } from "../core/rpc";
import { cursor } from "../editor/state";
import { FileIcon } from "../kit/fileIcons";
import { Icon } from "../kit/icons";
import { Popover } from "../kit/Popover";
import { Select } from "../kit/Select";
import { LogChips } from "./agentLogs";
import { AgentMark } from "./agentMark";
import { StillRuns } from "./agentTerminal";
import { PieceChip } from "./agentWith";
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
        <AgentMark agent={props.agent} size={15} />
        <span>
          <span class="strong">{nameOf(props.agent)}</span>{" "}
          {props.q.ours ? "wants to use this app" : wantsTo(step()?.tool)}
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
  /** Escape in an empty box. */
  stop?: () => void;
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
          else if (props.stop && !field.value.trim()) props.stop();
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
          onChange={(v) => props.change(c.id, c.type === "boolean" ? v === "true" : v)}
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

const lastOf = lastPart;

export function Talk(props: { s?: Session }) {
  let field: HTMLTextAreaElement | undefined;
  let box: HTMLDivElement | undefined;
  let input: HTMLInputElement | undefined;
  const id = () => props.s?.chat ?? "";
  const draft = () => draftOf(id());
  const [sending, setSending] = createSignal(false);
  const [over, setOver] = createSignal(false);
  const roots = (): string[] =>
    props.s ? rootsOf(props.s) : [draft().root || folderHere(), ...(draft().also ?? [])];
  const root = () => roots()[0] ?? "";
  const agent = (): Account | undefined =>
    accountsFor(...roots()).find((a) => a.id === draft().agent) ?? accountFor(...roots());
  const nobody = () => !props.s && !!accounts() && !agent();
  const focus = () => requestAnimationFrame(() => field?.focus({ preventScroll: true }));
  createEffect(
    on(talkTick, (n) => {
      if (n && id() === chosen()) focus();
    }),
  );
  const off = () => !draft().text.trim() || sending() || nobody();
  const go = async () => {
    if (off()) return;
    setSending(true);
    if (!props.s) setDraft("", { root: root(), also: roots().slice(1), agent: agent()?.id });
    await send(id());
    setSending(false);
    field?.focus();
  };
  const attach = (list: Piece[]) => {
    setDraft(id(), { pieces: withPieces(draft().pieces, list) });
    focus();
  };
  /** Before there is a session: what the account offers, asked once one is about to begin. */
  const [warm, setWarm] = createSignal(false);
  const offer = () => (props.s ? undefined : offerOf(agent()?.id ?? "", root()));
  createEffect(
    on(
      () => (props.s ? "" : `${agent()?.id ?? ""}\n${root()}\n${warm()}`),
      (now) => {
        const [a = "", r = "", is] = now.split("\n");
        if (!a || !r) return;
        void readOffer(a, r, false).then(() => {
          if (is === "true" && !offerOf(a, r)?.fresh) void readOffer(a, r, true);
        });
      },
    ),
  );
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
        views: true,
        hint: (d) => (d.all && d.all.length > 1 ? `Add ${d.all.length} files` : `Add ${d.name}`),
        drop: (d) =>
          void droppedPieces(d.all?.length ? d.all : [d.path], d.dir).then(attach, () => undefined),
      }),
    );
  });
  const known = () => props.s?.commands ?? offer()?.commands ?? [];
  const commands = () => {
    const list = known();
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
  /** Files, and what is declared in them; each goes along by its place. */
  const nameFile = () => {
    interface Symbol {
      name: string;
      kind: string;
      container: string;
      detail: string;
      locations: { root: string; path: string; line: number }[];
    }
    const [found, setFound] = createSignal<{ files: string[]; symbols: Symbol[] }>({
      files: [],
      symbols: [],
    });
    const f = fileHere();
    let asked = "\0";
    const ask = (q: string) => {
      if (q === asked) return;
      asked = q;
      const of = { query: q, roots: roots() };
      void Promise.all([
        call<{ files: { root: string; path: string }[] }>("search.files", { ...of, limit: 40 })
          .then((r) => r.files.map((x) => `${x.root}/${x.path}`))
          .catch(() => []),
        call<{ symbols: Symbol[] }>("search.symbols", { ...of, limit: 30 })
          .then((r) => r.symbols)
          .catch(() => []),
      ]).then(([files, symbols]) => q === asked && setFound({ files, symbols }));
    };
    const row = (path: string) => ({
      id: path,
      label: lastOf(path),
      description: below(path).split("/").slice(0, -1).join("/"),
      file: lastOf(path),
      group: "Files",
      run: () => attach([filePiece(path)]),
    });
    openPicker({
      title: "Add to the chat",
      placeholder: "Name of a file, a class or a method",
      asTyped: true,
      items: (q) => {
        const words = q.trim();
        if (!words) return f ? [row(`${f.root}/${f.path}`)] : [];
        ask(words);
        return [
          ...found().files.map(row),
          ...found().symbols.flatMap((s, i) => {
            const at = s.locations[0];
            if (!at) return [];
            return {
              id: `symbol${i}`,
              label: `${s.name}${s.detail}`,
              description: [s.container, lastOf(at.path)].filter(Boolean).join(", "),
              icon: "markup" as const,
              group: "Classes and methods",
              run: () =>
                void symbolPiece(at, s.name).then(
                  (p) => attach([p]),
                  () => attach([filePiece(`${at.root}/${at.path}`)]),
                ),
            };
          }),
        ];
      },
      onCancel: focus,
    });
  };
  const add = (e: MouseEvent & { currentTarget: HTMLElement }) => {
    const r = e.currentTarget.getBoundingClientRect();
    const f = fileHere();
    const lines = chosenLines();
    const method = methodHere();
    const put = (p?: Piece) => () => p && attach([p]);
    openContextMenu(
      r.left,
      r.bottom + 3,
      [
        { label: "Picture or file…", icon: "attach", run: () => input?.click() },
        { label: "File, class or method…", icon: "search", keys: "@", run: nameFile },
        {
          label: "Command of the agent…",
          icon: "command",
          keys: "/",
          disabled: !known().length,
          reason: "The agent told of none yet",
          run: commands,
        },
        {
          label: "Log of a running application…",
          icon: "terminal",
          about: "The agent reads on in it by itself",
          run: () => void pickLog(id()),
        },
        "-",
        { label: "From the editor", heading: true },
        {
          label: "The selected lines",
          icon: "markup",
          disabled: !lines,
          reason: "Select some lines first",
          run: put(lines),
        },
        {
          label: method ? `The method ${method.title}` : "The method at the cursor",
          icon: "evaluate",
          disabled: !method,
          reason: "The cursor is not in a method",
          run: put(method),
        },
        {
          label: f ? `The file ${lastOf(f.path)}` : "The open file",
          icon: "file",
          disabled: !f,
          reason: "No file is open",
          run: put(f ? filePiece(`${f.root}/${f.path}`) : undefined),
        },
      ],
      { above: r.top - 3, back: e.currentTarget },
    );
  };
  /** The lines chosen in the editor, else the open file, offered until they go along. */
  const offered = createMemo(() => {
    const f = fileHere();
    cursor();
    if (!f) return;
    const path = `${f.root}/${f.path}`;
    if (!roots().some((r) => f.root === r || path.startsWith(`${r}/`))) return;
    const p = chosenLines() ?? filePiece(path);
    const had = draft().pieces;
    return withPieces(had, [p]).length === had.length ? undefined : p;
  });
  const setRoots = (list: string[]) => {
    if (props.s) void setFolders(props.s.chat, list.slice(1));
    else setDraft("", { root: list[0], also: list.slice(1) });
  };
  const attached = () => logs()[id()] ?? [];
  followLogs();
  const whom = () => (props.s ? nameOf(props.s.agent) : agent()?.name);
  return (
    <div class="agent-talk" ref={box} onFocusIn={() => setWarm(true)}>
      <For each={props.s?.asks ?? []}>
        {(q) => <Question q={q} chat={id()} agent={props.s?.agent ?? ""} />}
      </For>
      <Show when={props.s}>{(s) => <StillRuns s={s()} />}</Show>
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
            <Show
              when={
                draft().pieces.length || draft().pictures.length || offered() || attached().length
              }
            >
              <div class="say-with">
                <LogChips
                  list={attached()}
                  show={showLog}
                  drop={(l) => void attachLog(id(), l, false).catch(failed)}
                />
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
                    <PieceChip
                      p={p}
                      drop={() => setDraft(id(), { pieces: draft().pieces.filter((x) => x !== p) })}
                    />
                  )}
                </For>
                <Show when={offered()}>
                  {(p) => (
                    <button
                      type="button"
                      class="say-piece offer"
                      title={
                        linesOf(p()) ? "Add the selected lines" : `Add the open file: ${p().title}`
                      }
                      onClick={() => attach([p()])}
                    >
                      <Icon name="plus" size={12} />
                      <FileIcon kind={fileKind(p().title)} />
                      <span class="truncate">{p().title}</span>
                      <Show when={linesOf(p())}>{(l) => <span class="meta num">{l()}</span>}</Show>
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
              <span class="grow" />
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
            slash={known().length ? commands : undefined}
            stop={props.s?.running ? () => void stop(id()) : undefined}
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
      <div class="say-line">
        <Show when={props.s}>
          {(s) => (
            <span class="say-whom" title={`This session is with ${nameOf(s().agent)}`}>
              <AgentMark agent={s().agent} size={16} />
              <span class="truncate">{nameOf(s().agent)}</span>
            </span>
          )}
        </Show>
        <Projects roots={roots()} fixed={props.s} set={setRoots} />
        <span class="say-choices">
          <Show
            when={props.s}
            fallback={
              <>
                <Select
                  quiet
                  label="Account"
                  empty="No agent"
                  value={agent()?.id ?? ""}
                  options={accountsFor(...roots()).map((a) => ({
                    value: a.id,
                    label: a.name,
                    sign: () => <AgentMark agent={a.id} />,
                    about: a.sign_in ? standing(a, who()[a.id]) : undefined,
                  }))}
                  onChange={(v) => {
                    setDraft("", { agent: v });
                    setWarm(true);
                  }}
                />
                <Show when={agent()}>
                  {(a) => (
                    <Before
                      agent={a().id}
                      root={root()}
                      ask={() => {
                        setWarm(true);
                        void readOffer(a().id, root(), true);
                      }}
                    />
                  )}
                </Show>
              </>
            }
          >
            {(s) => (
              <>
                <Choices
                  list={s().options}
                  change={(option, value) => void choose(s().chat, option, value)}
                />
                <Memory s={s()} />
              </>
            )}
          </Show>
        </span>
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

/** The choices of a session that is not there yet. */
function Before(props: { agent: string; root: string; ask: () => void }) {
  const offer = () => offerOf(props.agent, props.root);
  const why = () => refused()[props.agent];
  return (
    <>
      <Choices
        list={offer()?.options ?? []}
        change={(id, value) => {
          const c = offer()?.options.find((x) => x.id === id);
          if (c) wantIt(props.agent, props.root, c, value);
        }}
      />
      <Switch>
        <Match when={isAsking(props.agent)}>
          <span class="say-asking" role="status" aria-label="Asks what it offers">
            <span class="busy-ring" aria-hidden="true" />
          </span>
        </Match>
        <Match when={why()?.startsWith("Not signed in")}>
          <button type="button" class="pick" onClick={() => void signIn(props.agent)}>
            Sign in
          </button>
        </Match>
        <Match when={why() || !offer()}>
          <button
            type="button"
            class="pick"
            title={why() || "Ask the agent what it offers"}
            onClick={props.ask}
          >
            {why() ? "Its choices are not known" : "Model and mode"}
          </button>
        </Match>
      </Switch>
    </>
  );
}

/** The projects a session works in. A new one shows each; one that goes on, them all in a word. */
function Projects(props: { roots: string[]; fixed?: Session; set: (list: string[]) => void }) {
  const known = createMemo(() => {
    const list = (here()?.projects ?? []).map((p) => p.path);
    return [...new Set([folderHere(), ...list, ws()?.root ?? "", ...props.roots])].filter(Boolean);
  });
  const flip = (f: string) =>
    props.set(props.roots.includes(f) ? props.roots.filter((r) => r !== f) : [...props.roots, f]);
  const other = async () => {
    const f = await pickFolder();
    if (f && !props.roots.includes(f)) props.set([...props.roots, f]);
  };
  const open = (el: HTMLElement) => {
    const r = el.getBoundingClientRect();
    const busy = props.fixed?.running ? "It works; once it is done" : undefined;
    openContextMenu(
      r.left,
      r.bottom + 3,
      [
        { label: "Works in", heading: true },
        ...known().map((f): MenuEntry => {
          const first = f === props.roots[0];
          const stays = first && (!!props.fixed || props.roots.length === 1);
          return {
            label: lastOf(f),
            meta: f === ws()?.root ? "the open folder" : undefined,
            checked: props.roots.includes(f),
            disabled: stays || !!busy,
            reason: busy ?? "It needs one project to begin in",
            run: () => flip(f),
          };
        }),
        "-",
        { label: "Another folder…", disabled: !!busy, reason: busy, run: () => void other() },
      ],
      { above: r.top - 3, back: el },
    );
  };
  return (
    <span class="say-projects">
      <Show
        when={!props.fixed}
        fallback={
          <button
            type="button"
            class="pick"
            title={`Works in ${props.roots.join(", ")}`}
            aria-haspopup="menu"
            aria-label={`Projects: ${props.roots.map(lastOf).join(", ")}`}
            onClick={(e) => open(e.currentTarget)}
          >
            <Icon name="folder" size={13} />
            <span class="truncate">{sayProjects(props.roots.map(lastOf))}</span>
          </button>
        }
      >
        <For each={props.roots}>
          {(f) => (
            <span class="say-piece" title={f}>
              <Icon name="folder" size={13} />
              <span class="truncate">{lastOf(f)}</span>
              <Show when={props.roots.length > 1}>
                <button
                  type="button"
                  title="Leave it out"
                  aria-label={`Leave out ${lastOf(f)}`}
                  onClick={() => flip(f)}
                >
                  <Icon name="close" size={10} />
                </button>
              </Show>
            </span>
          )}
        </For>
        <button
          type="button"
          class="pick"
          title="Work in more projects at once"
          aria-haspopup="menu"
          onClick={(e) => open(e.currentTarget)}
        >
          <Icon name="plus" size={12} /> Project
        </button>
      </Show>
    </span>
  );
}

const thousands = (n: number) =>
  n >= 1e6
    ? `${(n / 1e6).toFixed(n % 1e6 ? 1 : 0)} M`
    : n >= 1000
      ? `${Math.round(n / 1000)} k`
      : `${n}`;
const ROUND = 2 * Math.PI * 5.5;
/** How full the agent's memory of the session is, as a ring; more on a click. */
function Memory(props: { s: Session }) {
  let button!: HTMLButtonElement;
  const [open, setOpen] = createSignal(false);
  const full = () => {
    const u = props.s.usage;
    return u?.used !== undefined && u.size ? Math.min(100, (u.used / u.size) * 100) : null;
  };
  const cost = () => {
    const c = props.s.usage?.cost;
    if (!c?.amount) return "";
    const currency = c.currency ?? "USD";
    return c.amount.toLocaleString([], { style: "currency", currency });
  };
  return (
    <Show when={full() !== null}>
      <button
        type="button"
        class="pick memory"
        ref={button}
        classList={{ low: (full() ?? 0) >= 80 }}
        title="How full its memory of this session is"
        aria-label={`Its memory is ${Math.round(full() ?? 0)} % full`}
        aria-haspopup="dialog"
        onClick={() => setOpen(true)}
      >
        <svg width="14" height="14" viewBox="0 0 14 14" aria-hidden="true">
          <circle cx="7" cy="7" r="5.5" />
          <circle
            class="is"
            cx="7"
            cy="7"
            r="5.5"
            stroke-dasharray={`${(ROUND * (full() ?? 0)) / 100} ${ROUND}`}
          />
        </svg>
      </button>
      <Show when={open()}>
        <Popover label="Its memory" at={button} width={270} close={() => setOpen(false)}>
          <section class="plan">
            <header>
              <span class="strong grow">Memory of this session</span>
              <span class="num fg2">{Math.round(full() ?? 0)} %</span>
            </header>
            <i class={`plan-bar ${(full() ?? 0) >= 80 ? "low" : ""}`} aria-hidden="true">
              <i style={{ width: `${full()}%` }} />
            </i>
            <p class="num">
              {thousands(props.s.usage?.used ?? 0)} of {thousands(props.s.usage?.size ?? 0)} tokens
            </p>
            <Show when={cost()}>
              <p class="num">Worth {cost()} so far, by the agent's own count</p>
            </Show>
          </section>
        </Popover>
      </Show>
    </Show>
  );
}
