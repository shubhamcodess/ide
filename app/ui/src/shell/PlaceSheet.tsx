/**
 * The one dialog about folders: a new organisation, a project to add, and the
 * question when a folder holds several organisations.
 */
import {
  createEffect,
  createSignal,
  createUniqueId,
  For,
  type JSX,
  on,
  onCleanup,
  onMount,
  Show,
} from "solid-js";
import { runCommand } from "../core/commands";
import { openFolder } from "../core/layout";
import { inShell, pickFolder } from "../core/os";
import {
  bringFolder,
  type Cloning,
  clone,
  clones,
  dropClone,
  joined,
  type Look,
  look,
  type Org,
  openEach,
  orgHere,
  say,
  sayLook,
  setSheet,
  sheet,
  tidy,
} from "../core/places";
import { call, status } from "../core/rpc";
import { Icon, type IconName } from "../kit/icons";

const close = () => setSheet(null);

/** A way to go on: what it is, and in one sentence what it does. */
export function Way(props: {
  icon: IconName;
  label: string;
  children: JSX.Element;
  onClick: () => void;
  keys?: JSX.Element;
}) {
  return (
    <button type="button" class="way" onClick={props.onClick}>
      <Icon name={props.icon} size={16} />
      <span class="way-text">
        <span class="way-label">{props.label}</span>
        <span class="way-about">{props.children}</span>
      </span>
      {props.keys}
    </button>
  );
}

function Seconds(props: { since: number }) {
  const [now, setNow] = createSignal(Date.now());
  const t = setInterval(() => setNow(Date.now()), 1000);
  onCleanup(() => clearInterval(t));
  return <span class="num">{Math.max(0, Math.round((now() - props.since) / 1000))} s</span>;
}

/** Clones on their way into an organisation, and those that failed with why. */
export function Clones(props: { org: Org }) {
  const mine = () => clones().filter((c) => c.into === props.org.root);
  return (
    <For each={mine()}>
      {(c: Cloning) => (
        <div class="clone-row" role="status">
          <Show
            when={c.failed}
            fallback={
              <>
                <span class="busy-ring" aria-hidden="true" />
                <span class="grow truncate">
                  Cloning <span class="strong">{c.name}</span>
                </span>
                <span class="meta">
                  <Seconds since={c.since} />
                </span>
              </>
            }
          >
            <Icon name="error" size={14} class="s-danger" />
            <span class="grow clone-why">
              <span class="strong">{c.name}</span> was not cloned: {c.failed}
            </span>
            <button type="button" class="btn ghost sm" onClick={() => void clone(props.org, c.url)}>
              Try again
            </button>
            <button type="button" class="btn ghost sm" onClick={() => dropClone(c.id)}>
              Dismiss
            </button>
          </Show>
        </div>
      )}
    </For>
  );
}

/** The three ways a project comes into an organisation; in the dialog and on Home. */
export function AddWays(props: { org: Org; focus?: boolean }) {
  const id = createUniqueId();
  const [url, setUrl] = createSignal("");
  let box!: HTMLInputElement;
  onMount(() => props.focus && box.focus());
  const go = (e: Event) => {
    e.preventDefault();
    if (!url().trim()) return box.focus();
    void clone(props.org, url().trim());
    setUrl("");
    box.focus();
  };
  return (
    <div class="ways">
      <form class="clone-form" onSubmit={go}>
        <label class="way-label" for={id}>
          Clone from Git
        </label>
        <div class="clone-line">
          <input
            id={id}
            class="input mono grow"
            ref={box}
            value={url()}
            placeholder="https://github.com/owner/project, or owner/project"
            spellcheck={false}
            autocomplete="off"
            onInput={(e) => setUrl(e.currentTarget.value)}
          />
          <button type="submit" class="btn primary" disabled={!url().trim()}>
            Clone
          </button>
        </div>
      </form>
      <Clones org={props.org} />
      <Way
        icon="list"
        label="Choose from GitHub"
        onClick={() => {
          close();
          runCommand("ui.open.catalog");
        }}
      >
        Every repository your account can see. Tick several and get them at once.
      </Way>
      <Show when={inShell()}>
        <Way
          icon="folder"
          label="Move in a folder from this computer"
          onClick={() => void bringFolder(props.org).then((ok) => ok && close())}
        >
          The folder moves to {tidy(props.org.root)}. You can move it back.
        </Way>
      </Show>
    </div>
  );
}

