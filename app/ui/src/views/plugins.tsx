/** Plugins in one place: added after one saw all in them, switched whole or by part, removed whole. */

import { createMemo, createSignal, For, type JSX, onMount, Show } from "solid-js";
import { accounts, loadAccounts, nameOf, openPage } from "../core/agents";
import { askConfirm } from "../core/confirm";
import { whenOf } from "../core/hooks";
import type { Server } from "../core/mcp";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { openWeb } from "../core/os";
import { lastPart, tidy } from "../core/places";
import {
  check,
  counts,
  drop,
  fetchOf,
  found,
  holds,
  isOn,
  look,
  only,
  type Plugin,
  plugins,
  readFound,
  readLists,
  refresh,
  saidOf,
  setPlugin,
  take,
  trouble,
  watchPlugins,
} from "../core/plugins";
import { locked } from "../core/prefs";
import { call } from "../core/rpc";
import { setOn as setSkill, skills, watchSkills } from "../core/skills";
import { has } from "../core/wild";
import { VendorMark } from "../kit/agentMarks";
import { Grip, remembered } from "../kit/Grip";
import { Icon } from "../kit/icons";
import { Rows } from "../kit/Rows";
import { OnOff } from "./agentParts";
import { Bring } from "./bring";
import { PluginAsks } from "./pluginAsks";
import { FileChange, PluginChanges } from "./pluginChanges";
import { PluginLists } from "./pluginLists";
import { PluginMake } from "./pluginMake";
import { SkillFiles } from "./skillFiles";
import { Thing, ThingGroup, Things } from "./things";
import { inWords, kindName, Whom } from "./whom";
import "./agents.css";
import "./kafka.css";
import "./toolsPage.css";
import "./mcp.css";
import "./skills.css";
import "./plugins.css";

const [width, setWidth] = remembered("plugins.detail", 520);
/** The one that is shown, by its folder. */
const [shown, setShown] = createSignal("");
const keyOf = (p: Plugin) => p.dir ?? p.name;

async function quietly(work: Promise<unknown>): Promise<boolean> {
  try {
    await work;
    await refresh();
    return true;
  } catch (e) {
    notify({ kind: "error", text: saidOf(e) });
    return false;
  }
}
async function remove(p: Plugin) {
  const yes = await askConfirm({
    title: `Remove ${p.title}?`,
    body: "Its skills, hooks, instructions and MCP servers go with it, and what its programs kept. Copies you made stay.",
    action: "Remove",
  });
  if (yes) await quietly(drop(p.name));
}

