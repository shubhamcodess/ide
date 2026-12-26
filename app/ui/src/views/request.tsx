/**
 * The window for HTTP requests: what is saved and was sent at the left, the
 * request in the middle, the answer at the right.
 */
import { createEffect, createSignal, on, onMount, Show } from "solid-js";
import {
  atHome,
  changed,
  chooseEnv,
  chooseTarget,
  copyCurl,
  copyHttp,
  current,
  type Env,
  edit,
  envNow,
  envOpen,
  giveUp,
  lists,
  newRequest,
  placeNow,
  refreshRequests,
  removeEnv,
  save,
  saveEnv,
  send,
  setAddress,
  setEnvOpen,
  targets,
} from "../core/http";
import { fromCurl, KEPT } from "../core/httpText";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { configs, message, refreshRuns } from "../core/running";
import type { Var } from "../editor/envText";
import { goTo } from "../editor/goto";
import { Grip, remembered } from "../kit/Grip";
import { Icon } from "../kit/icons";
import { Combo, Select } from "../kit/Select";
import { EnvEditor } from "./envEditor";
import { RequestAnswer } from "./requestAnswer";
import { groupsOf, RequestList } from "./requestList";
import { RequestParts } from "./requestParts";

const METHODS = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
const [listOn, setListOn] = remembered("requests.list.on", true);
const [listWide, setListWide] = remembered("requests.list", 230);
const [askWide, setAskWide] = remembered("requests.ask", 400);

/** A named set of variables: `{{host}}` in a request is filled in from it. */
function EnvForm(props: { env: Env }) {
  const [name, setName] = createSignal(props.env.name);
  const [vars, setVars] = createSignal<Var[]>(
    props.env.vars.map((v) => ({
      name: v.name,
      value: v.value === KEPT ? "" : v.value,
      secret: v.secret,
      kept: v.value === KEPT ? "yes" : "",
    })),
  );
  const done = async () => {
    const ok = await saveEnv({
      ...props.env,
      name: name(),
      vars: vars().map((v) => ({
        name: v.name,
        secret: v.secret,
        value: v.secret && v.kept && !v.value ? KEPT : v.value,
      })),
    });
    if (ok) setEnvOpen(null);
  };
  return (
    <div class="req-env">
      <label class="req-row">
        <span class="meta">Name</span>
        <input
          class="input grow"
          value={name()}
          placeholder="Local, Test, Production"
          ref={(el) => !props.env.id && queueMicrotask(() => el.focus())}
          onInput={(e) => setName(e.currentTarget.value)}
        />
      </label>
      <EnvEditor
        vars={vars()}
        root={placeNow()}
        files={[]}
        secrets={true}
        set={setVars}
        change={(at, change) => setVars(vars().map((v, i) => (i === at ? { ...v, ...change } : v)))}
      />
      <p class="meta">Write {"{{NAME}}"} in an address, a header or a body to use one.</p>
      <div class="req-tools">
        <button type="button" class="btn primary" disabled={!name().trim()} onClick={done}>
          Save environment
        </button>
        <button type="button" class="btn" onClick={() => setEnvOpen(null)}>
          Cancel
        </button>
        <span class="grow" />
        <Show when={props.env.id}>
          <button
            type="button"
            class="btn ghost"
            onClick={() => {
              void removeEnv(props.env.id);
              setEnvOpen(null);
            }}
          >
            Remove
          </button>
        </Show>
      </div>
    </div>
  );
}