function NewOrg(props: { after?: (o: Org) => void }) {
  const [name, setName] = createSignal("");
  const [parent, setParent] = createSignal("");
  const [there, setThere] = createSignal<Look | null>(null);
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  let box!: HTMLInputElement;
  onMount(async () => {
    box.focus();
    // Beside the organisation that is open, else where code usually is.
    const root = orgHere()?.space ? undefined : orgHere()?.root;
    const near = root?.replace(/[\\/][^\\/]+$/, "");
    const usual = await call<{ suggested: string | null }>("folder.home", {}).catch(() => null);
    if (!parent()) setParent(near || usual?.suggested || "");
  });
  const path = () =>
    name().trim() && parent().trim() ? joined(parent().trim(), name().trim()) : "";
  let timer: ReturnType<typeof setTimeout> | undefined;
  createEffect(
    on(path, (p) => {
      clearTimeout(timer);
      setThere(null);
      setError("");
      if (!p) return;
      timer = setTimeout(async () => {
        const l = await look(p).catch(() => null);
        if (path() === p) setThere(l);
      }, 150);
    }),
  );
  onCleanup(() => clearTimeout(timer));
  const exists = () => there() && there()?.kind !== "missing";
  const save = async (e: Event) => {
    e.preventDefault();
    if (!path() || busy()) return;
    setBusy(true);
    try {
      const made = await call<{ path: string; name: string; existed: boolean }>("folder.make", {
        parent: parent().trim(),
        name: name().trim(),
      });
      const org = { name: made.name, root: made.path };
      if (props.after) {
        close();
        props.after(org);
        return;
      }
      openFolder(made.path);
      const l = await look(made.path).catch(() => null);
      if (l?.projects.length) close();
      else setSheet({ kind: "add", org, fresh: !made.existed });
    } catch (x) {
      setError(x instanceof Error ? x.message : String(x));
    } finally {
      setBusy(false);
    }
  };
  return (
    <form onSubmit={save}>
      <h2 class="home-title" id="sheet-title">
        New organisation
      </h2>
      <p class="fg2 sheet-about">
        An ordinary folder on this computer. The projects you put in it are searched, run and
        committed together.
      </p>
      <label class="sheet-row">
        <span class="fg2 signin-label">Name</span>
        <input
          class="input grow"
          ref={box}
          value={name()}
          placeholder="For example Acme"
          spellcheck={false}
          autocomplete="off"
          onInput={(e) => setName(e.currentTarget.value)}
        />
      </label>
      <div class="sheet-row">
        <label class="fg2 signin-label" for="org-place">
          Place
        </label>
        <input
          id="org-place"
          class="input grow"
          value={parent()}
          spellcheck={false}
          autocomplete="off"
          onInput={(e) => setParent(e.currentTarget.value)}
        />
        <Show when={inShell()}>
          <button
            type="button"
            class="btn"
            onClick={() => void pickFolder().then((p) => p && setParent(p))}
          >
            Choose…
          </button>
        </Show>
      </div>
      <p class="sheet-note" classList={{ "s-danger": !!error() }} aria-live="polite">
        <Show when={!error()} fallback={`Not made: ${error()}.`}>
          <Show
            when={path() && status() === "connected"}
            fallback={path() ? "Waiting for the background service…" : "Give it a name."}
          >
            <Show when={exists()} fallback={`Makes ${tidy(path())}`}>
              {tidy(path())} is there already, with {sayLook(there() as Look)}. It opens as it is.
            </Show>
          </Show>
        </Show>
      </p>
      <div class="sheet-foot">
        <button type="button" class="btn ghost" onClick={close}>
          Cancel
        </button>
        <button type="submit" class="btn primary" disabled={!path() || busy()}>
          {exists() ? "Open" : "Create"}
        </button>
      </div>
    </form>
  );
}

