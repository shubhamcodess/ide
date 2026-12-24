/** A value of a stopped program as JSON, read through the debugger as far as it goes. */
import type { Variable } from "./debug";

/** What is inside a value, with the words of each. */
export type Inside = (v: Variable) => Promise<Variable[]>;

const MOST = 5000;
const DEEP = 16;
const LITERAL = /^(?:-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?|true|false|null)$/;
const NUMBERS =
  /^(?:Integer|Long|Double|Float|Short|Byte|Boolean|BigDecimal|BigInteger|Atomic\w+)$/;
/** Said by their words, not by what they are made of. */
const WORDS =
  /^(?:Local(?:Date|Time|DateTime)|(?:Zoned|Offset)DateTime|OffsetTime|Instant|Duration|Period|Year|YearMonth|MonthDay|Zone\w+|UUID|URI|URL|Locale|Currency|Date|Timestamp|Path|UnixPath|WindowsPath|File|Character|Class|Regex|Pattern|StringBuilder)$/;
/** Made by the compiler, not by the person. */
const NOT_DATA = /^(?:serialVersionUID|Companion|INSTANCE|\$\w+)$/;

const bare = (t: string) => t.replace(/^"([\s\S]*)"$/, "$1");
/** The class without its package, and the number of the object. */
export function classOf(v: { value: string; type?: string | null }): { name: string; id: string } {
  const at = /^([\w$.]+(?:<.*>)?(?:\[\d*\])*)@(\w+)/;
  const m = at.exec(v.type ?? "") ?? at.exec(v.value);
  const name = (m?.[1] ?? v.type ?? "").replace(/<.*>/, "").replace(/^.*[.$](?=\w)/, "");
  return { name, id: m?.[2] ?? "" };
}
/** The words of an object, after its name and number. */
const wordsOf = (v: Variable) => bare(v.value.replace(/^[\w$.<>[\]]+@\w+\s*/, "").trim());

/** `left` counts what is not in it: too much, too deep, or an object inside itself. */
export async function toJson(
  root: Variable,
  inside: Inside,
): Promise<{ text: string; left: number }> {
  let count = 0;
  let left = 0;
  const none = () => {
    left++;
    return "null";
  };
  const read = async (v: Variable, above: string[]): Promise<string> => {
    if (++count > MOST || above.length > DEEP) return none();
    const { name, id } = classOf(v);
    if (LITERAL.test(v.value)) return v.value;
    if (/^["']/.test(v.value) && (!v.type || /^(?:java\.lang\.)?(?:String|char)\b/.test(v.type)))
      return JSON.stringify(v.value.slice(1, -1));
    if (!v.reference) return JSON.stringify(v.value);
    const words = wordsOf(v);
    if (NUMBERS.test(name) && LITERAL.test(words)) return words;
    if (WORDS.test(name)) return JSON.stringify(words);
    if (id && above.includes(id)) return none();
    const next = id ? [...above, id] : above;
    const all = (await inside(v)).filter((x) => !NOT_DATA.test(x.name));
    const numbered = all.every((x) => /^\[?\d+\]?$/.test(x.name));
    if (numbered && (all.length || /\[\d*\]$|List|Set|Map|Collection|Deque|Queue/.test(name))) {
      const isMap = /Map/.test(name);
      const out: string[] = [];
      for (const x of all) {
        if (!isMap) {
          out.push(await read(x, next));
          continue;
        }
        const pair = await inside(x);
        const key = pair.find((k) => k.name === "key");
        const value = pair.find((k) => k.name === "value");
        if (!key || !value) out.push(`${JSON.stringify(x.name)}:${none()}`);
        else {
          const k = await read(key, next);
          out.push(`${k.startsWith('"') ? k : JSON.stringify(k)}:${await read(value, next)}`);
        }
      }
      return isMap ? `{${out.join(",")}}` : `[${out.join(",")}]`;
    }
    const constant = all.find((x) => x.name === "name");
    if (constant && all.some((x) => x.name === "ordinal")) return read(constant, next);
    const out: string[] = [];
    for (const x of all) out.push(`${JSON.stringify(x.name)}:${await read(x, next)}`);
    return `{${out.join(",")}}`;
  };
  return { text: await read(root, []), left };
}
