/** What came back: how it went, the text laid out, the headers, and ways to copy it. */
import { createMemo, createSignal, For, Show } from "solid-js";
import { openSettings } from "../core/commands";
import { type Answer, copyCurl, type Draft, giveUp } from "../core/http";
import { kindOf, laidOut } from "../core/httpText";
import { openView } from "../core/layout";
import { openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import { saveText } from "../core/os";
import { message } from "../core/running";
import { bytes } from "../core/units";
import { debugging, setShown, standing } from "../editor/debug";
import { copyText } from "../editor/gitActions";
import { CodeBox } from "../kit/CodeBox";
import { Icon } from "../kit/icons";

const [side, setSide] = createSignal<"body" | "headers">("body");
/** As it came, not laid out. */
const [raw, setRaw] = createSignal(false);

const toDebugger = (id: string) => {
  setShown(id);
  openView("debugger", { singleton: true, where: "bottom" });
};
/** Nothing yet, or why there is no answer. */
function Unanswered(props: { text?: string }) {
  return (
    <>
      <span>{props.text ?? "The answer comes here."}</span>
      <Show when={/did not answer within/.test(props.text ?? "")}>
        <button type="button" class="btn sm" onClick={() => openSettings("HTTP requests")}>
          Change the time limit
        </button>
      </Show>
    </>
  );
}

const header = (a: Answer, name: string) =>
  a.headers.find(([k]) => k.toLowerCase() === name)?.[1] ?? "";
/** A name for the file: the end of the address, and what it is. */
export function fileOf(url: string, type: string, kind: string): string {
  const last = url
    .replace(/[?#].*$/, "")
    .replace(/^\w+:\/\/[^/]*/, "")
    .split("/")
    .filter(Boolean)
    .pop();
  const end = /html/i.test(type) ? "html" : kind === "text" ? "txt" : kind;
  const name = (last ?? "answer").replace(/[^\w.-]/g, "-");
  return /\.\w{1,5}$/.test(name) ? name : `${name}.${end}`;
}

export function RequestAnswer(props: { d: Draft }) {
  let find: (() => void) | undefined;
  const a = () => props.d.answer;
  const type = createMemo(() => {
    const it = a();
    return it ? header(it, "content-type") : "";
  });
  const text = createMemo(() => {
    const it = a();
    return !it ? "" : raw() ? it.body : laidOut(type(), it.body);
  });
  const kind = createMemo(() => kindOf(type(), a()?.body ?? ""));
  const heads = () => (a()?.headers ?? []).map(([k, v]) => `${k}: ${v}`).join("\n");
  const save = async () => {
    try {
      const file = await saveText(fileOf(props.d.req.url, type(), kind()), text());
      if (file) notify({ kind: "success", text: `Saved as ${file}` });
    } catch (e) {
      notify({ kind: "error", text: message(e) });
    }
  };
  const more = (x: number, y: number, back?: HTMLElement) =>
    openContextMenu(
      x,
      y,
      [
        { label: "Copy", heading: true },
        { label: "The answer", run: () => void copyText(text(), "the answer") },
        { label: "Its headers", run: () => void copyText(heads(), "the headers") },
        {
          label: "The body that was sent",
          disabled: !props.d.req.body.text,
          run: () => void copyText(props.d.req.body.text, "the body"),
        },
        { label: "The request as curl", run: () => copyCurl(props.d.req, props.d.file) },
        "-",
        { label: "Save the answer to a file…", disabled: a()?.binary, run: () => void save() },
        { label: "Show it as it came", checked: raw(), run: () => setRaw(!raw()) },
      ],
      back ? { back } : undefined,
    );
  const good = () => (a()?.status ?? 0) < 400;
  return (
    <div class="req-answer">
      <Show
        when={!props.d.since && a()}
        fallback={
          <div class="view-empty" classList={{ "req-bad": !!props.d.failed && !props.d.since }}>
            <Show when={props.d.since} fallback={<Unanswered text={props.d.failed} />}>
              <span>
                Waiting for the answer…
                <Show when={debugging()}> There is no time limit while you debug.</Show>
              </span>
              <Show when={standing()}>
                {(s) => (
                  <button type="button" class="btn sm" onClick={() => toDebugger(s().id)}>
                    Stopped at {s().at}
                  </button>
                )}
              </Show>
              <button type="button" class="btn sm" onClick={giveUp}>
                Stop waiting
              </button>
            </Show>
          </div>
        }
      >
        {(it) => (
          <>
            <div class="hier-head">
              <span class={`run-mark ${good() ? "good" : "bad"}`}>
                <Icon name={good() ? "check" : "error"} size={14} />
              </span>
              <span class="req-status">
                {it().status} {it().reason}
              </span>
              <span
                class="meta truncate grow"
                title={it().went ? `It was sent on to ${it().went}` : undefined}
              >
                {it().ms} ms, {bytes(it().bytes)}
                {it().cut ? ", cut at 4 MB" : ""}
                {it().went ? `, sent on to ${it().went}` : ""}
              </span>
              <button
                type="button"
                class="find-toggle"
                classList={{ on: side() === "body" }}
                aria-pressed={side() === "body"}
                onClick={() => setSide("body")}
              >
                Answer
              </button>
              <button
                type="button"
                class="find-toggle"
                classList={{ on: side() === "headers" }}
                aria-pressed={side() === "headers"}
                onClick={() => setSide("headers")}
              >
                Headers {it().headers.length}
              </button>
              <button
                type="button"
                class="icon-btn"
                title="Find in the answer"
                aria-label="Find in the answer"
                onClick={() => {
                  setSide("body");
                  queueMicrotask(() => find?.());
                }}
              >
                <Icon name="search" size={14} />
              </button>
              <button
                type="button"
                class="icon-btn"
                title={side() === "body" ? "Copy the answer" : "Copy the headers"}
                aria-label="Copy what is shown"
                onClick={() =>
                  side() === "body"
                    ? void copyText(text(), "the answer")
                    : void copyText(heads(), "the headers")
                }
              >
                <Icon name="copy" size={14} />
              </button>
              <button
                type="button"
                class="icon-btn"
                title="More to copy, save to a file"
                aria-label="More for the answer"
                onClick={(e) => {
                  const r = e.currentTarget.getBoundingClientRect();
                  more(r.left, r.bottom + 3, e.currentTarget);
                }}
              >
                <Icon name="more" size={14} />
              </button>
            </div>
            <Show
              when={side() === "body"}
              fallback={
                <div class="req-scroll selectable">
                  <div class="env-table req-pairs">
                    <For each={it().headers}>
                      {([k, v]) => (
                        // biome-ignore lint/a11y/noStaticElementInteractions: a menu more; the text can be selected too
                        <div
                          class="env-row"
                          onContextMenu={(e) => {
                            e.preventDefault();
                            openContextMenu(e.clientX, e.clientY, [
                              { label: "Copy the value", run: () => void copyText(v, "the value") },
                              {
                                label: "Copy name and value",
                                run: () => void copyText(`${k}: ${v}`, "the header"),
                              },
                            ]);
                          }}
                        >
                          <span class="mono req-name">{k}</span>
                          <span class="mono req-value">{v}</span>
                        </div>
                      )}
                    </For>
                  </div>
                </div>
              }
            >
              <Show
                when={!it().binary && it().body}
                fallback={
                  <div class="view-empty">
                    {it().binary
                      ? `This is no text: ${type() || "unknown kind"}, ${bytes(it().bytes)}.`
                      : "The answer has no text."}
                  </div>
                }
              >
                <CodeBox
                  label="Answer"
                  value={text()}
                  kind={kind()}
                  finder={(f) => {
                    find = f;
                  }}
                />
              </Show>
            </Show>
          </>
        )}
      </Show>
    </div>
  );
}
