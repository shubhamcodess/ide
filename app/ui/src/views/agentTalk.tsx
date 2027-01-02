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
  spokenPiece,
  symbolPiece,
} from "../core/agentPieces";
import { agentPrefs, logs, teamsOn } from "../core/agentPrefs";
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
  openPage,
  send,
  sessions,
  setDraft,
  setFolders,
  setLasting,
  stepsOf,
  stop,
  talkTick,
  vendorOf,
} from "../core/agents";
import {
  type Asked,
  type Did,
  flipFolder,
  lastPart,
  linesOf,
  newsIn,
  type Piece,
  rootsOf,
  type Said,
  type Session,
  sayProjects,
  wantsTo,
  withPieces,
} from "../core/agentText";
import { anewAt, closed, closeNear, type Near, nearing, sayWhen, used } from "../core/agentUsage";
import { isLong, isPasted, pastedPiece, readFiles } from "../core/attach";
import { openSettings } from "../core/commands";
import { dropTarget } from "../core/drag";
import { goOnElsewhere } from "../core/handover";
import { isMac, keyFor, strokeOf } from "../core/keymap";
import { ws } from "../core/layout";
import { setMemory } from "../core/memory";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { openWeb, pickFolder } from "../core/os";
import { goesTo } from "../core/ownText";
import { openPicker } from "../core/palette";
import { here } from "../core/places";
import { call } from "../core/rpc";
import { pastOf, type Walk, walkOn } from "../core/said";
import { shownAside } from "../core/sessionPanel";
import {
  alwaysLocked,
  gitReady,
  isSkill,
  lastingIn,
  type Skill,
  setGitReady,
  skillPiece,
  skillsFor,
  typedSkill,
  watchSkills,
} from "../core/skills";
import { partOf, setLeads } from "../core/swarm";
import { beginning, finish, type Into, talking } from "../core/voice";
import { cursor } from "../editor/state";
import { FileIcon } from "../kit/fileIcons";
import { Icon } from "../kit/icons";
import { Select } from "../kit/Select";
import { Memory, ModelPick, Modes } from "./agentChoice";
import { LogChips } from "./agentLogs";
import { AgentMark } from "./agentMark";
import { StillRuns } from "./agentTerminal";
import { PieceChip } from "./agentWith";
import { fileKind } from "./fileKinds";
import { GitSteps } from "./gitSteps";
import { AsksHere } from "./memoryParts";
import { SkillFiles } from "./skillFiles";
import { SwarmPlan } from "./swarm";
import { Listening, MicButton, VoiceOffer } from "./voice";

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
          {props.q.plan
            ? "has a plan for a swarm"
            : props.q.git
              ? "has a plan for Git"
              : props.q.ours
                ? "wants to use this app"
                : wantsTo(step()?.tool)}
        </span>
      </p>
      <Show
        when={props.q.plan}
        fallback={
          <Show when={props.q.git} fallback={<pre class="agent-ask-what selectable">{what()}</pre>}>
            {(g) => (
              <section class="agent-ask-git scroll" aria-label="What Git is to do">
                <p>
                  <span class="strong">{g().summary}</span>
                  <span class="meta">
                    {[g().repository, g().branch].filter(Boolean).join(", ")}
                  </span>
                </p>
                <GitSteps steps={g().steps} />
              </section>
            )}
          </Show>
        }
      >
        <SwarmPlan chat={props.chat} title={props.q.title} />
      </Show>
      <Show when={props.q.skill}>
        {(s) => (
          <section class="agent-ask-skill scroll" aria-label="What is in the skill">
            <Show when={s().programs.length}>
              <p class="s-warn">
                {s().programs.length === 1
                  ? "One of its files is a program."
                  : `${s().programs.length} of its files are programs.`}{" "}
                An agent that runs one still asks as for any command.
              </p>
            </Show>
            <SkillFiles dir={s().dir} files={s().files} programs={s().programs} />
          </section>
        )}
      </Show>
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
  /** A long text that was pasted. */
  long?: (text: string) => void;
  /** Earlier messages, the newest first: Up and Down lead through them. */
  past?: () => string[];
  ref?: (el: HTMLTextAreaElement) => void;
}) {
  let el: HTMLTextAreaElement | undefined;
  let walk: Walk | null = null;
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
        if (list.length && props.files) {
          e.preventDefault();
          props.files(list);
          return;
        }
        const text = e.clipboardData?.getData("text/plain") ?? "";
        if (!props.long || !agentPrefs().paste || !isLong(text)) return;
        e.preventDefault();
        props.long(text);
      }}
      onKeyDown={(e) => {
        // Talking begins and ends from here too.
        if (strokeOf(e) !== keyFor("agents.talk")) e.stopPropagation();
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
        } else if (/^Arrow(Up|Down)$/.test(e.key) && props.past && !e.isComposing) {
          if (mod || e.shiftKey || e.altKey || field.selectionStart !== field.selectionEnd) return;
          const now = { text: field.value, caret: field.selectionStart, walk };
          const to = walkOn(e.key, now, props.past());
          if (!to) return;
          e.preventDefault();
          walk = to.walk;
          field.value = to.text;
          props.set(to.text);
          stretch();
          field.setSelectionRange(to.text.length, to.text.length);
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

/** The frame round the words: what goes along above, the choices and the button below. */
export function TalkBox(props: {
  children: JSX.Element;
  foot: JSX.Element;
  top?: JSX.Element;
  /** One talks into it: its words are not settled yet. */
  talks?: boolean;
}) {
  let box: HTMLDivElement | undefined;
  return (
    <div
      class="say-in"
      classList={{ talks: props.talks }}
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

/** A limit is near or reached: what the account's own program tells of it, and no more. */
function Nearly(props: { agent: string; s?: Session }) {
  const [now, setNow] = createSignal(Date.now());
  const t = setInterval(() => setNow(Date.now()), 60_000);
  onCleanup(() => clearInterval(t));
  const near = createMemo(() => {
    const n = agentPrefs().usage ? nearing(used()[props.agent], now()) : undefined;
    return n && !closed().includes(n.key) ? n : undefined;
  });
  const anew = () => {
    const at = near() && anewAt((near() as Near).meter);
    return at ? `Resets ${sayWhen(at, now())}` : "";
  };
  return (
    <Show when={near()}>
      {(n) => (
        <div class="say-near" classList={{ gone: n().gone }} role="status">
          <Icon name="gauge" size={14} />
          <span class="strong">
            {n().meter.label ?? n().pool.label ?? "Limit"}{" "}
            {typeof n().meter.percent === "number"
              ? `at ${Math.floor(n().meter.percent as number)} %`
              : n().gone
                ? "reached"
                : "is near"}
          </span>
          <span class="meta grow truncate" title={n().pool.note ?? undefined}>
            {[anew(), n().pool.note].filter(Boolean).join(". ")}
          </span>
          <Show when={props.s && props.s.turns > 0 && !partOf(props.s.chat) && props.s}>
            {(s) => (
              <button
                type="button"
                class="btn sm"
                title="A new session goes on with what was said and done here"
                onClick={() => void goOnElsewhere(s())}
              >
                Go on with another agent…
              </button>
            )}
          </Show>
          <Show when={n().pool.url}>
            {(url) => (
              <button
                type="button"
                class="btn sm"
                title={`Open ${url()}`}
                onClick={() => void openWeb(url())}
              >
                {n().pool.label ?? "See the usage"}
              </button>
            )}
          </Show>
          <button
            type="button"
            class="icon-btn"
            title="Close. It comes back when more is used"
            aria-label="Close"
            onClick={() => closeNear(n().key)}
          >
            <Icon name="close" size={12} />
          </button>
        </div>
      )}
    </Show>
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
  /** Where the words go, with a key or a model of one's own. */
  const goes = () =>
    goesTo(
      (props.s ? accounts()?.find((a) => a.id === props.s?.agent) : agent())?.connection ??
        undefined,
    );
  const nobody = () => !props.s && !!accounts() && !agent();
  const focus = () => requestAnimationFrame(() => field?.focus({ preventScroll: true }));
  createEffect(
    on(talkTick, (n) => {
      if (n && id() === chosen()) focus();
    }),
  );
  const talks = () => talking() === id();
  const off = () => (!draft().text.trim() && !talks()) || sending() || nobody();
  const go = async () => {
    if (off()) return;
    setSending(true);
    // The last words are still on their way.
    if (talks()) await finish();
    if (!draft().text.trim()) return void setSending(false);
    if (/^\/[a-z0-9]/.test(draft().text.trim())) {
      const there = (await skillsFor(roots())).map((s) => s.name);
      const t = typedSkill(
        draft().text,
        there,
        known().map((c) => c.name),
      );
      if (t)
        setDraft(id(), {
          text: t.words,
          pieces: withPieces(draft().pieces, [skillPiece(t.name)]),
        });
    }
    if (!props.s) setDraft("", { root: root(), also: roots().slice(1), agent: agent()?.id });
    const at = id();
    if (gitReady() === at) setGitReady(undefined);
    await send(at);
    setSending(false);
    field?.focus();
  };
  /** What goes along and is read here before it is sent. */
  const [looked, setLooked] = createSignal<Piece>();
  const lookedAt = () => draft().pieces.find((p) => p === looked());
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
  const choices = () => props.s?.options ?? offer()?.options ?? [];
  const change = (what: string, value: unknown) => {
    if (props.s) return void choose(props.s.chat, what, value);
    const c = choices().find((x) => x.id === what);
    const a = agent();
    if (c && a) wantIt(a.id, root(), c, value);
  };
  /** Where what one says goes. */
  const into = (): Into => {
    const at = id();
    return {
      id: at,
      roots: roots(),
      read: () => {
        const text = draftOf(at).text;
        const mine = document.activeElement === field && field?.value === text ? field : null;
        return {
          text,
          from: mine ? mine.selectionStart : text.length,
          to: mine ? mine.selectionEnd : text.length,
        };
      },
      write: (text, caret) => {
        setDraft(at, { text });
        if (field?.value !== text || id() !== at) return;
        field.focus({ preventScroll: true });
        field.setSelectionRange(caret, caret);
        field.scrollTop = field.scrollHeight;
      },
      found: (files, lines) => {
        const open = fileHere();
        const list = files.map((f) => ({ path: f.path, lines: f.lines }));
        // "lines 12 to 26" and no file: those of the open one.
        if (lines && open && !files.length) list.push({ path: `${open.root}/${open.path}`, lines });
        if (!list.length) return;
        void Promise.all(list.map((f) => spokenPiece(rootsAt(at), f.path, f.lines))).then((p) =>
          setDraft(at, { pieces: withPieces(draftOf(at).pieces, p) }),
        );
      },
      send: () => void go(),
    };
  };
  const rootsAt = (at: string) => (at === id() ? roots() : []);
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
  /** What one said in this session; in a new one, what one said in the others. */
  const past = () =>
    pastOf(
      (props.s ? [props.s] : sessions())
        .flatMap((s) => stepsOf(s.chat) ?? [])
        .filter((x): x is Said => x.kind === "said" && x.who === "person" && !newsIn(x.text)),
    );
  const known = () => props.s?.commands ?? offer()?.commands ?? [];
  const picked = (name: string) => draft().pieces.some((p) => isSkill(p) && p.title === name);
  const flip = (name: string) =>
    picked(name)
      ? setDraft(id(), {
          pieces: draft().pieces.filter((p) => !(isSkill(p) && p.title === name)),
        })
      : attach([skillPiece(name)]);
  /** On for all of this session, until it is taken off. */
  onMount(watchSkills);
  const chosenHere = () => (props.s ? props.s.lasting : draft().lasting) ?? {};
  const lasting = () => {
    const id = props.s?.agent ?? agent()?.id;
    return lastingIn(chosenHere(), id ? { id, vendor: vendorOf(id) } : undefined, roots());
  };
  const lasts = (name: string) => lasting().some((s) => s.name === name);
  const setLast = (name: string, on: boolean) =>
    props.s
      ? void setLasting(props.s.chat, name, on)
      : setDraft(id(), { lasting: { ...chosenHere(), [name]: on } });
  const skillRows = (list: Skill[]) =>
    list.map((s) => ({
      id: `skill:${s.name}`,
      label: s.name,
      description: s.lasting ? `For the whole session. ${s.about}` : s.about,
      icon: picked(s.name) || lasts(s.name) ? ("check" as const) : ("skill" as const),
      group: "Skills",
      run: () => {
        if (s.lasting || lasts(s.name)) setLast(s.name, !lasts(s.name));
        else flip(s.name);
        focus();
      },
    }));
  const pickSkill = async () => {
    const list = await skillsFor(roots());
    openPicker({
      title: "Skills",
      placeholder: "What the agent is to work by",
      items: () => [
        ...skillRows(list),
        {
          id: "all",
          label: list.length ? "All skills…" : "No skills yet: write one, or bring one in",
          icon: "settings",
          run: () => openPage("skills"),
        },
      ],
      onCancel: focus,
    });
  };
  const commands = async () => {
    const list = known();
    const there = await skillsFor(roots());
    if (!list.length && !there.length) return say("/");
    openPicker({
      title: "Commands and skills",
      placeholder: "Name of a command or a skill",
      items: () => [
        ...skillRows(there),
        ...list.map((c) => ({
          group: "Commands of the agent",
          id: c.name,
          label: `/${c.name}`,
          description: c.description,
          run: () => {
            setDraft(id(), { text: `/${c.name} ` });
            focus();
          },
        })),
      ],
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
          run: () => void commands(),
        },
        {
          label: "Skill…",
          icon: "skill",
          about: "A way to do a kind of work",
          run: () => void pickSkill(),
        },
        {
          label: "Log of a running application…",
          icon: "terminal",
          about: "The agent reads on in it by itself",
          run: () => void pickLog(id()),
        },
        {
          label: "No memory in this session",
          icon: "bookmark",
          about: "It gets no notes and keeps none",
          checked: props.s ? !!props.s.memory?.off : draft().memory === false,
          run: () =>
            props.s
              ? void setMemory(props.s.chat, !!props.s.memory?.off)
              : setDraft("", { memory: draft().memory === false ? undefined : false }),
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
    if (props.s) void setFolders(props.s.chat, list[0] ?? props.s.root, list.slice(1));
    else
      setDraft("", {
        root: list[0],
        also: list.slice(1),
        // A group is one of its project.
        ...(list[0] === roots()[0] ? {} : { group: undefined }),
      });
  };
  const attached = () => logs()[id()] ?? [];
  followLogs();
  const leads = () => (props.s ? !!props.s.team : !!draft().team);
  const whom = () => (props.s ? nameOf(props.s.agent) : agent()?.name);
  return (
    <div class="agent-talk" ref={box} onFocusIn={() => setWarm(true)}>
      <For each={props.s?.asks ?? []}>
        {(q) => <Question q={q} chat={id()} agent={props.s?.agent ?? ""} />}
      </For>
      <Show when={props.s && !props.s.asks.length}>
        <AsksHere chat={id()} />
      </Show>
      <Show when={!shownAside(id(), "running") && props.s}>{(s) => <StillRuns s={s()} />}</Show>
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
        <Nearly agent={props.s?.agent ?? agent()?.id ?? ""} s={props.s} />
        <VoiceOffer chat={id()} />
        <Show when={gitReady() === id() && !nobody() && draft().pieces.some(isGit)}>
          <GitReady
            typed={!!draft().text.trim()}
            say={(text) => {
              setDraft(id(), { text });
              focus();
            }}
          />
        </Show>
        <TalkBox
          talks={talks()}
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
                      open={looked() === p}
                      press={p.text ? () => setLooked(looked() === p ? undefined : p) : undefined}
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
              <Show when={lookedAt()}>
                {(p) => (
                  <section class="say-look" aria-label={p().title}>
                    <pre class="act-out selectable">{p().text}</pre>
                    <div class="say-look-foot">
                      <Show when={isPasted(p())}>
                        <button
                          type="button"
                          class="btn ghost sm"
                          onClick={() => {
                            const { text, pieces } = draft();
                            const at = field?.selectionStart ?? text.length;
                            const it = p();
                            setDraft(id(), {
                              text: text.slice(0, at) + it.text + text.slice(at),
                              pieces: pieces.filter((x) => x !== it),
                            });
                            focus();
                          }}
                        >
                          Put it into the box
                        </button>
                      </Show>
                      <button type="button" class="btn ghost sm" onClick={() => setLooked()}>
                        Close
                      </button>
                    </div>
                  </section>
                )}
              </Show>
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
              <Show when={!talks()} fallback={<Listening />}>
                <Modes list={choices()} change={change} />
                <span class="grow" />
                <Show when={!props.s && agent()}>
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
                <ModelPick list={choices()} change={change} />
              </Show>
              <MicButton chat={id()} into={into} />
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
            slash={() => void commands()}
            past={past}
            stop={props.s?.running ? () => void stop(id()) : undefined}
            name={nameFile}
            files={(list) => void take(list)}
            long={(text) => {
              const p = pastedPiece(text, draft().pieces);
              if (p) attach([p]);
            }}
            label={props.s ? "Tell this session" : "What a new session is to do"}
            place={
              talks()
                ? beginning()
                  ? "The microphone opens…"
                  : "Listening…"
                : props.s?.running
                  ? "Say what comes next"
                  : props.s
                    ? `Reply to ${whom()}`
                    : `Tell ${whom() ?? "an agent"} what to do. @ names a file`
            }
          />
        </TalkBox>
        <div class="say-tray">
          <Show
            when={props.s}
            fallback={
              <Select
                quiet
                class="say-whom"
                label="Account"
                empty="No agent"
                value={agent()?.id ?? ""}
                options={accountsFor(...roots()).map((a) => ({
                  value: a.id,
                  label: a.name,
                  sign: () => <AgentMark agent={a.id} size={15} />,
                  about: a.sign_in || a.connection ? standing(a, who()[a.id]) : undefined,
                }))}
                onChange={(v) => {
                  setDraft("", { agent: v });
                  setWarm(true);
                }}
              />
            }
          >
            {(s) => (
              <span class="say-whom" title={`This session is with ${nameOf(s().agent)}`}>
                <AgentMark agent={s().agent} size={15} />
                <span class="truncate">{nameOf(s().agent)}</span>
              </span>
            )}
          </Show>
          <Show when={goes()}>
            {(where) => (
              <span
                class="meta truncate say-goes"
                title={`What is said here, and the code it reads, ${where() === "on this computer" ? "stays on this computer" : `goes ${where()}`}`}
              >
                {where()}
              </span>
            )}
          </Show>
          <Projects roots={roots()} fixed={props.s} set={setRoots} />
          <Show when={!props.s && draft().group}>
            {(g) => (
              <button
                type="button"
                class="pick"
                title={`It begins in the group ${g()}. Click to begin it outside`}
                aria-label={`In the group ${g()}, take it out`}
                onClick={() => setDraft("", { group: undefined })}
              >
                <Icon name="layers" size={13} />
                <span class="truncate">{g()}</span>
                <Icon name="close" size={11} />
              </button>
            )}
          </Show>
          <Show when={(teamsOn() || leads()) && !(props.s && partOf(props.s.chat))}>
            <button
              type="button"
              class="pick say-swarm"
              classList={{ on: leads() }}
              aria-pressed={leads()}
              disabled={props.s?.running}
              title={
                props.s?.running
                  ? `Swarm is ${leads() ? "on" : "off"}. You can switch it when the agent has finished answering.`
                  : leads()
                    ? "Swarm is on: for a big task the agent proposes a plan, and several agents do the parts at the same time. Nothing starts before you agree."
                    : "Swarm: several agents share a big task. Switch it on, say the task, and agree to the plan."
              }
              onClick={() =>
                props.s ? void setLeads(props.s.chat, !leads()) : setDraft("", { team: !leads() })
              }
            >
              <Icon name="team" size={13} />
              <span class="truncate">Swarm</span>
            </button>
          </Show>
          <button
            type="button"
            class="pick say-swarm"
            classList={{ on: draft().pieces.some(isSkill) }}
            aria-haspopup="dialog"
            title="Skills: pick what the agent is to work by in this message. It also finds the ones that fit by itself."
            onClick={() => void pickSkill()}
          >
            <Icon name="skill" size={13} />
            <span class="truncate">Skills</span>
          </button>
          <For each={lasting()}>
            {(s) => (
              <button
                type="button"
                class="pick say-swarm say-lasting on"
                aria-label={`${s.name} is on: switch it off for this session`}
                title={`${s.name} counts for every message.\n${s.about}${
                  alwaysLocked() && s.always
                    ? "\nYour organisation has it on."
                    : "\nClick to switch it off for this session."
                }`}
                disabled={alwaysLocked() && s.always}
                onClick={() => setLast(s.name, false)}
              >
                <span class="truncate">{s.name}</span>
                <Icon name="close" size={11} />
              </button>
            )}
          </For>
          <span class="grow" />
          <Show when={props.s}>{(s) => <Memory s={s()} />}</Show>
        </div>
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

const isGit = (p: Piece) => isSkill(p) && p.title === "git";
const GIT_ASKS = [
  "Commit my changes in sensible parts",
  "Bring my branch up to date with main",
  "Take back my last commit, keep the changes",
];
/** Says that the agent is ready for Git, and what one can ask. */
function GitReady(props: { typed: boolean; say: (text: string) => void }) {
  return (
    <div class="git-ready" role="status">
      <p>
        <span class="strong">Ready for Git.</span> Ask anything about this repository, or say what
        is to be done. You see a plan before anything changes.
      </p>
      <button
        type="button"
        class="icon-btn"
        title="Close"
        aria-label="Close"
        onClick={() => setGitReady(undefined)}
      >
        <Icon name="close" size={12} />
      </button>
      <Show when={!props.typed}>
        <div class="git-ready-asks">
          <For each={GIT_ASKS}>
            {(t) => (
              <button type="button" class="btn sm" onClick={() => props.say(t)}>
                {t}
              </button>
            )}
          </For>
        </div>
      </Show>
    </div>
  );
}

/** What stands in the place of the model while that is not known. */
function Before(props: { agent: string; root: string; ask: () => void }) {
  const offer = () => offerOf(props.agent, props.root);
  const why = () => refused()[props.agent];
  return (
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
  );
}

/** The projects a session works in, in a word; its menu adds one or takes one away. */
function Projects(props: { roots: string[]; fixed?: Session; set: (list: string[]) => void }) {
  const known = createMemo(() => {
    const list = (here()?.projects ?? []).map((p) => p.path);
    return [...new Set([folderHere(), ...list, ws()?.root ?? "", ...props.roots])].filter(Boolean);
  });
  const flip = (f: string) => props.set(flipFolder(props.roots, f));
  const other = async () => {
    const f = await pickFolder();
    if (f && !props.roots.includes(f)) flip(f);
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
          const stays = f === props.roots[0] && props.roots.length === 1;
          return {
            label: lastOf(f),
            meta: f === ws()?.root ? "the open folder" : undefined,
            checked: props.roots.includes(f),
            disabled: stays || !!busy,
            reason: busy ?? "It works here now. Choose another one to change it",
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
    <button
      type="button"
      class="pick say-projects"
      title={`Works in ${props.roots.join(", ")}\nClick to work in another project, or in several at once`}
      aria-haspopup="menu"
      aria-label={`Projects: ${props.roots.map(lastOf).join(", ")}`}
      onClick={(e) => open(e.currentTarget)}
    >
      <Icon name="folder" size={13} />
      <span class="truncate">{sayProjects(props.roots.map(lastOf))}</span>
      <Icon name="chevron" size={12} />
    </button>
  );
}
