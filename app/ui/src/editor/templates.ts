// biome-ignore-all lint/suspicious/noTemplateCurlyInString: places to fill in, not JavaScript.
/**
 * Live templates: short words that become code (`sout`, `fori`), words typed
 * behind a value (`users.for`), and what can be put around lines (Surround
 * with). Java and Kotlin have their own; the person can add more, or give one
 * of these another text, in Settings.
 *
 * A text has places to fill in: `${name}` holds "name" and Tab goes to the next
 * one; places of one name are written together. `${}` is where the cursor ends.
 * `$CLASS$`, `$METHOD$` and `$PARAMS$` are known from the code around it;
 * `$VALUE$` is the value before the dot, `$NAME$` a name made from it, and
 * `$SELECTION$` the lines that are surrounded.
 */
import { type CodeLang, type Own, own } from "../core/ownTemplates";

export type { CodeLang };
/** Where a word means something: among statements, among members, at the top of a file, or anywhere. */
export type Spot = "statement" | "member" | "any";

export interface Template {
  /** What one types. */
  word: string;
  says: string;
  text: string;
  at?: Spot;
  /** What the text needs, such as `java.util.List`. */
  imports?: string[];
}
export interface Behind {
  word: string;
  says: string;
  text: string;
  /** It becomes a statement: the value must be all of one. */
  statement?: boolean;
  /** Takes the longest value before the dot (`a > b.if`), not the shortest. */
  long?: boolean;
  imports?: string[];
}
export interface Around {
  name: string;
  text: string;
  /** Goes around a value rather than lines. */
  value?: boolean;
}

const T = (
  word: string,
  says: string,
  text: string,
  at: Spot = "statement",
  imports?: string[],
) => ({
  word,
  says,
  text,
  at,
  imports,
});
const P = (
  word: string,
  says: string,
  text: string,
  more: Partial<Behind> = { statement: true, long: true },
): Behind => ({ word, says, text, ...more });

const VALUE = {};
const LONG = { long: true };
const LINES = { statement: true };

const JAVA: Template[] = [
  T("sout", "print a line", "System.out.println(${});"),
  T("serr", "print a line to the error output", "System.err.println(${});"),
  T("souf", "print with a pattern", 'System.out.printf("${}");'),
  T("soutm", "print the class and method", 'System.out.println("$CLASS$.$METHOD$");'),
  T("soutp", "print the parameters", "System.out.println($PARAMS$);"),
  T("soutv", "print a value with its name", 'System.out.println("${value} = " + ${value});'),
  T("fori", "count from 0", "for (int ${i} = 0; ${i} < ${count}; ${i}++) {\n\t${}\n}"),
  T("iter", "each of a collection", "for (var ${item} : ${items}) {\n\t${}\n}"),
  T(
    "itco",
    "with an iterator",
    "for (Iterator<${String}> it = ${items}.iterator(); it.hasNext(); ) {\n\t${String} ${item} = it.next();\n\t${}\n}",
    "statement",
    ["java.util.Iterator"],
  ),
  T("ifn", "if null", "if (${value} == null) {\n\t${}\n}"),
  T("inn", "if not null", "if (${value} != null) {\n\t${}\n}"),
  T("lazy", "make it at first use", "if (${field} == null) {\n\t${field} = new ${Object}(${});\n}"),
  T("mn", "the smaller of two", "${a} = Math.min(${a}, ${b});"),
  T("mx", "the greater of two", "${a} = Math.max(${a}, ${b});"),
  T(
    "tryc",
    "try and catch",
    "try {\n\t${}\n} catch (${Exception} e) {\n\tthrow new ${RuntimeException}(e);\n}",
  ),
  T("tryr", "try with a resource", "try (var ${in} = ${open()}) {\n\t${}\n}"),
  T("thr", "throw", "throw new ${IllegalStateException}(${});"),
  T("todo", "still to do", "// TODO ${}", "any"),
  T("fixme", "still wrong", "// FIXME ${}", "any"),
  T("St", "String", "String ", "any"),
  T(
    "main",
    "where a program starts",
    "public static void main(String[] args) {\n\t${}\n}",
    "member",
  ),
  T(
    "psvm",
    "where a program starts",
    "public static void main(String[] args) {\n\t${}\n}",
    "member",
  ),
  T("psf", "public static final", "public static final ", "member"),
  T("psfs", "a constant text", 'public static final String ${NAME} = "${}";', "member"),
  T("psfi", "a constant number", "public static final int ${1:NAME} = ${2:0};", "member"),
  T("prsf", "private static final", "private static final ", "member"),
  T(
    "logger",
    "a logger (SLF4J)",
    "private static final Logger ${log} = LoggerFactory.getLogger($CLASS$.class);",
    "member",
    ["org.slf4j.Logger", "org.slf4j.LoggerFactory"],
  ),
  T("test", "a test (JUnit 5)", "@Test\nvoid ${name}() {\n\t${}\n}", "member", [
    "org.junit.jupiter.api.Test",
  ]),
  T("bfe", "before each test", "@BeforeEach\nvoid ${setUp}() {\n\t${}\n}", "member", [
    "org.junit.jupiter.api.BeforeEach",
  ]),
  T("afe", "after each test", "@AfterEach\nvoid ${tearDown}() {\n\t${}\n}", "member", [
    "org.junit.jupiter.api.AfterEach",
  ]),
];

