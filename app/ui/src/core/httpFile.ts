/**
 * `.http` files as other tools write them: requests one under the other, parted
 * by `###`, with `@name = value` above them. Scripts in them are never run; of
 * an answer only the plain way to keep a value of it is understood.
 */
import {
  blank,
  headersIn,
  KEPT,
  kindOf,
  namesIn,
  type Pair,
  pair,
  paramsOf,
  type Req,
} from "./httpText";

export interface FileVar {
  name: string;
  value: string;
  line: number;
}
/** A place in the file that is not understood or not supported. */
export interface Wrong {
  line: number;
  message: string;
}
/** `name` gets what stands in the answer at `from`: `body.a.b[0]` or `header:Name`. */
export interface Take {
  name: string;
  from: string;
}
export interface FileRequest {
  /** Its name, or what it asks for. */
  title: string;
  /** Only when it was given one. */
  name: string;
  /** The line with the method; first and last line of all that belongs to it. All from 1. */
  line: number;
  from: number;
  to: number;
  req: Req;
  takes: Take[];
}
export interface HttpFile {
  vars: FileVar[];
  requests: FileRequest[];
  wrong: Wrong[];
}

const VERB = /^([A-Z][A-Z-]*)\s+(\S.*)$/;
const OTHER = /^(GRAPHQL|WEBSOCKET|GRPC|RSOCKET)\s/;
const ADDRESS = /^(https?:\/\/|\{\{|\/)\S/i;
const VAR = /^@([\w.-]+)\s*=\s*(.*)$/;
const SET =
  /client\.global\.set\(\s*["']([\w.-]+)["']\s*,\s*(?:response\.(body[\w.$[\]"']*)|response\.headers\.valueOf\(\s*["']([\w-]+)["']\s*\))\s*\)/g;

/** Beside the folder of the file; an absolute path stays. */
export function beside(dir: string, path: string): string {
  if (!dir || /^([\\/]|[A-Za-z]:|\{\{)/.test(path)) return path;
  const out = dir.replace(/[\\/]+$/, "").split(/[\\/]/);
  for (const p of path.split(/[\\/]/)) {
    if (p === "..") out.pop();
    else if (p !== ".") out.push(p);
  }
  return out.join("/");
}

function authOf(r: Req) {
  const at = r.headers.findIndex((h) => /^authorization$/i.test(h.name));
  const m = /^(basic|bearer)\s+(.+)$/i.exec(r.headers[at]?.value ?? "");
  if (!m) return;
  const value = (m[2] ?? "").trim();
  if (/^bearer$/i.test(m[1] ?? "")) r.auth = { ...r.auth, kind: "bearer", secret: value };
  else {
    // `Basic name password`, `Basic name:password`, or encoded already, which goes as it is.
    const two = /^("[^"]*"|\{\{[^}]*\}\}|[^\s:]+)(?:\s+|:)(.+)$/.exec(value);
    if (!two) return;
    const bare = (t = "") => t.replace(/^"(.*)"$/, "$1");
    r.auth = { ...r.auth, kind: "basic", user: bare(two[1]), secret: bare(two[2]) };
  }
  r.headers.splice(at, 1);
}

function partsOf(lines: string[], mark: string, dir: string): Pair[] {
  const out: Pair[] = [];
  let now: { heads: Pair[]; body: string[]; inBody: boolean } | null = null;
  const done = () => {
    if (!now) return;
    const about = now.heads.find((h) => /^content-disposition$/i.test(h.name))?.value ?? "";
    const type = now.heads.find((h) => /^content-type$/i.test(h.name))?.value ?? "";
    const file = /^<@?\s+(.+)$/.exec(now.body[0] ?? "");
    out.push({
      ...pair(
        /(?:^|[;\s])name="?([^";]*)"?/i.exec(about)?.[1] ?? "",
        file ? beside(dir, (file[1] ?? "").trim()) : now.body.join("\n"),
      ),
      ...(file ? { file: true } : {}),
      ...(type ? { type } : {}),
    });
  };
  for (const l of lines) {
    const t = l.trim();
    if (t === `--${mark}--`) break;
    if (t === `--${mark}`) {
      done();
      now = { heads: [], body: [], inBody: false };
    } else if (now?.inBody) now.body.push(l);
    else if (now && !t) now.inBody = true;
    else now?.heads.push(...headersIn(l));
  }
  done();
  return out;
}

function bodyOf(r: Req, raw: string[], dir: string, say: (m: string) => void) {
  const lines = [...raw];
  while (lines.length && !lines.at(-1)?.trim()) lines.pop();
  while (lines.length && !lines[0]?.trim()) lines.shift();
  if (!lines.some((l) => l.trim())) return;
  const typeAt = r.headers.findIndex((h) => /^content-type$/i.test(h.name));
  const type = r.headers[typeAt]?.value ?? "";
  const mark = /multipart\/.*boundary="?([^";]+)"?/i.exec(type)?.[1];
  if (mark) {
    r.body = { kind: "files", text: "", fields: partsOf(lines, mark, dir) };
    r.headers.splice(typeAt, 1);
    return;
  }
  const file = /^<(@?)\s+(.+)$/.exec(lines.find((l) => l.trim()) ?? "");
  if (file) {
    if (file[1]) say("Variables inside this file are not filled in.");
    if (lines.filter((l) => l.trim()).length > 1)
      say("Text and a file in one body are not supported: only the file is sent.");
    r.body = { kind: "file", text: beside(dir, (file[2] ?? "").trim()), fields: [] };
    return;
  }
  if (/x-www-form-urlencoded/i.test(type)) {
    const all = lines.map((l) => l.trim()).join("");
    const fields = paramsOf(`?${all.replace(/\s*([&=])\s*/g, "$1")}`).filter((f) => f.name);
    r.body = { kind: "form", text: "", fields };
    r.headers.splice(typeAt, 1);
    return;
  }
  const text = lines.join("\n");
  r.body = { kind: type ? (kindOf(type, "") as string) : guessed(text), text, fields: [] };
}
const guessed = (t: string) =>
  /^\s*(\{(?!\{)|\[)/.test(t) ? "json" : /^\s*</.test(t) ? "xml" : "text";

/** Reads a file; `dir` is its folder, for the files it names. */
export function readHttp(text: string, dir = ""): HttpFile {
  const lines = text.split(/\r?\n/);
  const vars: FileVar[] = [];
  const requests: FileRequest[] = [];
  const wrong: Wrong[] = [];
  let i = 0;
  while (i < lines.length) {
    const from = i;
    let end = i + 1;
    while (end < lines.length && !lines[end]?.startsWith("###")) end++;
    one(from, end);
    i = end;
  }
  return { vars, requests, wrong };

  function one(from: number, end: number) {
    let name = /^###+\s*(.*?)\s*$/.exec(lines[from] ?? "")?.[1] ?? "";
    let follow = true;
    let n = name || lines[from]?.startsWith("###") ? from + 1 : from;
    let script = false;
    let r: Req | null = null;
    let line = 0;
    for (; n < end; n++) {
      const l = lines[n] ?? "";
      const t = l.trim();
      if (script) {
        script = !t.includes("%}");
        continue;
      }
      if (!t) continue;
      const v = VAR.exec(t);
      if (v?.[1]) {
        vars.push({ name: v[1], value: (v[2] ?? "").trim(), line: n + 1 });
        continue;
      }
      if (/^(#|\/\/)/.test(t)) {
        const word = /^(?:#+|\/\/)\s*@([\w-]+)\s*=?\s*(.*)$/.exec(t);
        if (word?.[1] === "name" && word[2]) name = word[2].trim();
        if (word?.[1] === "no-redirect") follow = false;
        continue;
      }
      if (/^<\s*(\{%|\S+\.js\b)/.test(t)) {
        script = t.includes("{%") && !t.includes("%}");
        wrong.push({ line: n + 1, message: "Scripts are not run." });
        continue;
      }
      if (/^(import|run)\s/.test(t) || OTHER.test(t)) {
        const what = OTHER.test(t) ? `${t.split(/\s/)[0]} requests` : `“${t.split(/\s/)[0]}”`;
        wrong.push({ line: n + 1, message: `${what} are not supported here.` });
        return;
      }
      const m = VERB.exec(t);
      if (!m && !ADDRESS.test(t)) {
        wrong.push({
          line: n + 1,
          message: "A request begins with its method and address: GET https://…",
        });
        return;
      }
      line = n + 1;
      r = blank({ method: m?.[1] ?? "GET", url: (m?.[2] ?? t).trim(), follow });
      n++;
      break;
    }
    if (!r) return;
    const q = r;
    // The address may go on in lines that are set in.
    while (n < end && /^\s+\S/.test(lines[n] ?? "")) q.url += (lines[n++] ?? "").trim();
    q.url = q.url.replace(/\s+HTTP\/[\d.]+$/, "").replace(/ (?![^{]*\}\})/g, "%20");
    for (; n < end; n++) {
      const l = lines[n] ?? "";
      if (!l.trim()) break;
      if (/^\s*(#|\/\/)/.test(l)) continue;
      if (/^(>|<>|<\s*\{%)/.test(l)) break;
      const h = headersIn(l)[0];
      if (h) q.headers.push(h);
      else
        wrong.push({
          line: n + 1,
          message: "A header is “Name: value”; the body comes after an empty line.",
        });
    }
    const body: string[] = [];
    const takes: Take[] = [];
    const bodyAt = n + 1;
    for (; n < end; n++) {
      const l = lines[n] ?? "";
      if (/^(<>|>>!?)\s/.test(l)) continue;
      if (/^>\s*(\{%|\S+\.js\b)/.test(l)) {
        const at = n;
        let all = l;
        if (l.includes("{%")) while (!all.includes("%}") && n + 1 < end) all += `\n${lines[++n]}`;
        const known = [...all.matchAll(SET)];
        for (const k of known)
          takes.push({ name: k[1] ?? "", from: k[3] ? `header:${k[3]}` : (k[2] ?? "") });
        const rest = all.replace(SET, "").replace(/\/\/[^\n]*|^>\s*\{%|%\}|[;\s]/g, "");
        if (rest)
          wrong.push({
            line: at + 1,
            message: "Scripts are not run, only client.global.set(name, response.body…).",
          });
        continue;
      }
      body.push(l);
    }
    const host = q.headers.findIndex((h) => /^host$/i.test(h.name));
    if (q.url.startsWith("/") && host >= 0) {
      const at = q.headers[host]?.value ?? "";
      q.url = (/^https?:/i.test(at) ? at : `http://${at}`) + q.url;
      q.headers.splice(host, 1);
    }
    authOf(q);
    bodyOf(q, body, dir, (message) => wrong.push({ line: bodyAt + 1, message }));
    let to = end;
    while (to > line && !lines[to - 1]?.trim()) to--;
    q.name = name;
    requests.push({
      title: name || `${q.method} ${q.url}`,
      name,
      line,
      from: from + 1,
      to,
      req: q,
      takes,
    });
  }
}

/** The request a line belongs to: the lines above it with its name do too. */
export const requestAt = (f: HttpFile, line: number) =>
  f.requests.find((r) => line >= r.from && line <= r.to) ??
  f.requests.findLast((r) => r.from <= line);

// --- values of answers that came before -----------------------------------------

/** `$.a.b[0]`, `a["b"].c`: the value there as text. */
export function inJson(body: string, path: string): string | undefined {
  let at: unknown;
  try {
    // Ids with more digits than a number holds stay what they are.
    at = JSON.parse(
      body.replace(/("(?:[^"\\]|\\.)*")|(-?\d{16,}(?![\d.eE]))/g, (_, s, n) => s ?? `"${n}"`),
    );
  } catch {
    return path.replace(/^\$?\.?\*?/, "") ? undefined : body;
  }
  for (const m of path.matchAll(/\[(\d+)\]|\[["']([^"']+)["']\]|([\w-]+)/g)) {
    if (typeof at !== "object" || at === null) return undefined;
    at = (at as Record<string, unknown>)[m[1] ?? m[2] ?? m[3] ?? ""];
  }
  return at === undefined ? undefined : typeof at === "object" ? JSON.stringify(at) : String(at);
}
interface Came {
  headers: [string, string][];
  body: string;
}
const headerOf = (a: Came, name: string) =>
  a.headers.find(([k]) => k.toLowerCase() === name.toLowerCase())?.[1];
export const taken = (t: Take, a: Came) =>
  t.from.startsWith("header:")
    ? headerOf(a, t.from.slice(7))
    : inJson(a.body, t.from.replace(/^body/, ""));
/** `{{login.response.body.$.token}}`, by the names of requests that were answered. */
export function fromAnswer(name: string, of: (request: string) => Came | undefined) {
  const m = /^([\w-]+)\.response\.(body|headers)\.?(.*)$/.exec(name);
  const a = m && of(m[1] ?? "");
  if (!a) return undefined;
  return m[2] === "headers" ? headerOf(a, m[3] ?? "") : inJson(a.body, m[3] ?? "");
}

/** Every `{{name}}` in a text, with its place. */
export const namesOf = (text: string) =>
  [...text.matchAll(/\{\{\s*([\w.$[\](), -]+?)\s*\}\}/g)].map((m) => ({
    name: m[1] ?? "",
    from: m.index,
    to: m.index + m[0].length,
  }));

// --- environments that lie beside it ----------------------------------------------

export type FileEnvs = Record<string, Record<string, string>>;
/** `http-client.env.json`, and the private one over it. */
export function envsIn(...texts: (string | null | undefined)[]): FileEnvs {
  const out: FileEnvs = {};
  let shared: Record<string, string> = {};
  for (const t of texts) {
    let all: unknown;
    try {
      all = JSON.parse(t || "{}");
    } catch {
      continue;
    }
    for (const [env, vars] of Object.entries(all ?? {})) {
      if (typeof vars !== "object" || vars === null) continue;
      const own = Object.fromEntries(
        Object.entries(vars)
          .filter(([k]) => k !== "SSLConfiguration" && k !== "Security")
          .map(([k, v]) => [k, typeof v === "string" ? v : JSON.stringify(v)]),
      );
      if (env === "$shared") shared = { ...shared, ...own };
      else out[env] = { ...out[env], ...own };
    }
  }
  for (const env of Object.keys(out)) out[env] = { ...shared, ...out[env] };
  return out;
}

// --- written --------------------------------------------------------------------

/** A request as a file has it. What is kept apart gets a variable in its place. */
export function toHttp(r: Req, base = "", title = r.name): string {
  let url = r.url;
  for (const n of namesIn(url)) {
    const v = r.path[n];
    const at = new RegExp(
      `(?<!\\{)\\{\\*?${n.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}(?::(?:[^{}]|\\{[^{}]*\\})*)?\\}(?!\\})`,
    );
    url = url.replace(at, () => (v ? (v.includes("{{") ? v : encodeURIComponent(v)) : `{{${n}}}`));
  }
  if (url.startsWith("/")) url = base + url;
  const secret = (v: string, name: string) => (v === KEPT || !v ? `{{${name}}}` : v);
  const heads = r.headers
    .filter((h) => h.on && h.name)
    .map((h) => `${h.name}: ${secret(h.value, h.name.toLowerCase())}`);
  const a = r.auth;
  if (a.kind === "bearer") heads.push(`Authorization: Bearer ${secret(a.secret, "token")}`);
  if (a.kind === "basic")
    heads.push(`Authorization: Basic ${a.user || "{{user}}"} ${secret(a.secret, "password")}`);
  if (a.kind === "key" && a.name) {
    const v = secret(a.secret, "apiKey");
    if (a.query) url += `${url.includes("?") ? "&" : "?"}${a.name}=${v}`;
    else heads.push(`${a.name}: ${v}`);
  }
  const typed = heads.some((h) => /^content-type:/i.test(h));
  const { kind } = r.body;
  const fields = r.body.fields.filter((f) => f.on && f.name);
  const enc = (t: string) => t.replace(/[%&=+#\s]/g, (c) => encodeURIComponent(c));
  let body = "";
  if (kind === "form") {
    if (!typed) heads.push("Content-Type: application/x-www-form-urlencoded");
    body = fields.map((f) => `${enc(f.name)}=${enc(f.value)}`).join("&\n");
  } else if (kind === "files") {
    heads.push("Content-Type: multipart/form-data; boundary=part");
    body = fields
      .map((f) => {
        const file = f.file ? `; filename="${f.value.split(/[\\/]/).pop() || "file"}"` : "";
        const type = f.type ? `\nContent-Type: ${f.type}` : "";
        const own = f.file ? `< ${f.value || "./file"}` : f.value;
        return `--part\nContent-Disposition: form-data; name="${f.name}"${file}${type}\n\n${own}`;
      })
      .concat("--part--")
      .join("\n");
  } else if (kind === "file") body = `< ${r.body.text}`;
  else if (r.body.text) {
    const type = { json: "application/json", xml: "application/xml", text: "text/plain" }[kind];
    if (type && !typed) heads.push(`Content-Type: ${type}`);
    if (kind !== "none") body = r.body.text;
  }
  const off = r.off.length ? `# Also: ${r.off.map((p) => `${p.name}=${p.value}`).join("&")}\n` : "";
  const stay = r.follow ? "" : "# @no-redirect\n";
  return `### ${title}\n${off}${stay}${[`${r.method} ${url}`, ...heads].join("\n")}\n${body ? `\n${body}\n` : ""}`;
}
