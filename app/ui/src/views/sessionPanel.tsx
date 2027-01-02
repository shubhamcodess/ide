/** The session panel and its tabs (core/sessionPanel.ts). */
import {
  createEffect,
  createMemo,
  createSignal,
  For,
  type JSX,
  Match,
  onCleanup,
  Show,
  Switch,
} from "solid-js";
import { isPicture, madeIn, pictureAt, splitPath, whatIsAt, wholePath } from "../core/agentFiles";
import { showLog } from "../core/agentLogs";
import { logs, workShown } from "../core/agentPrefs";
import {
  type Changed,
  changesOf,
  current,
  draftOf,
  folderHere,
  keep,
  openAt,
  openNamed,
  setDraft,
  setTalkTick,
  stepsOf,
  undo,
} from "../core/agents";
import {
  type Did,
  lastPart,
  planOf,
  rootsOf,
  type Said,
  type Session,
  shownPath,
  withPieces,
} from "../core/agentText";
import { costOf } from "../core/agentUsage";
import { openContextMenu } from "../core/menu";
import { spentSays } from "../core/ownText";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { alive, runs, setShownRun } from "../core/running";
import {
  choosePanelParts,
  helpersIn,
  large,
  openTab,
  PARTS,
  type PartId,
  panelFits,
  panelOpen,
  papersIn,
  partsOff,
  readIn,
  setLarge,
  setPanelOpen,
  skillsIn,
  tabOf,
} from "../core/sessionPanel";
import { teamOf } from "../core/swarm";
import { openTool } from "../core/tools";
import type { DiffHandle } from "../editor/diffKit";
import type { Status } from "../editor/gitStatus";
import { gitTick } from "../editor/state";
import { FileIcon } from "../kit/fileIcons";
import { Grip, remembered } from "../kit/Grip";
import { Icon } from "../kit/icons";
import { loaded } from "../kit/loaded";
import { Markdown } from "../kit/Markdown";
import { Rows } from "../kit/Rows";
import { ContextOf } from "./agentChoice";
import { fileWays } from "./agentMade";
import { ChangedFile, counts, TaskList } from "./agentShelf";
import { Size, web } from "./agentSteps";
import { StillRuns } from "./agentTerminal";
import { fileKind } from "./fileKinds";
import { MemoryPart } from "./memoryParts";
import { Swarm } from "./swarm";
import "./sessionPanel.css";

const [width, setWidth] = remembered("agents.panel.width", 320);
/** A change or a document wants more room than the parts. */
const [broad, setBroad] = remembered("agents.panel.broad", 620);
const [shut, setShut] = createSignal<readonly PartId[]>([]);

/** In the panel while it is open, and in the head of the session to bring it back. */
export function PanelToggle(props: { inside?: boolean }) {
  const says = () => (panelOpen() ? "Hide the session panel" : "Show the session panel");
  return (
    <Show when={panelFits() && panelOpen() === !!props.inside}>
      <button
        type="button"
        class="icon-btn"
        classList={{ on: panelOpen() }}
        aria-pressed={panelOpen()}
        title={says()}
        aria-label={says()}
        onClick={() => setPanelOpen(!panelOpen())}
      >
        <Icon name="overview" size={16} />
      </button>
    </Show>
  );
}

