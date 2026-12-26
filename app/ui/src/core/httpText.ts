/** Texts of HTTP requests: addresses with parameters, curl both ways, JSON and XML laid out. */

export interface Pair {
  name: string;
  value: string;
  /** Unticked ones stay in the list and are not sent. */
  on: boolean;
  /** The value is the path of a file. */
  file?: boolean;
  /** The type of a part in a form with files, when it has one of its own. */
  type?: string;
}
/** A request as it is kept; the daemon has the same. */
export interface Req {
  id: string;
  name: string;
  group: string;
  place: string;
  /** The application it goes to; the address is then a path. */
  run: string;
  method: string;
  url: string;
  /** Parameters that are not sent now. */
  off: Pair[];
  /** Values for `{names}` in the path. */
  path: Record<string, string>;
  headers: Pair[];
  auth: { kind: string; user: string; name: string; secret: string; query: boolean };
  body: { kind: string; text: string; fields: Pair[] };
  follow: boolean;
}
/** Stands for a secret that the daemon keeps and does not show. */
export const KEPT = "(kept)";

export const pair = (name = "", value = ""): Pair => ({ name, value, on: true });
export const blank = (more: Partial<Req> = {}): Req => ({
  id: "",
  name: "",
  group: "",
  place: "",
  run: "",
  method: "GET",
  url: "",
  off: [],
  path: {},
  headers: [],
  auth: { kind: "none", user: "", name: "", secret: "", query: false },
  body: { kind: "none", text: "", fields: [] },
  follow: true,
  ...more,
});

// --- the address --------------------------------------------------------------

