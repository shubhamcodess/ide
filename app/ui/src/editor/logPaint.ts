/**
 * Colours for what programs print: the program's own when it writes some,
 * else what every Java developer reads in it: time, level, logger, exceptions,
 * frames, what Maven, Gradle and test runners say at the end.
 */
import { linksIn } from "./termLinks";

export type Link =
  | { kind: "web"; url: string }
  | { kind: "file"; path: string; line: number; col?: number }
  | { kind: "class"; name: string; line: number };
export interface Piece {
  text: string;
  /** Class names: `log-time`, `log-error`, `ansi-red`… */
  cls?: string;
  link?: Link;
}

// biome-ignore lint/suspicious/noControlCharactersInRegex: colours a program writes start with one
const CODES = /\u001b\[([0-9;?]*)([A-Za-z])/g;
export const plain = (text: string) => text.replace(CODES, "").replace(/\r/g, "");

const NAMES = ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"];
/** The program's own colours, or null when it writes none. */
function ansi(text: string): Piece[] | null {
  if (!text.includes("\u001b[")) return null;
  const out: Piece[] = [];
  let colour = "";
  let bold = false;
  let dim = false;
  let at = 0;
  const say = (t: string) => {
    if (!t) return;
    const cls = [colour && `ansi-${colour}`, bold && "log-bold", dim && "log-dim"]
      .filter(Boolean)
      .join(" ");
    out.push(cls ? { text: t, cls } : { text: t });
  };
  for (const m of text.matchAll(CODES)) {
    say(text.slice(at, m.index));
    at = m.index + m[0].length;
    if (m[2] !== "m") continue;
    const codes = (m[1] || "0").split(";").map(Number);
    for (let i = 0; i < codes.length; i++) {
      const c = codes[i] ?? 0;
      if (c === 0) {
        colour = "";
        bold = dim = false;
      } else if (c === 1) bold = true;
      else if (c === 2) dim = true;
      else if (c === 22) bold = dim = false;
      else if (c === 39) colour = "";
      else if (c >= 30 && c < 38) colour = NAMES[c - 30] ?? "";
      else if (c >= 90 && c < 98) colour = NAMES[c - 90] ?? "";
      // 256 colours and true colour: their numbers are not codes of their own.
      else if (c === 38 || c === 48) i += codes[i + 1] === 5 ? 2 : 4;
    }
  }
  say(text.slice(at));
  return out;
}

const TIME =
  /^(?:\d{4}-\d\d-\d\d[T ])?\d\d:\d\d:\d\d(?:[.,]\d{1,9})?(?:Z|[+-]\d\d:?\d\d)?(?=\s|$|\])/;
