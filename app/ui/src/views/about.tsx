/** What this app is: its version and what it runs on, to read or to pass on. */
import { For, Show } from "solid-js";
import { appInfo, infoRows } from "../core/app";
import { notify } from "../core/notify";
import { copyToClipboard } from "../core/os";
import { createRead } from "../core/read";
import { Popover } from "../kit/Popover";
import "./about.css";

export function About(props: { at: HTMLElement; close: () => void }) {
  const [info] = createRead(appInfo);
  const copy = async () => {
    const i = info.latest;
    if (!i) return;
    const rows = infoRows(i).map(([k, v]) => `${k}: ${v}`);
    await copyToClipboard([i.name, ...rows].join("\n"));
    notify({ kind: "success", text: "Copied." });
    props.close();
  };
  return (
    <Popover label="About" at={props.at} width={300} close={props.close}>
      <div class="about">
        <Show
          when={!info.error && info.latest}
          fallback={
            <p class="meta">{info.error ? "The local service does not answer." : "Reading…"}</p>
          }
        >
          {(i) => (
            <>
              <h3>{i().name}</h3>
              <dl>
                <For each={infoRows(i())}>
                  {([k, v]) => (
                    <>
                      <dt>{k}</dt>
                      <dd>{v}</dd>
                    </>
                  )}
                </For>
              </dl>
              <button type="button" class="btn sm" onClick={() => void copy()}>
                Copy
              </button>
            </>
          )}
        </Show>
      </div>
    </Popover>
  );
}
