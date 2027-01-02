/**
 * Accounts of agents: who is signed in, signing in, and getting a program
 * (ADR-0097). It lives here and not in a page, so a sign-in goes on when the
 * page is closed, and the conversation can ask for another account as well.
 */
import { createSignal } from "solid-js";
import { freeTitle } from "../editor/terminal";
import { failed } from "./access";
import { type Signed, standing } from "./accountText";
import { type Account, accounts, loadAccounts, newSession, setDraft, setUsual } from "./agents";
import { askConfirm } from "./confirm";
import { openView, uid } from "./layout";
import { notify } from "./notify";
import { openPicker } from "./palette";
import { savePref } from "./prefs";
import { call, subscribe } from "./rpc";
import { bytes } from "./units";

const [who, setWho] = createSignal<Record<string, Signed>>({});
/** Accounts that are asked for the first time. */
const [looking, setLooking] = createSignal<string[]>([]);
/** Accounts whose sign-in is under way in a terminal. */
const [signing, setSigning] = createSignal<string[]>([]);
/** The account whose program is on its way. */
const [getting, setGetting] = createSignal("");

export { getting, looking, signing, who };

export const isReady = (a: Account) => a.allowed && !!a.program && (!a.needs_tool || !!a.tool);
const byId = (id: string) => accounts()?.find((a) => a.id === id);
/** Who is being asked now: its program is asked once at a time. */
const asked = new Map<string, Promise<Signed>>();
const forget = (id: string) => {
  asked.delete(id);
  setWho(({ [id]: _, ...rest }) => rest);
};

/** Asks the program of an account who is signed in. */
export function lookWho(id: string): Promise<Signed> {
  const under = asked.get(id);
  if (under) return under;
  if (!who()[id]) setLooking((l) => [...new Set([...l, id])]);
  const p: Promise<Signed> = call<Signed>("ai.account.check", { agent: id }, 30_000)
    .catch((): Signed => ({ signed_in: null }))
    .then((r) => {
      // One that was signed out meanwhile is asked anew.
      if (asked.get(id) !== p) return asked.get(id) ?? r;
      asked.delete(id);
      setLooking((l) => l.filter((x) => x !== id));
      // No answer is no news: what is known stays.
      const now = r.signed_in === null ? (who()[id] ?? r) : r;
      setWho((all) => ({ ...all, [id]: now }));
      return now;
    });
  asked.set(id, p);
  return p;
}
/** Reads the accounts again, and who is signed in to those that can say it. */
export async function refresh(only?: string) {
  const list = await loadAccounts();
  await Promise.all(
    list
      .filter((a) => a.sign_in && isReady(a) && (!only || a.id === only))
      .map((a) => lookWho(a.id)),
  );
}

let heard = false;
/** The accounts change with the settings, wherever those are changed. */
export function hearAccounts() {
  if (heard) return;
  heard = true;
  let soon: number | undefined;
  void subscribe(["settings.changed", "ai.agent.got", "ai.connection.changed"], (e) => {
    const p = e.payload as { data?: { key?: string }; key?: string } | undefined;
    const key = p?.data?.key ?? p?.key ?? "";
    if (key && !/^ai(\.(agents?|providers|connections|own|here_only))?(\.|$)/.test(key)) return;
    clearTimeout(soon);
    soon = window.setTimeout(() => void refresh().catch(() => undefined), 150);
  }).catch(() => {
    heard = false;
  });
}

const EVERY_MS = 3000;
const PATIENCE_MS = 10 * 60_000;
/** Opens the maker's sign-in in a terminal and waits until it is done. */
export async function signIn(id: string): Promise<boolean> {
  // Never what was read before: its folder may have changed since.
  await loadAccounts().catch(failed);
  const a = byId(id);
  if (!a?.sign_in) return false;
  openView("terminal", {
    where: "bottom",
    props: {
      title: freeTitle(`Sign in: ${a.name}`),
      key: uid(),
      env: JSON.stringify(a.sign_in.env),
      run: a.sign_in.run,
    },
  });
  if (signing().includes(id)) return false;
  setSigning((l) => [...l, id]);
  const until = Date.now() + PATIENCE_MS;
  let r: Signed = { signed_in: false };
  while (Date.now() < until && byId(id)) {
    await new Promise((f) => setTimeout(f, EVERY_MS));
    r = await lookWho(id);
    if (r.signed_in !== false) break;
  }
  setSigning((l) => l.filter((x) => x !== id));
  if (!r.signed_in) return false;
  // One that runs already read the sign-in of before.
  await call("ai.agent.stop", { agent: id }).catch(() => undefined);
  await useIt(id);
  notify({
    kind: "success",
    text: `${a.name}: signed in${r.as ? ` as ${r.as}` : ""}. New sessions use it.`,
    actions: [{ label: "New session", run: () => start(id) }],
  });
  return true;
}
/** Makes an account the one for new sessions. */
export async function useIt(id: string) {
  localStorage.setItem("agents.last", id);
  if (await savePref("ai.agent", id)) setUsual(id);
}
function start(id: string, text?: string) {
  setDraft("", { agent: id, ...(text ? { text } : {}) });
  newSession();
}

