/**
 * Local history of a file or folder: its versions on the left, what each one
 * changed on the right, and the ways back (editor/localHistory.ts).
 */
import { createEffect, createMemo, createSignal, on, onCleanup, Show, untrack } from "solid-js";
import { askConfirm } from "../core/confirm";
import { ago } from "../core/estate";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { said } from "../editor/branches";
import { type DiffHandle, showDiff } from "../editor/diffKit";
import { unix } from "../editor/doc";
import {
  backBefore,
  backTo,
  bringBack,
  causeOf,
  exportHistory,
  importHistory,
  type Label,
  nameOf,
  openLocalHistory,
  putLabel,
  type Row,
  restoreDeleted,
  rowsOf,
  textNow,
  type Version,
} from "../editor/localHistory";
import { relative } from "../editor/navigate";
import { revertBlock } from "../editor/revertBlock";
import { filesTick, gitTick, savedAt } from "../editor/state";
import { FileIcon } from "../kit/fileIcons";
import { Grip, remembered } from "../kit/Grip";
import { Icon } from "../kit/icons";
import { revealRow, VirtualList } from "../kit/VirtualList";
import { DiffLayout, unified } from "./diff";
import { fileKind } from "./fileKinds";
import type { ViewProps } from "./registry";

const ROW = 40;
const PAGE = 300;
const [width, setWidth] = remembered("localhistory", 300);

interface Sides {
  of: string;
  before: string;
  after: string;
}
const time = (at: number) =>
  new Date(at).toLocaleString([], { dateStyle: "medium", timeStyle: "medium" });