interface Part {
  id: PartId;
  /** In a word or number what is in it. */
  sign: () => JSX.Element;
  body: () => JSX.Element;
}
/** The parts of a session that have something to show, in their order. */
function partsFor(session: () => Session | undefined): () => Part[] {
  const chat = () => session()?.chat ?? "";
  const steps = createMemo(() => stepsOf(chat()) ?? []);
  const live = () => !!session()?.running;
  const plan = createMemo(() => planOf(steps())?.steps ?? []);
  const files = () => changesOf(chat());
  const sum = createMemo(() =>
    files().reduce(
      (n, f) => {
        const c = counts(f);
        return { added: n.added + c.added, removed: n.removed + c.removed };
      },
      { added: 0, removed: 0 },
    ),
  );
  const helpers = createMemo(() => helpersIn(steps(), live()));
  const made = loaded(
    () => {
      const s = session();
      if (!s) return undefined;
      const all = steps();
      const did = all.filter((x): x is Did => x.kind === "did").slice(-80);
      const words = all.filter((x): x is Said => x.kind === "said" && x.who === "agent").slice(-20);
      // Looked at again when a turn ends, not with every word of it.
      return {
        root: s.root,
        since: s.created,
        papers: papersIn(all),
        words: s.running ? "" : words.map((w) => w.text).join("\n"),
        did: s.running ? [] : did.flatMap((d) => [d.title, ...d.files.map((f) => f.path)]),
      };
    },
    async (q) => {
      const papers = q.papers.map((p) => wholePath(q.root, p));
      const [at, more] = await Promise.all([
        papers.length ? whatIsAt(papers) : [],
        madeIn(q.root, q),
      ]);
      const mine = papers.flatMap((path, i) => {
        const h = at[i];
        return h && !h.dir ? [{ path, ...h }] : [];
      });
      return [...mine, ...more.filter((m) => !papers.includes(m.path))].slice(0, 40);
    },
  );
  const apps = () => runs().filter(alive);
  const mine = () => logs()[chat()] ?? [];
  const going = () => (session()?.terminals?.length ?? 0) + apps().length;
  const roots = () => {
    const s = session();
    if (s) return rootsOf(s);
    const d = draftOf("");
    return [d.root || folderHere(), ...(d.also ?? [])].filter(Boolean);
  };
  const [repos] = createRead(
    () => ({ roots: roots().join("\n"), tick: gitTick(), edits: session()?.edits }),
    (q): Promise<Status[]> =>
      Promise.all(
        q.roots
          .split("\n")
          .filter(Boolean)
          .map((root) => call<Status>("git.status", { root }).catch(() => null)),
      ).then((l) => l.filter((x): x is Status => !!x?.files)),
  );
  const full = () => {
    const u = session()?.usage;
    return u?.used !== undefined && u.size ? Math.min(100, (100 * u.used) / u.size) : undefined;
  };
  const look = (f: Changed) =>
    workShown() ? openAt(chat(), f.path) : setLarge({ chat: chat(), kind: "change", path: f.path });
  const all: Record<PartId, { has: () => boolean } & Omit<Part, "id">> = {
    plan: {
      has: () => plan().length > 0,
      sign: () => `${plan().filter((x) => x.status === "completed").length}/${plan().length}`,
      body: () => (
        <div class="tasks">
          <TaskList steps={plan()} live={live()} />
        </div>
      ),
    },
    changes: {
      has: () => files().length > 0,
      sign: () => <Size {...sum()} />,
      body: () => (
        <>
          <div class="agent-files">
            <Rows each={files()} by={(f) => f.file}>
              {(f) => (
                <Show when={session()}>
                  {(s) => <ChangedFile s={s()} f={f()} alone={false} look={look} />}
                </Show>
              )}
            </Rows>
          </div>
          <Show when={!live()}>
            <div class="sp-acts">
              <button type="button" class="btn sm" onClick={() => void keep(chat())}>
                Keep all
              </button>
              <button type="button" class="btn ghost sm" onClick={() => void undo(chat())}>
                Undo all
              </button>
              <button
                type="button"
                class="btn ghost sm"
                title="Open the Git panel to commit"
                onClick={() => void import("../core/gitTab").then((g) => g.openGitTab("commit"))}
              >
                Commit…
              </button>
            </div>
          </Show>
        </>
      ),
    },
    made: {
      has: () => (made()?.length ?? 0) > 0,
      sign: () => made()?.length,
      body: () => (
        <Rows each={made() ?? []} by={(m) => m.path}>
          {(m) => (
            <div class="sp-row">
              <button
                type="button"
                class="sp-go"
                title={m().path}
                onClick={() =>
                  reads(m().path) && !workShown()
                    ? setLarge({ chat: chat(), kind: "doc", path: m().path })
                    : openAt(chat(), m().path)
                }
              >
                <FileIcon kind={fileKind(m().path)} />
                <span class="truncate">{lastPart(m().path)}</span>
              </button>
              <Ways chat={chat()} path={m().path} />
            </div>
          )}
        </Rows>
      ),
    },
    running: {
      has: () => going() + mine().length > 0,
      sign: () => going() || "",
      body: () => (
        <>
          <Show when={session()}>{(s) => <StillRuns s={s()} />}</Show>
          <For each={apps()}>
            {(r) => (
              <button
                type="button"
                class="sp-row sp-go"
                title="Show its output"
                onClick={() => {
                  setShownRun(r.run);
                  openTool("run");
                }}
              >
                <span class="sp-dot" />
                <span class="truncate grow">{r.name}</span>
                <span class="meta num">
                  {Object.values(r.ports)
                    .map((p) => `:${p}`)
                    .join(" ")}
                </span>
              </button>
            )}
          </For>
          <For each={mine()}>
            {(l) => (
              <button
                type="button"
                class="sp-row sp-go"
                title="A log this session reads. Show it"
                onClick={() => showLog(l)}
              >
                <Icon name="terminal" size={14} />
                <span class="truncate grow">{l.name}</span>
                <span class="meta" classList={{ "n-del": !!l.errors }}>
                  {l.errors ? `${l.errors} new errors` : "log"}
                </span>
              </button>
            )}
          </For>
        </>
      ),
    },
    helpers: {
      has: () => !!teamOf(chat()) || helpers().length > 0,
      sign: () => helpers().length + (teamOf(chat())?.parts.length ?? 0),
      body: () => (
        <>
          <Show when={teamOf(chat())}>{(t) => <Swarm t={t()} />}</Show>
          <Rows each={helpers()} by={(h) => h.call}>
            {(h) => (
              <div class="sp-row">
                <Show
                  when={h().state === "works"}
                  fallback={<Icon name={h().state === "failed" ? "warning" : "check"} size={13} />}
                >
                  <span class="busy-ring" />
                </Show>
                <span class="truncate grow" title={h().title}>
                  {h().title}
                </span>
                <span class="meta truncate">{h().kind}</span>
              </div>
            )}
          </Rows>
        </>
      ),
    },
    memory: {
      has: () => {
        const m = session()?.memory;
        return !!m && (m.off || m.used.length + m.learned.length > 0);
      },
      sign: () => {
        const m = session()?.memory;
        if (!m || m.off) return "off";
        const words = [
          m.used.length ? `${m.used.length} used` : "",
          m.learned.length ? `${m.learned.length} learned` : "",
        ];
        return words.filter(Boolean).join(", ");
      },
      body: () => <Show when={session()}>{(s) => <MemoryPart s={s()} />}</Show>,
    },
    context: {
      has: () => {
        const list = steps();
        return full() !== undefined || readIn(list).length + skillsIn(list).length > 0;
      },
      sign: () => (full() === undefined ? "" : `${Math.round(full() ?? 0)} %`),
      body: () => <Context s={session()} />,
    },
    place: {
      has: () => (repos.latest?.length ?? 0) > 0,
      sign: () => <span class="truncate">{repos.latest?.[0]?.branch ?? ""}</span>,
      body: () => (
        <Rows each={repos.latest ?? []} by={(r) => r.root}>
          {(r) => <Place r={r()} />}
        </Rows>
      ),
    },
  };
  return () =>
    PARTS.filter((p) => !partsOff().includes(p.id) && all[p.id].has()).map((p) => ({
      id: p.id,
      sign: all[p.id].sign,
      body: all[p.id].body,
    }));
}

