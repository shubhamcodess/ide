/** A picture file in an editor tab: fitted, or at its own size on a click. */
import { createResource, createSignal, onCleanup, onMount, Show } from "solid-js";
import { pictureAt, whatIsAt } from "../core/agentFiles";
import { bytes } from "../core/units";
import "./picture.css";

export function PictureFile(props: { root: string; path: string }) {
  const full = () => `${props.root.replace(/[\\/]+$/, "")}/${props.path}`;
  const [shot, { refetch }] = createResource(full, async (path) => {
    const [at] = await whatIsAt([path]);
    return { at, data: at ? await pictureAt(path, at.modified) : null };
  });
  const [own, setOwn] = createSignal(false);
  const [dims, setDims] = createSignal("");
  // Drawn anew by a program or an agent meanwhile.
  const again = () => void refetch();
  onMount(() => window.addEventListener("focus", again));
  onCleanup(() => window.removeEventListener("focus", again));
  return (
    <div class="picture-file">
      <Show
        when={shot.latest?.data}
        fallback={
          <Show when={!shot.loading}>
            <div class="editor-error">
              {shot.latest?.at
                ? "This picture is too large to show here."
                : `${props.path} was deleted.`}
            </div>
          </Show>
        }
      >
        {(d) => (
          <>
            <button
              type="button"
              class="picture-stage"
              classList={{ own: own() }}
              aria-label={own() ? "Fit it into the view" : "Show it at its own size"}
              onClick={() => setOwn(!own())}
            >
              <img
                src={d()}
                alt={props.path}
                onLoad={(e) =>
                  setDims(`${e.currentTarget.naturalWidth} × ${e.currentTarget.naturalHeight}`)
                }
              />
            </button>
            <div class="picture-foot num">
              <span>{dims()}</span>
              <span>{bytes(shot.latest?.at?.size ?? 0)}</span>
              <span>{own() ? "Own size" : "Fitted"}</span>
            </div>
          </>
        )}
      </Show>
    </div>
  );
}
