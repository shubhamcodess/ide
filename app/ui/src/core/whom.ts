/**
 * For which agents something is, and where (ADR-0129): one rule for skills, MCP
 * servers, hooks and what comes after them. Nothing named is everyone, everywhere.
 */
export interface ForWhom {
  /** Accounts by their id, or all of a kind as `kind:claude`. */
  agents: string[];
  projects: string[];
}
type Known = { id: string; vendor: string };
const KIND = "kind:";

export const reaches = (agents: string[] | undefined, id: string, kind: string) =>
  !agents?.length || agents.includes(id) || agents.includes(KIND + kind);

/** The kinds one has accounts of, each once, in their order. */
export const kindsOf = (all: Known[]) => [...new Set(all.map((a) => a.vendor))];

/** Whether all, some or none of a kind are among them. */
export function kindStands(agents: string[], kind: string, all: Known[]): "all" | "some" | "none" {
  const its = all.filter((a) => a.vendor === kind);
  const n = its.filter((a) => reaches(agents, a.id, kind)).length;
  return n === 0 ? "none" : n === its.length ? "all" : "some";
}

/**
 * The list after one box was ticked or not. A kind stands for accounts that come
 * later too, so a whole kind is kept as one. Null when nobody would be left.
 * What names an account that is not here now stays.
 */
export function ticked(
  agents: string[],
  what: { kind: string; id?: string },
  on: boolean,
  all: Known[],
): string[] | null {
  const changed = (a: Known) => a.vendor === what.kind && (!what.id || a.id === what.id);
  const chosen = all.filter((a) => (changed(a) ? on : reaches(agents, a.id, a.vendor)));
  if (!chosen.length) return null;
  const kinds = kindsOf(all);
  const whole = kinds.filter((k) =>
    all.every((a) => a.vendor !== k || chosen.some((c) => c.id === a.id)),
  );
  const elsewhere = agents.filter((a) =>
    a.startsWith(KIND) ? !kinds.includes(a.slice(KIND.length)) : !all.some((x) => x.id === a),
  );
  if (whole.length === kinds.length) return [];
  return [
    ...whole.map((k) => KIND + k),
    ...chosen.filter((a) => !whole.includes(a.vendor)).map((a) => a.id),
    ...elsewhere,
  ];
}

/** Whom it is for in a few words; empty when it is for everyone. */
export function sayWhom(
  w: Partial<ForWhom> | undefined,
  kind: (id: string) => string,
  account: (id: string) => string,
  folder: (path: string) => string,
): string {
  const names = (w?.agents ?? []).map((a) =>
    a.startsWith(KIND) ? kind(a.slice(KIND.length)) : account(a),
  );
  const at = (w?.projects ?? []).map(folder);
  return [names.length && `Only ${names.join(", ")}`, at.length && `only in ${at.join(", ")}`]
    .filter(Boolean)
    .join(", ")
    .replace(/^o/, "O");
}