export function LocalHistory(props: ViewProps) {
  let list: HTMLDivElement | undefined;
  let host: HTMLDivElement | undefined;
  const path = () => props.view.props?.path ?? "";
  const dir = () => !!props.view.props?.dir;
  const [limit, setLimit] = createSignal(PAGE);
  const [chosen, setChosen] = createSignal("");
  const [toNow, setToNow] = createSignal(false);
  const [open, setOpen] = createSignal<ReadonlySet<string>>(new Set());
  const [tick, setTick] = createSignal(0);
  const again = () => setTick(tick() + 1);
  createEffect(
    on(path, () => {
      setLimit(PAGE);
      setChosen("");
      setToNow(false);
      setOpen(new Set<string>());
    }),
  );
  const [read] = createRead(
    () => ({
      path: path(),
      limit: limit(),
      tick: [tick(), filesTick(), savedAt(), gitTick()].join(),
    }),
    async (q) => ({
      path: q.path,
      ...(await call<{ versions: Version[]; labels: Label[]; more: boolean }>(
        "localhistory.timeline",
        { path: q.path, limit: q.limit },
        30_000,
      )),
    }),
  );
  const known = () => {
    const r = read.error ? undefined : read.latest;
    return r?.path === path() ? r : undefined;
  };
  const rows = createMemo(() => {
    const k = known();
    return k ? rowsOf(k.versions, k.labels, !dir(), open()) : [];
  });
  const at = createMemo(() => rows().findIndex((r) => r.id === chosen()));
  const current = () => rows()[at()];
  createEffect(() => {
    if (rows().length && at() < 0)
      setChosen((rows().find((r) => r.kind !== "label") ?? rows()[0])?.id ?? "");
  });
  const move = (i: number) => {
    const to = Math.max(0, Math.min(rows().length - 1, i));
    setChosen(rows()[to]?.id ?? "");
    revealRow(list, to, ROW);
  };
  const toggle = (id: string, on?: boolean) => {
    const next = new Set(open());
    if (on ?? !next.has(id)) next.add(id);
    else next.delete(id);
    setOpen(next);
  };

  /** The version whose text is shown: of saves in a row, the last. */
  const shown = (): Version | undefined => {
    const r = current();
    return r?.kind === "version" ? r.v : r?.kind === "group" ? r.of[0] : undefined;
  };
  const [sides] = createRead(
    () => {
      const r = current();
      const v = shown();
      if (!v) return null;
      // Saves in a row are compared with what was before the first of them.
      const from = r?.kind === "group" && !dir() ? (r.of.at(-1)?.id ?? v.id) : v.id;
      return { v, from, now: toNow(), tick: `${savedAt()} ${filesTick()}` };
    },
    async ({ v, from, now }): Promise<Sides> => {
      const of = `${v.id} ${from} ${now}`;
      interface Text {
        text: string | null;
        previous: { text: string | null } | null;
      }
      const ask = (id: number) => call<Text>("localhistory.version", { id, previous: !now });
      const mine = await ask(v.id);
      const text = unix(mine.text ?? "");
      if (now) return { of, before: text, after: (await textNow(v.path)) ?? "" };
      const first = from === v.id ? mine : await ask(from);
      // Nothing older is known: it says nothing of what changed.
      const old = first.previous
        ? unix(first.previous.text ?? "")
        : v.cause === "created"
          ? ""
          : text;
      return { of, before: old, after: text };
    },
  );
  const [diff, setDiff] = createSignal<DiffHandle | null>(null);
  createEffect(() => {
    const s = sides.error ? undefined : sides();
    const one = unified();
    const v = untrack(shown);
    if (!s || !host || !v) return;
    const now = untrack(toNow);
    setDiff(
      showDiff(host, untrack(diff), {
        ...s,
        path: v.path,
        unified: one,
        // Some lines of an old version: back into the file as it is now.
        blockActions: now
          ? (_, back) => [
              {
                label: "Bring back",
                icon: "revert",
                title: "Bring these lines back into the file",
                run: () => void revertBlock(v.path, s.after, back).then(again),
              },
            ]
          : undefined,
      }),
    );
  });
  onCleanup(() => diff()?.destroy());

  const back = async (v: Version) => {
    if (v.gone) return;
    const t = new Date(v.at).toLocaleTimeString([], { timeStyle: "short" });
    if (
      await bringBack(
        [{ path: v.path, id: v.id }],
        "Bring a version back",
        `${nameOf(v.path)} is as it was at ${t}.`,
      )
    )
      again();
  };
  const menu = (r: Row): MenuEntry[] => {
    if (r.kind === "label")
      return [
        { label: "Bring all back to this label", run: () => void backTo(path(), r.at) },
        {
          label: "Remove the label",
          run: () =>
            void call("localhistory.unlabel", { id: r.label.id }).then(again, (e) =>
              notify({ kind: "error", text: said(e) }),
            ),
        },
      ];
    const v = (r.kind === "version" ? r.v : r.of[0]) as Version;
    const one = r.kind === "version" || !dir();
    return [
      ...(one
        ? [
            {
              label: "Bring this version back",
              disabled: v.gone,
              reason: "The file was deleted here; take the version before",
              run: () => void back(v),
            },
            {
              label: "Compare with the file as it is now",
              run: () => {
                setChosen(r.id);
                setToNow(true);
              },
            },
          ]
        : []),
      ...(v.action
        ? [
            {
              label: `Take back all of “${causeOf(v)}”`,
              run: () => void backBefore(v.action ?? "", causeOf(v)),
            },
          ]
        : []),
      ...(dir()
        ? [
            { label: "Bring the folder back to this time", run: () => void backTo(path(), r.at) },
            ...(one
              ? [{ label: "Local history of the file", run: () => openLocalHistory(v.path) }]
              : []),
          ]
        : []),
    ];
  };
  const forget = async () => {
    const yes = await askConfirm({
      title: `Delete the local history of ${nameOf(path())}?`,
      body: "Its versions cannot be brought back then; the files stay",
      action: "Delete the history",
    });
    if (!yes) return;
    await call("localhistory.forget", { path: path() }).catch((e) =>
      notify({ kind: "error", text: said(e) }),
    );
    again();
  };
  const more = (): MenuEntry[] => [
    ...(dir() ? [{ label: "Restore deleted files…", run: () => void restoreDeleted(path()) }] : []),
    { label: "Export to a file…", run: () => void exportHistory(path()) },
    ...(dir()
      ? [{ label: "Import from a file…", run: () => void importHistory(path(), again) }]
      : []),
    "-",
    { label: "Delete this history…", danger: true, run: () => void forget() },
  ];
  const place = (p: string) => (relative(p)?.path ?? p).split("/").slice(0, -1).join("/");

  return (
    <div class="diff-view">
      <div class="diff-bar">
        <span class="strong truncate" title={path()}>
          {nameOf(path())}
        </span>
        <span class="fg3 num">
          {known() ? `${known()?.versions.length}${known()?.more ? "+" : ""} versions` : ""}
        </span>
        <span class="grow" />
        <button
          type="button"
          class="btn sm"
          disabled={!shown() || shown()?.gone || (current()?.kind === "group" && dir())}
          title="Bring the chosen version of the file back"
          onClick={() => {
            const v = shown();
            if (v) void back(v);
          }}
        >
          Bring back
        </button>
        <button type="button" class="btn sm" onClick={() => putLabel(path(), again)}>
          Label…
        </button>
        <div class="segmented">
          <button
            type="button"
            class="btn sm"
            classList={{ on: !toNow() }}
            aria-pressed={!toNow()}
            title="What this version changed"
            onClick={() => setToNow(false)}
          >
            This change
          </button>
          <button
            type="button"
            class="btn sm"
            classList={{ on: toNow() }}
            aria-pressed={toNow()}
            title="Everything that is different in the file since then"
            onClick={() => setToNow(true)}
          >
            Since then
          </button>
        </div>
        <DiffLayout />
        <button
          type="button"
          class="icon-btn"
          aria-label="More"
          title="More"
          onClick={(e) => {
            const r = e.currentTarget.getBoundingClientRect();
            openContextMenu(r.left, r.bottom + 4, more());
          }}
        >
          <Icon name="more" size={14} />
        </button>
      </div>
      <Show
        when={rows().length}
        fallback={
          <div class="view-empty">
            {read.error
              ? said(read.error)
              : known()
                ? "Nothing is kept yet. Each change is, from now on."
                : "Reading the versions…"}
          </div>
        }
      >
        <div class="hist-main">
          <div class="hist-side" style={{ "flex-basis": `${width()}px` }}>
            <VirtualList
              items={rows()}
              rowHeight={ROW}
              role="listbox"
              label="Versions"
              class="hist-list"
              activeId={at() >= 0 ? `${props.view.id}-${at()}` : undefined}
              ref={(el) => {
                list = el;
                el.addEventListener(
                  "scroll",
                  () => {
                    if (!known()?.more || read.loading) return;
                    if (el.scrollTop + el.clientHeight > el.scrollHeight - 20 * ROW)
                      setLimit(Math.min(5000, limit() + PAGE * 2));
                  },
                  { passive: true },
                );
              }}
              onKeyDown={(e) => {
                const r = current();
                const page = Math.max(1, Math.floor((list?.clientHeight ?? 400) / ROW) - 1);
                const to: Record<string, number> = {
                  ArrowDown: at() + 1,
                  ArrowUp: at() - 1,
                  PageDown: at() + page,
                  PageUp: at() - page,
                  Home: 0,
                  End: rows().length - 1,
                };
                const i = to[e.key];
                if (i !== undefined) move(i);
                else if (r?.kind === "group" && (e.key === "ArrowRight" || e.key === "ArrowLeft"))
                  toggle(r.id, e.key === "ArrowRight");
                else return;
                e.preventDefault();
              }}
            >
              {(r, i) => (
                <button
                  type="button"
                  role="option"
                  id={`${props.view.id}-${i}`}
                  tabIndex={-1}
                  aria-selected={r.id === chosen()}
                  class="row tree-row hist-row"
                  classList={{
                    on: r.id === chosen(),
                    inside: r.kind === "version" && !!r.inside,
                  }}
                  title={r.kind === "version" ? `${r.v.path}\n${time(r.at)}` : time(r.at)}
                  onClick={() => {
                    if (r.kind === "group" && chosen() === r.id) toggle(r.id);
                    setChosen(r.id);
                    list?.focus();
                  }}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    setChosen(r.id);
                    openContextMenu(e.clientX, e.clientY, menu(r));
                  }}
                >
                  <RowText r={r} dir={dir()} place={place} toggle={() => toggle(r.id)} />
                </button>
              )}
            </VirtualList>
          </div>
          <Grip
            label="Width of the versions"
            size={width()}
            min={200}
            max={700}
            grows="right"
            set={setWidth}
          />
          <div class="hist-diff">
            <Show when={sides.error}>
              <div class="view-empty">{said(sides.error)}</div>
            </Show>
            <div
              class="diff-host cm-host"
              classList={{ gone: !!sides.error || !shown() }}
              ref={(el) => {
                host = el;
              }}
            />
          </div>
        </div>
      </Show>
    </div>
  );
}