const reads = (path: string) => isPicture(path) || /\.(md|mdx|txt|adoc|csv|tsv)$/i.test(path);
function Ways(props: { chat: string; path: string }) {
  return (
    <button
      type="button"
      class="icon-btn"
      title="More for this file"
      aria-label={`More for ${lastPart(props.path)}`}
      aria-haspopup="menu"
      onClick={(e) => {
        const at = e.currentTarget.getBoundingClientRect();
        openContextMenu(at.right, at.bottom + 3, fileWays(props.chat, props.path), {
          back: e.currentTarget,
        });
      }}
    >
      <Icon name="more" size={14} />
    </button>
  );
}

function Context(props: { s?: Session }) {
  const steps = () => (props.s ? (stepsOf(props.s.chat) ?? []) : []);
  const read = createMemo(() => readIn(steps()));
  const skills = createMemo(() => skillsIn(steps()));
  const [all, setAll] = createSignal(false);
  const cost = () => (props.s ? costOf(props.s) : "");
  /** With a key or a model of one's own: what its server counted. */
  const spent = () => spentSays(props.s?.spent ?? undefined);
  return (
    <>
      <Show when={props.s}>
        {(s) => (
          <div class="sp-memory">
            <ContextOf s={s()} />
          </div>
        )}
      </Show>
      <Show when={spent() || cost()}>
        <div
          class="sp-row"
          title={spent() ? "All that was sent and written, each question anew" : undefined}
        >
          <Icon name="activity" size={14} />
          <span class="truncate grow">{[spent(), cost()].filter(Boolean).join(", ")}</span>
          <span class="meta">so far</span>
        </div>
      </Show>
      <Show when={skills().length}>
        <div class="sp-row">
          <Icon name="skill" size={14} />
          <span class="truncate grow" title={skills().join(", ")}>
            {skills().join(", ")}
          </span>
          <span class="meta">skills used</span>
        </div>
      </Show>
      <Show when={props.s?.turns}>
        <button
          type="button"
          class="sp-row sp-go"
          onClick={() => void import("../core/rules").then((m) => m.showSent())}
        >
          <Icon name="page" size={14} />
          <span class="truncate grow">Instructions</span>
          <span class="meta">what it was told</span>
        </button>
      </Show>
      <Show when={read().length}>
        <button
          type="button"
          class="sp-row sp-go"
          aria-expanded={all()}
          onClick={() => setAll(!all())}
        >
          <Icon name="file" size={14} />
          <span class="grow">
            {read().length} {read().length === 1 ? "file" : "files"} read
          </span>
          <Icon name="chevron" size={12} class={all() ? "" : "turn-right"} />
        </button>
        <Show when={all()}>
          <For each={read().slice(0, 60)}>
            {(p) => (
              <button
                type="button"
                class="sp-row sp-go sp-in"
                title={p}
                onClick={() => props.s && openAt(props.s.chat, p)}
              >
                <FileIcon kind={fileKind(p)} />
                <span class="truncate">{lastPart(p)}</span>
              </button>
            )}
          </For>
        </Show>
      </Show>
    </>
  );
}

