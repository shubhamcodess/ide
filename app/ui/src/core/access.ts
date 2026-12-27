/**
 * Keys: which one a repository uses, and what to do when a server says no.
 * The daemon answers a refusal with its reason and its repairs; they become
 * the buttons of one notice, and the operation goes on after the repair.
 */
import { createSignal } from "solid-js";
import { openView, ws } from "./layout";
import { type NoteAction, notify } from "./notify";
import { openWeb } from "./os";
import { openPicker, type PickItem } from "./palette";
import { savePref } from "./prefs";
import { call } from "./rpc";

export type KeyKind = "token" | "gh" | "app" | "ssh";
export interface KeyBrief {
  id: string;
  name: string;
  kind: KeyKind;
  server: string;
  login: string | null;
}
export interface Limit {
  limit: number;
  remaining: number;
  reset: number;
}
export interface Use {
  scope: "repo" | "group" | "owner" | "server";
  value: string;
  way: "https" | "ssh";
}
export interface Key extends KeyBrief {
  org: string;
  scopes: string[] | null;
  expires: string | null;
  path: string | null;
  there: boolean;
  /** Whether its server takes it; `null` when nobody asked since the start. */
  takes: boolean | null;
  /** The keychain gives it only after asking the person. */
  locked: boolean;
  limit: Limit | null;
  used_by: Use[];
}
/** A key that was asked for a repository and turned down. */
export interface Tried {
  key: KeyBrief;
  why: "locked" | "expired" | "sso" | "unseen" | "right" | "offline" | "wait";
  url: string | null;
  said: string;
}
/** One owner of this workspace's repositories, and the key that opens them. */
export interface Owner {
  server: string;
  owner: string;
  key: KeyBrief | null;
  /** Why this one: `owner` is a choice of the person for all of the owner's. */
  by: string;
  /** The organisation it was put in. */
  org: string | null;
  tried: Tried[];
  /** Git itself goes over SSH there. */
  ssh: boolean;
  repos: { root: string; repo: string }[];
}
export interface Binding extends Use {
  server: string;
  key: string;
  by: "you" | "found";
}
/** A company or a group: its repositories are opened with its accounts. */
export interface Org {
  /** `default` holds the accounts of no organisation. */
  id: string;
  name: string;
  /** Whose repositories are its own: `server/owner`. */
  owners: string[];
}
export interface Keys {
  orgs: Org[];
  keys: Key[];
  bindings: Binding[];
}
export interface Found {
  cli: boolean;
  home: string | null;
  changed: number;
  accounts: { server: string; login: string; active: boolean; added: boolean }[];
  ssh: { path: string; hosts: string[]; public: boolean; added: boolean }[];
}
export interface Repair {
  id: "sign_in" | "renew" | "choose" | "page" | "ssh_add" | "https" | "terminal" | "lend";
  label: string;
  url?: string;
  run?: string;
}
export interface Refusal {
  blocked: "access";
  reason: string;
  message: string;
  repairs: Repair[];
  server?: string;
  repo?: string | null;
  key?: string | null;
  url?: string;
}
export interface RepoAccess {
  url: string;
  server: string | null;
  repo: string | null;
  owner: string | null;
  way: "https" | "ssh";
  key: KeyBrief | null;
  by: string;
  others: KeyBrief[];
  push: boolean | null;
  why: string | null;
  limit?: Limit | null;
}

/** Already told on the screen, with its repair: nothing more to say. */
export class Told extends Error {}
export const text = (e: unknown) => (e instanceof Error ? e.message : String(e));
/** Says what went wrong, unless the notice with the repair already did. */
export function failed(e: unknown, before = "") {
  if (!(e instanceof Told)) notify({ kind: "error", text: before + text(e) });
}
export const isRefusal = (r: unknown): r is Refusal =>
  !!r && typeof r === "object" && (r as { blocked?: unknown }).blocked === "access";

