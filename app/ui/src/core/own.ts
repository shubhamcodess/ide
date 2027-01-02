/** Connections to models of one's own: read, tried, saved and taken out (ADR-0148). */
import { createSignal } from "solid-js";
import { type Account, accounts, loadAccounts } from "./agents";
import { openSettings } from "./commands";
import type { Connection, Kind, OwnDraft, OwnModel, Rules, Spent, Tried } from "./ownText";
import { specOf } from "./ownText";
import { savePref } from "./prefs";
import { call, subscribe } from "./rpc";

export interface All {
  connections: Connection[];
  kinds: Kind[];
  rules: Rules;
  /** Fewer tokens at once are little for an agent. */
  enough: number;
}
export interface Found {
  kind: string;
  title: string;
  address: string;
  models: OwnModel[];
}

const [own, setOwn] = createSignal<All | null>(null);
/** A form that is asked for from outside the page: `new`, or an account. */
const [asked, setAsked] = createSignal("");

export { asked, own, setAsked };

export async function loadOwn(): Promise<All> {
  const r = await call<All>(
    "ai.connections",
    { utc_offset_minutes: -new Date().getTimezoneOffset() },
    30_000,
  );
  setOwn(r);
  return r;
}
export const connectionOf = (a: Account | undefined) =>
  own()?.connections.find((c) => c.id === a?.connection?.id);

let heard = false;
/** They change with the settings, and with a key. */
export function hearOwn() {
  if (heard) return;
  heard = true;
  let soon: number | undefined;
  void subscribe(["settings.changed", "ai.connection.changed"], (e) => {
    const p = e.payload as { data?: { key?: string }; key?: string } | undefined;
    const key = p?.data?.key ?? p?.key ?? "";
    if (key && !/^ai(\.(connections|own|here_only|providers))?(\.|$)/.test(key)) return;
    clearTimeout(soon);
    soon = window.setTimeout(() => void loadOwn().catch(() => undefined), 150);
  }).catch(() => {
    heard = false;
  });
}

/** What a question about a form needs: the key only where one was typed in. */
const about = (d: OwnDraft, id: string) => ({
  id,
  // One of the organisation is asked as it is set.
  ...(d.given ? {} : { connection: specOf(d) }),
  ...(d.key.trim() ? { key: d.key.trim() } : {}),
});
/** Before it is saved it has no id yet; any will do. */
const idOf = (d: OwnDraft) => d.connection ?? "new";

export const lookModels = (d: OwnDraft) =>
  call<{ models: OwnModel[] }>("ai.connection.look", about(d, idOf(d)), 120_000);
export const tryIt = (d: OwnDraft, model: string) =>
  call<Tried>("ai.connection.test", { ...about(d, idOf(d)), model }, 11 * 60_000);
export const findHere = () =>
  call<{ found: Found[] }>("ai.connection.found", {}, 60_000).then((r) => r.found);
export const usedDays = (id: string) =>
  call<{ days: (Spent & { ago: number })[] }>("ai.connection.used", { id }).then((r) => r.days);

/** Saves the connection, its key and the account over it. The id of the account. */
export async function saveOwn(
  d: OwnDraft,
  fresh: () => string,
  only_in: string[],
  /** What is set for the account now: what the form does not show stays. */
  was: (account: string) => unknown,
) {
  const id = d.connection ?? fresh();
  if (!d.given) {
    // First whether it is right: then nothing half is left behind.
    await call("ai.connection.check", { id, connection: specOf(d) });
  }
  if (d.key.trim()) await call("ai.connection.key", about(d, id));
  if (!d.given && !(await savePref(`ai.connections.${id}`, specOf(d)))) return undefined;
  const account = d.account ?? (d.given ? fresh() : id);
  const { off: _, ...kept } = (was(account) ?? {}) as Record<string, unknown>;
  const spec = { ...kept, kind: "copilot", name: d.name.trim(), connection: id, only_in };
  if (!(await savePref(`ai.agents.${account}`, spec))) return undefined;
  await Promise.all([loadOwn(), loadAccounts()]);
  return account;
}
/** Takes an account out, and its connection with the key where nobody else needs it. */
export async function dropOwn(a: Account) {
  const c = connectionOf(a);
  const id = a.connection?.id;
  const others = (accounts() ?? []).some((x) => x.id !== a.id && x.connection?.id === id);
  await call("settings.reset", { key: `ai.agents.${a.id}` });
  if (id && !others) {
    await call("ai.connection.forget", { id });
    if (!c?.locked) await call("settings.reset", { key: `ai.connections.${id}` });
  }
  await Promise.all([loadOwn(), loadAccounts()]);
}

/** The form for a new one, wherever one is. */
export function addOwnKey() {
  setAsked("new");
  openSettings("Agents");
}
