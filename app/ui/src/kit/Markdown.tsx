/** Text from a server, laid out. Only elements made here: nothing in the text becomes HTML by itself. */
import { createEffect } from "solid-js";
import { drawText } from "./doc/draw";

export function Markdown(props: { text: string; open: (url: string) => void }) {
  let box: HTMLDivElement | undefined;
  createEffect(() => {
    const page = drawText(props.text.replace(/\r\n/g, "\n"), {
      open: (url) => /^https?:/i.test(url) && props.open(url),
    });
    box?.replaceChildren(...page.childNodes);
  });
  return <div class="md doc" ref={box} />;
}