function Add(props: { org: Org; fresh?: boolean }) {
  return (
    <>
      <h2 class="home-title" id="sheet-title">
        {props.fresh ? `${props.org.name} is ready` : `Add projects to ${props.org.name}`}
      </h2>
      <p class="fg2 sheet-about">
        {props.fresh ? "Now add its first project." : "Add as many as you like."} A folder you put
        into <span class="mono">{tidy(props.org.root)}</span> yourself shows up too.
      </p>
      <AddWays org={props.org} focus />
      <div class="sheet-foot">
        <button type="button" class="btn ghost" onClick={close}>
          {clones().some((c) => !c.failed) ? "Close, cloning goes on" : "Close"}
        </button>
      </div>
    </>
  );
}

/** A folder of organisations: each on its own, or all as one. */
function Choose(props: { look: Look }) {
  const [off, setOff] = createSignal<string[]>([]);
  const chosen = () => props.look.groups.filter((g) => !off().includes(g.path));
  const flip = (p: string) =>
    setOff(off().includes(p) ? off().filter((x) => x !== p) : [...off(), p]);
  let first!: HTMLButtonElement;
  onMount(() => first.focus());
  return (
    <>
      <h2 class="home-title" id="sheet-title">
        {props.look.name} holds {props.look.groups.length} folders with projects
      </h2>
      <p class="fg2 sheet-about">Open each one as an organisation, or all of them as one?</p>
      <div class="sheet-list">
        <For each={props.look.groups}>
          {(g) => (
            <label class="sheet-tick">
              <input
                type="checkbox"
                checked={!off().includes(g.path)}
                onChange={() => flip(g.path)}
              />
              <span class="grow truncate">{g.name}</span>
              <span class="meta num">{say(g.projects, "project")}</span>
            </label>
          )}
        </For>
      </div>
      <div class="sheet-foot">
        <button type="button" class="btn ghost" onClick={close}>
          Cancel
        </button>
        <button
          type="button"
          class="btn"
          onClick={() => {
            close();
            openFolder(props.look.path);
          }}
        >
          All as one: {props.look.name}
        </button>
        <button
          type="button"
          class="btn primary"
          ref={first}
          disabled={!chosen().length}
          onClick={() => {
            close();
            openEach(chosen().map((g) => g.path));
          }}
        >
          Open {say(chosen().length, "organisation")}
        </button>
      </div>
    </>
  );
}

export function PlaceSheet() {
  return (
    <Show when={sheet()} keyed>
      {(s) => {
        let box!: HTMLDivElement;
        const from = document.activeElement as HTMLElement | null;
        const key = (e: KeyboardEvent) => {
          if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            close();
          } else if (e.key === "Tab") {
            const all = [
              ...box.querySelectorAll<HTMLElement>("button:not(:disabled), input:not(:disabled)"),
            ];
            const edge = e.shiftKey ? all[0] : all[all.length - 1];
            if (document.activeElement !== edge && box.contains(document.activeElement)) return;
            e.preventDefault();
            (e.shiftKey ? all[all.length - 1] : all[0])?.focus();
          }
        };
        window.addEventListener("keydown", key, true);
        onCleanup(() => {
          window.removeEventListener("keydown", key, true);
          if (from?.isConnected) from.focus();
        });
        return (
          <div class="sheet-wrap">
            <div class="scrim" onPointerDown={close} />
            <div
              class="pop place-sheet"
              role="dialog"
              aria-modal="true"
              aria-labelledby="sheet-title"
              ref={box}
            >
              {s.kind === "new" ? (
                <NewOrg after={s.after} />
              ) : s.kind === "add" ? (
                <Add org={s.org} fresh={s.fresh} />
              ) : (
                <Choose look={s.look} />
              )}
            </div>
          </div>
        );
      }}
    </Show>
  );
}