function Place(props: { r: Status }) {
  const r = () => props.r;
  const stands = () =>
    [r().ahead ? `${r().ahead} to push` : "", r().behind ? `${r().behind} to pull` : ""]
      .filter(Boolean)
      .join(", ");
  const git = () => void import("../core/gitTab").then((g) => g.openGitTab("commit"));
  return (
    <div class="sp-place">
      <div class="sp-row" title={r().root}>
        <Icon name="folder" size={14} />
        <span class="truncate grow">{lastPart(r().root)}</span>
      </div>
      <button
        type="button"
        class="sp-row sp-go"
        title="Every Git action for this repository"
        aria-haspopup="menu"
        onClick={async (e) => {
          const el = e.currentTarget;
          const at = el.getBoundingClientRect();
          const { gitMenu } = await import("../core/gitSync");
          openContextMenu(at.left, at.bottom + 3, gitMenu(r(), { panel: git }), { back: el });
        }}
      >
        <Icon name="branch" size={14} />
        <span class="truncate grow">{r().branch ?? "no branch"}</span>
        <span class="meta">{stands()}</span>
        <Icon name="chevron" size={12} />
      </button>
      <Show when={r().files.length}>
        <button type="button" class="sp-row sp-go" title="Open the Git panel" onClick={git}>
          <Icon name="commit" size={14} />
          <span class="truncate grow">
            {r().files.length} {r().files.length === 1 ? "file" : "files"} not committed
          </span>
        </button>
      </Show>
      <button
        type="button"
        class="sp-row sp-go"
        title="Make this session ready for Git"
        onClick={() => void import("../core/skills").then((m) => m.askGit(r().root))}
      >
        <Icon name="agent" size={14} />
        <span class="truncate grow">Ask Git</span>
      </button>
    </div>
  );
}

