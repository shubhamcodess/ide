/** What can be clicked in a terminal: pages, files with lines, commits, `#123`, branches. */

export type TermLink = { start: number; end: number } & (
  | { kind: "web"; url: string }
  | { kind: "file"; path: string; line?: number; col?: number }
  | { kind: "commit"; sha: string }
  | { kind: "pull"; number: number }
  | { kind: "branch"; name: string }
);

const WEB = /https?:\/\/[^\s"'<>`|\\^{}]+/g;
/** A path with an ending, then `:12`, `:12:3`, `(12)` or `:[12,3]` as Maven writes it. */
const FILE =
  /((?:[A-Za-z]:)?[\w.@+~/\\-]*[\w-]\.[A-Za-z][\w]{0,9})(?::(\d+)(?::(\d+))?|\((\d+)(?:,\s?(\d+))?\)|:\[(\d+),(\d+)\])?/g;
const SHA = /(?<![\w./-])[0-9a-f]{7,40}(?![\w-]|\.\w)/g;
const PULL = /(?<![\w&/#])#(\d{1,7})(?!\w)/g;
/** Endings of files that programs print; `e.g` and `github.com` are none of them. */
const ENDINGS =
  /\.(java|kts?|xml|ya?ml|json|properties|gradle|toml|md|txt|log|sh|bash|zsh|sql|[cm]?[jt]sx?|css|html?|rs|py|go|rb|c|h|cc|cpp|hpp|cs|php|proto|graphql|csv|conf|cfg|ini|env|lock|dockerfile)$/i;

export function linksIn(text: string, branches: ReadonlySet<string> = new Set()): TermLink[] {
  const out: TermLink[] = [];
  const free = (s: number, e: number) => !out.some((l) => s < l.end && e > l.start);
  for (const m of text.matchAll(WEB)) {
    let url = m[0].replace(/[.,;:!?]+$/, "");
    // A bracket that was opened before the address is not part of it.
    while (/[)\]]$/.test(url) && !/[([]/.test(url)) url = url.slice(0, -1);
    out.push({ kind: "web", url, start: m.index, end: m.index + url.length });
  }
  for (const m of text.matchAll(FILE)) {
    const path = m[1] ?? "";
    if (!ENDINGS.test(path) || !free(m.index, m.index + m[0].length)) continue;
    const line = m[2] ?? m[4] ?? m[6];
    const col = m[3] ?? m[5] ?? m[7];
    out.push({
      kind: "file",
      path,
      ...(line ? { line: Number(line) } : {}),
      ...(col ? { col: Number(col) } : {}),
      start: m.index,
      end: m.index + m[0].length,
    });
  }
  for (const m of text.matchAll(PULL)) {
    const end = m.index + m[0].length;
    if (free(m.index, end)) out.push({ kind: "pull", number: Number(m[1]), start: m.index, end });
  }
  for (const m of text.matchAll(SHA)) {
    const end = m.index + m[0].length;
    // Digits alone are a number, letters alone a word (`defaced`).
    if (/\d/.test(m[0]) && /[a-f]/.test(m[0]) && free(m.index, end))
      out.push({ kind: "commit", sha: m[0], start: m.index, end });
  }
  if (branches.size)
    for (const m of text.matchAll(/[^\s'"`()[\],:;]+/g)) {
      const word = m[0].replace(/[.*]+$/, "");
      const end = m.index + word.length;
      if (branches.has(word) && free(m.index, end))
        out.push({ kind: "branch", name: word, start: m.index, end });
    }
  return out.sort((a, b) => a.start - b.start);
}

// biome-ignore lint/suspicious/noControlCharactersInRegex: these are the terminal's own codes
const CODES = /\x1b(?:\[[0-?]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\)|[@-Z\\-_])/g;
/** Words of a refused sign-in: worth asking the daemon what they mean. */
const REFUSED =
  /could not read Username|Authentication failed for|Invalid username or (?:token|password)|Permission denied \(publickey|SAML SSO|Permission to \S+ denied to|Repository not found|Write access to repository not granted|without `?workflow`? scope|Host key verification failed/i;

/** The plain text of a refused sign-in in what a program just wrote, else null. */
export function refusalIn(output: string): string | null {
  const plain = output.replace(CODES, "").replace(/\r/g, "");
  return REFUSED.test(plain) ? plain.slice(-4000) : null;
}
