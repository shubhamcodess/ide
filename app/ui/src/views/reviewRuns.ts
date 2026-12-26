/** A run setting of one folder, made to fit another folder of the same repository. */
import type { Profile } from "../core/running";

/** Every path under `from`, in any text of the value, leads to the same place under `to`. */
export function movedTo<T>(value: T, from: string, to: string): T {
  if (typeof value === "string")
    return (value === from ? to : value.split(`${from}/`).join(`${to}/`)) as T;
  if (Array.isArray(value)) return value.map((v) => movedTo(v, from, to)) as T;
  if (value && typeof value === "object")
    return Object.fromEntries(
      Object.entries(value).map(([k, v]) => [k, movedTo(v, from, to)]),
    ) as T;
  return value;
}

const SECRET = /pass(word|wd)?|secret|token|api.?key|private.?key|credential/i;
export const holdsSecrets = (p: Profile) =>
  Object.keys(p.secret_env ?? {}).length + Object.keys(p.secret_props ?? {}).length > 0 ||
  [...Object.keys(p.env ?? {}), ...Object.keys(p.props ?? {})].some((k) => SECRET.test(k)) ||
  [...(p.args ?? []), ...(p.vm_args ?? [])].some((a) => SECRET.test(a.split("=")[0] ?? ""));
