/** The person's own live templates (setting `editor.templates`); what is built in is in `editor/templates.ts`. */
import { createSignal } from "solid-js";

export type CodeLang = "java" | "kotlin";

/** One of the person's own; with `$SELECTION$` it is offered by Surround with. */
export interface Own {
  word: string;
  says: string;
  text: string;
  /** For one language, or for every file. */
  lang: CodeLang | "all";
}

const WORD = /^[\w$-]{1,30}$/;
/** What can be read of a list in the settings. */
export const ownFrom = (said: unknown): Own[] =>
  Array.isArray(said)
    ? said.flatMap((x) => {
        const o = x as Partial<Own> | null;
        if (typeof o?.word !== "string" || !WORD.test(o.word)) return [];
        if (typeof o.text !== "string" || !o.text.trim()) return [];
        const lang = o.lang === "java" || o.lang === "kotlin" ? o.lang : "all";
        return [{ word: o.word, says: String(o.says ?? ""), text: o.text, lang } as Own];
      })
    : [];
/** Why one cannot be kept as it is; null when it can. */
export function ownWrong(o: Own, others: Own[]): string | null {
  if (!WORD.test(o.word)) return "The word has letters, digits, - or _, without blanks.";
  if (!o.text.trim()) return "It has no text yet.";
  if (others.some((x) => x.word === o.word && x.lang === o.lang))
    return `There is already one of yours called ${o.word}.`;
  return null;
}

export const [own, setOwn] = createSignal<Own[]>([]);