const KOTLIN: Template[] = [
  T("sout", "print a line", "println(${})"),
  T("soutm", "print the class and method", 'println("$CLASS$.$METHOD$")'),
  T("soutp", "print the parameters", "println($PARAMS$)"),
  T("soutv", "print a value with its name", 'println("${value} = $\\{${value}\\}")'),
  T("fori", "count from 0", "for (${i} in 0..<${count}) {\n\t${}\n}"),
  T("iter", "each of a collection", "for (${item} in ${items}) {\n\t${}\n}"),
  T("itin", "each with its place", "for ((${i}, ${item}) in ${items}.withIndex()) {\n\t${}\n}"),
  T("ifn", "if null", "if (${value} == null) {\n\t${}\n}"),
  T("inn", "if not null", "if (${value} != null) {\n\t${}\n}"),
  T("wh", "when", "when (${value}) {\n\t${this one} -> ${that}\n\telse -> ${TODO()}\n}"),
  T(
    "tryc",
    "try and catch",
    "try {\n\t${}\n} catch (${e}: ${Exception}) {\n\tthrow ${IllegalStateException}(${e})\n}",
  ),
  T("tryr", "use a resource and close it", "${open()}.use { ${it} ->\n\t${}\n}"),
  T("thr", "throw", "throw ${IllegalStateException}(${})"),
  T("todo", "still to do", "// TODO ${}", "any"),
  T("fixme", "still wrong", "// FIXME ${}", "any"),
  T("main", "where a program starts", "fun main() {\n\t${}\n}", "any"),
  T("maina", "the same, with arguments", "fun main(args: Array<String>) {\n\t${}\n}", "any"),
  T("fun0", "a function", "fun ${name}(): ${Unit} {\n\t${}\n}", "member"),
  T("fun1", "a function of one value", "fun ${name}(${a}: ${Any}): ${Unit} {\n\t${}\n}", "member"),
  T("exfun", "an extension", "fun ${Any}.${name}(): ${Unit} {\n\t${}\n}", "member"),
  T("comp", "a companion", "companion object {\n\t${}\n}", "member"),
  T("const", "a constant", 'const val ${NAME} = "${}"', "member"),
  T("lazy", "a value made at first use", "val ${name} by lazy { ${} }", "any"),
  T("datac", "a data class", "data class ${Name}(val ${id}: ${String})", "any"),
  T(
    "logger",
    "a logger (SLF4J)",
    "private val ${log} = LoggerFactory.getLogger($CLASS$::class.java)",
    "member",
    ["org.slf4j.LoggerFactory"],
  ),
  T("test", "a test (JUnit 5)", "@Test\nfun `${does something}`() {\n\t${}\n}", "member", [
    "org.junit.jupiter.api.Test",
  ]),
  T("bfe", "before each test", "@BeforeEach\nfun ${setUp}() {\n\t${}\n}", "member", [
    "org.junit.jupiter.api.BeforeEach",
  ]),
  T("afe", "after each test", "@AfterEach\nfun ${tearDown}() {\n\t${}\n}", "member", [
    "org.junit.jupiter.api.AfterEach",
  ]),
];