/** What the Accounts page is asked to do, and what goes on when it is done. */
export interface Ask {
  server?: string;
  renew?: string;
  after?: () => void;
}
export const [keysAsk, setKeysAsk] = createSignal<Ask | null>(null);
/** Counts up when keys or their use change, so screens read again. */
export const [keysTick, setKeysTick] = createSignal(0);
export const keysChanged = () => setKeysTick((n) => n + 1);
/** Opens the settings at the keys; the shell sets it, so nothing here knows pages. */
export const door = { open: () => {} };
export function openKeys(ask: Ask | null = null) {
  setKeysAsk(ask);
  door.open();
}

const web = (url: string) => void openWeb(url).catch((e) => failed(e));

/** A terminal tab that runs a command the person can watch. */
export function runInTerminal(title: string, cwd: string | undefined, run: string): boolean {
  if (!ws()) return false;
  openView("terminal", {
    props: { title, ...(cwd ? { cwd } : {}), run, key: `${Date.now()}` },
    where: "bottom",
  });
  return true;
}

/** Another key for a repository: this one only, or all of its owner. */
export async function pickKey(
  at: { root?: string; url?: string; repo?: string | null },
  then?: () => void,
) {
  const a = await call<RepoAccess>("access.repo", { ...at, quiet: true }, 30_000).catch((e) => {
    failed(e);
    return null;
  });
  if (!a?.server) return;
  const server = a.server;
  const bind = async (k: KeyBrief, scope: "repo" | "owner", value: string) => {
    try {
      if (scope === "owner" && a.repo)
        // What was found for this one repository would win over the rule for all.
        await call("access.unbind", { scope: "repo", server, value: a.repo, way: a.way });
      await call("access.bind", { scope, server, value, key: k.id });
      keysChanged();
      if (then) then();
      else notify({ kind: "success", text: `${value} uses ${k.name} now.` });
    } catch (e) {
      failed(e);
    }
  };
  const where = (k: KeyBrief) => {
    if (!a.repo) return;
    const repo = a.repo;
    openPicker({
      title: `Use ${k.name} for`,
      placeholder: "Where this key is used",
      items: () => [
        {
          id: "repo",
          label: repo,
          description: "only this one",
          run: () => void bind(k, "repo", repo),
        },
        ...(a.owner
          ? [
              {
                id: "owner",
                label: `All repositories of ${a.owner}`,
                run: () => void bind(k, "owner", a.owner as string),
              },
            ]
          : []),
      ],
    });
  };
  openPicker({
    title: `Key for ${a.repo ?? server}`,
    placeholder: a.key ? `Now: ${a.key.name}` : "No key is set",
    items: () => [
      ...[...(a.key ? [a.key] : []), ...a.others].map((k) => ({
        id: k.id,
        label: k.name,
        description: k.id === a.key?.id ? "used now" : KINDS[k.kind],
        icon: "lock" as const,
        run: () => where(k),
      })),
      {
        id: "add",
        label: "Add a key…",
        icon: "plus" as const,
        run: () => openKeys({ server, after: then }),
      },
    ],
  });
}

/** A key kept before anybody asked whose it is has only its server's name. */
export const nameOf = (k: Pick<KeyBrief, "name" | "server">) =>
  k.name === k.server ? "Unknown account" : k.name;

/** Why a key does not open something, after its name. */
export function whyText(t: Tried): string {
  switch (t.why) {
    case "locked":
      return "is locked in the keychain";
    case "expired":
      return "is no longer accepted";
    case "sso":
      return "has to be approved there (single sign-on)";
    case "unseen":
      return "has no access";
    case "offline":
      return "could not be asked: no connection";
    default:
      return `was refused: ${t.said}`;
  }
}

/** Where GitHub shows, and lets one change, what a key reaches. */
export function reachPage(k: KeyBrief): string {
  const at = `https://${k.server}/settings`;
  // GitHub CLI signs in as one application, the same for everybody.
  if (k.kind === "gh" && k.server === "github.com")
    return `${at}/connections/applications/178c6fc778ccc68e1d6a`;
  return k.kind === "app" ? `${at}/installations` : `${at}/tokens`;
}

