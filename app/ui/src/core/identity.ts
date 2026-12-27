/** Who commits: names and e-mail addresses, and which repositories take which (northstar §9.2). */
import { createSignal } from "solid-js";
import { call } from "./rpc";

export interface Identity {
  id: string;
  label?: string | null;
  name: string;
  email: string;
  signing_format?: "ssh" | "openpgp" | "x509" | null;
  signing_key?: string | null;
  credential?: string | null;
}
export interface IdRule {
  scope: string;
  value: string;
  identity: string;
}
export interface Who {
  name?: string | null;
  email?: string | null;
}
export interface IdCheck {
  root: string;
  effective: Who;
  expected: (Who & { id: string }) | null;
  /** Why that one: a rule, or `worktree` when it was chosen for this project. */
  rule?: { scope: string } | null;
  /** What the rules alone say. */
  by_rule?: (Who & { id: string }) | null;
  ok: boolean;
}
export const whoText = (w: Who) =>
  w.name && w.email ? `${w.name} <${w.email}>` : w.email || w.name || "";

/** Goes up when an identity or a rule changes. */
export const [idTick, setIdTick] = createSignal(0);
/** A project whose menu asked for a new name: Settings opens the form, and it takes the name. */
export const [nameAsk, setNameAsk] = createSignal("");

const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();
/** Everything that no other rule names. */
export const REST: IdRule = { scope: "host", value: "*", identity: "" };

/** The identity that all of these owners share: its id, "" for none, null when they differ. */
export function sharedBy(owners: string[], rules: IdRule[]): string | null {
  const ids = owners.map(
    (o) => rules.find((r) => r.scope === "org" && same(r.value, o))?.identity ?? "",
  );
  return ids.every((i) => i === ids[0]) ? (ids[0] ?? "") : null;
}

/** What to save and to forget when the owners of an organisation change. */
export function movedOwners(before: string[], after: string[], rules: IdRule[]) {
  const identity = before.length ? sharedBy(before, rules) : "";
  const gone = before.filter((o) => !after.some((a) => same(a, o)));
  return {
    save: identity ? after.filter((o) => !before.some((b) => same(b, o))) : [],
    forget: identity ? gone : [],
    identity: identity ?? "",
  };
}

/** A name for the store, from the address; another one when it is taken. */
export function newId(email: string, taken: string[]): string {
  const base =
    email
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-|-$/g, "") || "identity";
  for (let n = 1; ; n++) {
    const id = n === 1 ? base : `${base}-${n}`;
    if (!taken.includes(id)) return id;
  }
}

export async function readIdentities(): Promise<{ identities: Identity[]; rules: IdRule[] }> {
  const [a, b] = await Promise.all([
    call<{ identities: Identity[] }>("git.identity.list", {}),
    call<{ rules: IdRule[] }>("git.rule.list", {}),
  ]);
  return { ...a, ...b };
}

/** Identities to choose from: the address tells them apart, the name often does not. */
export const identityOptions = (all: Identity[]) =>
  all.map((i) => ({ value: i.id, label: i.email, meta: i.name }));

/** Runs something for each, a few at a time; says for how many it failed. */
export async function forEach<T>(all: T[], run: (one: T) => Promise<unknown>, atOnce = 6) {
  let next = 0;
  let failed = 0;
  const worker = async () => {
    while (next < all.length) {
      const one = all[next++] as T;
      await run(one).catch(() => {
        failed++;
      });
    }
  };
  await Promise.all(Array.from({ length: Math.min(atOnce, all.length) }, worker));
  return failed;
}

/**
 * One identity for some owners (`null`: for the rest), and for their repositories that
 * are open here. One that has another by the person's own choice keeps it.
 */
export async function useIdentity(owners: string[] | null, id: string, roots: string[]) {
  const at = owners ? owners.map((value) => ({ scope: "org", value })) : [REST];
  for (const { scope, value } of at)
    if (id) await call("git.rule.save", { scope, value, identity: id });
    else await call("git.rule.remove", { scope, value });
  let kept = 0;
  const failed = id
    ? await forEach(roots, async (root) => {
        const c = await call<IdCheck>("git.identity.check", { root });
        if (c.rule?.scope === "worktree" && c.expected?.id !== id) kept++;
        else await call("git.identity.apply", { root });
      })
    : 0;
  setIdTick(idTick() + 1);
  return { done: id ? roots.length - failed - kept : 0, failed, kept };
}