export function Plugins() {
  const [bring, setBring] = createSignal(false);
  const [making, setMaking] = createSignal(false);
  const [words, setWords] = createSignal("");
  const [seeking, setSeeking] = createSignal(false);
  const [brought, setBrought] = createSignal<{ from: string; list: Plugin[] } | null>(null);
  /** Those of a list, or updates, that are looked at, with where they came from. */
  const [looked, setLooked] = createSignal<{ from: string; id: string; p: Plugin }[]>([]);
  onMount(() => {
    watchPlugins();
    watchSkills();
    if (!accounts()) void loadAccounts().catch(() => undefined);
    void readLists().catch(() => undefined);
    void readFound().catch(() => undefined);
  });
  const installed = () => found().flatMap((f) => f.plugins);
  const isNew = (p: Plugin) =>
    [...(brought()?.list ?? []), ...looked().map((l) => l.p), ...installed()].some(
      (b) => b.dir && b.dir === p.dir,
    );
  const one = createMemo(() =>
    [
      ...(plugins() ?? []),
      ...(brought()?.list ?? []),
      ...looked().map((l) => l.p),
      ...installed(),
    ].find((p) => keyOf(p) === shown()),
  );
  const cameFrom = (p: Plugin) => looked().find((l) => l.p.dir === p.dir)?.from;
  const lookAt = (from: string, id: string, p: Plugin) => {
    setLooked([...looked().filter((l) => l.id !== id && l.p.dir !== p.dir), { from, id, p }]);
    setShown(keyOf(p));
  };
  const updates = () =>
    looked().filter((l) => l.p.had === false && l.id.startsWith("update ")) ?? [];
  /** Looks where each came from; gives how many are another there. */
  const seek = async (which: Plugin[]) => {
    setSeeking(true);
    const failed: string[] = [];
    let news = 0;
    for (const p of which) {
      try {
        const r = await check(p.name);
        if (r.plugin.had) continue;
        news += 1;
        const id = `update ${p.name}`;
        setLooked([...looked().filter((l) => l.id !== id), { from: r.source, id, p: r.plugin }]);
        if (which.length === 1) setShown(keyOf(r.plugin));
      } catch (e) {
        failed.push(`${p.title}: ${saidOf(e)}`);
      }
    }
    setSeeking(false);
    if (failed.length) notify({ kind: "error", text: failed.join("\n") });
    else if (!news)
      notify({
        kind: "success",
        text: which.length === 1 ? `${which[0]?.title} is up to date.` : "All are up to date.",
      });
  };
  const fits = (p: Plugin) =>
    words()
      .toLowerCase()
      .split(/\s+/)
      .every((w) => has(`${p.name} ${p.title} ${p.about ?? ""} ${holds(p)}`.toLowerCase(), w));
  const add = async (p: Plugin) => {
    const from = cameFrom(p) ?? (brought()?.list.includes(p) ? brought()?.from : "") ?? "";
    try {
      const r = await take(p, from);
      await refresh();
      setLooked(looked().filter((l) => l.p.dir !== p.dir));
      const b = brought();
      if (b?.list.some((x) => x.dir === p.dir)) {
        const left = b.list.filter((x) => x.dir !== p.dir);
        setBrought(left.length ? { from: b.from, list: left } : null);
        if (!left.length) setBring(false);
      }
      void readLists().catch(() => undefined);
      void readFound().catch(() => undefined);
      const now = plugins()?.find((x) => x.name === r.name);
      setShown(now ? keyOf(now) : "");
      if (r.missed.length)
        notify({
          kind: "info",
          text: `Added, but for: ${r.missed.map((m) => `${m.what} (${m.why})`).join("; ")}`,
        });
    } catch (e) {
      notify({ kind: "error", text: saidOf(e) });
    }
  };
  const menu = (p: Plugin): MenuEntry[] => [
    {
      label: "Look for an update",
      icon: "sync",
      disabled: seeking() || (!p.source && !p.list),
      run: () => void seek([p]),
    },
    {
      label: "Remove…",
      danger: true,
      run: () => void remove(p),
    },
  ];
  const row = (p: () => Plugin) => (
    <Thing
      name={p().title}
      kind={p().version}
      sign={<Icon name="plugin" size={14} />}
      says={
        <Show
          when={p().problem}
          fallback={
            <Show when={!isNew(p()) && p().needs?.length} fallback={holds(p()) || p().about}>
              <span class="mcp-word s-warn">Waits for: {p().needs?.join(", ")}</span>
            </Show>
          }
        >
          {(w) => <span class="mcp-word bad">Does not count: {w()}</span>}
        </Show>
      }
      hint={[p().problem, p().about, p().source && tidy(p().source ?? "")]
        .filter(Boolean)
        .join("\n")}
      dim={!isNew(p()) && (!p().on || !counts())}
      chosen={shown() === keyOf(p())}
      open={() => setShown(shown() === keyOf(p()) ? "" : keyOf(p()))}
      remove={isNew(p()) ? undefined : () => void remove(p())}
      menu={
        isNew(p())
          ? undefined
          : (x, y, by) => openContextMenu(x, y, menu(p()), by ? { back: by } : undefined)
      }
    >
      <Show
        when={isNew(p())}
        fallback={
          <>
            <Show when={inWords(p().for)}>
              {(w) => (
                <span class="meta truncate skills-for" title={w()}>
                  {w()}
                </span>
              )}
            </Show>
            <OnOff
              label={`${p().title} counts`}
              on={!!p().on && !p().problem}
              off={!counts() || !!p().problem}
              set={(on) => void quietly(setPlugin(p().name, { on }))}
            />
          </>
        }
      >
        <button
          type="button"
          class="btn sm"
          aria-label={`Look at ${p().title}`}
          onClick={() => setShown(keyOf(p()))}
        >
          {p().had ? "You have it" : p().had === false ? "Look at the update…" : "Look…"}
        </button>
      </Show>
    </Thing>
  );
  return (
    <div class="mcp">
      <div class="mcp-in">
        <div class="mcp-list scroll">
          <div class="things-page">
            <Show when={trouble()}>
              <p class="view-empty s-danger">{trouble()}</p>
            </Show>
            <Show when={!counts()}>
              <p class="view-empty">Plugins are switched off in Settings, Agent plugins.</p>
            </Show>
            <div class="skills-search">
              <Icon name="search" size={14} />
              <input
                aria-label="Search the plugins"
                placeholder="Search yours and the lists"
                spellcheck={false}
                value={words()}
                onInput={(e) => setWords(e.currentTarget.value)}
              />
            </div>
            <Show when={making()}>
              <PluginMake close={() => setMaking(false)} />
            </Show>
            <Show when={bring()}>
              <Bring
                label="Add a plugin"
                example="https://github.com/team/plugin"
                look={async (from) => {
                  const list = await look(from);
                  setBrought({ from, list });
                  setShown(list.length === 1 && list[0] ? keyOf(list[0]) : "");
                }}
                close={() => {
                  setBring(false);
                  setBrought(null);
                }}
              />
            </Show>
            <Things label="Plugins">
              <Show when={brought()}>
                {(b) => (
                  <ThingGroup
                    title={`In ${lastPart(b().from) || b().from}`}
                    says="Nothing of it is used before you look at one and add it."
                    count={b().list.length}
                  >
                    <Rows each={b().list} by={keyOf}>
                      {(p) => row(p)}
                    </Rows>
                  </ThingGroup>
                )}
              </Show>
              <Show when={updates().length}>
                <ThingGroup
                  title="Updates"
                  says="The one you have counts until you say yes to the new one."
                  count={updates().length}
                >
                  <Rows each={updates().map((u) => u.p)} by={keyOf}>
                    {(p) => row(p)}
                  </Rows>
                </ThingGroup>
              </Show>
              <ThingGroup
                title="Yours"
                says="Every agent gets what is in them, whichever agent they were made for."
                count={plugins()?.length}
                end={
                  <Show when={plugins()?.length}>
                    <button
                      type="button"
                      class="btn ghost sm"
                      disabled={seeking()}
                      onClick={() => void seek((plugins() ?? []).filter((p) => p.source))}
                    >
                      {seeking() ? "Looking…" : "Look for updates"}
                    </button>
                  </Show>
                }
                add={{
                  label: "Add a plugin",
                  menu: true,
                  run: (by) => {
                    const b = by.getBoundingClientRect();
                    openContextMenu(
                      b.left,
                      b.bottom,
                      [
                        {
                          label: "From a folder, archive or address…",
                          icon: "folder",
                          disabled: only(),
                          run: () => {
                            setMaking(false);
                            setBring(true);
                          },
                        },
                        {
                          label: "Make one of yours…",
                          icon: "plus",
                          run: () => {
                            setBring(false);
                            setShown("");
                            setMaking(true);
                          },
                        },
                      ],
                      { back: by },
                    );
                  },
                }}
              >
                <Rows
                  each={(plugins() ?? []).filter(fits)}
                  by={keyOf}
                  fallback={
                    <Show when={plugins()?.length === 0}>
                      <p class="thing-none">
                        None yet. A plugin brings skills, hooks, instructions and MCP servers in one
                        go. Those made for Claude Code, Copilot or Codex work here for all.
                      </p>
                    </Show>
                  }
                >
                  {(p) => row(p)}
                </Rows>
              </ThingGroup>
              <For each={found()}>
                {(f) => (
                  <Show when={f.plugins.some(fits)}>
                    <ThingGroup
                      title={`In ${kindName(f.kind)}`}
                      says="Installed there and used there only. Add one here and the other agents get it too; that one keeps its own."
                      sign={<VendorMark vendor={f.kind} size={14} />}
                      count={f.plugins.length}
                    >
                      <Rows each={f.plugins.filter(fits)} by={keyOf}>
                        {(p) => row(p)}
                      </Rows>
                    </ThingGroup>
                  </Show>
                )}
              </For>
              <PluginLists
                words={words().trim()}
                shown={looked().find((l) => keyOf(l.p) === shown())?.id ?? ""}
                look={async (list, e) => {
                  const p = await fetchOf(list, e.name);
                  if (p) lookAt(list, `${list} ${e.name}`, p);
                }}
              />
            </Things>
          </div>
        </div>
        <Show when={one() && shown()} keyed>
          <Grip
            label="Width of the details"
            size={width()}
            min={300}
            max={900}
            grows="left"
            set={setWidth}
          />
          <Detail
            p={one() as Plugin}
            fresh={isNew(one() as Plugin)}
            from={cameFrom(one() as Plugin) ?? brought()?.from ?? (one() as Plugin).dir ?? ""}
            width={width()}
            add={add}
            menu={menu}
          />
        </Show>
      </div>
    </div>
  );
}

