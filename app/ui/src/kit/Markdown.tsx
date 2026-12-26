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
  /^(?!\w+:\/\/)((?:[\w.@~-]*[\\/])*[\w.@-]+\.(?:java|kts?|groovy|gradle|scala|xml|ya?ml|json|properties|toml|sql|md|txt|html?|s?css|[cm]?[jt]sx?|py|rs|go|rb|php|cs|swift|sh|proto|http|env|conf|csv|tsv|log|vue|svelte|png|gif|webp|svg|jpe?g|avif|pdf|docx?|xlsx?|pptx?))(?:(?::|#L)(\d+))?(?:[-:]\S*)?$/i;
/** A whole path may hold spaces, and name a file of any kind. */
const WHOLE = /^((?:~|[A-Za-z]:)?[\\/](?:[^\\/:*?"<>|]+[\\/])+[^\\/:*?"<>|]+\.\w{1,8})(?::(\d+))?$/;
export function fileIn(words: string): { path: string; line?: number } | null {
  const m = FILE.exec(words.trim()) ?? WHOLE.exec(words.trim());
  return m?.[1] ? { path: m[1], line: m[2] ? Number(m[2]) : undefined } : null;
}

export function Markdown(props: {
  text: string;
  open: (url: string) => void;
  /** Code in colours, each block with a head to copy it from. */
  code?: boolean;
  /** Names of files open them. */
  file?: (path: string, line?: number) => void;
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
        const f = fileIn(decodeURI(url));
        if (f) props.file?.(f.path, f.line);
      },
      picture: props.picture,
      paint: props.code ? painted : undefined,
    });
    if (props.code)
      for (const pre of page.querySelectorAll("pre")) framed(pre, props.put, props.acts);
    if (props.file)
      for (const c of page.querySelectorAll<HTMLElement>("code:not(pre code)")) {
        const f = c.closest("a") ? null : fileIn(c.textContent ?? "");
        if (!f) continue;
        c.classList.add("names-file");
        c.setAttribute("role", "link");
        c.title = "Show it in the editor";
        c.addEventListener("click", () => props.file?.(f.path, f.line));
      }
    box?.replaceChildren(...page.childNodes);
  });
  return <div class="md doc" ref={box} />;
}
