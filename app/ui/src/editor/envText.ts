/**
 * Environment variables as people have them at hand: lines, one line with
 * commas or semicolons, `export`, docker's `-e`, JSON, YAML, Kubernetes.
 */

/** Stands for a value that is in the keychain and is not shown. */
export const KEPT = "(in the keychain)";

const unquote = (v: string) => v.trim().replace(/^(["'])([\s\S]*)\1$/, "$2");

export function pastedVars(text: string): [string, string][] {
  const t = text.trim();
  if (/^\{[\s\S]*\}$/.test(t)) {
    try {
      const o = JSON.parse(t) as Record<string, unknown>;
      return Object.entries(o)
        .filter(([, v]) => v === null || typeof v !== "object")
        .map(([k, v]) => [k, v === null ? "" : String(v)]);
    } catch {
      // Not JSON after all.
    }
  }
  // Kubernetes and Compose lists: `- name: A` with `value: b` below.
  const pairs = [...t.matchAll(/^\s*-?\s*name:[ \t]*(\S+)[ \t]*\r?\n\s*value:[ \t]*(.*)$/gm)];
  if (pairs.length) return pairs.map((m) => [unquote(m[1] ?? ""), unquote(m[2] ?? "")]);
  return (
    t
      .replace(/(^|\s)(?:-e|--env)[ =]/g, "\n")
      // A comma inside a value is no end: the next name must follow it.
      .split(/\r?\n|[;,](?=\s*(?:export\s+|-D)?[A-Za-z_][\w.[\]-]*\s*=)/)
      .flatMap((l): [string, string][] => {
        const m =
          /^\s*(?:-\s+)?(?:export\s+|set\s+|-D)?["']?([A-Za-z_][\w.[\]-]*)["']?\s*=\s*(.*?)\s*;?\s*$/.exec(
            l,
          ) ??
          // YAML: only names as variables have them, or any sentence would do.
          /^\s*["']?([A-Z_][A-Z0-9_]*)["']?:\s+(.*?)\s*,?\s*$/.exec(l);
        return m?.[1] ? [[m[1], unquote(m[2] ?? "")]] : [];
      })
  );
}

export interface Var {
  name: string;
  value: string;
  secret: boolean;
  /** Its value is in the keychain already. */
  kept: string;
}
export const SECRET = /pass(?:word|wd)?|secret|token|credential|private|api_?key/i;

/** Pasted ones join those that are there; one with the same name is replaced. */
export function joined(have: Var[], more: [string, string][], secrets: boolean): Var[] {
  const out = have.filter((v) => v.name.trim() || v.value).map((v) => ({ ...v }));
  for (const [name, value] of more) {
    const was = out.find((v) => v.name === name);
    if (was) {
      if (value === KEPT) continue;
      Object.assign(was, { value, kept: "" });
    } else if (value !== KEPT)
      out.push({ name, value, secret: secrets && SECRET.test(name), kept: "" });
  }
  return out;
}

export const asText = (vars: Var[]) =>
  vars
    .filter((v) => v.name.trim())
    .map((v) => `${v.name}=${v.secret ? KEPT : v.value}`)
    .join("\n");

/** The list a text says: what is not in it any more goes. */
export function fromText(text: string, have: Var[], secrets: boolean): Var[] {
  const more = pastedVars(text);
  const names = new Set(more.map(([n]) => n));
  return joined(
    have.filter((v) => names.has(v.name)),
    more,
    secrets,
  );
}

/** Names that are there twice: the last one would win without a word. */
export function doubled(vars: Var[]): string[] {
  const seen = new Set<string>();
  const twice = new Set<string>();
  for (const { name } of vars) {
    const n = name.trim();
    if (n && seen.has(n)) twice.add(n);
    seen.add(n);
  }
  return [...twice];
}