const cutUrl = (url: string) => {
  const m = /^([^?#]*)(?:\?([^#]*))?(#.*)?$/s.exec(url);
  return { path: m?.[1] ?? url, query: m?.[2] ?? "", end: m?.[3] ?? "" };
};
const read = (t: string) => {
  try {
    return decodeURIComponent(t.replace(/\+/g, " "));
  } catch {
    return t;
  }
};
/** Only what would end the value; the daemon encodes the rest. */
const write = (t: string) => t.replace(/[%&#+]/g, (c) => encodeURIComponent(c));

export const paramsOf = (url: string): Pair[] => {
  const { query } = cutUrl(url);
  if (!query) return [];
  return query.split("&").map((p) => {
    const at = p.indexOf("=");
    return at < 0 ? pair(read(p)) : pair(read(p.slice(0, at)), read(p.slice(at + 1)));
  });
};
export function withParams(url: string, rows: Pair[]): string {
  const { path, end } = cutUrl(url);
  const q = rows
    .map((r) => write(r.name).replace(/=/g, "%3D") + (r.value ? `=${write(r.value)}` : ""))
    .join("&");
  return path + (rows.length ? `?${q}` : "") + end;
}

/** The names in the path that need a value: `{id}`, not the variable `{{id}}`. */
export function namesIn(url: string): string[] {
  const path = cutUrl(url).path.replace(/\{\{[^}]*\}\}/g, "");
  const names = [...path.matchAll(/\{\*?([^{}:]+)(?::(?:[^{}]|\{[^{}]*\})*)?\}/g)];
  return [...new Set(names.map((m) => m[1] ?? ""))].filter(Boolean);
}

// --- laid out -----------------------------------------------------------------

/**
 * JSON on lines of its own; anything else as it came. The text itself is moved,
 * never read into numbers: an id with 19 digits stays what it is.
 */
export function pretty(text: string): string {
  if (!/^\s*[[{]/.test(text)) return text;
  try {
    JSON.parse(text);
  } catch {
    return text;
  }
  const out: string[] = [];
  let depth = 0;
  const line = () => `\n${"  ".repeat(depth)}`;
  for (const [t] of text.matchAll(/"(?:[^"\\]|\\.)*"|[{[]\s*[}\]]|[{}[\],:]|[^\s{}[\],:"]+/g)) {
    if (t === "{" || t === "[") {
      depth++;
      out.push(t, line());
    } else if (t === "}" || t === "]") {
      depth--;
      out.push(line(), t);
    } else if (t === ",") out.push(t, line());
    else if (t === ":") out.push(": ");
    else out.push(/^[{[]/.test(t) ? t.replace(/\s/g, "") : t);
  }
  return out.join("");
}

/** Why a text is no JSON; nothing when it is, or when variables stand in it. */
export function notJson(text: string): string {
  if (!text.trim()) return "";
  try {
    JSON.parse(text.replace(/\{\{[\w.-]+\}\}/g, "0"));
    return "";
  } catch (e) {
    return e instanceof Error ? e.message.replace(/^JSON\.parse: |^JSON Parse error: /, "") : "";
  }
}

/** XML with one element on a line. A text with words between its tags is left alone. */
export function prettyXml(text: string): string {
  const parts = text.match(/<!\[CDATA\[[\s\S]*?\]\]>|<!--[\s\S]*?-->|<[^>]+>|[^<]+/g);
  if (!parts || !/^\s*</.test(text)) return text;
  const out: string[] = [];
  let depth = 0;
  /** What the line before was: an opening tag may take its text and its end beside it. */
  let last: "open" | "text" | "" = "";
  for (const p of parts) {
    if (!p.trim()) continue;
    const pad = "  ".repeat(Math.max(0, depth));
    if (!p.startsWith("<") || p.startsWith("<![CDATA[")) {
      if (last !== "open") return text;
      out[out.length - 1] += p.trim();
      last = "text";
    } else if (p.startsWith("</")) {
      depth--;
      if (last) out[out.length - 1] += p;
      else out.push("  ".repeat(Math.max(0, depth)) + p);
      last = "";
    } else {
      if (last === "text") return text;
      out.push(pad + p);
      const opens = !/^<[?!]/.test(p) && !p.endsWith("/>");
      if (opens) depth++;
      last = opens ? "open" : "";
    }
  }
  return depth === 0 ? out.join("\n") : text;
}

export type Kind = "json" | "xml" | "yaml" | "text";
export const kindOf = (type: string, text: string): Kind =>
  /json/i.test(type) || (/^\s*[[{]/.test(text) && !notJson(text))
    ? "json"
    : /xml|html/i.test(type)
      ? "xml"
      : "text";
/** HTML stays as it came: moving its tags would change what it shows. */
export const laidOut = (type: string, text: string) =>
  /html/i.test(type) ? text : kindOf(type, text) === "xml" ? prettyXml(text) : pretty(text);

// --- curl ---------------------------------------------------------------------

/** The words of a command line, as a shell reads them. */
export function shellWords(text: string): string[] {
  const out: string[] = [];
  let word = "";
  let any = false;
  const t = text.replace(/\\\r?\n/g, " ").replace(/\^\r?\n/g, " ");
  for (let i = 0; i < t.length; i++) {
    const c = t[i] ?? "";
    if (/\s/.test(c)) {
      if (any) out.push(word);
      word = "";
      any = false;
      continue;
    }
    any = true;
    if (c === "'" || (c === "$" && t[i + 1] === "'")) {
      const dollar = c === "$";
      if (dollar) i++;
      for (i++; i < t.length && t[i] !== "'"; i++) {
        if (dollar && t[i] === "\\") {
          i++;
          const n = t[i] ?? "";
          const hex = n === "u" ? t.slice(i + 1, i + 5) : n === "x" ? t.slice(i + 1, i + 3) : "";
          if (hex) i += hex.length;
          word += hex
            ? String.fromCharCode(Number.parseInt(hex, 16))
            : (({ n: "\n", t: "\t", r: "\r" } as Record<string, string>)[n] ?? n);
        } else word += t[i];
      }
    } else if (c === '"') {
      for (i++; i < t.length && t[i] !== '"'; i++) {
        if (t[i] === "\\" && /["\\$`]/.test(t[i + 1] ?? "")) i++;
        word += t[i];
      }
    } else if (c === "\\") word += t[++i] ?? "";
    else word += c;
  }
  if (any) out.push(word);
  return out;
}

/** A request from a curl command, as browsers and API pages give it; `null` when it is none. */
export function fromCurl(text: string): Req | null {
  const words = shellWords(text.trim().replace(/^\$\s+/, ""));
  if (!/^curl(\.exe)?$/.test(words[0] ?? "")) return null;
  const r = blank({ follow: false });
  let method = "";
  let get = false;
  const data: string[] = [];
  const WITH =
    /^(-[XHduFbAeomxT]|--(request|header|data(-raw|-binary|-ascii|-urlencode)?|json|user|form(-string)?|cookie|user-agent|referer|url|output|max-time|connect-timeout|proxy|cacert|cert|key))$/;
  for (let i = 1; i < words.length; i++) {
    let w = words[i] ?? "";
    let v = "";
    const long = /^(--[\w-]+)=([\s\S]*)$/.exec(w);
    const short = /^(-[XHduFbAe])([\s\S]+)$/.exec(w);
    if (long) [, w = "", v = ""] = long;
    else if (short && !w.startsWith("--")) [, w = "", v = ""] = short;
    else if (WITH.test(w)) v = words[++i] ?? "";
    if (w === "-X" || w === "--request") method = v.toUpperCase();
    else if (w === "-H" || w === "--header") {
      const at = v.indexOf(":");
      if (at > 0) r.headers.push(pair(v.slice(0, at).trim(), v.slice(at + 1).trim()));
    } else if (w === "--json") {
      data.push(v);
      r.headers.push(pair("Content-Type", "application/json"));
    } else if (w === "--data-urlencode") {
      const at = v.indexOf("=");
      data.push(
        at < 0
          ? encodeURIComponent(v)
          : `${v.slice(0, at + 1)}${encodeURIComponent(v.slice(at + 1))}`,
      );
    } else if (w === "-d" || w.startsWith("--data")) data.push(v);
    else if (w === "-F" || w.startsWith("--form")) {
      const at = v.indexOf("=");
      const value = v.slice(at + 1);
      const file = value.startsWith("@") && w !== "--form-string";
      r.body.kind = "files";
      r.body.fields.push({
        ...pair(v.slice(0, at), file ? value.slice(1).replace(/;type=.*$/, "") : value),
        ...(file ? { file } : {}),
      });
    } else if (w === "-u" || w === "--user") {
      const at = v.indexOf(":");
      r.auth = {
        ...r.auth,
        kind: "basic",
        user: at < 0 ? v : v.slice(0, at),
        secret: at < 0 ? "" : v.slice(at + 1),
      };
    } else if (w === "-b" || w === "--cookie") r.headers.push(pair("Cookie", v));
    else if (w === "-A" || w === "--user-agent") r.headers.push(pair("User-Agent", v));
    else if (w === "-e" || w === "--referer") r.headers.push(pair("Referer", v));
    else if (w === "--url") r.url = v;
    else if (w === "-I" || w === "--head") method = "HEAD";
    else if (w === "-G" || w === "--get") get = true;
    else if (w === "-L" || w === "--location" || /^-[a-zA-Z]*L[a-zA-Z]*$/.test(w)) r.follow = true;
    else if (!w.startsWith("-") && !r.url) r.url = w;
  }
  if (!r.url) return null;
  if (data.length && get) r.url += (r.url.includes("?") ? "&" : "?") + data.join("&");
  else if (data.length) {
    const type = r.headers.find((h) => /^content-type$/i.test(h.name))?.value ?? "";
    const all = data.join("&");
    const kind = kindOf(type, all);
    // curl says so itself when nobody else does.
    const form = type ? /x-www-form-urlencoded/i.test(type) : kind === "text";
    if (form) r.body = { kind: "form", text: "", fields: paramsOf(`?${all}`) };
    else r.body = { kind, text: kind === "json" ? pretty(all) : all, fields: [] };
  }
  const bearer = r.headers.findIndex(
    (h) => /^authorization$/i.test(h.name) && /^bearer\s/i.test(h.value),
  );
  if (bearer >= 0) {
    r.auth = { ...r.auth, kind: "bearer", secret: r.headers[bearer]?.value.slice(7).trim() ?? "" };
    r.headers.splice(bearer, 1);
  }
  r.method = method || (r.body.kind === "none" ? "GET" : "POST");
  return r;
}

const quote = (t: string) => (/^[\w./:@%+=,-]+$/.test(t) ? t : `'${t.replace(/'/g, "'\\''")}'`);

/** The request as a curl command. Secrets that are kept apart are not in it. */
export function toCurl(r: Req, base: string, vars: Record<string, string>): string {
  const v = (t: string) =>
    t
      .replace(/\{\{\s*([\w.-]+)\s*\}\}/g, (all, n: string) => vars[n] ?? all)
      .replaceAll(KEPT, "<not copied>");
  let url = v(r.url);
  const { path, query, end } = cutUrl(url);
  url =
    path.replace(/\{\*?([^{}:]+)(?::(?:[^{}]|\{[^{}]*\})*)?\}/g, (all, n: string) =>
      r.path[n] ? encodeURIComponent(v(r.path[n] ?? "")) : all,
    ) +
    (query ? `?${query}` : "") +
    end;
  if (url.startsWith("/")) url = base + url;
  const { auth: a, body: b } = r;
  const has = (n: string) => r.headers.some((h) => h.on && h.name.toLowerCase() === n);
  const heads = r.headers.filter((h) => h.on && h.name).map((h) => `${v(h.name)}: ${v(h.value)}`);
  if (a.kind === "bearer" && a.secret) heads.push(`Authorization: Bearer ${v(a.secret)}`);
  if (a.kind === "key" && a.name) {
    if (a.query)
      url += `${url.includes("?") ? "&" : "?"}${v(a.name)}=${encodeURIComponent(v(a.secret))}`;
    else heads.push(`${v(a.name)}: ${v(a.secret)}`);
  }
  const type = { json: "application/json", xml: "application/xml", text: "text/plain" }[b.kind];
  if (type && b.text && !has("content-type")) heads.push(`Content-Type: ${type}`);
  const fields = b.fields.filter((f) => f.on && f.name);
  const lines = [
    `curl${r.follow ? " -L" : ""}${r.method === "GET" && b.kind === "none" ? "" : ` -X ${r.method}`} ${quote(url)}`,
    ...(a.kind === "basic" ? [`-u ${quote(`${v(a.user)}:${v(a.secret)}`)}`] : []),
    ...heads.map((h) => `-H ${quote(h)}`),
    ...(type && b.text ? [`--data-raw ${quote(v(b.text))}`] : []),
    ...(b.kind === "file" && b.text ? [`--data-binary ${quote(`@${v(b.text)}`)}`] : []),
    ...(b.kind === "form"
      ? fields.map((f) => `--data-urlencode ${quote(`${v(f.name)}=${v(f.value)}`)}`)
      : []),
    ...(b.kind === "files"
      ? fields.map((f) => `-F ${quote(`${v(f.name)}=${f.file ? "@" : ""}${v(f.value)}`)}`)
      : []),
  ];
  return lines.join(" \\\n  ");
}

/** `Name: value` lines, as they are copied from a page or a log. */
export const headersIn = (text: string): Pair[] =>
  text.split(/\r?\n/).flatMap((l) => {
    const m = /^\s*([\w!#$%&'*+.^`|~-]+)\s*:\s*(.*?)\s*$/.exec(l);
    return m?.[1] ? [pair(m[1], m[2])] : [];
  });
