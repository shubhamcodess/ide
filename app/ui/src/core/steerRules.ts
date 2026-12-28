/**
 * From words to actions, by rule alone (northstar U7m, D-418). Nothing here
 * knows the window: it takes the words and what can be seen, and gives orders.
 * So the same rules are tried on recordings, without a window.
 *
 * A sentence is done as a whole or not at all: when one of its steps fits no
 * rule, none of them is an order. What deletes, runs, commits or pushes has no
 * rule here, and "send" counts only when it is said alone.
 */

export type What =
  | "panel"
  | "hide"
  | "scroll"
  | "folder"
  | "expand"
  | "collapse"
  | "file"
  | "line"
  | "agent"
  | "talk"
  | "stop"
  | "send"
  | "pick"
  | "back"
  | "forward"
  | "find"
  | "undo"
  | "quit";

export interface Order {
  what: What;
  /** The words it was made of. */
  said: string;
  /** What is meant, as it was said; none for "it" and "this file". */
  name?: string;
  /** "Java", "Kotlin": endings the file may have. */
  ends?: string[];
  /** "… in the payments folder". */
  within?: string;
  /** Said to be a file or a folder; none when it was not said. */
  sort?: "file" | "folder";
  n?: number;
  way?: "up" | "down" | "top" | "bottom";
  /** How far to scroll, in heights of what is seen. */
  far?: number;
  where?: Area;
  /** The view a panel is, or the words to look for. */
  id?: string;
}
export type Area = "files" | "code" | "agents";

export interface Spot {
  path: string;
  dir: boolean;
}
/** What the rules may know of the window. Paths begin at the open folder. */
export interface Seen {
  /** The rows of the tree, from the top down. */
  rows: Spot[];
  /** The chosen row. */
  on?: Spot;
  /** What the last order was about: "it". */
  last?: Spot;
  files: string[];
  folders: string[];
  /** So many choices stand there with a number. */
  choices: number;
}
export const NOTHING: Seen = { rows: [], files: [], folders: [], choices: 0 };

export interface Parsed {
  orders: Order[];
  /** The steps no rule knows, word for word. */
  lost: string[];
  /** It ends in the middle: more is to come. */
  open: boolean;
}

/* ---------- words ---------- */

const ONES =
  "zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen".split(
    " ",
  );
const TENS = "twenty thirty forty fifty sixty seventy eighty ninety".split(" ");
const NTH = "first second third fourth fifth sixth seventh eighth ninth".split(" ");
/** Where only a number can stand, these are one. */
const LIKE: Record<string, string> = {
  to: "2",
  too: "2",
  for: "4",
  fore: "4",
  tree: "3",
  won: "1",
  ate: "8",
  fourty: "40",
};

/** A number said in words or written; none when a word is no part of it. */
export function numberOf(text: string): number | undefined {
  const words = text
    .toLowerCase()
    .replace(/(\d),(?=\d{3}\b)/g, "$1")
    .split(/[\s-]+/)
    .filter(Boolean);
  if (!words.length) return undefined;
  let all = 0;
  let part = 0;
  let last = "";
  for (const said of words) {
    const w = LIKE[said] ?? said;
    if (w === "and" && last === "big") continue;
    const one = ONES.indexOf(w);
    const ten = TENS.indexOf(w);
    if (/^\d+$/.test(w)) {
      // "1 20" and "30 5", as recognisers write them.
      const n = Number(w);
      if (last === "digits" && part % 10 ** w.length !== 0) part = part * 10 ** w.length + n;
      else part += n;
      last = "digits";
    } else if (one >= 0) {
      // "one twenty five" is 125, "three four two" 342.
      if (last === "one") part = part * (one > 9 ? 100 : 10) + one;
      else part += one;
      last = "one";
    } else if (ten >= 0) {
      const n = (ten + 2) * 10;
      part = last === "one" ? part * 100 + n : part + n;
      last = "ten";
    } else if (w === "hundred") {
      part = (part || 1) * 100;
      last = "big";
    } else if (w === "thousand") {
      all += (part || 1) * 1000;
      part = 0;
      last = "big";
    } else return undefined;
  }
  return all + part;
}

