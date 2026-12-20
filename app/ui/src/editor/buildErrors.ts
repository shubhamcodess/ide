/**
 * Compile errors from Maven, Gradle and the Kotlin compiler, put on their
 * lines. They last until the file is edited or the next build.
 */
import { createStore, reconcile } from "solid-js/store";
import type { Issue } from "./doc";

/** `[ERROR] /a/B.java:[12,34] message` (Maven), `/a/B.java:12: error: message` (javac, Gradle), `e: file:///a/B.kt:12:34 message` (Kotlin). */
const MAVEN = /^\[(ERROR|WARNING)\]\s+(.+?\.(?:java|kts?)):\[(\d+)(?:,(\d+))?\]\s*(.*)$/;
const JAVAC = /^(?:\[[^\]]*\]\s*)?(.+?\.java):(\d+):\s+(error|warning):\s+(.*)$/;
const KOTLIN = /^([ew]):\s+(?:file:\/\/)?(.+?\.kts?):(\d+):(\d+):?\s+(.*)$/;

const clean = (p: string) => p.trim().replace(/^\/(?=[A-Za-z]:)/, "");

export function parseBuild(lines: string[]): Record<string, Issue[]> {
  const out: Record<string, Issue[]> = {};
  const seen = new Set<string>();
  const add = (path: string, line: string, col: string | undefined, sev: string, text: string) => {
    const key = `${path}:${line}:${text}`;
    if (seen.has(key)) return;
    seen.add(key);
    const at = { line: Math.max(0, Number(line) - 1), col: Math.max(0, Number(col ?? 1) - 1) };
    const list = out[clean(path)] ?? [];
    list.push({
      range: { start: at, end: col ? at : { line: at.line, col: 10_000 } },
      message: text.trim() || "the build failed here",
      severity: /^w/i.test(sev) ? "warning" : "error",
      source: "Build",
    });
    out[clean(path)] = list;
  };
  for (const raw of lines) {
    // Colours from the build tool.
    // biome-ignore lint/suspicious/noControlCharactersInRegex: escape sequences start with ESC
    const l = raw.replace(/\u001b\[[0-9;]*m/g, "").trimEnd();
    const m = l.match(MAVEN);
    if (m) {
      add(m[2] ?? "", m[3] ?? "1", m[4], m[1] ?? "", m[5] ?? "");
      continue;
    }
    const j = l.match(JAVAC);
    if (j) {
      add(j[1] ?? "", j[2] ?? "1", undefined, j[3] ?? "", j[4] ?? "");
      continue;
    }
    const k = l.match(KOTLIN);
    if (k) add(k[2] ?? "", k[3] ?? "1", k[4], k[1] ?? "", k[5] ?? "");
  }
  return out;
}

/** Keyed by absolute path. */
export const [buildIssues, setBuildIssues] = createStore<Record<string, Issue[]>>({});

/** Replaces what the last build said; returns how many errors there are and the first place. */
export function showBuild(lines: string[]): {
  errors: number;
  first?: { path: string; issue: Issue };
} {
  const found = parseBuild(lines);
  setBuildIssues(reconcile(found));
  let errors = 0;
  let first: { path: string; issue: Issue } | undefined;
  for (const [path, list] of Object.entries(found))
    for (const issue of list) {
      if (issue.severity !== "error") continue;
      errors++;
      first ??= { path, issue };
    }
  return { errors, first };
}
