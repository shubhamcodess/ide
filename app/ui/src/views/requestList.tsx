/** At the left: requests that are kept, in their groups, and what was sent before. */

import { createMemo, createSignal, For, Show } from "solid-js";
import { ago } from "../core/estate";
import {
  changed,
  copyCurl,
  current,
  type Draft,
  dropDraft,
  duplicate,
  forget,
  isOpen,
  lists,
  newRequest,
  openDraft,
  openKept,
  openSent,
  rearrange,
  remove,
  type Sent,
  targets,
  unsaved,
} from "../core/http";
import type { Req } from "../core/httpText";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { openPicker } from "../core/palette";
import { has } from "../core/wild";
import { Icon } from "../kit/icons";

/** One line of text, asked for. */
function askName(title: string, initial: string, run: (v: string) => void) {
  openPicker({
    title,
    placeholder: "Name",
    initial,
    asTyped: true,
    items: (q) => {
      const v = q.trim();
      return [
        { id: "go", label: v ? `Use “${v}”` : "Type a name", disabled: !v, run: () => run(v) },
      ];
    },
  });
}
export const groupsOf = (list: Req[]) =>
  [...new Set(list.map((r) => r.group).filter(Boolean))].sort((a, b) => a.localeCompare(b));

/** The address without its server, as one looks for it. */
const short = (r: Req) => r.url.replace(/^\w+:\/\/[^/?#]*(?=[/?#])/, "") || r.url;
const FOLDED = "requests.folded";
const [folded, setFolded] = createSignal<string[]>(
  JSON.parse(localStorage.getItem(FOLDED) ?? "[]") as string[],
);
const fold = (name: string) => {
  const now = folded().includes(name) ? folded().filter((f) => f !== name) : [...folded(), name];
  setFolded(now);
  localStorage.setItem(FOLDED, JSON.stringify(now));
};

export function RequestList(props: { save: () => void }) {
  const [find, setFind] = createSignal("");
  const any = (...t: string[]) => {
    const all = t.join(" ").toLowerCase();
    return find()
      .toLowerCase()
      .split(/\s+/)
      .every((w) => has(all, w));
  };
  const kept = createMemo(() => lists.kept.filter((r) => any(r.name, r.group, r.method, r.url)));
  const sent = createMemo(() =>
    lists.sent.filter((s) => any(s.request.method, s.to, s.request.url)),
  );
  const of = (group: string) => kept().filter((r) => r.group === group);

  const menu = (e: MouseEvent, items: MenuEntry[]) => {
    e.preventDefault();
    openContextMenu(e.clientX, e.clientY, items);
  };
  const keptMenu = (r: Req): MenuEntry[] => [
    {
      label: "Rename…",
      run: () => askName("Rename", r.name, (name) => void rearrange([r], { name })),
    },
    {
      label: "Move to a group",
      items: [
        ...groupsOf(lists.kept).map((g) => ({
          label: g,
          checked: g === r.group,
          run: () => void rearrange([r], { group: g }),
        })),
        ...(r.group ? [{ label: "No group", run: () => void rearrange([r], { group: "" }) }] : []),
        "-",
        {
          label: "New group…",
          run: () => askName("New group", "", (group) => void rearrange([r], { group })),
        },
      ],
    },
    { label: "Duplicate", run: () => void duplicate(r) },
    { label: "Copy as curl", run: () => copyCurl(r) },
    "-",
    { label: "Remove", danger: true, run: () => void remove([r]) },
  ];
  const groupMenu = (g: string): MenuEntry[] => {
    const all = () => lists.kept.filter((r) => r.group === g);
    return [
      {
        label: "Rename the group…",
        run: () => askName("Rename the group", g, (group) => void rearrange(all(), { group })),
      },
      { label: "Take the group apart", run: () => void rearrange(all(), { group: "" }) },
      "-",
      {
        label: `Remove the group and its ${all().length}`,
        danger: true,
        run: () => void remove(all()),
      },
    ];
  };
  const sentMenu = (s: Sent): MenuEntry[] => [
    {
      label: "Save…",
      run: () => {
        openSent(s);
        props.save();
      },
    },
    { label: "Copy as curl", run: () => copyCurl(s.request) },
    "-",
    { label: "Take off the list", run: () => void forget(s.id) },
    { label: "Clear what was sent", danger: true, run: () => void forget() },
  ];

  const Kept = (p: { r: Req }) => {
    const on = () => isOpen(`r:${p.r.id}`);
    return (
      <button
        type="button"
        class="row req-item"
        classList={{ on: on(), inside: !!p.r.group }}
        title={`${p.r.name}\n${p.r.method} ${p.r.url}`}
        onClick={() => openKept(p.r)}
        onContextMenu={(e) => menu(e, keptMenu(p.r))}
      >
        <span class="mono req-verb">{p.r.method}</span>
        <span class="truncate grow">{p.r.name}</span>
        <Show when={on() && current() && changed(current() as Draft)}>
          <span class="meta">changed</span>
        </Show>
      </button>
    );
  };
  return (
    <div class="req-list">
      <div class="hier-head">
        <input
          class="input grow"
          placeholder="Find a request"
          aria-label="Find a request"
          value={find()}
          onInput={(e) => setFind(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key !== "Escape" || !find()) return;
            e.stopPropagation();
            setFind("");
          }}
        />
        <button
          type="button"
          class="icon-btn"
          title="New request"
          aria-label="New request"
          onClick={() => newRequest()}
        >
          <Icon name="plus" size={14} />
        </button>
        <button
          type="button"
          class="icon-btn"
          title="Requests from an OpenAPI description"
          aria-label="Requests from an OpenAPI description"
          onClick={(e) => {
            const el = e.currentTarget;
            const r = el.getBoundingClientRect();
            const from = () => import("../core/openapi");
            openContextMenu(
              r.left,
              r.bottom + 3,
              [
                { label: "From a file…", run: () => void from().then((m) => m.fromFile()) },
                ...targets().map((t) => ({
                  label: `From ${t.name}, which runs`,
                  run: () => void from().then((m) => m.fromApp(t.run)),
                })),
              ],
              { back: el },
            );
          }}
        >
          <Icon name="inject" size={14} />
        </button>
      </div>
      <div class="req-rows">
        <Show when={unsaved().length}>
          <div class="req-head meta">Not saved</div>
          <For each={unsaved()}>
            {(d) => (
              <button
                type="button"
                class="row req-item"
                classList={{ on: isOpen(d.key) }}
                title={`${d.req.method} ${d.req.url}`}
                onClick={() => openDraft(d.key)}
                onContextMenu={(e) =>
                  menu(e, [
                    {
                      label: "Save…",
                      run: () => {
                        openDraft(d.key);
                        props.save();
                      },
                    },
                    { label: "Copy as curl", run: () => copyCurl(d.req) },
                    "-",
                    { label: "Discard", danger: true, run: () => dropDraft(d.key) },
                  ])
                }
              >
                <span class="mono req-verb">{d.req.method}</span>
                <span class="truncate mono grow">{short(d.req)}</span>
              </button>
            )}
          </For>
        </Show>
        <div class="req-head meta">Saved</div>
        <Show when={!lists.kept.length}>
          <div class="req-none">Save a request to find it here again, in a group if you like.</div>
        </Show>
        <For each={groupsOf(kept())}>
          {(g) => (
            <>
              <button
                type="button"
                class="row req-item req-group"
                aria-expanded={!folded().includes(g)}
                onClick={() => fold(g)}
                onContextMenu={(e) => menu(e, groupMenu(g))}
              >
                <span class="req-turn" classList={{ shut: folded().includes(g) && !find() }}>
                  <Icon name="chevron" size={12} />
                </span>
                <span class="truncate grow">{g}</span>
                <span class="meta">{of(g).length}</span>
              </button>
              <Show when={!folded().includes(g) || find()}>
                <For each={of(g)}>{(r) => <Kept r={r} />}</For>
              </Show>
            </>
          )}
        </For>
        <For each={of("")}>{(r) => <Kept r={r} />}</For>
        <Show when={sent().length}>
          <div class="req-head meta">Sent before</div>
          <For each={sent()}>
            {(s) => (
              <button
                type="button"
                class="row req-item"
                classList={{ on: isOpen(`s:${s.id}`) }}
                title={`${s.request.method} ${s.to}\n${ago(s.at_ms)}${s.status ? `, ${s.status} in ${s.ms} ms` : ", no answer"}`}
                onClick={() => openSent(s)}
                onContextMenu={(e) => menu(e, sentMenu(s))}
              >
                <span class="mono req-verb">{s.request.method}</span>
                <span class="truncate mono grow">{short(s.request)}</span>
                <span class="meta" classList={{ "req-bad": !s.status || s.status >= 400 }}>
                  {s.status ?? "none"}
                </span>
              </button>
            )}
          </For>
        </Show>
      </div>
    </div>
  );
}
