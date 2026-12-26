/** Text from a server, laid out. Only elements made here: nothing in the text becomes HTML by itself. */
import { createEffect } from "solid-js";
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
function framed(pre: HTMLPreElement, put?: (code: string) => void) {
  const code = pre.textContent ?? "";
  const box = el("div", "md-block");
  pre.replaceWith(box);
  box.append(
    el(
      "div",
      "md-block-head",
      el("span", "", pre.dataset.lang || "Text"),
      el(
        "span",
        "md-block-acts",
        ...(put ? [putButton(() => put(code))] : []),
        copyButton(() => code),
      ),
    ),
    pre,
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
  /^(?!\w+:\/\/)((?:[\w.@~-]*[\\/])*[\w.@-]+\.(?:java|kts?|groovy|gradle|scala|xml|ya?ml|json|properties|toml|sql|md|txt|html?|s?css|[cm]?[jt]sx?|py|rs|go|rb|php|cs|swift|sh|proto|http|env|conf|csv|vue|svelte))(?:(?::|#L)(\d+))?(?:[-:]\S*)?$/i;
export function fileIn(words: string): { path: string; line?: number } | null {
  const m = FILE.exec(words.trim());
  return m?.[1] ? { path: m[1], line: m[2] ? Number(m[2]) : undefined } : null;
}

export function Markdown(props: {
  text: string;
  open: (url: string) => void;
  /** Code in colours, each block with a head to copy it from. */
  code?: boolean;
  /** Names of files open them. */
  file?: (path: string, line?: number) => void;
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
      paint: props.code ? painted : undefined,
    });
    if (props.code) for (const pre of page.querySelectorAll("pre")) framed(pre, props.put);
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
