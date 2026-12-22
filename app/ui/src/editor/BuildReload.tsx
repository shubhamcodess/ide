/** In a build file's editor: loads its changes, as IntelliJ's floating Maven and Gradle button. */
import { createMemo, onCleanup, onMount, Show } from "solid-js";
import { followDisk, type Stamp } from "../core/disk";
import { keyFor } from "../core/keymap";
import { Icon } from "../kit/icons";
import { BUILD_FILE } from "../views/fileKinds";
import {
  absolute,
  builds,
  loadBuild,
  loadingBuilds,
  lookAtBuild,
  toolName,
  watchBuilds,
} from "./build";
import type { ToolProps } from "./EditorTools";
import { isLibrary } from "./navigate";
import { dirtyFiles } from "./state";

function Button(p: ToolProps) {
  const file = absolute(p.root, p.path);
  const build = () => builds[file];
  const busy = () => !!loadingBuilds[build()?.root ?? ""];
  const changes = createMemo(
    () => !!dirtyFiles[file] || build()?.status === "stale" || build()?.status === "unreadable",
  );
  const tool = () => toolName(build());
  const text = () => {
    if (busy()) return `Loading ${tool()}…`;
    if (changes()) return `Load ${tool()} changes`;
    return build()?.status === "none" ? `Load ${tool()}` : "";
  };
  const hint = () => {
    const key = keyFor("build.load");
    const what = changes()
      ? "The libraries and modules of this file are not loaded yet"
      : build()?.status === "none"
        ? "The libraries of this build were never loaded"
        : `${tool()} is up to date. Load its libraries again`;
    return busy() ? `${tool()} is resolving the libraries` : `${what}${key ? ` (${key})` : ""}`;
  };
  onMount(() => {
    watchBuilds();
    void lookAtBuild(file);
    // Saved here, or changed by Git or another program.
    let known: Stamp = null;
    onCleanup(
      followDisk(p.root, {
        paths: () => ({ [p.path]: known }),
        changed: (_, stamp) => {
          known = stamp;
          void lookAtBuild(file);
        },
      }),
    );
  });
  return (
    <Show when={build()?.tool}>
      <button
        type="button"
        class="etool etool-build"
        classList={{ wanted: !!text() && !busy() }}
        aria-label={text() || `Load ${tool()} again`}
        title={hint()}
        disabled={busy()}
        onClick={() => void loadBuild(file)}
      >
        <Show when={busy()} fallback={<Icon name="reload" size={14} />}>
          <span class="busy-ring" aria-hidden="true" />
        </Show>
        <Show when={text()}>
          <span>{text()}</span>
        </Show>
      </button>
      <span class="etool-sep" />
    </Show>
  );
}

export function BuildReload(p: ToolProps) {
  return (
    <Show when={BUILD_FILE.test(p.path.split("/").pop() ?? "") && !isLibrary(p.root)}>
      <Button {...p} />
    </Show>
  );
}