/** Beside the conversation, while the code is away. */
export function SessionPanel() {
  const parts = partsFor(current);
  const big = () => {
    const l = large();
    return l && l.chat === (current()?.chat ?? "") ? l : undefined;
  };
  const size = () => (big() ? broad() : width());
  return (
    <>
      <Grip
        quiet={!big()}
        label="Width of the session panel"
        size={size()}
        min={big() ? 380 : 260}
        max={big() ? 1100 : 520}
        grows="left"
        set={(px) => (big() ? setBroad(px) : setWidth(px))}
      />
      <aside
        class="session-panel"
        classList={{ large: !!big() }}
        aria-label="This session"
        style={{ flex: `0 1 ${size()}px` }}
        onKeyDown={(e) => {
          if (e.key !== "Escape" || !big() || e.defaultPrevented) return;
          e.stopPropagation();
          setLarge(undefined);
        }}
      >
        <Show
          when={big()}
          keyed
          fallback={
            <>
              <header class="sp-lid" classList={{ alone: !current() }}>
                <button
                  type="button"
                  class="icon-btn sp-choose"
                  title="Choose what is shown here"
                  aria-label="Choose what is shown here"
                  aria-haspopup="menu"
                  onClick={(e) => choosePanelParts(e.currentTarget)}
                >
                  <Icon name="more" size={15} />
                </button>
                <PanelToggle inside />
              </header>
              <div class="sp-parts">
                <Rows each={parts()} by={(p) => p.id}>
                  {(p) => <Card part={p()} />}
                </Rows>
              </div>
            </>
          }
        >
          {(l) => (
            <Switch>
              <Match when={l.kind === "change"}>
                <LargeChange chat={l.chat} path={l.path} />
              </Match>
              <Match when={l.kind === "doc"}>
                <LargeDoc chat={l.chat} path={l.path} />
              </Match>
            </Switch>
          )}
        </Show>
      </aside>
    </>
  );
}
const faceOf = (id: PartId) => PARTS.find((p) => p.id === id) ?? PARTS[0];
function Card(props: { part: Part }) {
  // A part is the same as long as it stands: its insides follow by themselves.
  const { id, sign, body } = props.part;
  const open = () => !shut().includes(id);
  return (
    <section class="sp-card" aria-label={faceOf(id).title}>
      <button
        type="button"
        class="sp-head"
        aria-expanded={open()}
        onClick={() => setShut(open() ? [...shut(), id] : shut().filter((x) => x !== id))}
      >
        <span>{faceOf(id).title}</span>
        <Icon name="chevron" size={12} class={open() ? "" : "turn-right"} />
        {/* Those two say it in their rows. */}
        <Show when={id !== "place" && id !== "context"}>
          <span class="sp-sign num">{sign()}</span>
        </Show>
      </button>
      <Show when={open()}>
        <div class="sp-body">{body()}</div>
      </Show>
    </section>
  );
}

/**
 * The same parts while the code is beside the conversation: a row of tabs. The
 * open one stands above the talk, which moves down for it and is never covered.
 */
