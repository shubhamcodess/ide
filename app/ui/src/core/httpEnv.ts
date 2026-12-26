/**
 * What a `.http` file fills its names with: the environments that lie beside
 * it, what answers before it left, and values that are made up.
 */
import { createSignal } from "solid-js";
import { createStore } from "solid-js/store";
import { type Answer, chooseEnv, envNow, placeNow } from "./http";
import { envsIn, type FileEnvs, fromAnswer, type HttpFile, namesOf } from "./httpFile";
import type { Req } from "./httpText";
import { call } from "./rpc";

export interface FileAt {
  root: string;
  path: string;
}
export const ENV_FILE = "http-client.env.json";
const PRIVATE = "http-client.private.env.json";
export interface Envs {
  /** The folder the files lie in; null when there are none. */
  dir: string | null;
  all: FileEnvs;
  /** The names of the private file: their values are not copied. */
  secret: Record<string, string[]>;
}
const NONE: Envs = { dir: null, all: {}, secret: {} };
const [known, setKnown] = createStore<Record<string, Envs>>({});
export const wholeOf = (f: FileAt) => `${f.root.replace(/[\\/]+$/, "")}/${f.path}`;
export const folderOf = (path: string) => path.replace(/[^\\/]*$/, "").replace(/[\\/]+$/, "");
export const envsOf = (f: FileAt) => known[wholeOf(f)] ?? NONE;

const text = (root: string, path: string) =>
  call<{ text?: string | null }>("file.read", { root, path }).then(
    (r) => r.text ?? null,
    () => null,
  );
/** Looks for the files beside it, then further up in the project. */
export async function loadEnvs(f: FileAt): Promise<Envs> {
  let found = NONE;
  for (let dir = folderOf(f.path); ; dir = folderOf(dir)) {
    const [open, own] = await Promise.all(
      [ENV_FILE, PRIVATE].map((n) => text(f.root, dir ? `${dir}/${n}` : n)),
    );
    if (open !== null || own !== null) {
      const secret = Object.entries(envsIn(own)).map(([k, v]) => [k, Object.keys(v)]);
      found = { dir, all: envsIn(open, own), secret: Object.fromEntries(secret) };
      break;
    }
    if (!dir) break;
  }
  setKnown(wholeOf(f), undefined as never);
  setKnown(wholeOf(f), found);
  return found;
}

const KEY = "requests.fileEnv.";
const [chosen, setChosen] = createSignal<Record<string, string>>({});
/** The environment of the files that is chosen in this place, if this file has it. */
export const fileEnv = (f: FileAt) => {
  const name = chosen()[placeNow()] ?? localStorage.getItem(KEY + placeNow()) ?? "";
  return !envNow() && envsOf(f).all[name] ? name : "";
};
/** One is chosen at a time: of the files, or of the window. */
export function chooseFileEnv(name: string) {
  setChosen({ ...chosen(), [placeNow()]: name });
  localStorage.setItem(KEY + placeNow(), name);
  chooseEnv("");
}

// --- what came before ----------------------------------------------------------

const kept: Record<string, Record<string, string>> = {};
const came = new Map<string, Record<string, Answer>>();
/** Kept by the answers of this session, for all files of the place. */
export const globals = () => kept[placeNow()] ?? {};
export const keepGlobal = (name: string, value: string) => {
  kept[placeNow()] = { ...globals(), [name]: value };
};
export const keepAnswer = (f: FileAt, name: string, a: Answer) =>
  came.set(wholeOf(f), { ...came.get(wholeOf(f)), [name]: a });

export const MADE = [
  "$uuid",
  "$timestamp",
  "$isoTimestamp",
  "$randomInt",
  "$random.integer(1, 100)",
  "$random.alphanumeric(10)",
];
const made = (n: string) =>
  /^\$(uuid|guid|timestamp|isoTimestamp|randomInt|random\.(uuid|integer|alphanumeric))\b/.test(n);
const inAnswer = /^([\w-]+)\.response\.(body|headers)\b/;

/** All that has a value for this file now. */
export function varsOf(f: FileAt, h: HttpFile) {
  const env = fileEnv(f);
  return {
    env: env
      ? {
          name: env,
          vars: Object.entries(envsOf(f).all[env] ?? {}),
          secret: envsOf(f).secret[env] ?? [],
        }
      : undefined,
    vars: [...Object.entries(globals()), ...h.vars.map((v): [string, string] => [v.name, v.value])],
  };
}
/** Why a name has no value, or "" when it has one or will get one. */
export function missing(name: string, f: FileAt, h: HttpFile): string {
  if (made(name)) return "";
  if (name.startsWith("$")) return `${name} is not known here.`;
  const from = inAnswer.exec(name)?.[1];
  if (from)
    return h.requests.some((r) => r.name === from) ? "" : `No request here is named ${from}.`;
  const v = varsOf(f, h);
  if (
    [...v.vars, ...(v.env?.vars ?? [])].some(([n]) => n === name) ||
    envNow()?.vars.some((x) => x.name === name) ||
    h.requests.some((r) => r.takes.some((t) => t.name === name))
  )
    return "";
  const has = Object.keys(envsOf(f).all).filter((e) => envsOf(f).all[e]?.[name] !== undefined);
  return has.length && !v.env && !envNow()
    ? `${name} has a value in ${has.join(", ")}: choose an environment.`
    : `No value for ${name}. Write @${name} = … above, or put it in an environment.`;
}
/** Values out of answers that a request speaks of; `need` is one that was not sent yet. */
export function answersFor(f: FileAt, h: HttpFile, r: Req) {
  const all = came.get(wholeOf(f)) ?? {};
  const vars: [string, string][] = [];
  const spoken = namesOf(JSON.stringify(r) + h.vars.map((v) => v.value).join("\n"));
  for (const { name } of spoken) {
    const from = inAnswer.exec(name)?.[1];
    if (!from) continue;
    const v = fromAnswer(name, (n) => all[n]);
    if (v !== undefined) vars.push([name, v]);
    else if (JSON.stringify(r).includes(name))
      return {
        vars,
        need: all[from]
          ? `The answer of ${from} has nothing at ${name.replace(/^[\w-]+\.response\./, "")}.`
          : `Send ${from} first: this needs its answer.`,
      };
  }
  return { vars, need: "" };
}
