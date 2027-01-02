/** Text from a server, laid out. Only elements made here: nothing in the text becomes HTML by itself. */
import { createEffect, type JSX } from "solid-js";
import { insert } from "solid-js/web";
import { lineTokens } from "../editor/hoverText";
import { copyButton, drawText, el } from "./doc/draw";

/** Languages whose words the quick colours know. */
const KNOWN =
  /^(java|kotlin|kts?|groovy|gradle|scala|js|ts|jsx|tsx|javascript|typescript|go|c#|cs)$/i;
const painted = (code: string, lang: string): Node => {
  const out = document.createDocumentFragment();
  if (!KNOWN.test(lang)) {
    out.append(code);
    return out;
  }
  code.split("\n").forEach((line, i) => {
    if (i) out.append("\n");
    for (const t of lineTokens(line)) out.append(t.cls ? el("span", t.cls, t.text) : t.text);
  });
  return out;
};
/** A block of code with its language and a way to copy it. */
function holding(what: JSX.Element): HTMLElement {
  const at = el("span", "md-held");
  insert(at, what);
  return at;
}
type Acts = (code: string, lang: string) => { head: JSX.Element; foot: JSX.Element } | undefined;
function framed(pre: HTMLPreElement, put?: (code: string) => void, acts?: Acts) {
  const code = pre.textContent ?? "";
  const more = acts?.(code, pre.dataset.lang ?? "");
  const box = el("div", "md-block");
  pre.replaceWith(box);
  box.append(
    el(
      "div",
      "md-block-head",
      el("span", "", pre.dataset.lang || (more ? "Command" : "Text")),
      el(
        "span",
        "md-block-acts",
        ...(more ? [holding(more.head)] : []),
        ...(put ? [putButton(() => put(code))] : []),
        copyButton(() => code),
      ),
    ),
    pre,
    ...(more ? [holding(more.foot)] : []),
  );
}

function putButton(run: () => void) {
  const b = el("button", "doc-copy", "Insert");
  b.type = "button";
  b.title = "Put it at the cursor of the editor";
  b.addEventListener("click", run);
  return b;
}
/** "src/Prices.java:12" and "Prices.kt#L12": a file and maybe a line. */
const FILE =
  /^(?!\w+:\/\/)((?:[\w.@~-]*[\\/])*[\w.@-]+\.(?:java|kts?|groovy|gradle|scala|xml|ya?ml|json|properties|toml|sql|md|txt|html?|s?css|[cm]?[jt]sx?|py|rs|go|rb|php|cs|swift|sh|proto|http|env|conf|csv|tsv|log|vue|svelte|png|gif|webp|svg|jpe?g|avif|pdf|docx?|xlsx?|pptx?))(?:(?::|#L)(\d+)(?:[-–]L?(\d+))?)?(?:[-:]\S*)?$/i;
/** A whole path may hold spaces, and name a file of any kind. */
const WHOLE =
  /^((?:~|[A-Za-z]:)?[\\/](?:[^\\/:*?"<>|]+[\\/])+[^\\/:*?"<>|]+\.\w{1,8})(?::(\d+)(?:[-–](\d+))?)?$/;
export interface FileSpot {
  path: string;
  line?: number;
  /** The last line, where several are named. */
  to?: number;
}
export function fileIn(words: string): FileSpot | null {
  const m = FILE.exec(words.trim()) ?? WHOLE.exec(words.trim());
  if (!m?.[1]) return null;
  const line = m[2] ? Number(m[2]) : undefined;
  const to = m[3] ? Number(m[3]) : 0;
  return { path: m[1], line, ...(line && to > line ? { to } : {}) };
}
/** What each path is called: its name, with folders before it only where names are the same. */
export function shortNames(paths: readonly string[]): Map<string, string> {
  const all = [...new Set(paths)].map((p) => ({ p, parts: p.split(/[\\/]/).filter(Boolean) }));
  const tail = (x: { parts: string[] }, n: number) => x.parts.slice(-n).join("/");
  return new Map(
    all.map((x) => {
      let n = 1;
      while (n < x.parts.length && all.some((y) => y !== x && tail(y, n) === tail(x, n))) n++;
      return [x.p, tail(x, n)];
    }),
  );
}

export function Markdown(props: {
  text: string;
  open: (url: string) => void;
  /** Code in colours, each block with a head to copy it from. */
  code?: boolean;
  /** Names of files open them. */
  file?: (path: string, line?: number, to?: number) => void;
  /** The way back to what was said in another session: `session:chat-1#5`. */
  session?: (chat: string, n: number) => void;
  /** Files are shown by their name; the whole path is said when one points at it. */
  short?: boolean;
  /** Pictures on this computer, as data. */
  picture?: (path: string) => Promise<string | null>;
  /** What else can be done with a block of code, over and below it. */
  acts?: Acts;
  /** A block of code can be put into the editor. */
  put?: (code: string) => void;
}) {
  let box: HTMLDivElement | undefined;
  createEffect(() => {
    const page = drawText(props.text.replace(/\r\n/g, "\n"), {
      open: (url) => {
        if (/^https?:/i.test(url)) return props.open(url);
        const was = /^session:([\w-]+)#(\d+)$/.exec(url);
        if (was?.[1]) return props.session?.(was[1], Number(was[2]));
        const f = fileIn(decodeURI(url));
        if (f) props.file?.(f.path, f.line, f.to);
      },
      picture: props.picture,
      paint: props.code ? painted : undefined,
    });
    if (props.code)
      for (const pre of page.querySelectorAll("pre")) framed(pre, props.put, props.acts);
    if (props.file) {
      const named = [...page.querySelectorAll<HTMLElement>("code:not(pre code)")].flatMap((c) => {
        const f = c.closest("a") ? null : fileIn(c.textContent ?? "");
        return f ? [{ c, f }] : [];
      });
      const names = props.short ? shortNames(named.map((n) => n.f.path)) : null;
      for (const { c, f } of named) {
        const name = names?.get(f.path);
        const whole = c.textContent ?? "";
        if (name && name !== f.path)
          c.textContent = `${name}${f.line ? `:${f.line}${f.to ? `-${f.to}` : ""}` : ""}`;
        c.classList.add("names-file");
        c.setAttribute("role", "link");
        c.title = `${whole}\nShow it in the editor`;
        c.addEventListener("click", () => props.file?.(f.path, f.line, f.to));
      }
    }
    box?.replaceChildren(...page.childNodes);
  });
  return <div class="md doc" ref={box} />;
}