/** Asks the server with a key; the keychain may ask the person first. */
export async function unlockKey(k: KeyBrief) {
  try {
    const r = await call<Refusal | { key: Key }>("access.key.check", { id: k.id }, 300_000);
    if (isRefusal(r)) refused({ ...r, key: k.id });
    else notify({ kind: "success", text: `${r.key.name} works.` });
  } catch (e) {
    failed(e);
  }
  keysChanged();
}

/** What can be done when no key opens the repositories of an owner. */
export function openFix(o: Pick<Owner, "server" | "owner" | "tried">, again: () => void) {
  openPicker({
    title: `Open the repositories of ${o.owner}`,
    placeholder: "What to do",
    items: () => [
      {
        id: "add",
        label: "Sign in with another account",
        description: `one that belongs to ${o.owner}`,
        icon: "plus" as const,
        run: () => openKeys({ server: o.server, after: again }),
      },
      ...o.tried.flatMap((t): PickItem[] =>
        t.why === "locked"
          ? [
              {
                id: t.key.id,
                label: `Unlock ${nameOf(t.key)}`,
                description: "the system asks for your keychain password",
                icon: "lock" as const,
                run: () => void unlockKey(t.key).then(again),
              },
            ]
          : t.why === "expired"
            ? [
                {
                  id: t.key.id,
                  label: `Renew ${nameOf(t.key)}`,
                  description: KINDS[t.key.kind],
                  icon: "lock" as const,
                  run: () => openKeys({ server: o.server, renew: t.key.id, after: again }),
                },
              ]
            : t.why === "offline" || t.why === "wait"
              ? []
              : [
                  {
                    id: t.key.id,
                    label: `Allow ${nameOf(t.key)} for ${o.owner} on GitHub`,
                    description: "opens the page for it",
                    icon: "server" as const,
                    run: () => web(t.url ?? reachPage(t.key)),
                  },
                ],
      ),
      { id: "again", label: "Look again", icon: "reload" as const, run: again },
    ],
  });
}

/** Another account for all repositories of an owner; `null` finds it by itself. */
export async function useFor(o: Owner, key: string | null, bindings: Binding[]) {
  const mine = (b: Binding) =>
    b.way === "https" &&
    b.server === o.server &&
    (b.scope === "repo"
      ? b.value.startsWith(`${o.owner.toLowerCase()}/`)
      : b.scope === "owner" && b.value === o.owner.toLowerCase());
  try {
    // What was found for single ones would win over the choice for all.
    for (const b of bindings.filter(mine)) await call("access.unbind", { ...b });
    if (key) await call("access.bind", { scope: "owner", server: o.server, value: o.owner, key });
  } catch (e) {
    failed(e);
  }
  keysChanged();
}

export const KINDS: Record<KeyKind, string> = {
  token: "access token",
  gh: "GitHub CLI",
  app: "GitHub App",
  ssh: "SSH key",
};

async function toHttps(r: Refusal, root: string, again?: () => void) {
  const done = await call<{ before: string }>("git.remote.set", {
    root,
    url: `https://${r.server}/${r.repo}.git`,
  });
  notify({
    kind: "success",
    text: `${r.repo} is reached over HTTPS now.`,
    actions: [
      {
        label: "Undo",
        run: () =>
          void call("git.remote.set", { root, url: done.before }).then(
            () => notify({ kind: "success", text: "SSH again." }),
            (e) => failed(e),
          ),
      },
    ],
  });
  again?.();
}

