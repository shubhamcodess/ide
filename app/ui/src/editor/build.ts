/**
 * The build of a Maven or Gradle repository and its libraries (ADR-0049):
 * whether what the build files ask for is loaded, and loading it into the
 * running Java server without a restart.
 */
import { createStore } from "solid-js/store";
import { helps } from "../core/builds";
import { checkQuietly } from "../core/holes";
import { notify } from "../core/notify";
import type { Failure } from "../core/project";
import { call, subscribe } from "../core/rpc";
import { isTrusted, trust } from "../core/trust";
import { BUILD_FILE } from "../views/fileKinds";
import { LANGS, restartAll, setNoLibraries } from "./lsp";
import { activeFile, openEditors } from "./state";

export interface Build {
  root: string;
  tool: "maven" | "gradle" | null;
  /** `unreadable`: the build file has an error of its own. */
  status: "fresh" | "stale" | "none" | "unreadable";
}

/** By build file. */
export const [builds, setBuilds] = createStore<Record<string, Build>>({});
/** Repositories whose build runs now. */
export const [loadingBuilds, setLoadingBuilds] = createStore<Record<string, boolean>>({});

export const absolute = (root: string, path: string) => `${root.replace(/[\\/]+$/, "")}/${path}`;
export const toolName = (b?: Build) => (b?.tool === "gradle" ? "Gradle" : "Maven");

/** Asks again whether a build file's changes are loaded. */
export async function lookAtBuild(file: string): Promise<Build | null> {
  try {
    const b = await call<Build>("lsp.build_state", { path: file });
    setBuilds(file, b);
    return b;
  } catch {
    return null;
  }
}

/** The other build files of the same repository that are on screen. */
const lookAtAll = (root: string) =>
  Promise.all(
    Object.keys(builds)
      .filter((f) => builds[f]?.root === root)
      .map(lookAtBuild),
  );

interface Loaded {
  root: string;
  status: "loaded" | "failed" | "untrusted";
  reason?: string;
  act?: Failure["act"];
  file?: string | null;
  libraries?: number;
  restart?: boolean;
}

/** Saves the open build files, runs the build tool and hands its libraries to the Java server. */
export async function loadBuild(file: string): Promise<void> {
  const b = await lookAtBuild(file);
  if (!b?.tool) {
    notify({ kind: "info", text: "No Maven or Gradle build here. Open a file of one first." });
    return;
  }
  if (loadingBuilds[b.root]) return;
  const tool = toolName(b);
  setLoadingBuilds(b.root, true);
  try {
    // The build tool reads the disk, not the editors.
    for (const s of openEditors.values())
      if (
        s.file.startsWith(`${b.root}/`) &&
        BUILD_FILE.test(s.file.split("/").pop() ?? "") &&
        s.text() !== s.savedText()
      )
        await s.save();
    const r = await call<Loaded>("lsp.load_build", { path: file }, 660_000);
    if (r.status === "untrusted") {
      notify({
        kind: "info",
        text: `${tool} runs code from this repository, so it needs your trust first.`,
        actions: [
          {
            label: "Trust and load",
            run: () =>
              void (async () => {
                if (isTrusted(b.root) || (await trust(b.root))) await loadBuild(file);
              })(),
          },
        ],
      });
      return;
    }
    if (r.status === "failed") {
      notify({
        kind: "error",
        text: `${tool} could not load the changes: ${r.reason ?? "the build failed"}`,
        actions: [
          ...helps(r, b.root, b.tool),
          { label: "Try again", run: () => void loadBuild(file) },
        ],
      });
      return;
    }
    for (const l of LANGS) setNoLibraries(l, false);
    if (r.restart) await restartAll();
    void checkQuietly(b.root, true);
    const n = r.libraries ?? 0;
    notify({
      kind: "success",
      text: `${tool} changes loaded: ${n} ${n === 1 ? "library" : "libraries"}.`,
    });
  } catch (e) {
    notify({
      kind: "error",
      text: `${tool} could not load the changes: ${e instanceof Error ? e.message : e}`,
    });
  } finally {
    setLoadingBuilds(b.root, false);
    void lookAtAll(b.root);
  }
}

/** A build file changed: its editor shows the button; from elsewhere it is asked. */
function changed(root: string) {
  void lookAtAll(root);
  const f = activeFile();
  if (loadingBuilds[root] || (f && BUILD_FILE.test(f.path.split("/").pop() ?? ""))) return;
  void lookAtBuild(`${root}/pom.xml`).then((b) => {
    if (b?.status !== "stale") return;
    notify({
      kind: "info",
      text: `The build files changed. Load the ${toolName(b)} changes to use the new libraries.`,
      actions: [{ label: "Load changes", run: () => void loadBuild(`${root}/pom.xml`) }],
    });
  });
}

let watching = false;
export function watchBuilds() {
  if (watching) return;
  watching = true;
  void subscribe(["lsp.build_changed"], (e) => {
    if (e.topic !== "lsp.build_changed") return;
    const p = e.payload as { data?: { root?: string }; root?: string } | undefined;
    const root = p?.data?.root ?? p?.root;
    if (root) changed(root);
  }).catch(() => {
    watching = false;
  });
}