function RowText(props: {
  r: Row;
  dir: boolean;
  place: (p: string) => string;
  toggle: () => void;
}) {
  const when = () => (
    <span class="num" title={time(props.r.at)}>
      {ago(new Date(props.r.at).toISOString())}
    </span>
  );
  const r = props.r;
  if (r.kind === "label")
    return (
      <>
        <span class="hist-top">
          <Icon name="bookmark" size={14} />
          <span class="grow truncate strong">{r.label.name}</span>
        </span>
        <span class="hist-by meta">
          <span class="grow">Label</span>
          {when()}
        </span>
      </>
    );
  if (r.kind === "group") {
    const count = new Set(r.of.map((v) => v.path)).size;
    const first = r.of[0] as Version;
    return (
      <>
        <span class="hist-top">
          {/* biome-ignore lint/a11y/noStaticElementInteractions: the arrow keys do the same */}
          {/* biome-ignore lint/a11y/useKeyWithClickEvents: the arrow keys do the same */}
          <span
            class="hist-twist"
            onClick={(e) => {
              e.stopPropagation();
              props.toggle();
            }}
          >
            <Icon name="chevron" size={12} class={r.open ? "" : "turn-right"} />
          </span>
          <span class="grow truncate">{causeOf(first)}</span>
        </span>
        <span class="hist-by meta">
          <span class="grow">{props.dir ? `${count} files` : `${r.of.length} times`}</span>
          {when()}
        </span>
      </>
    );
  }
  const v = r.v;
  return (
    <>
      <span class="hist-top">
        <Show when={props.dir}>
          <FileIcon kind={fileKind(v.path)} />
        </Show>
        <span class="grow truncate">{props.dir ? nameOf(v.path) : causeOf(v)}</span>
      </span>
      <span class="hist-by meta">
        <span class="grow truncate">
          {props.dir
            ? [causeOf(v), props.place(v.path)].filter(Boolean).join(", ")
            : v.gone
              ? ""
              : sizeOf(v.size)}
        </span>
        {when()}
      </span>
    </>
  );
}

const sizeOf = (n: number) => (n < 1024 ? `${n} bytes` : `${Math.round(n / 1024)} KB`);