const JAVA_BEHIND: Behind[] = [
  P("var", "keep it in a variable", "var ${$NAME$} = $VALUE$;${}", LONG),
  P("val", "keep it in one that stays", "final var ${$NAME$} = $VALUE$;${}", LONG),
  P("field", "set a field", "this.${$NAME$} = $VALUE$;${}", { statement: true, long: true }),
  P("for", "each of it", "for (var ${$ITEM$} : $VALUE$) {\n\t${}\n}"),
  P("iter", "each of it", "for (var ${$ITEM$} : $VALUE$) {\n\t${}\n}"),
  P("fori", "count up to it", "for (int ${i} = 0; ${i} < $VALUE$; ${i}++) {\n\t${}\n}"),
  P("forr", "count down from it", "for (int ${i} = $VALUE$ - 1; ${i} >= 0; ${i}--) {\n\t${}\n}"),
  P("if", "if it is so", "if ($VALUE$) {\n\t${}\n}"),
  P("else", "if it is not so", "if ($NOT$) {\n\t${}\n}"),
  P("while", "as long as it is so", "while ($VALUE$) {\n\t${}\n}"),
  P("null", "if it is null", "if ($VALUE$ == null) {\n\t${}\n}"),
  P("nn", "if it is not null", "if ($VALUE$ != null) {\n\t${}\n}"),
  P("notnull", "if it is not null", "if ($VALUE$ != null) {\n\t${}\n}"),
  P("switch", "by its value", "switch ($VALUE$) {\n\tcase ${} -> {\n\t}\n}"),
  P("return", "give it back", "return $VALUE$;${}"),
  P("throw", "throw it", "throw $VALUE$;${}"),
  P("try", "try it", "try {\n\t$VALUE$;\n} catch (${Exception} e) {\n\t${}\n}"),
  P("twr", "use it and close it", "try (var ${$NAME$} = $VALUE$) {\n\t${}\n}"),
  P("sync", "one thread at a time", "synchronized ($VALUE$) {\n\t${}\n}"),
  P("assert", "it must be so", "assert $VALUE$;${}"),
  P("sout", "print it", "System.out.println($VALUE$);${}"),
  P("serr", "print it to the error output", "System.err.println($VALUE$);${}"),
  P("soutv", "print it with its name", 'System.out.println("$SAID$ = " + $VALUE$);${}'),
  P("not", "the opposite", "$NOT$${}", LONG),
  P("par", "in brackets", "($VALUE$)${}", LONG),
  P("cast", "as another type", "((${Type}) $VALUE$)${}", VALUE),
  P("arg", "as an argument", "${method}($VALUE$)${}", LONG),
  P("new", "make one", "new $VALUE$(${})", VALUE),
  P("opt", "as an Optional", "Optional.ofNullable($VALUE$)${}", {
    imports: ["java.util.Optional"],
  }),
  P("stream", "as a stream", "Arrays.stream($VALUE$)${}", { imports: ["java.util.Arrays"] }),
  P("reqnonnull", "it must not be null", "Objects.requireNonNull($VALUE$)${}", {
    imports: ["java.util.Objects"],
  }),
  P("lambda", "as a function", "() -> $VALUE$${}", LONG),
];

const KOTLIN_BEHIND: Behind[] = [
  P("val", "keep it in a value", "val ${$NAME$} = $VALUE$${}", LONG),
  P("var", "keep it in a variable", "var ${$NAME$} = $VALUE$${}", LONG),
  P("for", "each of it", "for (${$ITEM$} in $VALUE$) {\n\t${}\n}"),
  P("iter", "each of it", "for (${$ITEM$} in $VALUE$) {\n\t${}\n}"),
  P("fori", "count up to it", "for (${i} in 0..<$VALUE$) {\n\t${}\n}"),
  P("forr", "count down from it", "for (${i} in $VALUE$ - 1 downTo 0) {\n\t${}\n}"),
  P("if", "if it is so", "if ($VALUE$) {\n\t${}\n}"),
  P("else", "if it is not so", "if ($NOT$) {\n\t${}\n}"),
  P("while", "as long as it is so", "while ($VALUE$) {\n\t${}\n}"),
  P("null", "if it is null", "if ($VALUE$ == null) {\n\t${}\n}"),
  P("nn", "if it is not null", "if ($VALUE$ != null) {\n\t${}\n}"),
  P("notnull", "if it is not null", "if ($VALUE$ != null) {\n\t${}\n}"),
  P("when", "by its value", "when ($VALUE$) {\n\t${}\n}"),
  P("return", "give it back", "return $VALUE$${}"),
  P("throw", "throw it", "throw $VALUE$${}"),
  P("try", "try it", "try {\n\t$VALUE$\n} catch (e: ${Exception}) {\n\t${}\n}"),
  P("sout", "print it", "println($VALUE$)${}"),
  P("soutv", "print it with its name", 'println("$SAID$ = $IN$")${}'),
  P("not", "the opposite", "$NOT$${}", LONG),
  P("par", "in brackets", "($VALUE$)${}", LONG),
  P("cast", "as another type", "($VALUE$ as ${Type})${}", VALUE),
  P("arg", "as an argument", "${method}($VALUE$)${}", LONG),
  P("with", "with it as this", "with($VALUE$) {\n\t${}\n}", LINES),
];