export function PanelTabs(props: { s: Session }) {
  const parts = partsFor(() => props.s);
  const open = () => parts().find((p) => p.id === tabOf(props.s.chat));
  const shutIt = () => openTab(props.s.chat, "");
  return (
    <Show when={parts().length}>
      <div class="sp-tabs" role="toolbar" aria-label="This session">
        <Rows each={parts()} by={(p) => p.id}>
          {(p) => {
            const { id, sign } = p();
            const on = () => open()?.id === id;
            return (
              <button
                type="button"
                classList={{ on: on() }}
                aria-expanded={on()}
                aria-label={faceOf(id).title}
                title={faceOf(id).title}
                onClick={() => openTab(props.s.chat, on() ? "" : id)}
              >
                <Icon name={faceOf(id).icon} size={13} />
                <span class="sp-name">{faceOf(id).title}</span>
                <span class="sp-sign num">{sign()}</span>
              </button>
            );
          }}
        </Rows>
      </div>
      <Show when={open()?.id} keyed>
        {(id) => (
          <section
            class="sp-drawer"
            aria-label={faceOf(id).title}
            onKeyDown={(e) => {
              if (e.key !== "Escape") return;
              e.stopPropagation();
              shutIt();
            }}
          >
            <div class="sp-body">{open()?.body()}</div>
            <button
              type="button"
              class="icon-btn sp-shut"
              title="Close (Esc)"
              aria-label="Close"
              onClick={shutIt}
            >
              <Icon name="close" size={12} />
            </button>
          </section>
        )}
      </Show>
    </Show>
  );
}

function LargeTop(props: { path: string; title: string; children?: JSX.Element }) {
  return (
    <header class="sp-top">
      <button
        type="button"
        class="icon-btn"
        title="Back (Esc)"
        aria-label="Back to the session panel"
        ref={(el) => queueMicrotask(() => el.focus({ preventScroll: true }))}
        onClick={() => setLarge(undefined)}
      >
        <Icon name="chevron" size={14} class="turn-back" />
      </button>
      <FileIcon kind={fileKind(props.path)} />
      <h2 class="truncate grow" title={props.path}>
        {props.title}
      </h2>
      {props.children}
    </header>
  );
}

