/**
 * Connections to models of one's own (ADR-0148): what a form holds, what is
 * missing in it, and what is said of one. No state here, so it can be tested.
 */
import { has } from "./wild";

export interface OwnModel {
  id: string;
  name?: string;
  /** Tokens it reads at once; none when nobody knows. */
  reads?: number | null;
  writes?: number | null;
  tools?: boolean | null;
  pictures?: boolean;
  known?: string;
  /** Its server is here, but it runs elsewhere. */
  elsewhere?: boolean;
  /** False where the organisation does not allow it. */
  allowed?: boolean;
}
export interface Price {
  input: number;
  output: number;
  currency: string;
}
export interface Spent {
  input: number;
  kept?: number;
  output: number;
  asked: number;
  guessed?: number;
}
export interface Connection {
  id: string;
  name: string;
  /** Why it cannot be used; the rest may be missing then. */
  why?: string | null;
  kind?: string;
  kind_title?: string;
  address?: string;
  host?: string;
  here?: boolean;
  stays?: boolean;
  api?: string;
  version?: string | null;
  models?: OwnModel[];
  usual?: string | null;
  only_in?: string[];
  here_only?: boolean;
  tokens_a_day?: number | null;
  price?: Price | null;
  locked?: boolean;
  has_key?: boolean | null;
  today?: Spent;
  /** Why no more can be asked today. */
  over?: string | null;
}
export interface Kind {
  id: string;
  title: string;
  address: string;
  needs_key: boolean;
  /** It tells its models. */
  lists: boolean;
  allowed: boolean;
}
export interface Rules {
  closed: boolean;
  kinds: string[] | null;
  addresses: string[] | null;
  models: string[] | null;
  tokens_a_day: number | null;
  today: number;
  here_only: unknown;
  /** The organisation lets only its own accounts run. */
  refused: boolean;
  locked: { tokens_a_day: boolean; here_only: boolean };
}
export interface Step {
  ok: boolean | null;
  what: string;
  text: string;
}
export interface Tried {
  ok: boolean;
  steps: Step[];
  model: OwnModel;
  tokens: number;
}

/** What one fills in. */
export interface OwnDraft {
  /** The account that is changed; none for a new one. */
  account?: string;
  /** Its connection; the organisation's own are only named, never changed. */
  connection?: string;
  given?: boolean;
  kind: string;
  name: string;
  address: string;
  version: string;
  /** What was typed in now. One that is kept is never shown. */
  key: string;
  models: OwnModel[];
  usual: string;
  only: string;
  here_only: boolean;
  limit: string;
  price_in: string;
  price_out: string;
  currency: string;
}

const digits = (n: number | string) => {
  const [whole = "", part] = String(n).split(".");
  return whole.replace(/\B(?=(\d{3})+$)/g, ",") + (part ? `.${part}` : "");
};
export const sayNumber = (n: number) => digits(Math.round(n * 100) / 100);

/** Where the words of a session go, for the line below it. */
export function goesTo(c: Connection | undefined | null): string {
  if (!c?.host) return "";
  if (c.stays) return "on this computer";
  return c.here ? `to ${c.host}, which sends some on` : `to ${c.host}`;
}
/** The mark beside an account. */
export const markOf = (c: Connection) => (c.stays ? "on this computer" : "own key");

/** What a model can do, in a few words. */
export function modelSays(m: OwnModel): string {
  return [
    m.reads ? `reads ${digits(m.reads)} tokens` : "",
    m.tools === false ? "for questions only" : "",
    m.pictures ? "sees pictures" : "",
    m.elsewhere ? "runs elsewhere" : "",
    m.allowed === false ? "not allowed by your organisation" : "",
  ]
    .filter(Boolean)
    .join(", ");
}

/** Models with all of the words in their names; the ticked ones stand above, apart. */
export function findModels(all: OwnModel[], words: string, ticked: OwnModel[]): OwnModel[] {
  const w = words.toLowerCase().split(/\s+/).filter(Boolean);
  const on = new Set(ticked.map((m) => m.id));
  return all.filter((m) => {
    const t = `${m.id} ${m.name ?? ""}`.toLowerCase();
    return !on.has(m.id) && w.every((x) => has(t, x));
  });
}