const JAVA_AROUND: Around[] = [
  { name: "if", text: "if (${condition}) {\n\t$SELECTION$\n}" },
  { name: "if / else", text: "if (${condition}) {\n\t$SELECTION$\n} else {\n\t${}\n}" },
  { name: "while", text: "while (${condition}) {\n\t$SELECTION$\n}" },
  { name: "do / while", text: "do {\n\t$SELECTION$\n} while (${condition});" },
  { name: "for", text: "for (int ${i} = 0; ${i} < ${count}; ${i}++) {\n\t$SELECTION$\n}" },
  {
    name: "try / catch",
    text: "try {\n\t$SELECTION$\n} catch (${Exception} e) {\n\tthrow new ${RuntimeException}(e);\n}",
  },
  { name: "try / finally", text: "try {\n\t$SELECTION$\n} finally {\n\t${}\n}" },
  {
    name: "try / catch / finally",
    text: "try {\n\t$SELECTION$\n} catch (${Exception} e) {\n\tthrow new ${RuntimeException}(e);\n} finally {\n\t${}\n}",
  },
  { name: "synchronized", text: "synchronized (${this}) {\n\t$SELECTION$\n}" },
  { name: "Runnable", text: "Runnable ${task} = () -> {\n\t$SELECTION$\n};" },
  { name: "{ }", text: "{\n\t$SELECTION$\n}" },
  { name: "( )", text: "($SELECTION$)", value: true },
  { name: "!( )", text: "!($SELECTION$)", value: true },
  { name: "((Type) … )", text: "((${Type}) $SELECTION$)", value: true },
];
const KOTLIN_AROUND: Around[] = [
  { name: "if", text: "if (${condition}) {\n\t$SELECTION$\n}" },
  { name: "if / else", text: "if (${condition}) {\n\t$SELECTION$\n} else {\n\t${}\n}" },
  { name: "while", text: "while (${condition}) {\n\t$SELECTION$\n}" },
  { name: "do / while", text: "do {\n\t$SELECTION$\n} while (${condition})" },
  { name: "for", text: "for (${item} in ${items}) {\n\t$SELECTION$\n}" },
  {
    name: "try / catch",
    text: "try {\n\t$SELECTION$\n} catch (e: ${Exception}) {\n\tthrow ${IllegalStateException}(e)\n}",
  },
  { name: "try / finally", text: "try {\n\t$SELECTION$\n} finally {\n\t${}\n}" },
  {
    name: "try / catch / finally",
    text: "try {\n\t$SELECTION$\n} catch (e: ${Exception}) {\n\tthrow ${IllegalStateException}(e)\n} finally {\n\t${}\n}",
  },
  { name: "synchronized", text: "synchronized(${this}) {\n\t$SELECTION$\n}" },
  { name: "run", text: "run {\n\t$SELECTION$\n}" },
  { name: "with", text: "with(${value}) {\n\t$SELECTION$\n}" },
  { name: "( )", text: "($SELECTION$)", value: true },
  { name: "!( )", text: "!($SELECTION$)", value: true },
  { name: "( … as Type)", text: "($SELECTION$ as ${Type})", value: true },
];

export const BUILT_IN: Record<CodeLang, Template[]> = { java: JAVA, kotlin: KOTLIN };
export const BEHIND: Record<CodeLang, Behind[]> = { java: JAVA_BEHIND, kotlin: KOTLIN_BEHIND };
export const AROUND: Record<CodeLang, Around[]> = { java: JAVA_AROUND, kotlin: KOTLIN_AROUND };

export { type Own, own, ownFrom, ownWrong, setOwn } from "../core/ownTemplates";