/** A key of the settings has small letters, digits and _ only. */
const freeId = (base: string) => {
  const all = (accounts() ?? []).map((a) => a.id);
  let id = base;
  for (let n = 2; all.includes(id); n++) id = `${base}_${n}`;
  return id;
};
/** One more account of a maker, with a sign-in of its own. */
export async function addOwn(vendor: string, title: string): Promise<string | undefined> {
  const id = freeId(`${vendor}_personal`);
  const name = `${title}, personal${id.endsWith("personal") ? "" : ` ${id.split("_").pop()}`}`;
  const spec = { kind: vendor, name, own_sign_in: true, only_in: [] };
  if (!(await savePref(`ai.agents.${id}`, spec))) return undefined;
  await loadAccounts();
  return id;
}

/**
 * Asks which account of a maker to work with: those that are here, each with
 * who is signed in, or a new one. `text` goes along to a new session.
 */
export async function chooseAccount(vendor: string, title: string, text?: string) {
  await refresh().catch(failed);
  const mine = (accounts() ?? []).filter((a) => a.vendor === vendor && isReady(a));
  const take = async (a: Account) => {
    // Copilot does not say who is signed in; it asks when it is used.
    if (who()[a.id]?.signed_in === false) {
      if (await signIn(a.id)) start(a.id, text);
      return;
    }
    await useIt(a.id);
    start(a.id, text);
  };
  openPicker({
    title: `Which ${title}?`,
    placeholder: "Choose the account for new sessions",
    items: () => [
      ...mine.map((a) => ({
        id: a.id,
        label: a.name,
        description: standing(a, who()[a.id]),
        run: () => void take(a),
      })),
      ...(mine.some((a) => a.several === false)
        ? []
        : [
            {
              id: "+",
              label: `Another ${title} account…`,
              description: "Your own subscription, beside the others. You sign in in the browser.",
              run: () =>
                void addOwn(vendor, title).then(async (id) => {
                  if (id && (await signIn(id))) start(id, text);
                }),
            },
          ]),
      ...(vendor === "copilot"
        ? [
            {
              id: "key",
              label: "With your own key or model…",
              description: "A provider you pay yourself, or a model on this computer.",
              run: () => void import("./own").then((o) => o.addOwnKey()),
            },
          ]
        : []),
    ],
  });
}

/** Gets the maker's program after a yes that names the file. */
export async function getProgram(a: Account) {
  const o = a.offer;
  if (!o || getting()) return;
  const size = o.size ? `, ${bytes(o.size)}` : "";
  const ok = await askConfirm({
    title: `Get the program for ${a.vendor_title}?`,
    body: `${o.file}${size}, from ${o.url}. Licence: ${o.licence}. It goes into this app's own folder.`,
    action: "Download",
  });
  if (!ok) return;
  setGetting(a.id);
  try {
    await call("ai.account.get", { agent: a.id, confirm: true }, 15 * 60_000);
    await refresh(a.id);
    const now = byId(a.id);
    const inside = who()[a.id]?.signed_in;
    notify({
      kind: "success",
      text: `${a.name} is ready.${inside || a.connection ? "" : " Sign in next."}`,
      actions:
        !inside && now?.sign_in ? [{ label: "Sign in…", run: () => void signIn(a.id) }] : undefined,
    });
  } catch (e) {
    failed(e);
  } finally {
    setGetting("");
  }
}
/** Deletes the own sign-in of an account. */
export async function signOut(id: string) {
  await call("ai.account.forget", { agent: id });
  forget(id);
  await refresh(id);
}