/** One changed file; words about lines of it go into the message box. */
function LargeChange(props: { chat: string; path: string }) {
  let host: HTMLDivElement | undefined;
  let handle: DiffHandle | null = null;
  let gone = false;
  const files = () => changesOf(props.chat);
  const at = () => files().findIndex((f) => f.path === props.path);
  const file = () => files()[at()];
  const [lines, setLines] = createSignal<{ from: number; to: number; text: string }>();
  const [says, setSays] = createSignal("");
  createEffect(() => {
    const f = file();
    if (!f) return;
    const { before, after, path } = f;
    void Promise.all([import("../editor/diffKit"), import("@codemirror/view")]).then(([m, v]) => {
      if (gone || !host) return;
      handle = m.showDiff(host, handle, {
        before: before ?? "",
        after: after ?? "",
        path,
        unified: true,
        of: `${props.chat}|${path}`,
        extra: (side) =>
          side === "old"
            ? []
            : v.EditorView.updateListener.of((u) => {
                if (!u.selectionSet) return;
                const { doc, selection } = u.state;
                const from = doc.lineAt(selection.main.from);
                const to = doc.lineAt(selection.main.to);
                setLines({
                  from: from.number,
                  to: to.number,
                  text: doc.sliceString(from.from, to.to),
                });
              }),
      });
    });
  });
  // Kept or put back: there is nothing to look at any more, but maybe another one.
  createEffect(() => {
    if (file()) return;
    const next = files()[0];
    setLarge(next && { chat: props.chat, kind: "change", path: next.path });
  });
  onCleanup(() => {
    gone = true;
    handle?.destroy();
  });
  const go = (by: number) => {
    const f = files()[(at() + by + files().length) % files().length];
    if (f) setLarge({ chat: props.chat, kind: "change", path: f.path });
  };
  const name = () => lastPart(props.path);
  const where = () => {
    const l = lines();
    return l ? (l.from === l.to ? `line ${l.from}` : `lines ${l.from}–${l.to}`) : "";
  };
  const add = () => {
    const l = lines();
    const text = says().trim();
    const s = current();
    if (!l || !text || !s) return;
    const d = draftOf(props.chat);
    const path = file()?.file ?? props.path;
    setDraft(props.chat, {
      text: `${d.text.trimEnd()}${d.text.trim() ? "\n" : ""}${name()}, ${where()}: ${text}`,
      pieces: withPieces(d.pieces, [
        {
          title: name(),
          text: l.text.slice(0, 8000),
          at: { kind: "lines", path, from: l.from, to: l.to },
        },
      ]),
    });
    setSays("");
    setLines(undefined);
    setTalkTick((n) => n + 1);
  };
  return (
    <>
      <LargeTop path={props.path} title={shownPath(current() as Session, props.path)}>
        <Show when={files().length > 1}>
          <span class="meta num">
            {at() + 1} of {files().length}
          </span>
          <button
            type="button"
            class="icon-btn"
            title="The one before"
            aria-label="The one before"
            onClick={() => go(-1)}
          >
            <Icon name="arrowUp" size={14} />
          </button>
          <button
            type="button"
            class="icon-btn"
            title="The next one"
            aria-label="The next one"
            onClick={() => go(1)}
          >
            <Icon name="arrowDown" size={14} />
          </button>
        </Show>
        <Show when={file()?.after != null}>
          <button type="button" class="btn ghost sm" onClick={() => openAt(props.chat, props.path)}>
            Open in the editor
          </button>
        </Show>
        <Show when={!current()?.running}>
          <button
            type="button"
            class="btn ghost sm"
            onClick={() => void undo(props.chat, props.path)}
          >
            Undo
          </button>
          <button type="button" class="btn sm" onClick={() => void keep(props.chat, props.path)}>
            Keep
          </button>
        </Show>
      </LargeTop>
      <Show when={!file()?.unreadable} fallback={<p class="sp-none">This file is not text.</p>}>
        <div class="diff-host sp-diff" ref={host} />
      </Show>
      <form
        class="sp-say"
        onSubmit={(e) => {
          e.preventDefault();
          add();
        }}
      >
        <Show
          when={lines()}
          fallback={
            <span class="meta">Click a line, or select some, to say something about it.</span>
          }
        >
          <input
            class="input grow"
            aria-label={`About ${where()}`}
            placeholder={`About ${where()}`}
            value={says()}
            onInput={(e) => setSays(e.currentTarget.value)}
          />
          <button type="submit" class="btn sm" disabled={!says().trim()}>
            Add to message
          </button>
        </Show>
      </form>
    </>
  );
}

/** A document or picture it made, as one reads it. */
function LargeDoc(props: { chat: string; path: string }) {
  const [file] = createRead(
    () => ({ path: props.path, edits: current()?.edits, live: current()?.running }),
    async (q) => {
      const at = splitPath(q.path);
      if (isPicture(q.path)) return { picture: await pictureAt(q.path, Date.now()) };
      return { text: (await call<{ text: string | null }>("file.read", at)).text ?? "" };
    },
  );
  const text = () => file.latest?.text;
  return (
    <>
      <LargeTop path={props.path} title={lastPart(props.path)}>
        <Ways chat={props.chat} path={props.path} />
      </LargeTop>
      <div class="sp-doc selectable">
        <Show when={file.error}>
          <p class="sp-none">This file cannot be read now.</p>
        </Show>
        <Show when={file.latest?.picture}>
          {(src) => <img src={src()} alt={lastPart(props.path)} />}
        </Show>
        <Show when={text() !== undefined}>
          <Show when={/\.mdx?$/i.test(props.path)} fallback={<pre>{text()}</pre>}>
            <Markdown
              text={text() ?? ""}
              code
              open={web}
              file={(p, line, to) => void openNamed(props.chat, p, line, to)}
            />
          </Show>
        </Show>
      </div>
    </>
  );
}
