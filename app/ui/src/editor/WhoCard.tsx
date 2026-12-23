/** The card of a commit in the editor: who, when, why, and where to go from there. */

import { For, Show } from "solid-js";
import { ago } from "../core/estate";
import { notify } from "../core/notify";
import { copyToClipboard, openWeb } from "../core/os";
import { readSettings } from "../core/prefs";
import { showPull } from "../core/pulls";
import { createRead } from "../core/read";
import { call } from "../core/rpc";
import { pageOf, refsIn, ticketPage } from "./whoText";

export interface WhoCardProps {
  root: string;
  sha: string;
  author: string;
  email: string;
  time: number;
  summary: string;
  actions: { label: string; title?: string; run: () => void }[];
}

/** Where a repository lives on the web, asked once. */
const webs = new Map<string, Promise<string | null>>();
const webOf = (root: string) => {
  let w = webs.get(root);
  if (!w) {
    w = call<{ web: string | null }>("git.web", { root }).then(
      (r) => r.web,
      () => {
        webs.delete(root);
        return null;
      },
    );
    webs.set(root, w);
  }
  return w;
};

const go = (url: string) =>
  openWeb(url).catch((e) =>
    notify({ kind: "error", text: e instanceof Error ? e.message : String(e) }),
  );

export function WhoCard(props: WhoCardProps) {
  const [more] = createRead(async () => {
    const [shown, web, set] = await Promise.all([
      call<{ message: string }>("git.show", { root: props.root, rev: props.sha, files: false }),
      webOf(props.root),
      readSettings().catch(() => null),
    ]);
    const git = set?.effective.git as Record<string, unknown> | undefined;
    const pattern = git?.ticket_link ?? set?.effective["git.ticket_link"];
    return { message: shown.message, web, pattern };
  });
  const ready = () => (more.error ? undefined : more());
  const body = () => ready()?.message.split("\n").slice(1).join("\n").trim() ?? "";
  const refs = () => refsIn(ready()?.message ?? props.summary);
  const links = () => {
    const web = ready()?.web;
    return [
      ...refs().pulls.map((n) => ({
        label: `Pull request #${n}`,
        url: web ? pageOf(web, "pull", n) : null,
        run: () => showPull({ root: props.root, number: n }),
      })),
      ...refs().tickets.map((t) => ({
        label: t,
        url: ticketPage(ready()?.pattern, t),
        run: undefined,
      })),
    ];
  };
  return (
    <>
      <div class="wc-body">
        <div class="strong">{props.summary}</div>
        <Show when={body()}>
          <div class="wc-text scroll">{body()}</div>
        </Show>
        <div class="wc-by">
          {props.author} <span class="fg3">{props.email}</span>
          <br />
          <span class="fg3">
            {new Date(props.time * 1000).toLocaleString()} ({ago(props.time)})
          </span>
        </div>
        <Show when={links().length}>
          <div class="wc-links">
            <For each={links()}>
              {(l) => (
                <Show
                  when={l.url}
                  fallback={
                    <span class="log-ref" title="Set git.ticket_link to open tickets from here">
                      {l.label}
                    </span>
                  }
                >
                  {(url) => (
                    <button
                      type="button"
                      class="log-ref"
                      title={l.run ? "Open it here" : `Open ${url()} in your browser`}
                      onClick={() => (l.run ? l.run() : void go(url()))}
                    >
                      {l.label}
                    </button>
                  )}
                </Show>
              )}
            </For>
          </div>
        </Show>
      </div>
      <div class="wc-foot">
        <For each={props.actions}>
          {(a) => (
            <button type="button" class="btn ghost sm" title={a.title} onClick={() => a.run()}>
              {a.label}
            </button>
          )}
        </For>
        <span class="grow" />
        <button
          type="button"
          class="log-id mono"
          title={`${props.sha}\nClick to copy`}
          onClick={() =>
            void copyToClipboard(props.sha)
              .then(() => notify({ kind: "success", text: `Copied ${props.sha.slice(0, 8)}` }))
              .catch(() => notify({ kind: "error", text: "Copying is not allowed here." }))
          }
        >
          {props.sha.slice(0, 8)}
        </button>
      </div>
    </>
  );
}
