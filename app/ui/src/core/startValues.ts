/**
 * What an application starts with: every variable and property, where it is
 * set, and what it took the place of.
 */

import type { Var } from "../editor/envText";
import { call } from "./rpc";
import { has } from "./wild";

export type Layer =
  "defaults" | "folder" | "profile" | "workspace" | "group" | "managed" | "instance" | "arguments";
export interface Value {
  layer: Layer;
  /** Which folder, workspace or group. */
  from?: string;
  /** Not there for a secret. */
  value?: string;
  secret?: boolean;
  /** Its secret is not in the keychain. */
  missing?: boolean;
  overrides?: Value[];
}
export interface StartValues {
  env: Record<string, Value>;
  props: Record<string, Value>;
  /** The group whose shared values count. */
  group: string | null;
  /** It runs: these are not what it was started with. */
  running?: { changed: string[] };
}
export interface Row extends Value {
  name: string;
  /** The last that was replaced comes first. */
  was: Value[];
  changed: boolean;
  /** The property that Spring takes instead of this variable. */
  beaten?: string;
}

const last = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;
/** Where a value is set, in words. */
export function placeOf(v: Value): string {
  switch (v.layer) {
    case "defaults":
      return "Built in, to use less memory";
    case "folder":
      return `Shared in ${last(v.from ?? "")}`;
    case "profile":
      return "This run setting";
    case "workspace":
      return `Workspace ${v.from ?? ""}`;
    case "group":
      return `Group ${v.from ?? ""}`;
    case "managed":
      return "Chosen at each start";
    case "instance":
      return "Given for this start only";
    case "arguments":
      return "Its arguments";
  }
}

/** Spring reads `SHOP_DB_URL` as `shop.db.url`, whatever its dashes and case. */
const loose = (name: string) => name.toLowerCase().replace(/[^a-z0-9]/g, "");

export function rowsOf(all: StartValues, kind: "env" | "props", spring: boolean, find = ""): Row[] {
  const changed = new Set(all.running?.changed);
  const props = new Map(
    spring && kind === "env" ? Object.keys(all.props).map((p) => [loose(p), p]) : [],
  );
  const q = find.trim().toLowerCase();
  return Object.entries(all[kind])
    .map(([name, v]) => ({
      ...v,
      name,
      was: [...(v.overrides ?? [])].reverse(),
      changed: changed.has(name),
      beaten: props.get(loose(name)),
    }))
    .filter(
      (r) =>
        !q ||
        [r, ...r.was].some((v) => has(`${r.name} ${v.value ?? ""} ${placeOf(v)}`.toLowerCase(), q)),
    )
    .sort((a, b) => a.name.localeCompare(b.name));
}

/** Values that several run settings share. */
export interface Shared {
  scope: "folder" | "group" | "workspace";
  name: string;
  env: Record<string, string>;
  props: Record<string, string>;
  secret_env?: Record<string, string>;
  secret_props?: Record<string, string>;
}
export const sharedOf = async (scope: Shared["scope"], name: string): Promise<Shared> =>
  (await call<{ layers: Shared[] }>("run.layer.list", {})).layers.find(
    (l) => l.scope === scope && l.name === name,
  ) ?? { scope, name, env: {}, props: {} };

export const varsOf = (
  plain: Record<string, string>,
  secret: Record<string, string> = {},
): Var[] => [
  ...Object.entries(plain).map(([name, value]) => ({ name, value, secret: false, kept: "" })),
  ...Object.entries(secret).map(([name, kept]) => ({ name, value: "", secret: true, kept })),
];

/** Keeps the secrets in the keychain, and says what goes into the setting. */
export async function keep(
  vars: Var[],
  keyFor: (name: string) => string,
): Promise<{ plain: Record<string, string>; secret: Record<string, string> }> {
  const plain: Record<string, string> = {};
  const secret: Record<string, string> = {};
  for (const v of vars) {
    const name = v.name.trim();
    if (!name) continue;
    if (!v.secret) {
      plain[name] = v.value;
      delete secret[name];
      continue;
    }
    const key = v.kept || keyFor(name);
    if (v.value) await call("run.secret.set", { key, value: v.value });
    secret[name] = key;
    delete plain[name];
  }
  return { plain, secret };
}

/** A key of its own: a renamed group must not lose its secrets to a new one. */
const sharedKey = (name: string) =>
  `run/shared/${crypto.randomUUID().slice(0, 13)}/${name.toLowerCase().replace(/[^a-z0-9._-]/g, "_")}`;

export async function saveShared(at: Pick<Shared, "scope" | "name">, env: Var[], props: Var[]) {
  const e = await keep(env, sharedKey);
  const p = await keep(props, sharedKey);
  const count = [e.plain, e.secret, p.plain, p.secret].flatMap((x) => Object.keys(x)).length;
  if (!count) return call("run.layer.remove", { scope: at.scope, name: at.name });
  return call("run.layer.save", {
    scope: at.scope,
    name: at.name,
    env: e.plain,
    secret_env: e.secret,
    props: p.plain,
    secret_props: p.secret,
  });
}