export const langOfPath = (path: string): CodeLang | null =>
  /\.java$/i.test(path) ? "java" : /\.kts?$/i.test(path) ? "kotlin" : null;

/** Every word that means something in a file; one's own comes before one that is built in. */
export function wordsFor(path: string, mine: Own[] = own()): Template[] {
  const lang = langOfPath(path);
  const chosen = mine.filter(
    (o) => (o.lang === "all" || o.lang === lang) && !o.text.includes("$SELECTION$"),
  );
  const taken = new Set(chosen.map((o) => o.word));
  return [
    ...chosen.map((o) => ({ word: o.word, says: o.says, text: o.text, at: "any" as const })),
    ...(lang ? BUILT_IN[lang] : []).filter((t) => !taken.has(t.word)),
  ];
}
export function aroundsFor(path: string, mine: Own[] = own()): Around[] {
  const lang = langOfPath(path);
  return [
    ...(lang ? AROUND[lang] : []),
    ...mine
      .filter((o) => (o.lang === "all" || o.lang === lang) && o.text.includes("$SELECTION$"))
      .map((o) => ({ name: o.word, text: o.text })),
  ];
}

// --- names and texts ------------------------------------------------------------

const KEYWORDS = new Set(
  "abstract as assert boolean break byte case catch char class const continue default do double else enum extends false final finally float for fun goto if implements import in instanceof int interface is long native new null package private protected public return short static super switch synchronized this throw throws transient true try typealias val var void volatile when while".split(
    " ",
  ),
);

/** The last name in a value: `repo.findUsers(1)` → `findUsers`. */
function lastName(value: string): { name: string; made: boolean } {
  let v = value.trim();
  if (/^".*"$/s.test(v)) return { name: "text", made: false };
  if (/^-?[\d_]+[lL]?$/.test(v)) return { name: "number", made: false };
  const made = /^new\s+([\w.]+)/.exec(v);
  if (made) return { name: made[1]?.split(".").pop() ?? "", made: true };
  // What stands in brackets at the end is not its name.
  for (;;) {
    const close = v.at(-1);
    const open =
      close === ")" ? "(" : close === "]" ? "[" : close === "}" ? "{" : close === ">" ? "<" : "";
    if (!open) break;
    let depth = 0;
    let i = v.length - 1;
    for (; i >= 0; i--) {
      if (v[i] === close) depth++;
      else if (v[i] === open && --depth === 0) break;
    }
    if (i <= 0) return { name: "", made: false };
    v = v.slice(0, i).trimEnd();
  }
  return { name: /[\w$]+$/.exec(v)?.[0] ?? "", made: false };
}
const decap = (s: string) =>
  /^[A-Z]{2,}$/.test(s)
    ? s.toLowerCase()
    : s.replace(/^[A-Z]+(?=[A-Z][a-z])|^[A-Z]/, (m) => m.toLowerCase());
const usable = (s: string, other: string) =>
  !s || /^\d/.test(s) ? other : KEYWORDS.has(s) ? `${s}1` : s;

/** A name for what a value gives: `getUserName()` → `userName`, `new Order()` → `order`. */
export function nameFor(value: string): string {
  const { name } = lastName(value);
  const bare = name.replace(
    /^(get|find|is|has|load|fetch|read|create|build|make|to|of)(?=[A-Z])/,
    "",
  );
  // `findById` and `getByName` say how, not what.
  const what = /^By[A-Z]/.test(bare) ? "" : bare.replace(/By[A-Z]\w*$/, "");
  return usable(decap(what), "value");
}
/** A name for one of many: `users` → `user`, `entries` → `entry`. */
export function itemOf(value: string): string {
  const many = nameFor(value).replace(/(List|Set|Collection|Array)$/, "");
  const one = many
    .replace(/ies$/, "y")
    .replace(/(ss|sh|ch|x|z)es$/, "$1")
    .replace(/([^s])s$/, "$1");
  return usable(one === nameFor(value) || !one || one === "value" ? "item" : one, "item");
}