export function RequestView() {
  const [naming, setNaming] = createSignal<{ name: string; group: string } | null>(null);
  createEffect(
    on(placeNow, () => {
      setNaming(null);
      void Promise.all([refreshRuns().catch(() => undefined), refreshRequests()])
        .then(() => !current() && newRequest())
        .catch((e) => notify({ kind: "error", text: message(e) }));
    }),
  );
  // Another request is open: its name is not asked for any more.
  createEffect(
    on(
      () => current()?.key,
      () => setNaming(null),
      { defer: true },
    ),
  );

  const ask = () => {
    const d = current();
    if (!d) return;
    const last = d.req.url
      .replace(/[?#].*$/, "")
      .split("/")
      .filter((p) => p && !p.startsWith("{"))
      .pop();
    setNaming({ name: d.req.name || last || "", group: d.req.group });
  };
  const keep = () => {
    const d = current();
    if (d?.req.id) void save();
    else ask();
  };
  const keepAs = async () => {
    const n = naming();
    if (n?.name.trim() && (await save(n))) setNaming(null);
  };
  let root!: HTMLDivElement;
  onMount(() => {
    // Before the keys of the program, which would save the file that is open.
    root.addEventListener(
      "keydown",
      (e) => {
        if (!(e.metaKey || e.ctrlKey)) return;
        if (e.key === "Enter") void send();
        else if (e.key.toLowerCase() === "s" && !e.shiftKey) keep();
        else return;
        e.preventDefault();
        e.stopPropagation();
      },
      true,
    );
  });

  const apps = () => {
    const live = targets().map((t) => ({ value: t.run, label: t.name, meta: `:${t.port}` }));
    const mine = current()?.req.run;
    const name = configs().find((c) => c.run === mine)?.name ?? mine ?? "";
    return [
      ...live,
      ...(mine && !live.some((l) => l.value === mine)
        ? [{ value: mine, label: name, meta: "not running" }]
        : []),
      { value: "", label: "Any address" },
    ];
  };
  /** The one of the file the open request is from. */
  const ofFile = () => current()?.file?.env?.name;
  const environments = () => [
    { value: "", label: ofFile() ?? "No environment", meta: ofFile() ? "of the file" : undefined },
    ...lists.envs.map((e) => ({ value: e.id, label: e.name })),
    ...(envNow() ? [{ value: "+edit", label: `Change ${envNow()?.name}…` }] : []),
    { value: "+new", label: "New environment…" },
  ];
  const paste = (e: ClipboardEvent) => {
    const r = fromCurl(e.clipboardData?.getData("text") ?? "");
    if (!r) return;
    e.preventDefault();
    newRequest(atHome(r));
  };
  const options = (el: HTMLElement) => {
    const d = current();
    if (!d) return;
    const r = el.getBoundingClientRect();
    openContextMenu(
      r.left,
      r.bottom + 3,
      [
        { label: "Save as another…", run: ask },
        { label: "Copy as curl", run: () => copyCurl(d.req, d.file) },
        { label: "Copy for a .http file", run: () => copyHttp(d.req) },
        "-",
        {
          label: "Follow to where an answer points",
          checked: d.req.follow,
          run: () =>
            edit((q) => {
              q.follow = !q.follow;
            }),
        },
      ],
      { back: el },
    );
  };
  return (
    // A click on a button gives no focus on a Mac: the window takes it, so its keys go on working.
    <div class="tests-view req-view" ref={root} tabIndex={-1}>
      <Show when={current()}>
        {(d) => (
          <>
            <div class="hier-head req-line">
              <button
                type="button"
                class="icon-btn"
                classList={{ on: listOn() }}
                aria-pressed={listOn()}
                title={listOn() ? "Hide the list" : "Show the list"}
                aria-label="List of requests"
                onClick={() => setListOn(!listOn())}
              >
                <Icon name="panelLeft" size={14} />
              </button>
              <Select
                label="Method"
                class="req-method"
                value={d().req.method}
                options={[
                  ...METHODS,
                  ...(METHODS.includes(d().req.method) ? [] : [d().req.method]),
                ].map((m) => ({ value: m, label: m }))}
                onChange={(v) =>
                  edit((r) => {
                    r.method = v;
                  })
                }
              />
              <Select
                label="Application"
                class="req-app"
                value={d().req.run}
                options={apps()}
                onChange={chooseTarget}
              />
              <input
                class="input mono grow req-url"
                aria-label="Address"
                placeholder={d().req.run ? "/path?name=value" : "https://… or paste a curl command"}
                spellcheck={false}
                value={d().req.url}
                onInput={(e) => setAddress(e.currentTarget.value)}
                onPaste={paste}
                onKeyDown={(e) => {
                  if (e.key === "Enter" && !e.metaKey && !e.ctrlKey) void send();
                }}
              />
              <Select
                label="Environment"
                class="req-envs"
                value={envNow()?.id ?? ""}
                options={environments()}
                onChange={(v) => {
                  if (v === "+new") setEnvOpen({ id: "", name: "", place: "", vars: [] });
                  else if (v === "+edit") setEnvOpen(envNow() ?? null);
                  else chooseEnv(v);
                }}
              />
              <button
                type="button"
                class="btn"
                disabled={!!d().req.id && !changed(d())}
                onClick={keep}
              >
                Save
              </button>
              <Show
                when={!d().since}
                fallback={
                  <button type="button" class="btn req-send" onClick={giveUp}>
                    Stop
                  </button>
                }
              >
                <button type="button" class="btn primary req-send" onClick={() => void send()}>
                  Send
                </button>
              </Show>
              <button
                type="button"
                class="icon-btn"
                title="More for this request"
                aria-label="More for this request"
                onClick={(e) => options(e.currentTarget)}
              >
                <Icon name="more" size={14} />
              </button>
            </div>
            <Show when={naming()}>
              {(n) => (
                <form
                  class="hier-head req-naming"
                  onSubmit={(e) => {
                    e.preventDefault();
                    void keepAs();
                  }}
                  onKeyDown={(e) => {
                    if (e.key !== "Escape") return;
                    e.stopPropagation();
                    setNaming(null);
                  }}
                >
                  <span class="meta">Save as</span>
                  <input
                    class="input"
                    aria-label="Name"
                    placeholder="Name"
                    value={n().name}
                    ref={(el) => queueMicrotask(() => el.select())}
                    onInput={(e) => setNaming({ ...n(), name: e.currentTarget.value })}
                  />
                  <span class="meta">in the group</span>
                  <Combo
                    label="Group"
                    place="None"
                    value={n().group}
                    onInput={(group) => setNaming({ ...n(), group })}
                    options={() => groupsOf(lists.kept).map((g) => ({ value: g, label: g }))}
                  />
                  <button type="submit" class="btn" disabled={!n().name.trim()}>
                    Save it
                  </button>
                  <button type="button" class="btn ghost" onClick={() => setNaming(null)}>
                    Cancel
                  </button>
                </form>
              )}
            </Show>
            <Show when={d().file}>
              {(f) => (
                <div class="hier-head req-from">
                  <span class="meta">From</span>
                  <button
                    type="button"
                    class="link truncate"
                    title={`${f().path}, line ${f().line}`}
                    onClick={() => goTo(f().root, f().path, f().line)}
                  >
                    {f().title}
                  </button>
                  <span class="meta truncate grow">
                    {f().path.replace(/^.*\//, "")}; what you change here stays out of the file
                  </span>
                </div>
              )}
            </Show>
            <div class="req-main">
              <Show when={listOn()}>
                <div class="req-side" style={{ "--wide": `${listWide()}px` }}>
                  <RequestList save={ask} />
                </div>
                <Grip
                  label="Width of the list"
                  size={listWide()}
                  min={150}
                  max={460}
                  grows="right"
                  set={setListWide}
                />
              </Show>
              <Show
                when={envOpen()}
                keyed
                fallback={
                  <>
                    <div class="req-ask" style={{ "--wide": `${askWide()}px` }}>
                      {/* Another request has a body with an undo of its own. */}
                      <Show when={d().key} keyed>
                        <RequestParts d={d()} />
                      </Show>
                    </div>
                    <Grip
                      label="Width of the request"
                      size={askWide()}
                      min={240}
                      max={1100}
                      grows="right"
                      set={setAskWide}
                    />
                    <RequestAnswer d={d()} />
                  </>
                }
              >
                {(e) => <EnvForm env={e} />}
              </Show>
            </div>
          </>
        )}
      </Show>
    </div>
  );
}
