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
function framed(pre: HTMLPreElement) {
  const code = pre.textContent ?? "";
  const box = el("div", "md-block");
  pre.replaceWith(box);
  box.append(
    el(
      "div",
      "md-block-head",
      el("span", "", pre.dataset.lang || "Text"),
      copyButton(() => code),
    ),
    pre,
  );
}

export function Markdown(props: {
  text: string;
  open: (url: string) => void;
  /** Code in colours, each block with a head to copy it from. */
  code?: boolean;
}) {
  let box: HTMLDivElement | undefined;
  createEffect(() => {
    const page = drawText(props.text.replace(/\r\n/g, "\n"), {
      open: (url) => /^https?:/i.test(url) && props.open(url),
      paint: props.code ? painted : undefined,
    });
    if (props.code) for (const pre of page.querySelectorAll("pre")) framed(pre);
    box?.replaceChildren(...page.childNodes);
  });
  return <div class="md doc" ref={box} />;
}