const ENDS: [RegExp, string[]][] = [
  [/^java$/, ["java"]],
  [/^(kotlin|cotlin|kt)$/, ["kt", "kts"]],
  [/^xml$/, ["xml"]],
  [/^(yaml|yml|yamel)$/, ["yaml", "yml"]],
  [/^(json|jason)$/, ["json"]],
  [/^(sql|sequel)$/, ["sql"]],
  [/^properties$/, ["properties"]],
  [/^gradle$/, ["gradle", "kts"]],
  [/^(markdown|md)$/, ["md"]],
];
/** The tools one can name. The first one that fits counts. */
const PANELS: [RegExp, string, Area?][] = [
  [/^(files?|project|file tree|project tree|tree|explorer|file explorer)$/, "files", "files"],
  [/^(git )?(changes|commit)$/, "changes"],
  [/^(git )?log$/, "log"],
  [/^(terminal|shell|console)$/, "terminal"],
  [/^(problems?|errors?)$/, "problems"],
  [/^(structure|outline)$/, "structure"],
  [/^tests?$/, "tests"],
  [/^run$/, "run"],
  [/^(debug|debugger)$/, "debugger"],
  [/^(containers?|docker)$/, "containers"],
  [/^(kafka|cafka|kafka topics)$/, "kafka"],
  [/^kubernetes$/, "kube"],
  [/^(database|data base|db)$/, "database"],
  [/^spring$/, "spring"],
  [/^bookmarks?$/, "bookmarks"],
  [/^(pulls?|pull requests?)$/, "pulls"],
  [/^(to ?dos?|todo list)$/, "todo"],
  [/^agent activity$/, "activity"],
  [/^(ai )?(agents?|asian|agent's)$/, "agents", "agents"],
];
export const panelOf = (name: string) => PANELS.find(([r]) => r.test(name));

/** What recognisers make of the words of an order. */
const HEARD: [RegExp, string][] = [
  [/^(school|skull|scrawl|scroll it|role|roll) (?=up|down|to|the|a)/, "scroll "],
  [/^(expanded|expanding|expands|ex pand|x ?pand|spend|expense) /, "expand "],
  [/^(expanded|x ?pand|ex pand)$/, "expand"],
  [/^(collapsed|collapses|colapse|collapsing|call apps|collab) /, "collapse "],
  [/^(clothes|closed|clause) (?=the |it$)/, "close "],
  [/^(opened|opens|opening|hope in|oh pen) /, "open "],
  [/^(goto|go two|go too|got to|go through) /, "go to "],
  [/\b(lion|lying|lane) (?=number |\d)/, "line "],
  [/^(cent|sent|scent|sand)( it| that| the message)?$/, "send$2"],
  [/^(stock|stopped|stops)$/, "stop"],
];
/** What says nothing about the order. */
const POLITE =
  /^(?:please|now|okay|ok|and|then|so|just|also|next|after that|can you|could you|would you|will you|let's|let us|i want to|i want you to|i'd like to|we|kindly|hey|alright|all right|well)[,\s]+/;
const TAIL = /[,\s]+(?:please|now|for me|once|again|then|and|okay|ok|only|there|here)$/;

function bare(said: string): string {
  let t = said
    .toLowerCase()
    .replace(/[‘’]/g, "'")
    .replace(/[.,;:!?]+(?=\s|$)/g, "")
    .replace(/\s+(?:dot|point) (?=[a-z]+\b)/g, ".")
    .replace(/\s+/g, " ")
    .trim();
  for (let was = ""; was !== t; ) {
    was = t;
    t = t.replace(POLITE, "").replace(TAIL, "").trim();
  }
  for (const [from, to] of HEARD) t = t.replace(from, to);
  return t;
}

/** What a step names: the thing, its kind, and where it lies. */
function thing(text: string): Pick<Order, "name" | "ends" | "within" | "sort"> | undefined {
  let t = text.trim();
  let within: string | undefined;
  const place =
    /^(.+?) (?:in|inside|under|of|from) (?:the )?(.+?)(?: (?:folder|directory|package|module|service|project))?$/.exec(
      t,
    );
  if (place?.[1] && place[2]) {
    t = place[1];
    within = place[2];
  }
  t = t.replace(/^(?:the|a|an|my|our) /, "");
  if (/^(?:it|this|that|this one|that one|this row|the same)$/.test(t)) return { within };
  t = t.replace(/^(?:this|that) /, "");
  let sort: Order["sort"];
  let m = /^(?:(.*?) ?)?\b(folder|directory|package|module)$/.exec(t);
  if (!m) {
    const front = /^(folder|directory|package|module)(?: called| named)? (.+)$/.exec(t);
    if (front) m = [front[0], front[2], front[1]] as unknown as RegExpExecArray;
  }
  if (m) return { name: m[1]?.trim() || undefined, sort: "folder", within };
  const file = /^(?:(.*?) ?)?\b(file|class|interface|tab|enum|record)$/.exec(t);
  const front = /^(file|class|interface|enum|record)(?: called| named)? (.+)$/.exec(t);
  if (file || front) {
    sort = "file";
    t = (file ? file[1] : front?.[2])?.trim() ?? "";
  }
  // "order service java file", "the Kotlin file order mapper"
  const words = t.split(" ");
  for (const at of [words.length - 1, 0]) {
    const e = ENDS.find(([r]) => r.test(words[at] ?? ""))?.[1];
    if (!e || !(sort || words.length > 1)) continue;
    const left = words.filter((_, i) => i !== at).join(" ");
    return { name: left || undefined, ends: e, sort: "file", within };
  }
  return { name: t || undefined, sort, within };
}

type Rule = [what: What, example: string, fits: (t: string, seen: Seen) => Partial<Order> | null];
const words =
  (r: RegExp, make: (m: RegExpExecArray) => Partial<Order> | null = () => ({})) =>
  (t: string) => {
    const m = r.exec(t);
    return m ? make(m) : null;
  };
const named =
  (r: RegExp, more: (t: Partial<Order>) => Partial<Order> | null = (t) => t) =>
  (t: string) => {
    const m = r.exec(t);
    const it = m && thing(m[1] ?? "");
    return it ? more(it) : null;
  };

/** The table. The first rule that fits is the one. */
export const RULES: Rule[] = [
  [
    "quit",
    "stop listening",
    words(/^(?:stop|end|quit|finish) (?:listening|steering|voice control)$/),
  ],
  [
    "stop",
    "stop",
    words(
      /^(?:stop|full stop)$|^(?:stop|end|finish) (?:talking|dictating|dictation|writing|recording|the mic|the microphone)$/,
    ),
  ],
  ["send", "send", words(/^send(?: it| this| that| the message| message)?$/)],
  ["undo", "undo that", words(/^(?:undo|take back)(?: it| that| this)?$/)],
  [
    "pick",
    "number two",
    (t, seen) => {
      const m =
        /^(?:(?:pick|choose|select|take|open|go to) )?(?:the )?(number |option |choice )?(.+?)( one)?$/.exec(
          t,
        );
      if (!m?.[2] || (!m[1] && !seen.choices)) return null;
      const nth = NTH.indexOf(m[2]);
      const n = nth >= 0 ? nth + 1 : numberOf(m[2]);
      return n && n <= 9 ? { n } : null;
    },
  ],
  [
    "line",
    "go to line 30",
    words(
      /^(?:(?:go|jump|scroll|move|take me|come|get)(?: down| up)?(?: to| on)? )?(?:the )?line (?:number )?(.+)$|^go to (\S+(?: hundred.*)?)$/,
      (m) => {
        const n = numberOf(m[1] ?? m[2] ?? "");
        return n ? { n, where: "code" } : null;
      },
    ),
  ],
  [
    "scroll",
    "scroll down",
    (t) => {
      const m =
        /^(?:scroll|(page)|(?:go|jump|move) (?:back )?to the(?: very)?(?= (?:top|bottom|end|beginning|start)))\b(.*)$/.exec(
          t,
        );
      if (!m) return null;
      const o: Partial<Order> = { way: "down", far: 0.8 };
      if (m[1] && !/up|down/.test(m[2] ?? "")) return null;
      for (const w of (m[2] ?? "").split(" ").filter(Boolean)) {
        if (/^(up|down|top|bottom)$/.test(w)) o.way = w as Order["way"];
        else if (/^(end)$/.test(w)) o.way = "bottom";
        else if (/^(beginning|start)$/.test(w)) o.way = "top";
        else if (/^(little|bit|slightly)$/.test(w)) o.far = 0.3;
        else if (/^(lot|more|further|far)$/.test(w)) o.far = w === "lot" || w === "far" ? 2.4 : 0.8;
        else if (/^(files?|tree|project|folders?)$/.test(w)) o.where = "files";
        else if (/^(code|editor|class)$/.test(w)) o.where = "code";
        else if (/^(agents?|chat|conversation|answer)$/.test(w)) o.where = "agents";
        else if (!/^(the|to|a|in|of|very|page|panel|list|by|it|and|once)$/.test(w)) return null;
      }
      return o;
    },
  ],
  ["back", "go back", words(/^(?:go |navigate )?back$/)],
  ["forward", "go forward", words(/^(?:go |navigate )?forwards?$/)],
  [
    "talk",
    "click the mic",
    words(
      /^(?:click|press|tap|hit|push|start|use|turn on|switch on|open|enable)(?: on)?(?: the)? (?:mic|mike|mick|mick's|make|mix|microphone)(?: button| icon)?$|^(?:start |begin )?(?:talking|dictating|dictation|writing|a message|the message)$|^(?:talk|speak) to (?:the |my )?agents?$|^(?:write|dictate)(?: a| the)? message$/,
    ),
  ],
  [
    "agent",
    "open the agent panel",
    words(
      /^(?:open|show|go to|bring up|switch to|focus)(?: me)?(?: the| my| an)? (?:ai )?(?:agents?|agent's|asian)(?: panel| panels| window| chat| box| view| tab)?$/,
    ),
  ],
  [
    "hide",
    "close the terminal",
    words(
      /^(?:close|hide|shut)(?: the| my)? (.+?)( panel| view| window| tool| tab)?$/,
      (m): Partial<Order> | null => {
        if (/^search$/.test(m[1] ?? "")) return { id: "search" };
        const p = panelOf(m[1] ?? "");
        return p ? { id: p[1] } : null;
      },
    ),
  ],
  [
    "panel",
    "open the files panel",
    words(
      /^(?:open|show|go to|bring up|switch to|focus|expand)(?: me)?(?: up)?(?: the| my)? (.+?)( panel| view| window| tool| tab)?$/,
      (m): Partial<Order> | null => {
        const p = panelOf(m[1] ?? "");
        return p ? { id: p[1], where: p[2] } : null;
      },
    ),
  ],
  [
    "find",
    "search for refund",
    words(/^(?:search|look)(?: for)? (.+)$|^find (.+)$/, (m) => ({ id: m[1] ?? m[2] })),
  ],
  ["collapse", "collapse it", named(/^(?:collapse|fold)(?: (.+))?$/)],
  [
    "collapse",
    "close the billing folder",
    named(/^(?:close|shut) (.+)$/, (o) => (o.sort === "folder" ? o : null)),
  ],
  [
    "expand",
    "expand the billing folder",
    named(/^(?:expand|unfold|open up)(?: (.+))?$/, (o) => (o.sort === "file" ? null : o)),
  ],
  [
    "expand",
    "open the billing folder",
    named(/^open (.+)$/, (o) => (o.sort === "folder" ? o : null)),
  ],
  [
    "folder",
    "go to the billing folder",
    named(
      /^(?:go|jump|move|take me|navigate|come)(?: down| up| in)?(?: to| into)? (.+)$|^(?:select|show)(?: me)? (.+)$/,
      (o) => (o.sort === "folder" ? o : null),
    ),
  ],
  [
    "file",
    "open order service",
    named(
      /^(?:open|show me|show|go to|jump to|take me to|switch to|edit|select|navigate to)(?: up)? (.+)$/,
    ),
  ],
];

/** One step as an order. */
export function one(said: string, seen: Seen = NOTHING): Order | undefined {
  const t = bare(said);
  if (!t) return undefined;
  for (const [what, , fits] of RULES) {
    const o = fits(t, seen);
    if (o) return { what, said: said.trim(), ...o };
  }
}

/** With these a step begins. */
const BEGINS =
  /^(?:open|show|close|hide|go|goto|jump|scroll|page|expand|unfold|collapse|fold|click|press|tap|start|stop|send|find|search|pick|choose|select|undo|take|switch|navigate|line|number|bring|edit|please|then|and|now|talk|dictate|write)$/i;
/** More is to come after these. */
const HANGS =
  /(?:^|\s)(?:to|the|a|line|number|open|go|and|then|this|click|press|tap|search|find|for|in|show|close|hide|jump|please|java|kotlin|on|down to|called|named|hundred)$/i;

/** Whether what is named is there; what names nothing always is. */
const there = (o: Order, seen: Seen) =>
  !o.name || !/^(file|folder|expand|collapse)$/.test(o.what) || resolve(o, seen).length > 0;

/** The steps of a piece that has no pause in it. */
function steps(piece: string[], seen: Seen, depth = 0): Order[] | undefined {
  const whole = one(piece.join(" "), seen);
  if (whole && there(whole, seen) && whole.what !== "find") return [whole];
  let begun = false;
  if (depth < 12)
    for (let i = 1; i < piece.length; i++) {
      if (!BEGINS.test((piece[i] ?? "").replace(/\W+$/, ""))) continue;
      const left = one(piece.slice(0, i).join(" "), seen);
      if (!left || !there(left, seen)) continue;
      begun = true;
      const right = steps(piece.slice(i), seen, depth + 1);
      if (right) return [left, ...right];
    }
  // It began well and went on as no order does: that is not one long name.
  return whole && !(begun && !there(whole, seen)) ? [whole] : undefined;
}

/** The words as orders, from the first to the last. */
export function parse(text: string, seen: Seen = NOTHING): Parsed {
  const said = text.replace(/\s+/g, " ").trim();
  // At a comma or a full stop that is not in a name, when a new step begins there.
  const pieces: string[][] = [];
  let begins = true;
  for (const w of said.split(" ").filter(Boolean)) {
    const word = w.replace(/^\W+|\W+$/g, "");
    if (begins && (BEGINS.test(word) || !pieces.length)) pieces.push([w]);
    else pieces.at(-1)?.push(w);
    begins = /[,.;:!?]$/.test(w);
  }
  const orders: Order[] = [];
  const lost: string[] = [];
  for (const p of pieces) {
    // "and" or "okay" alone, before a pause.
    if (!bare(p.join(" ")) || /^(?:and|then|please|now|okay|ok|so)$/.test(bare(p.join(" "))))
      continue;
    const got = steps(p, seen);
    if (got) orders.push(...got);
    else lost.push(p.join(" "));
  }
  // It goes to somebody else, so it is said on its own.
  if (orders.length > 1) for (const o of orders.filter((x) => x.what === "send")) lost.push(o.said);
  const end = said.replace(/[.,;:!?]+$/, "");
  return {
    orders: lost.length ? [] : orders,
    lost,
    open: !!said && HANGS.test(end) && !/^(?:number|line) (?:to|for)$/i.test(end),
  };
}

/* ---------- names ---------- */

const key = (t: string) => t.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");
export const lastPart = (p: string) => p.slice(p.lastIndexOf("/") + 1);
const stem = (f: string) => (f.lastIndexOf(".") > 0 ? f.slice(0, f.lastIndexOf(".")) : f);

/** How many letters differ, two that changed places being one; more than `most` is not counted. */
function apart(a: string, b: string, most: number): number {
  if (Math.abs(a.length - b.length) > most) return most + 1;
  let before: number[] = [];
  let row = Array.from({ length: b.length + 1 }, (_, i) => i);
  for (let i = 1; i <= a.length; i++) {
    const next = [i];
    for (let j = 1; j <= b.length; j++) {
      const same = a[i - 1] === b[j - 1] ? 0 : 1;
      let d = Math.min((row[j] ?? 0) + 1, (next[j - 1] ?? 0) + 1, (row[j - 1] ?? 0) + same);
      if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1])
        d = Math.min(d, (before[j - 2] ?? 0) + 1);
      next.push(d);
    }
    before = row;
    row = next;
  }
  return row[b.length] ?? most + 1;
}

/** Letters that sound alike, also in Indian English: v and w, t and th, z and s. */
const sound = (k: string) =>
  k
    .replace(/ph/g, "f")
    .replace(/th/g, "t")
    .replace(/w/g, "v")
    .replace(/ck|q|c(?![eiy])/g, "k")
    .replace(/[zc]/g, "s")
    .replace(/j/g, "g")
    .replace(/(?!^)[aeiouyh]/g, "")
    .replace(/(.)\1+/g, "$1");

/** From 0 to 1: how likely one meant this name. */
export function alike(said: string, name: string): number {
  const a = key(said);
  const b = key(name);
  if (!a || !b) return 0;
  if (a === b) return 1;
  const long = Math.max(a.length, b.length);
  const near = 1 - apart(a, b, Math.floor(long * 0.4)) / long;
  const s = sound(a);
  // The same sounds in another writing: "cafca", "invoise".
  if (near >= 0.5 && s.length >= 3 && s === sound(b)) return Math.max(near, 0.9);
  // One plural more or less is the same name.
  if (`${a}s` === b || a === `${b}s`) return Math.max(near, 0.93);
  return near;
}

const LEAST = 0.8;
/** Nearer to each other than this, one is asked which is meant. */
const CLOSE = 0.03;
const MOST = 9;

/** What an order may mean, the likely ones first: one is it, more than one is a question. */
export function resolve(o: Order, seen: Seen): Spot[] {
  const fits = (s: Spot) =>
    (o.sort !== "file" || !s.dir) &&
    (o.sort !== "folder" || s.dir) &&
    (o.what !== "expand" || s.dir) &&
    (o.what !== "collapse" || s.dir) &&
    (o.what !== "folder" || s.dir) &&
    (!o.ends || o.ends.some((e) => s.path.toLowerCase().endsWith(`.${e}`))) &&
    (!o.within ||
      s.path
        .split("/")
        .slice(0, -1)
        .some((p) => alike(o.within ?? "", p) >= LEAST));
  if (!o.name) {
    // "it": the last one, else the chosen row; "this Java file": also the only one one can see.
    const now = [seen.last, seen.on].find((s): s is Spot => !!s && fits(s));
    if (now && (!o.ends || !now.dir)) return [now];
    if (o.what !== "file") {
      // "expand it", on a file: the folder it lies in.
      const f = seen.last ?? seen.on;
      const up =
        f && !f.dir && f.path.includes("/") ? f.path.slice(0, f.path.lastIndexOf("/")) : "";
      return up ? [{ path: up, dir: true }] : [];
    }
    if (o.sort !== "file") return [];
    const files = seen.rows.filter((r) => !r.dir && fits(r));
    const inside = seen.last?.dir
      ? files.filter((r) => r.path.startsWith(`${seen.last?.path}/`))
      : [];
    return (inside.length ? inside : files).slice(0, MOST);
  }
  const name = o.name;
  const shown = new Set(seen.rows.map((r) => r.path));
  const known = new Map<string, number>();
  const score = (path: string, dir: boolean) => {
    const base = lastPart(path);
    let s = known.get(base);
    if (s === undefined) {
      s = Math.max(alike(name, base), dir ? 0 : alike(name, stem(base)));
      known.set(base, s);
    }
    return s;
  };
  const all: { s: Spot; at: number }[] = [];
  const done = new Set<string>();
  const take = (path: string, dir: boolean) => {
    if (done.has(path)) return;
    done.add(path);
    const s = { path, dir };
    const n = score(path, dir);
    if (n < LEAST || !fits(s)) return;
    // Exactly the name before nearly the name; what one sees before what one does not;
    // and "open" is said of files, a folder is called one.
    const file = o.what === "file" && !dir;
    all.push({
      s,
      at: n + (n === 1 ? 0.1 : 0) + (shown.has(path) ? 0.06 : 0) + (file ? 0.1 : 0),
    });
  };
  for (const r of seen.rows) take(r.path, r.dir);
  if (o.sort !== "file" && o.what !== "file") for (const f of seen.folders) take(f, true);
  if (o.sort !== "folder") for (const f of seen.files) take(f, false);
  if (o.what === "file" && !o.sort) for (const f of seen.folders) take(f, true);
  all.sort((a, b) => b.at - a.at || a.s.path.length - b.s.path.length);
  const best = all[0]?.at ?? 0;
  return all
    .filter((x) => best - x.at < CLOSE)
    .slice(0, MOST)
    .map((x) => x.s);
}

/** The folders files lie in. */
export function foldersOf(files: readonly string[]): string[] {
  const out = new Set<string>();
  for (const f of files)
    for (let at = f.lastIndexOf("/"); at > 0; at = f.lastIndexOf("/", at - 1)) {
      const d = f.slice(0, at);
      if (out.has(d)) break;
      out.add(d);
    }
  return [...out];
}

/* ---------- when ---------- */

/** So long after the last word an order is done. */
export const PAUSE_MS = 300;
/** What ends in the middle, or fits no rule yet, may still go on. */
export const WAIT_MS = 1100;

/** Whether what was heard is to be done now; `end`: nothing follows. */
export function due(p: Parsed, quiet: number, end: boolean): boolean {
  if (end) return true;
  return quiet >= (p.orders.length && !p.open ? PAUSE_MS : WAIT_MS);
}

/** So long a pause sets an order apart from the words of a message. */
export const APART_MS = 600;
const ALONE: [RegExp, What][] = [
  [/^(?:stop|stock|stopped|stop (?:talking|writing|dictating|the mic|the microphone))$/, "stop"],
  [/^(?:send|send it|send the message)$/, "send"],
  [/^(?:back to steering|stop listening)$/, "stop"],
];
/**
 * While one writes, an order counts only when it was said alone after a pause.
 * `before` is what stood there at that pause. Gives the message without it.
 */
export function alone(before: string, now: string): { what: What; keep: string } | undefined {
  const w = (t: string) => t.trim().split(/\s+/).filter(Boolean);
  const all = w(now);
  const had = w(before);
  const tail = all.slice(had.length);
  if (!tail.length || tail.length > 3) return undefined;
  // What was heard before may be written a little otherwise now, but it is the same.
  const last = had.length ? key(had.at(-1) ?? "") : "";
  if (last && key(all[had.length - 1] ?? "") !== last) return undefined;
  const t = key2(tail.join(" "));
  const what = ALONE.find(([r]) => r.test(t))?.[1];
  return what && { what, keep: now.trimEnd().slice(0, cut(now, tail.length)).trimEnd() };
}
const key2 = (t: string) =>
  t
    .toLowerCase()
    .replace(/[^\p{L}\p{N} ]/gu, "")
    .replace(/\s+/g, " ")
    .trim();
/** Where the last `n` words begin. */
function cut(text: string, n: number): number {
  const m = [...text.matchAll(/\S+/g)];
  return m[m.length - n]?.index ?? 0;
}