function Part(props: { name: string; says?: string; code?: string; children?: JSX.Element }) {
  return (
    <div class="plugin-part">
      <div>
        <span>{props.name}</span>
        <Show when={props.says}>
          <p class="meta">{props.says}</p>
        </Show>
        <Show when={props.code}>
          <p class="mono selectable">{props.code}</p>
        </Show>
      </div>
      {props.children}
    </div>
  );
}
const lineOf = (s: Server) => s.url || [s.command, ...(s.args ?? [])].join(" ");

function Detail(props: {
  p: Plugin;
  /** It is only looked at. */
  fresh: boolean;
  /** Where it was looked for. */
  from: string;
  width: number;
  add: (p: Plugin) => Promise<void>;
  menu: (p: Plugin) => MenuEntry[];
}) {
  const [busy, setBusy] = createSignal(false);
  // The list may have lost it a moment ago.
  const p = createMemo<Plugin>((was) => props.p ?? was, props.p);
  const whom = () => ({ agents: p().for?.agents ?? [], projects: p().for?.projects ?? [] });
  const off = () => !counts() || !p().on;
  /** A switch of one part; none while it is only looked at. */
  const Switch = (s: { name: string; part: string }) => (
    <Show when={!props.fresh}>
      <OnOff
        label={`${s.name} of ${p().title}`}
        on={isOn(p(), s.part)}
        off={off()}
        set={(on) => void quietly(setPlugin(p().name, { part: s.part, on }))}
      />
    </Show>
  );
  const skillNow = (name: string) =>
    skills()?.find((s) => s.name === name && s.from === "plugin" && s.of === p().name);
  const serverNow = (name: string) =>
    p().servers_now?.find((s) => s.name === name || s.name === `${p().name}-${name}`);
  const first = () =>
    [
      ...(p().changes?.files ?? []).filter((f) => f.how === "changed").map((f) => f.file),
      ...(p().programs ?? []),
      ...(p().skills ?? []).map((s) => `${s.dir.slice((p().dir ?? "").length + 1)}/SKILL.md`),
    ]
      .map((f) => f.replace(/\\/g, "/"))
      .find((f) => p().files?.includes(f)) ??
    p().files?.[0] ??
    "";
  return (
    <aside
      class="activity-detail mcp-detail"
      style={{ "--wide": `${props.width}px` }}
      aria-label={p().title}
    >
      <div class="activity-detail-head">
        <span class="strong truncate grow">
          {p().title}{" "}
          <span class="meta">{[p().version, p().author].filter(Boolean).join(", ")}</span>
        </span>
        <Show
          when={props.fresh}
          fallback={
            <button
              type="button"
              class="icon-btn"
              aria-label="More"
              title="More"
              aria-haspopup="menu"
              onClick={(e) => {
                const b = e.currentTarget.getBoundingClientRect();
                openContextMenu(b.right, b.bottom, props.menu(p()), { back: e.currentTarget });
              }}
            >
              <Icon name="more" size={14} />
            </button>
          }
        >
          <button
            type="button"
            class="btn primary sm"
            disabled={busy() || !!p().had}
            title="A yes to all that is shown here, as it is now"
            onClick={() => {
              setBusy(true);
              void props.add(p()).finally(() => setBusy(false));
            }}
          >
            {p().had ? "You have it" : p().had === false ? "Replace yours" : "Add it"}
          </button>
        </Show>
      </div>
      <Show when={p().problem}>
        <p class="s-danger">
          Nothing of it counts: {p().problem}. Remove it, or add it again from where it came.
        </p>
      </Show>
      <Show when={props.fresh}>
        <PluginChanges p={p()} />
      </Show>
      <p>{p().about}</p>
      <Show when={!props.fresh && p().itself?.length}>
        <p class="meta">
          {p().itself?.map(nameOf).join(", ")} has it installed by itself and uses its own; the
          others get this one.
        </p>
      </Show>
      <Show when={!props.fresh}>
        <PluginAsks p={p()} />
      </Show>
      <p class="meta selectable">
        {tidy(props.fresh ? props.from : (p().source ?? ""))}
        <Show when={p().homepage}>
          {(h) => (
            <>
              {" "}
              <button type="button" class="link" title={h()} onClick={() => void openWeb(h())}>
                Its page
              </button>
            </>
          )}
        </Show>
      </p>
      <Show when={props.fresh}>
        <p
          class={
            p().programs?.length || p().hooks?.length || p().servers?.length ? "s-warn" : "meta"
          }
        >
          {p().hooks?.length || p().servers?.length
            ? "Its hooks and MCP servers run on this computer as you, without a question each time. Add it only if you trust who made it."
            : p().programs?.length
              ? "It has programs. An agent that runs one still asks as for any command."
              : "It has no programs."}{" "}
          When it changes you are asked again.
        </p>
      </Show>
      <Show when={!props.fresh && !p().problem}>
        <section class="skills-whom" aria-label={`Who gets ${p().title}`}>
          <h4>For</h4>
          <Whom at={whom()} set={(w) => void quietly(setPlugin(p().name, w))} />
        </section>
      </Show>
      <div class="plugin-parts">
        <Show when={p().letters}>
          {(n) => (
            <p class="meta" title="Reckoned at four letters a token">
              An agent is told about {Math.max(10, Math.round(n() / 40) * 10).toLocaleString("en")}{" "}
              tokens of it as a session starts.
            </p>
          )}
        </Show>
        <Show when={p().hooks?.length}>
          <h4>Hooks</h4>
          <For each={p().hooks}>
            {(h) => (
              <Part
                name={whenOf(h.hook.on)}
                says={[h.hook.match].flat().filter(Boolean).join(", ")}
                code={h.hook.run ?? h.hook.url}
              >
                <Switch name={h.hook.name ?? whenOf(h.hook.on)} part={h.id} />
              </Part>
            )}
          </For>
        </Show>
        <Show when={p().servers?.length}>
          <h4>MCP servers</h4>
          <For each={p().servers}>
            {(s) => {
              const now = () => serverNow(s.name);
              const names = () => [...(s.env ?? []), ...(s.headers ?? [])].join(", ");
              return (
                <Part
                  name={now()?.name ?? s.name}
                  says={names() && `It is given ${names()}`}
                  code={lineOf(s)}
                >
                  <Show
                    when={!props.fresh && now()}
                    fallback={!props.fresh && <span class="meta">Not added</span>}
                  >
                    {(n) => (
                      <>
                        <button type="button" class="btn ghost sm" onClick={() => openPage("mcp")}>
                          Open
                        </button>
                        <OnOff
                          label={`${n().name} of ${p().title}`}
                          on={!n().off}
                          off={off()}
                          set={(on) => void quietly(call("mcp.set", { name: n().name, off: !on }))}
                        />
                      </>
                    )}
                  </Show>
                </Part>
              );
            }}
          </For>
        </Show>
        <Show when={p().skills?.length}>
          <h4>Skills</h4>
          <For each={p().skills}>
            {(s) => (
              <Part name={s.name} says={s.about}>
                <Show when={!props.fresh && skillNow(s.name)}>
                  {(n) => (
                    <Show
                      when={n().stands === "on" || n().stands === "off"}
                      fallback={
                        <span class="meta">
                          {n().stands === "behind"
                            ? "Another of this name goes first"
                            : "Not used: Settings, Skills lets none with programs be used"}
                        </span>
                      }
                    >
                      <OnOff
                        label={`${s.name} of ${p().title}`}
                        on={n().stands === "on"}
                        off={off() || locked().includes("ai.skills.off")}
                        set={(on) =>
                          void quietly(
                            setSkill(
                              s.name,
                              on,
                              (skills() ?? []).filter((x) => x.stands === "off").map((x) => x.name),
                            ),
                          )
                        }
                      />
                    </Show>
                  )}
                </Show>
              </Part>
            )}
          </For>
        </Show>
        <Show when={p().texts?.length}>
          <h4>Instructions</h4>
          <For each={p().texts}>
            {(t) => (
              <Part name={t.title} says={t.problem || t.text}>
                <Switch name={t.title} part={`text:${t.id}`} />
              </Part>
            )}
          </For>
        </Show>
        <Show when={p().commands?.length}>
          <h4>Commands, for Claude Code only</h4>
          <For each={p().commands}>
            {(c) => (
              <Part name={`/${p().name}:${c.name}`} says={c.about}>
                <Switch name={c.name} part={`command:${c.name}`} />
              </Part>
            )}
          </For>
        </Show>
        <Show when={p().helpers?.length}>
          <h4>Helpers, for Claude Code only</h4>
          <For each={p().helpers}>
            {(c) => (
              <Part name={c.name} says={c.about}>
                <Switch name={c.name} part={`helper:${c.name}`} />
              </Part>
            )}
          </For>
        </Show>
        <Show when={props.fresh && p().asks?.length}>
          <h4>What it asks for</h4>
          <For each={p().asks}>
            {(a) => (
              <Part
                name={a.title}
                says={[
                  a.about,
                  a.required && "It must have it.",
                  a.secret && "Kept in the keychain.",
                ]
                  .filter(Boolean)
                  .join(" ")}
              />
            )}
          </For>
        </Show>
        <Show when={p().left?.length}>
          <h4>Not used here</h4>
          <For each={p().left}>{(l) => <Part name={l.what ?? "A part of it"} says={l.why} />}</For>
        </Show>
      </div>
      <Show when={p().dir && p().files?.length}>
        <h4>Its files</h4>
        <SkillFiles
          dir={p().dir ?? ""}
          files={p().files ?? []}
          programs={p().programs ?? []}
          sum={p().sum}
          first={first()}
          over={(file) => (
            <Show when={props.fresh && p().changes}>
              <FileChange p={p()} file={file} />
            </Show>
          )}
          read={(file) => call<{ text: string }>("ai.plugins.read", { dir: p().dir, file })}
        />
      </Show>
    </aside>
  );
}
