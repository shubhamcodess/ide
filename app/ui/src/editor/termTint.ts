/**
 * Colours for what programs print plain: `kubectl` and many others never
 * colour their tables, and a bare shell prompt has none. Read from the text of
 * one line; nothing the shell or a program sees changes.
 */
export type Tone = "good" | "warn" | "bad" | "head" | "key" | "text" | "value" | "path" | "dim";
export interface Tint {
  start: number;
  end: number;
  tone: Tone;
}

const PROMPT =
  /^((?:\([^)]*\) )?[\w.-]+@[\w.-]+)([ :])(.*?) ?([%$#]) (?=\S)|^()()()([$%❯➜]) (?=\S)/;
const PROMPT_EMPTY = /^((?:\([^)]*\) )?[\w.-]+@[\w.-]+)([ :])(.*?) ?([%$#])\s*$/;
const GOOD =
  /^(Running|Ready|Completed?|Succeeded|Active|Bound|Available|Healthy|Synced|Normal|Created|True|Up|deployed|PASSED|OK)$/;
const WARN =
  /^(Pending|ContainerCreating|PodInitializing|Init:\d+\/\d+|Terminating|Unknown|Warning|Progressing|OutOfSync|Released|NotReady,SchedulingDisabled|Ready,SchedulingDisabled|Paused|Restarting|SKIPPED)$/;
const BAD =
  /^(CrashLoopBackOff|Error|Failed|ErrImagePull|ImagePullBackOff|InvalidImageName|OOMKilled|Evicted|NotReady|Lost|Degraded|False|CreateContainer\w*Error|RunContainerError|Init:(Error|CrashLoopBackOff|OOMKilled)|BackOff|Unhealthy|DeadlineExceeded|FAILED|(Failed|Err)[A-Z]\w*)$/;
const LEVEL = /(?<![\w./-])(FATAL|SEVERE|ERROR|WARN(?:ING)?|INFO|DEBUG|TRACE)(?![\w./-])/;
const STAMP =
  /^\[?\d{4}-\d\d-\d\d[T ]\d\d:\d\d(?::\d\d)?(?:[.,]\d+)?(?:Z|[+-]\d\d:?\d\d)?\]?(?=\s|$)/;
/** Longer lines are data, not something to read. */
const LONGEST = 2000;

/** A command as it stands behind a prompt, also while it is typed. */
function command(text: string, from: number, add: (s: number, e: number, tone: Tone) => void) {
  let first = true;
  for (const m of text
    .slice(from)
    .matchAll(/"(?:[^"\\]|\\.)*"?|'[^']*'?|&&|\|\|?|;|[^\s"'|;&]+|&/g)) {
    const s = from + m.index;
    const e = s + m[0].length;
    if (/^(&&?|\|\|?|;)$/.test(m[0])) {
      add(s, e, "dim");
      first = true;
    } else if (/^["']/.test(m[0])) {
      add(s, e, "text");
      first = false;
    } else if (first && /^\w+=/.test(m[0])) add(s, s + m[0].indexOf("="), "key");
    else if (first) {
      add(s, e, "good");
      // `sudo` and its like: the command is the next word.
      first = /^(sudo|time|env|nohup|exec|watch)$/.test(m[0]);
    } else if (/^--?[A-Za-z]/.test(m[0])) {
      const is = m[0].indexOf("=");
      add(s, is > 0 ? s + is : e, "value");
    }
  }
}

export function tintsIn(raw: string): Tint[] {
  const text = raw.trimEnd();
  const out: Tint[] = [];
  if (!text || text.length > LONGEST) return out;
  const add = (start: number, end: number, tone: Tone) => {
    if (end > start) out.push({ start, end, tone });
  };

  const p = PROMPT.exec(raw) ?? PROMPT_EMPTY.exec(raw);
  if (p) {
    const who = p[1]?.length ?? 0;
    const at = who + (p[2]?.length ?? 0);
    add(0, who, "good");
    add(at, at + (p[3]?.length ?? 0), "path");
    const sign = p[0].search(/[%$#❯➜]\s*$/);
    add(sign, sign + 1, "dim");
    command(text, p[0].length, add);
    return out;
  }

  const wrong =
    /^(error|fatal|Error from server(?: \(\w+\))?|Unable to connect to the server)(?=:)/i.exec(
      text,
    );
  if (wrong) {
    add(0, wrong[0].length, "bad");
    return out;
  }

  // A table: columns with two spaces or more between them.
  const cells = [...text.matchAll(/\S+(?: \S+)*/g)];
  if (cells.length > 1 && /^[A-Z][A-Z0-9 _()%/#-]*$/.test(text)) {
    add(0, text.length, "head");
    return out;
  }
  const stamp = STAMP.exec(text);
  if (stamp) add(0, stamp[0].length, "dim");
  const level = LEVEL.exec(text);
  if (level) {
    const w = level[1] ?? "";
    const tone = /^(FATAL|SEVERE|ERROR)$/.test(w)
      ? "bad"
      : w.startsWith("WARN")
        ? "warn"
        : w === "INFO"
          ? "good"
          : "dim";
    add(level.index, level.index + w.length, tone);
  }
  if (stamp || level) return out;

  if (cells.length > 2) {
    // A job that is done has nothing ready any more, and that is right.
    const over = cells.some((c) => /^(Completed|Succeeded)$/.test(c[0]));
    for (const [i, c] of cells.entries()) {
      const word = c[0];
      const end = c.index + word.length;
      const of = /^(\d+)\/(\d+)$/.exec(word);
      if (of) {
        const [have, want] = [Number(of[1]), Number(of[2])];
        add(c.index, end, !want || over ? "dim" : have >= want ? "good" : have ? "warn" : "bad");
      } else if (i && GOOD.test(word)) add(c.index, end, "good");
      else if (WARN.test(word)) add(c.index, end, "warn");
      else if (i && BAD.test(word)) add(c.index, end, "bad");
      else if (/^(<none>|<unknown>|-)$/.test(word) || /^(\d+[dhmsy])+$/.test(word))
        add(c.index, end, "dim");
    }
    if (out.length) return out;
  }

  // YAML, JSON and what `describe` writes: a name, then its value.
  const key =
    /^(\s*(?:- )*)("(?:[^"\\]|\\.)*"|[A-Za-z_][\w./-]*|[A-Z]\w+(?: [A-Z]\w+){1,2}(?=:\s{2})):(?=\s|$)/.exec(
      text,
    );
  if (key) {
    const s = (key[1] ?? "").length;
    add(s, s + (key[2] ?? "").length, "key");
    const rest = key[0].length;
    const v = /^\s*(\S.*?),?$/.exec(text.slice(rest));
    const word = v?.[1] ?? "";
    const at = rest + text.slice(rest).indexOf(word);
    if (/^".*"$|^'.*'$/.test(word)) add(at, at + word.length, "text");
    else if (/^(true|false|null|-?\d+(\.\d+)?)$/.test(word)) add(at, at + word.length, "value");
    else if (GOOD.test(word)) add(at, at + word.length, "good");
    else if (WARN.test(word)) add(at, at + word.length, "warn");
    else if (BAD.test(word)) add(at, at + word.length, "bad");
  }
  return out;
}
