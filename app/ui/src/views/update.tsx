/** A newer version: what is new in it, and one button that gets and opens it. */
import { createMemo, createSignal, Match, Show, Switch } from "solid-js";
import { look, sessions } from "../core/agents";
import { saveAll, unsaved } from "../core/app";
import { openWeb } from "../core/os";
import { alive, runs } from "../core/running";
import { getUpdate, newer, putUpdate, setStep, step } from "../core/updates";
import { Markdown } from "../kit/Markdown";
import { Popover } from "../kit/Popover";
import "./update.css";

const mb = (n: number) => `${(n / 1e6).toFixed(n < 1e7 ? 1 : 0)} MB`;
const many = (n: number, one: string, more: string) => (n === 1 ? `1 ${one}` : `${n} ${more}`);

/** What would be ended or lost, in words; "" for nothing. */
export const atWork = (agents: number, apps: number, files: number) => {
  const ends = [
    agents && many(agents, "agent at work", "agents at work"),
    apps && many(apps, "running application", "running applications"),
  ].filter(Boolean);
  return [
    ends.length && `The restart stops ${ends.join(" and ")}.`,
    files && `${many(files, "file is", "files are")} not saved yet.`,
  ]
    .filter(Boolean)
    .join(" ");
};

export function UpdatePanel(props: { at: HTMLElement; close: () => void }) {
  look();
  const [saving, setSaving] = createSignal(false);
  const agents = () => sessions().filter((s) => s.running).length;
  const apps = () => runs().filter(alive).length;
  const files = () => unsaved().length;
  const held = createMemo(() => atWork(agents(), apps(), files()));
  let open = true;
  const close = () => {
    open = false;
    props.close();
  };
  const put = async () => {
    setSaving(true);
    try {
      if (files()) await saveAll();
      await putUpdate();
    } catch (e) {
      setStep({ at: "failed", why: e instanceof Error ? e.message : String(e), ready: true });
    } finally {
      setSaving(false);
    }
  };
  const go = async () => {
    // One click is enough, unless something would be stopped or one went on working.
    if ((await getUpdate()) && open && !held()) await put();
  };
  const gets = () => {
    const s = step();
    return s.at === "gets" ? s : undefined;
  };
  const failed = () => {
    const s = step();
    return s.at === "failed" ? s : undefined;
  };
  const web = (url: string) => void openWeb(url).catch(() => undefined);
  return (
    <Popover label="Update" at={props.at} width={360} close={close}>
      <Show when={newer()}>
        {(n) => (
          <div class="update">
            <h3>Version {n().version}</h3>
            <Show when={n().notes}>
              <div class="update-notes">
                <Markdown text={n().notes} open={web} />
              </div>
            </Show>
            <Show when={n().stuck}>
              <p class="fg2">{n().stuck}</p>
            </Show>
            <Show when={failed()}>{(f) => <p class="s-danger">{f().why}</p>}</Show>
            <Show when={step().at === "ready"}>
              <p class="fg2">{held() || "Downloaded and checked."}</p>
            </Show>
            <Show when={gets()}>
              {(g) => (
                <div class="update-gets">
                  <progress
                    aria-label="Downloaded"
                    value={g().all ? g().got : undefined}
                    max={g().all ?? undefined}
                  />
                  <span class="meta num">
                    {mb(g().got)}
                    {g().all ? ` of ${mb(g().all ?? 0)}` : ""}
                  </span>
                </div>
              )}
            </Show>
            <div class="update-foot">
              <Switch>
                <Match when={n().stuck}>
                  <Show when={n().page}>
                    <button type="button" class="btn sm" onClick={() => web(n().page)}>
                      Open the download page
                    </button>
                  </Show>
                </Match>
                <Match when={step().at === "gets"}>
                  <span class="meta">You can go on working.</span>
                </Match>
                <Match when={step().at === "puts"}>
                  <span class="busy-ring" aria-hidden="true" />
                  <span class="meta">Starting the new version…</span>
                </Match>
                <Match when={step().at === "ready" || failed()?.ready}>
                  <button
                    type="button"
                    class="btn sm primary"
                    disabled={saving()}
                    onClick={() => void put()}
                  >
                    {files() ? "Save all and restart" : "Restart now"}
                  </button>
                  <button type="button" class="btn sm ghost" onClick={close}>
                    Later
                  </button>
                </Match>
                <Match when={true}>
                  <button type="button" class="btn sm primary" onClick={() => void go()}>
                    {failed() ? "Try again" : "Update and restart"}
                  </button>
                  <button type="button" class="btn sm ghost" onClick={close}>
                    Later
                  </button>
                  <Show when={n().size}>{(s) => <span class="meta num">{mb(s())}</span>}</Show>
                </Match>
              </Switch>
            </div>
          </div>
        )}
      </Show>
    </Popover>
  );
}
