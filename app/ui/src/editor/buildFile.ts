/**
 * Help inside a build file (ADR-0053): the problems of its model, and where its
 * names lead. What can be typed is in complete.ts, adding a library in addLibrary.ts.
 */
import type { EditorState } from "@codemirror/state";
import type { EditorView } from "@codemirror/view";
import { checkQuietly, listeners } from "../core/holes";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import { lookAtBuild } from "./build";
import type { Issue, Pos } from "./doc";
import { goTo } from "./goto";

const isPom = (path: string) => /(^|\/)(pom\.xml|[^/]+\.pom)$/.test(path);
/** A Maven or Gradle file the daemon reads as one (mod-build). */
export const isBuildFile = (path: string) =>
  isPom(path) || /(\.gradle(\.kts)?|\.versions\.toml)$/.test(path);
/** The settings of a Spring application. */
export const isSpringConfig = (path: string) =>
  /(^|\/)(application|bootstrap)(-[\w.-]+)?\.(ya?ml|properties)$/.test(path);

interface Problem {
  from: number;
  to: number;
  message: string;
  severity: "error" | "warning";
  /** A known hole of a library, not a mistake. */
  security?: boolean;
  /** The version that closes it, and where it is written. */
  change?: { from: number; to: number; insert: string } | null;
}

const place = (state: EditorState, at: number): Pos => {
  const line = state.doc.lineAt(Math.min(at, state.doc.length));
  return { line: line.number - 1, col: Math.min(at, state.doc.length) - line.from };
};

/** Asks for the problems of the model a moment after the last change. */
export function modelProblems(
  view: EditorView,
  f: { root: string; path: string },
  show: (list: Issue[]) => void,
) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const look = async () => {
    const doc = view.state.doc;
    try {
      const r = await call<{ problems: Problem[] }>("build.check", { ...f, text: doc.toString() });
      if (!view.state.doc.eq(doc)) return;
      show(
        r.problems.map((p) => ({
          range: { start: place(view.state, p.from), end: place(view.state, p.to) },
          message: p.message,
          severity: p.severity,
          source: p.security ? "Security" : isPom(f.path) ? "Maven" : "Gradle",
          fix: p.change
            ? {
                title: `Change to ${p.change.insert}`,
                insert: p.change.insert,
                at: {
                  from: p.change.from,
                  to: p.change.to,
                  was: doc.sliceString(p.change.from, p.change.to),
                },
              }
            : undefined,
        })),
      );
    } catch {
      // The build is still checked when it is loaded.
    }
  };
  const again = () => void look();
  listeners.add(again);
  // Where it is allowed, its libraries are looked up by themselves.
  void lookAtBuild(`${f.root}/${f.path}`).then((b) => b?.tool && checkQuietly(b.root));
  return {
    soon(ms = 500) {
      clearTimeout(timer);
      timer = setTimeout(() => void look(), ms);
    },
    stop: () => {
      clearTimeout(timer);
      listeners.delete(again);
    },
  };
}

/** To the parent, module, library or property under a position. */
export async function goFromBuild(view: EditorView, f: { root: string; path: string }, at: number) {
  try {
    const { target } = await call<{
      target: { root: string; path: string; line: number; col: number } | null;
    }>("build.target", { ...f, text: view.state.doc.toString(), at });
    if (target) goTo(target.root, target.path, target.line + 1, target.col + 1);
    else
      notify({
        kind: "info",
        text: "Nothing to go to here, or this library is not on this computer yet. Load the build's changes to get it.",
      });
  } catch (e) {
    notify({ kind: "error", text: e instanceof Error ? e.message : String(e) });
  }
}