const TURNED: Record<string, string> = {
  "==": "!=",
  "!=": "==",
  "<": ">=",
  ">": "<=",
  "<=": ">",
  ">=": "<",
  "===": "!==",
  "!==": "===",
};
/** Names, calls and dots only: nothing in it binds weaker than a `!` before it. */
function chain(v: string): boolean {
  let depth = 0;
  for (const c of v) {
    if ("([".includes(c)) depth++;
    else if (")]".includes(c)) depth--;
    else if (!depth && !/[\w$.?]/.test(c)) return false;
    if (depth < 0) return false;
  }
  return depth === 0;
}
/** The opposite, as one would write it: `a == b` → `a != b`, `x.ok()` → `!x.ok()`. */
export function negate(value: string): string {
  const v = value.trim();
  if (v === "true" || v === "false") return v === "true" ? "false" : "true";
  if (chain(v)) return `!${v}`;
  if (v[0] === "!" && chain(v.slice(1))) return v.slice(1);
  const two = /^(.+?)\s*(===|!==|==|!=|<=|>=|<|>)\s*(.+)$/s.exec(v);
  // One comparison of two values, and nothing else that binds.
  if (
    two &&
    chain(two[1] ?? "") &&
    (chain(two[3] ?? "") || /^(-?\d[\d_.]*[lLfFdD]?|"[^"]*")$/.test(two[3] ?? ""))
  )
    return `${two[1]} ${TURNED[two[2] ?? ""]} ${two[3]}`;
  return `!(${v})`;
}

/** Text of the code itself inside a template: its braces are no places to fill in. */
export const literal = (s: string) => s.replace(/[{}]/g, "\\$&");

/** Puts what is known into a template; what is left are places to fill in. */
export function filled(text: string, known: Record<string, string>): string {
  // A place to fill in that holds something known (`${$NAME$}`) keeps it as its first text.
  return text.replace(/\$([A-Z]{2,})\$/g, (all, key: string) =>
    key in known ? (known[key] ?? "") : all,
  );
}

export function behindText(b: Behind, value: string, lang: CodeLang = "java"): string {
  // In a Kotlin text a `$` would begin a value.
  const quoted = value.replace(/["\\]/g, "\\$&");
  return filled(b.text, {
    VALUE: literal(value),
    NOT: literal(negate(value)),
    // In a Kotlin text a name stands without braces.
    IN: /^[A-Za-z_]\w*$/.test(value) ? `$${value}` : `$${literal(`{${value}}`)}`,
    NAME: nameFor(value),
    ITEM: itemOf(value),
    SAID: literal(lang === "kotlin" ? quoted.replace(/\$/g, "\\$$") : quoted),
  });
}

/** Lines without the indent they share. */
export function outdent(text: string): string {
  const lines = text.split("\n");
  const leads = lines.filter((l) => l.trim()).map((l) => /^[\t ]*/.exec(l)?.[0].length ?? 0);
  const least = leads.length ? Math.min(...leads) : 0;
  return lines.map((l) => (l.trim() ? l.slice(least) : "")).join("\n");
}
/** The template with the lines in it, each as far in as the place they go to. */
export function aroundText(a: Around, lines: string): string {
  return a.text.replace(
    /^([\t ]*)?(.*)\$SELECTION\$/m,
    (_all, lead: string | undefined, before: string) => {
      const body = literal(outdent(lines)).split("\n");
      return body
        .map((l, i) => (i ? (l ? (lead ?? "") + l : "") : (lead ?? "") + before + l))
        .join("\n");
    },
  );
}

/** Import lines that are missing, and where they go (an offset). */
export function importsToAdd(
  text: string,
  names: string[],
  lang: CodeLang,
): { at: number; insert: string } | null {
  const end = lang === "java" ? ";" : "";
  const has = (n: string) => {
    const pack = n.replace(/\.\w+$/, "").replace(/\./g, "\\.");
    const last = n.split(".").pop();
    return new RegExp(`^\\s*import\\s+${pack}\\.(${last}|\\*)\\s*;?\\s*$`, "m").test(text);
  };
  const missing = names.filter((n) => !has(n)).sort();
  if (!missing.length) return null;
  const lines = missing.map((n) => `import ${n}${end}`).join("\n");
  let last: RegExpExecArray | null = null;
  for (const m of text.matchAll(/^[ \t]*import\s+[\w.*`]+([ \t]+as[ \t]+\w+)?[ \t]*;?[ \t]*$/gm))
    last = m;
  if (last) return { at: last.index + last[0].length, insert: `\n${lines}` };
  const pack = /^[ \t]*package\s+[\w.`]+[ \t]*;?[ \t]*$/m.exec(text);
  if (pack) return { at: pack.index + pack[0].length, insert: `\n\n${lines}` };
  return { at: 0, insert: `${lines}\n\n` };
}
