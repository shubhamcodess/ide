/** Branch names as folders by `/`, and the rules for naming them (northstar §9.5). Pure. */

export interface TreeRow<T> {
  /** The whole path: `feature/pay` for a folder, the full name for a leaf. */
  key: string;
  label: string;
  depth: number;
  /** Set on a leaf. */
  item?: T;
  /** Leaves below a folder. */
  count?: number;
  open?: boolean;
}

/** Folders first come first served, in the order of their first name; a folder of one stays a name. */
export function folders<T extends { name: string }>(
  items: T[],
  isOpen: (key: string) => boolean,
  depth = 0,
  prefix = "",
): TreeRow<T>[] {
  const groups = new Map<string, T[]>();
  for (const it of items) {
    const rest = it.name.slice(prefix.length);
    const cut = rest.indexOf("/");
    const key = cut < 0 ? `=${it.name}` : prefix + rest.slice(0, cut);
    const g = groups.get(key);
    if (g) g.push(it);
    else groups.set(key, [it]);
  }
  return [...groups].flatMap(([key, list]) => {
    const [one] = list;
    if (list.length === 1 && one)
      return [{ key: one.name, label: one.name.slice(prefix.length), depth, item: one }];
    const open = isOpen(key);
    return [
      { key, label: key.slice(prefix.length), depth, count: list.length, open },
      ...(open ? folders(list, isOpen, depth + 1, `${key}/`) : []),
    ];
  });
}

export interface Kind {
  name: string;
  /** The branch it starts from; empty is the default branch. */
  from: string;
}
export interface BranchRules {
  /** `{kind}`, `{ticket}` and `{title}`. */
  pattern: string;
  kinds: Kind[];
  /** Names, or `release/*`: committing or pushing there asks first. */
  protected: string[];
}

export const PRESETS: { id: string; label: string; rules: BranchRules }[] = [
  {
    id: "github",
    label: "GitHub flow: short branches from the main one",
    rules: {
      pattern: "{kind}/{ticket}-{title}",
      kinds: ["feature", "fix", "chore"].map((name) => ({ name, from: "" })),
      protected: ["main", "master"],
    },
  },
  {
    id: "trunk",
    label: "Trunk-based: small, short-lived branches",
    rules: {
      pattern: "{ticket}-{title}",
      kinds: [{ name: "change", from: "" }],
      protected: ["release/*"],
    },
  },
  {
    id: "gitflow",
    label: "Git flow: develop, release and hotfix",
    rules: {
      pattern: "{kind}/{ticket}-{title}",
      kinds: [
        { name: "feature", from: "develop" },
        { name: "bugfix", from: "develop" },
        { name: "release", from: "develop" },
        { name: "hotfix", from: "main" },
      ],
      protected: ["main", "master", "develop", "release/*"],
    },
  },
];
/** Without rules set: the usual names, nothing protected. */
export const DEFAULT_RULES: BranchRules = {
  ...(PRESETS[0] as (typeof PRESETS)[number]).rules,
  protected: [],
};

export function rulesFrom(v: unknown): BranchRules {
  const r = v as Partial<BranchRules> | null;
  if (!r || typeof r.pattern !== "string" || !Array.isArray(r.kinds) || !r.kinds.length)
    return DEFAULT_RULES;
  return {
    pattern: r.pattern,
    kinds: r.kinds,
    protected: Array.isArray(r.protected) ? r.protected : [],
  };
}

const slug = (s: string) =>
  s
    .replace(/ß/g, "ss")
    .normalize("NFKD")
    .replace(/\p{M}+/gu, "")
    .replace(/[^\p{L}\p{N}]+/gu, "-")
    .replace(/^-+|-+$/g, "")
    .toLowerCase()
    .slice(0, 50)
    .replace(/-+$/, "");

/** `ABC-12 Fix the price` as a ticket and a title. */
export function readWork(text: string): { ticket: string; title: string } {
  const m = /^\s*(#\d+|[A-Za-z][A-Za-z0-9]*-\d+)\b[\s:–-]*/.exec(text);
  const ticket = m?.[1] ?? "";
  return {
    ticket: ticket.startsWith("#") ? ticket.slice(1) : ticket.toUpperCase(),
    title: text.slice(m?.[0].length ?? 0).trim(),
  };
}

/** The branch name for a piece of work; parts that are missing leave no stray dashes. */
export function branchName(rules: BranchRules, kind: string, text: string): string {
  const { ticket, title } = readWork(text);
  if (!ticket && !slug(title)) return "";
  return rules.pattern
    .replace("{kind}", kind)
    .replace("{ticket}", ticket)
    .replace("{title}", slug(title))
    .replace(/-{2,}/g, "-")
    .replace(/(^|\/)-+/g, "$1")
    .replace(/-+(\/|$)/g, "$1");
}