export function emptyDraft(kinds: Kind[]): OwnDraft {
  const k = kinds.find((x) => x.allowed) ?? kinds[0];
  return {
    kind: k?.id ?? "openai",
    name: "",
    address: k?.address ?? "",
    version: "",
    key: "",
    models: [],
    usual: "",
    only: "",
    here_only: false,
    limit: "",
    price_in: "",
    price_out: "",
    currency: "",
  };
}
/** Another kind: an address that nobody typed goes with it, and the models do. */
export function withKind(d: OwnDraft, kind: string, kinds: Kind[]): OwnDraft {
  const of = (id: string) => kinds.find((k) => k.id === id)?.address ?? "";
  const own = d.address.trim() && d.address.trim() !== of(d.kind);
  return {
    ...d,
    kind,
    address: own ? d.address : of(kind),
    models: [],
    usual: "",
  };
}
export function draftFrom(
  c: Connection,
  account?: { id: string; name: string; only_in: string[] },
): OwnDraft {
  const text = (n?: number | null) => (n === null || n === undefined ? "" : String(n));
  return {
    account: account?.id,
    connection: c.id,
    given: c.locked,
    kind: c.kind ?? "other",
    name: account?.name ?? c.name,
    address: c.address ?? "",
    version: c.version ?? "",
    key: "",
    models: (c.models ?? []).map(({ allowed: _, ...m }) => m),
    usual: c.usual ?? "",
    only: (account?.only_in ?? c.only_in ?? []).join("\n"),
    here_only: !!c.here_only,
    limit: text(c.tokens_a_day),
    price_in: text(c.price?.input),
    price_out: text(c.price?.output),
    currency: c.price?.currency ?? "",
  };
}
/** "1,000,000" or "1 000 000": a whole number above 0; none for nothing; NaN for no number. */
export function wholeOf(text: string): number | null {
  const t = text.replace(/[\s,_]/g, "");
  if (!t) return null;
  return /^\d{1,15}$/.test(t) && Number(t) > 0 ? Number(t) : Number.NaN;
}
function costOf(text: string): number | null {
  const t = text.trim().replace(",", ".");
  if (!t) return null;
  return /^\d{1,9}(\.\d{1,6})?$/.test(t) ? Number(t) : Number.NaN;
}

/** What is saved of it. The key is not in it: it goes to the keychain. */
export function specOf(d: OwnDraft): Record<string, unknown> {
  const limit = wholeOf(d.limit);
  const [input, output] = [costOf(d.price_in), costOf(d.price_out)];
  return {
    kind: d.kind,
    name: d.name.trim(),
    address: d.address.trim(),
    ...(d.version.trim() ? { version: d.version.trim() } : {}),
    // A setting in a file has no empty places.
    models: d.models.map((m) =>
      Object.fromEntries(
        Object.entries(m).filter(([k, v]) => k !== "allowed" && v !== null && v !== undefined),
      ),
    ),
    ...(d.models.some((m) => m.id === d.usual) ? { usual: d.usual } : {}),
    ...(d.here_only ? { here_only: true } : {}),
    ...(limit ? { tokens_a_day: limit } : {}),
    ...(input !== null && output !== null
      ? { price: { input, output, currency: d.currency.trim() } }
      : {}),
  };
}
const serverOf = (address: string) => {
  try {
    return new URL(address.trim()).host;
  } catch {
    return address.trim();
  }
};
/** Whether the key that is kept goes along: only to the server it was given for. */
export const keyHolds = (d: OwnDraft, was?: Connection) =>
  !!was?.has_key && serverOf(d.address) === serverOf(was.address ?? "");

/** What is missing before one can ask the server; nothing when all is there. */
export function lacksToAsk(d: OwnDraft, kinds: Kind[], was?: Connection): string {
  const k = kinds.find((x) => x.id === d.kind);
  if (!d.address.trim()) return "The address is missing.";
  if (k?.needs_key && !d.key.trim() && !keyHolds(d, was)) {
    return was?.has_key
      ? "The address is another one now: put the key in again. It goes only where it was given for."
      : "The key is missing.";
  }
  return "";
}
/** What is missing before it can be saved. */
export function lacks(d: OwnDraft, kinds: Kind[], was?: Connection): string {
  if (!d.name.trim()) return "Give it a name.";
  const ask = lacksToAsk(d, kinds, was);
  if (ask) return ask;
  if (d.given) return "";
  if (!d.models.length) return "Tick at least one model.";
  if (Number.isNaN(wholeOf(d.limit) ?? 0)) return "The limit is a whole number of tokens.";
  const price = [costOf(d.price_in), costOf(d.price_out)];
  if (price.some((p) => Number.isNaN(p ?? 0))) return "The price is a number, such as 2.50.";
  if ((price[0] === null) !== (price[1] === null))
    return "For the price, both are needed: what is read and what is written.";
  return "";
}

/** What was spent, where a price was typed in. */
export function costs(s: Spent | undefined, p: Price | null | undefined): string {
  if (!s || !p) return "";
  const n = (s.input * p.input + s.output * p.output) / 1_000_000;
  const shown = n > 0 && n < 0.01 ? "less than 0.01" : digits(n.toFixed(2));
  return [shown, p.currency].filter(Boolean).join(" ");
}
/** "1,200 tokens, 0.02 USD", for a session or a day. */
export function spentSays(s: Spent | undefined, p?: Price | null): string {
  if (!s?.asked) return "";
  const about = s.guessed ? "about " : "";
  return [`${about}${digits(s.input + s.output)} tokens`, costs(s, p)].filter(Boolean).join(", ");
}