/** One repair, and the operation again when it is done. */
export async function repair(r: Refusal, x: Repair, at: { root?: string }, again?: () => void) {
  try {
    switch (x.id) {
      case "sign_in":
        openKeys({ server: r.server, after: again });
        break;
      case "renew":
        openKeys({ server: r.server, renew: r.key ?? undefined, after: again });
        break;
      case "choose":
        await pickKey({ ...at, url: at.root ? undefined : r.url, repo: r.repo }, again);
        break;
      case "page":
        if (x.url) web(x.url);
        break;
      case "terminal":
        if (x.run && !runInTerminal(r.server ?? "ssh", at.root, x.run))
          notify({ kind: "info", text: `Run this in a terminal: ${x.run}` });
        break;
      case "ssh_add": {
        const done = await call<Refusal | { added: boolean; account: string }>(
          "access.ssh.upload",
          { ssh: r.key },
          30_000,
        );
        if (isRefusal(done)) refused(done, at, () => void repair(r, x, at, again));
        else {
          notify({ kind: "success", text: `The key is in ${done.account}'s account now.` });
          again?.();
        }
        break;
      }
      case "https":
        if (at.root && r.repo) await toHttps(r, at.root, again);
        break;
      case "lend":
        if (await savePref("terminal.lend_keys", true)) {
          openView("terminal", {
            props: {
              title: "Terminal",
              ...(at.root ? { cwd: at.root } : {}),
              key: `${Date.now()}`,
            },
            where: "bottom",
          });
          notify({
            kind: "success",
            text: "New terminals sign in to git with your keys. Settings, Git turns it off.",
          });
        }
        break;
    }
  } catch (e) {
    failed(e);
  }
}

/** A refusal in words, with its repairs as buttons. */
export function refused(r: Refusal, at: { root?: string } = {}, again?: () => void) {
  const can = r.repairs.filter(
    (x) => (x.id !== "https" || (at.root && r.repo)) && (x.id !== "ssh_add" || r.key),
  );
  const actions: NoteAction[] = can.map((x) => ({
    label: x.label,
    run: () => void repair(r, x, at, again),
  }));
  // After a page on GitHub nobody tells us it is done.
  if (again && r.repairs.some((x) => x.id === "page" || x.id === "terminal"))
    actions.push({ label: "Try again", run: again });
  notify({ kind: "error", text: r.message, actions });
}

/**
 * Runs an operation that talks to a server. A refusal becomes the notice with
 * its repairs, and `again` goes on from there; a key that renewed itself is
 * simply tried once more.
 */
export async function remote<T>(
  cmd: string,
  params: { root: string } & Record<string, unknown>,
  again: () => void,
  timeout = 180_000,
): Promise<T> {
  let r = await call<unknown>(cmd, params, timeout);
  if (isRefusal(r) && r.reason === "renewed") r = await call<unknown>(cmd, params, timeout);
  if (isRefusal(r)) {
    keysChanged(); // what was known about the key is asked again
    refused(r, { root: params.root }, again);
    throw new Told(r.message);
  }
  foundKey(r, params.root);
  return r as T;
}
/** A key that was found by itself is told once. */
export function foundKey(r: unknown, root: string) {
  const found = (r as { access?: KeyBrief } | null)?.access;
  if (!found) return;
  keysChanged();
  notify({
    kind: "info",
    text: `Signed in with ${found.name}: the key that can see this repository.`,
    actions: [{ label: "Change", run: () => void pickKey({ root }) }],
  });
}

/** What a key may do, in words; GitHub lists it only for classic tokens. */
export function rightsText(k: Pick<Key, "kind" | "scopes">): string {
  if (k.kind === "ssh") return "Git only, not the rest of GitHub";
  if (k.kind === "app") return "What the App was given";
  if (!k.scopes) return "set on GitHub for each repository";
  if (!k.scopes.length) return "Public repositories only";
  return k.scopes.join(", ");
}

/** When a key ends, and whether that is soon (two weeks). */
export function endText(
  expires: string | null,
  now = Date.now(),
): { text: string; soon: boolean } | null {
  if (!expires) return null;
  // GitHub writes "2026-12-31 23:59:59 UTC", or an offset in place of UTC.
  const at = Date.parse(
    expires
      .replace(" UTC", "Z")
      .replace(/ ([+-]\d{2}):?(\d{2})$/, "$1:$2")
      .replace(" ", "T"),
  );
  if (Number.isNaN(at)) return null;
  const days = Math.floor((at - now) / 86_400_000);
  if (at < now) return { text: "ended", soon: true };
  return {
    text: days === 0 ? "ends today" : `ends in ${days} ${days === 1 ? "day" : "days"}`,
    soon: days <= 14,
  };
}

export const useText = (u: Use) =>
  u.scope === "server"
    ? "everything else there"
    : u.scope === "owner"
      ? `all of ${u.value}`
      : u.scope === "group"
        ? `group ${u.value}`
        : u.value;