export const LEVEL = /\b(TRACE|DEBUG|INFO|WARN(?:ING)?|ERROR|FATAL|SEVERE)\b/;
const FRAME = /^(\s*at )((?:[\w.-]+(?:@[\w.-]+)?\/{1,2})?)([\w.$<>]+)\(([^)]*)\)(.*)$/;
const THROWN =
  /^(\s*(?:Caused by: |Suppressed: |Exception in thread "[^"]*" )?)((?:[\w$]+\.)+[A-Z][\w$]*(?:Exception|Error|Failure|Throwable)[\w$]*)(:?)(.*)$/;
const LIBRARY =
  /^(?:java|javax|jakarta|jdk|sun|com\.sun|kotlin|kotlinx|org\.(?:springframework|apache|junit|testng|mockito|hibernate|aspectj|gradle|assertj|hamcrest|opentest4j|slf4j|codehaus|eclipse|jetbrains)|ch\.qos|com\.(?:zaxxer|fasterxml|intellij)|net\.bytebuddy|io\.(?:netty|micrometer|undertow)|reactor|junit|worker\.org)\./;

/** Classes made while it runs have no source to look at either. */
const inLibrary = (method: string, source: string) =>
  LIBRARY.test(method) || source === "<generated>";
const OMITTED = /^\s*\.\.\. \d+ (?:more|common frames omitted)/;
/** A line of a stack trace that is in a library, which folds away. */
export function isLibraryFrame(text: string): boolean {
  if (OMITTED.test(text)) return true;
  const m = FRAME.exec(text);
  return !!m && inLibrary(m[3] ?? "", m[4] ?? "");
}

const levelClass = (l: string) =>
  /^(ERROR|FATAL|SEVERE)$/.test(l)
    ? "log-error"
    : /^WARN/.test(l)
      ? "log-warn"
      : l === "INFO"
        ? "log-info"
        : "log-dim";

function linked(text: string, cls?: string): Piece[] {
  // Most lines have neither an address nor a file: they cost one look.
  if (!/[.:]/.test(text)) return [cls ? { text, cls } : { text }];
  const out: Piece[] = [];
  let at = 0;
  const say = (t: string, link?: Link) => {
    if (t) out.push({ text: t, ...(cls ? { cls } : {}), ...(link ? { link } : {}) });
  };
  for (const l of linksIn(text)) {
    if (l.kind === "file" && !/^(?:\/|[A-Za-z]:)/.test(l.path)) continue;
    if (l.kind !== "file" && l.kind !== "web") continue;
    say(text.slice(at, l.start));
    say(
      text.slice(l.start, l.end),
      l.kind === "web"
        ? { kind: "web", url: l.url }
        : { kind: "file", path: l.path, line: l.line ?? 1, ...(l.col ? { col: l.col } : {}) },
    );
    at = l.end;
  }
  say(text.slice(at));
  return out.length ? out : [{ text, ...(cls ? { cls } : {}) }];
}

/** One line in pieces. `level` is what the daemon read in it, if it did. */
export function paint(raw: string, level?: string): Piece[] {
  const own = ansi(raw);
  // Its colours stay; a file or an address in it opens all the same.
  if (own) return own.flatMap((p) => linked(p.text, p.cls));
  const text = raw.replace(/\r/g, "");
  if (OMITTED.test(text)) return [{ text, cls: "log-dim" }];
  const frame = FRAME.exec(text);
  if (frame) {
    const [, at = "", module = "", method = "", source = "", rest = ""] = frame;
    const lib = inLibrary(method, source);
    const cls = lib ? "log-dim" : "log-own";
    const line = Number(/:(\d+)$/.exec(source)?.[1] ?? 0);
    // `com.corp.A$B.lambda$run$0` is in `com.corp.A`.
    const owner = method.slice(0, method.lastIndexOf(".")).split("$")[0] ?? "";
    return [
      { text: at + module, cls: "log-dim" },
      { text: `${method}(`, cls },
      line && !lib
        ? { text: source, cls, link: { kind: "class", name: owner, line } }
        : { text: source, cls },
      { text: ")", cls },
      ...(rest ? [{ text: rest, cls: "log-dim" }] : []),
    ];
  }
  const thrown = THROWN.exec(text);
  if (thrown)
    return [
      ...(thrown[1] ? [{ text: thrown[1], cls: "log-error" }] : []),
      { text: thrown[2] ?? "", cls: "log-error log-bold" },
      { text: `${thrown[3]}${thrown[4]}`, cls: "log-error" },
    ].filter((p) => p.text);

  // Maven: `[INFO] …`, and what it says at the end.
  const maven = /^\[(INFO|WARNING|ERROR|DEBUG)\]( ?)(.*)$/.exec(text);
  if (maven) {
    const [, l = "", gap = "", rest = ""] = maven;
    const head: Piece = { text: `[${l}]${gap}`, cls: levelClass(l) };
    if (/^-{5,}/.test(rest) && !/[a-z]/i.test(rest)) return [head, { text: rest, cls: "log-dim" }];
    const said = verdict(rest);
    if (said) return [head, { text: rest, cls: said }];
    if (/^-+[<( ].*[>) ]-+$/.test(rest)) return [head, { text: rest, cls: "log-name" }];
    return [head, ...linked(rest, l === "ERROR" ? "log-error" : undefined)];
  }
  const said = verdict(text);
  if (said) return [{ text, cls: said }];
  if (/^> Task /.test(text)) return [{ text, cls: "log-name" }];

  // A log line: time, level, thread and logger, then what it says.
  const time = TIME.exec(text)?.[0] ?? "";
  const word = LEVEL.exec(text.slice(0, 80));
  if (!word || (!time && word.index > 12)) return linked(text, level ? toneOf(level) : undefined);
  const out: Piece[] = [];
  if (time) out.push({ text: time, cls: "log-time" });
  const l = word[1] ?? "";
  const before = text.slice(time.length, word.index);
  if (before) out.push({ text: before, cls: "log-dim" });
  out.push({ text: l, cls: levelClass(l) });
  let rest = text.slice(word.index + l.length);
  // Spring Boot: ` 4711 --- [app] [main] c.c.shop.Orders      : text`; Logback: ` c.c.Orders - text`
  const logger = /^(.*?[\s\]])([\w$[\]./-]*[\w\]/])(\s*(?: : | --? |: ))/.exec(rest);
  if (logger && !/\s\S+\s\S+\s\S+\s\S+\s/.test((logger[1] ?? "").replace(/\[[^\]]*\]|---/g, ""))) {
    out.push(
      { text: logger[1] ?? "", cls: "log-dim" },
      { text: logger[2] ?? "", cls: "log-name" },
      { text: logger[3] ?? "", cls: "log-dim" },
    );
    rest = rest.slice(logger[0].length);
  }
  const tone = toneOf(l);
  out.push(...linked(rest, tone));
  return out.filter((p) => p.text);
}
const toneOf = (level: string) =>
  /^(error|fatal|severe)$/i.test(level)
    ? "log-error"
    : /^warn/i.test(level)
      ? "log-warn"
      : undefined;

