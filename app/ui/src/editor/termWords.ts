/**
 * Whether a line typed in a terminal is a command or plain words, and what a
 * command would do that cannot be taken back (ADR-0109).
 */

/** Words a sentence has and a command seldom. */
const SMALL = new Set(
  "a an the all my me i is are was were be in on of to from with without that which what how who where when why this these those it its for and or not every any no than bigger larger smaller older newer more less into by please do does did can could should would if there have has had about after before between only".split(
    " ",
  ),
);
/** Programs that are also verbs or questions of everyday speech. */
const VERBS = new Set(
  "find make kill open test time sort cut install start stop who which what where history compare watch split join link look say write read print more less top at jobs wait type help apply patch file clear strip rev".split(
    " ",
  ),
);
/** What follows these is text of its own. */
const TALKS = new Set("echo printf git gh claude codex copilot man say osascript ssh".split(" "));

/** Options, pipes, redirections, variables, paths, globs: a sentence has none. */
const SHELLISH =
  /(^|\s)-{1,2}[A-Za-z]|[|&;<>`]|\$[\w({]|(^|\s)(~|\.{1,2})(\/|\s|$)|(^|\s)\/\w|\*|\\|(^|\s)\w+=/;

/**
 * Whether a line is meant as words. `names` are the commands this shell knows;
 * null while they are not known.
 */
export function isWords(line: string, names: ReadonlySet<string> | null): boolean {
  const t = line.trim();
  const words = t.split(/\s+/);
  const first = words[0] ?? "";
  if (!first || /^[.~/\\$({[!#'"-]/.test(first) || /^\w+=/.test(first)) return false;
  const shellish = SHELLISH.test(t.replace(/\?$/, ""));
  const small = words.filter((w) => SMALL.has(w.toLowerCase().replace(/[^a-z]/g, ""))).length;
  if (names ? names.has(first) : TALKS.has(first)) {
    if (TALKS.has(first) || shellish) return false;
    // `make clean all install` is no sentence.
    const verb = VERBS.has(first) && small - words.filter((w) => w === "all").length > 0;
    return (words.length > 2 && verb) || (words.length > 3 && small > 1);
  }
  if (!names) return words.length > 2 && small > 0 && !shellish;
  // One unknown word is a slip of the hand: the shell says so.
  return words.length > 1 && (small > 0 || !shellish);
}

const RISKS: [RegExp, string][] = [
  [/(^|[\s;&|(])(mkfs\S*|dd\s+\S*of=|diskutil\s+erase\S*|format\s+\w:)/, "Erases a disk"],
  [
    /(^|[\s;&|(])(rm|rmdir|unlink|shred|del|rd|Remove-Item)\s|\s-delete\b|\bxargs\s+(-\S+\s+)*rm\b/,
    "Deletes files",
  ],
  [
    /\bgit\s+(reset\s+.*--hard|clean\s+-\w*f|checkout\s+(--|\.)|restore\s|stash\s+(drop|clear)|branch\s+-D)/,
    "Throws changes away",
  ],
  [/\bgit\s+push\s.*(--force|\s-f\b|\s\+)/, "Replaces commits on the server"],
  [/\b(drop\s+(table|database|schema)|truncate\s+table|delete\s+from)\b/i, "Deletes data"],
  [/\bkubectl\s+.*\b(delete|drain)\b|\bhelm\s+(uninstall|delete)\b/, "Deletes in the cluster"],
  [
    /\b(docker|podman)\s+.*\b(rm|rmi|prune)\b|\b(docker|podman)[\s-]compose\s+.*down\s+.*-v/,
    "Deletes containers or images",
  ],
  [/\b(curl|wget)\b.*\|\s*(sudo\s+)?(ba|z|da)?sh\b/, "Runs what it downloads"],
  [/(^|[\s;&|(])(sudo|doas|runas)\s/, "Runs as administrator"],
  [
    /(^|[\s;&|(])(kill|pkill|killall|taskkill|Stop-Process)\s|\bxargs\s+(-\S+\s+)*kill\b/,
    "Ends programs",
  ],
  [/\b(npm|yarn|pnpm|cargo)\s+publish\b|\bmvnw?\s.*\bdeploy\b/, "Publishes"],
  [/\bch(mod|own)\s+-\w*R/, "Changes rights of many files"],
];
/** What of a command cannot be taken back, in a few words; the worst first. */
export const riskOf = (command: string): string => RISKS.find(([r]) => r.test(command))?.[1] ?? "";

/** A command as it may stand on the line: nothing in it is a key press. */
export function safeText(command: string): string {
  return [...command.replace(/\r\n?/g, "\n").trim()]
    .filter((c) => c === "\n" || (c >= " " && c !== "\u007f" && !(c >= "\u0080" && c < "\u00a0")))
    .join("");
}

/** What follows the word that asks, such as `/t`; null for any other line. */
export function askedWith(line: string, word: string): string | null {
  const t = line.trimStart();
  if (!word || !t.startsWith(word)) return null;
  const rest = t.slice(word.length);
  return /^\s/.test(rest) && rest.trim() ? rest.trim() : null;
}
