/** A start that failed, in words: what is wrong, where, and what one can do. */

export interface StartFailure {
  title: string;
  /** One or two sentences under the title. */
  say: string;
  /** The first place in the code, when the compiler named one. */
  at?: { file: string; line: number; col: number };
  /** What the tools said, whole; empty when `say` is all there is. */
  details: string;
  /** What helps besides trying again. */
  help?: "setting" | "background";
}

/** Maven, javac under Gradle, and the Kotlin compiler under either. */
const PLACES = [
  /^\[ERROR\]\s+(?:file:\/\/)?(.+?\.(?:java|kt)):\[?(\d+)[,:](\d+)\]?:?\s*(.*)$/m,
  /^e:\s+(?:file:\/\/)?(.+?\.kt):(\d+):(\d+):?\s*(.*)$/m,
  /^(\/.+?\.java|[A-Za-z]:\\.+?\.java):(\d+)(?::(\d+))?:\s*error:\s*(.*)$/m,
];

export function explain(text: string): StartFailure {
  const lines = text.trim().split("\n");
  const first = lines[0] ?? "";
  const rest = lines.slice(1).join("\n").trim();
  if (/^compile failed/.test(first)) {
    for (const p of PLACES) {
      const m = p.exec(rest);
      if (!m) continue;
      const file = m[1] ?? "";
      const name = file.split(/[\\/]/).pop();
      return {
        title: "The code does not compile",
        say: `${name}, line ${m[2]}: ${m[4] || "see the output below"}`,
        at: { file, line: Number(m[2]), col: Number(m[3] ?? 1) },
        details: rest,
      };
    }
    const said = lines.find((l) => /^\[ERROR\]\s+\S/.test(l))?.replace(/^\[ERROR\]\s+/, "");
    return {
      title: /timed out/.test(first) ? "Compiling took too long" : "The build failed",
      say: said ?? "The build tool ended with an error.",
      details: rest,
    };
  }
  const libraries = /^The build tool could not tell the libraries: (.*)$/.exec(first);
  if (libraries)
    return {
      title: "The libraries could not be read",
      say: libraries[1] ?? "",
      details: rest,
    };
  if (/is already running$/.test(first))
    return {
      title: "Another job of this project is not done yet",
      say: "See it in Background work, wait for it or stop it there, then start again.",
      details: "",
      help: "background",
    };
  if (/^no JDK found/.test(first))
    return {
      title: "No Java was found to run it",
      say: "Choose one in the run setting, or install a JDK that fits the project.",
      details: "",
      help: "setting",
    };
  const secrets = /^these secrets are not in the keychain yet: (.*?);/.exec(first);
  if (secrets)
    return {
      title: "A secret has no value yet",
      say: `Give ${secrets[1]} a value in the run setting.`,
      details: "",
      help: "setting",
    };
  return { title: "It did not start", say: first, details: rest, help: "setting" };
}