export interface JsonLog {
  pieces: Piece[];
  /** The stack trace it carries, line by line. */
  trace: string[];
  /** Everything in it, written out. */
  whole: string[];
}
const deep = (v: unknown, key: string): unknown =>
  key in Object(v)
    ? (v as Record<string, unknown>)[key]
    : key
        .split(".")
        .reduce<unknown>((at, k) => (at as Record<string, unknown> | undefined)?.[k], v);
const firstText = (v: unknown, keys: string[]) => {
  for (const k of keys) {
    const x = deep(v, k);
    if (typeof x === "string" || typeof x === "number") return String(x);
  }
  return "";
};
/** A log line written as JSON, said the way other log lines are; null when it is none. */
export function jsonLog(text: string): JsonLog | null {
  if (!/^\s*\{/.test(text)) return null;
  let v: unknown;
  try {
    v = JSON.parse(text);
  } catch {
    return null;
  }
  const says = firstText(v, ["message", "msg", "@message"]);
  const level = firstText(v, ["level", "severity", "log.level", "levelname"]).toUpperCase();
  if (!says || !level) return null;
  const time = firstText(v, ["@timestamp", "timestamp", "time", "ts"]);
  const logger = firstText(v, ["logger_name", "logger", "log.logger", "loggerName"]);
  const trace = firstText(v, ["stack_trace", "exception", "error.stack_trace"]);
  return {
    pieces: [
      ...(time ? [{ text: `${time} `, cls: "log-time" }] : []),
      { text: level, cls: levelClass(level) },
      ...(logger ? [{ text: ` ${logger}`, cls: "log-name" }] : []),
      { text: " : ", cls: "log-dim" },
      ...linked(says.replace(/\s*\n\s*/g, " "), toneOf(level)),
    ],
    trace: trace ? trace.replace(/\r/g, "").trimEnd().split("\n") : [],
    whole: JSON.stringify(v, null, 2).split("\n"),
  };
}

const HEAD = /^(?:[\w$]+\.)+[\w$]*(?:Exception|Error|Throwable)\b/;
/** The level a line names itself, also as `level=error`, `[warn]` or in JSON; "" when none. */
export function levelOf(text: string): string {
  const m =
    LEVEL.exec(text.slice(0, 160)) ??
    /(?:\blevel=|"(?:level|severity|log\.level)"\s*:\s*)"?(\w+)/.exec(text.slice(0, 400)) ??
    /\[(trace|debug|info|warn(?:ing)?|error|crit|emerg|fatal)\]/i.exec(text.slice(0, 80));
  const l = (m?.[1] ?? "").toUpperCase();
  return /^WARN/.test(l) ? "WARN" : /^(CRIT|EMERG|SEVERE|FATAL|ERROR|ERR)/.test(l) ? "ERROR" : l;
}
/** Its own level, or for a stack trace the one of the entry `before` it. */
export function levelIn(text: string, before?: string): string | undefined {
  return /^\s|^(?:Caused by|Suppressed): /.test(text) || HEAD.test(text)
    ? before
    : levelOf(text) || undefined;
}

/** The same pieces with every place where `q` (lower case) stands marked. */
export function mark(pieces: Piece[], q: string): (Piece & { hit?: boolean })[] {
  if (!q) return pieces;
  return pieces.flatMap((p) => {
    const low = p.text.toLowerCase();
    const out: (Piece & { hit?: boolean })[] = [];
    let at = 0;
    for (let i = low.indexOf(q); i >= 0; i = low.indexOf(q, at)) {
      if (i > at) out.push({ ...p, text: p.text.slice(at, i) });
      out.push({ ...p, text: p.text.slice(i, i + q.length), hit: true });
      at = i + q.length;
    }
    if (at < p.text.length) out.push({ ...p, text: p.text.slice(at) });
    return out;
  });
}

/** The end of a build or of its tests, in the colour of how it went. */
function verdict(text: string): string | undefined {
  if (/^BUILD SUCCESS/.test(text)) return "log-ok log-bold";
  if (/^BUILD FAIL/.test(text) || /^FAILURE: /.test(text)) return "log-error log-bold";
  const t = /^Tests run: (\d+), Failures: (\d+), Errors: (\d+)/.exec(text);
  if (t) return Number(t[2]) + Number(t[3]) ? "log-error" : "log-ok";
  return undefined;
}

function lastOf<T>(list: T[], is: (x: T) => boolean): number {
  let i = list.length - 1;
  while (i >= 0 && !is(list[i] as T)) i--;
  return i;
}

/** The reason in the last lines of a program that ended by itself: what it says, and where. */
export function whyEnded(lines: { n: number; text: string }[]): { n: number; text: string } | null {
  const last = lines.slice(-600).map((l) => ({ n: l.n, text: plain(l.text) }));
  // Spring Boot explains some failures in words: those are better than the exception.
  const said = lastOf(last, (l) => /^APPLICATION FAILED TO START/.test(l.text));
  if (said >= 0) {
    const at = last.findIndex((l, i) => i > said && /^Description:/.test(l.text));
    const words = at < 0 ? undefined : last.slice(at + 1).find((l) => l.text.trim());
    if (words) return { n: words.n, text: words.text.trim() };
  }
  // The last cause of the last exception is the first thing that went wrong.
  const at = lastOf(last, (l) => THROWN.test(l.text) && !/^\s*Suppressed: /.test(l.text));
  const line = last[at];
  const m = line && THROWN.exec(line.text);
  if (!line || !m) return null;
  const name = (m[2] ?? "").split(".").pop() ?? "";
  const words = (m[4] ?? "").trim();
  return { n: line.n, text: words ? `${words} (${name})` : name };
}
