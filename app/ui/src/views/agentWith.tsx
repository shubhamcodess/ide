/** What goes along with words to an agent, drawn as what it is (ADR-0099). */
import { createSignal, For, type JSX, Match, Show, Switch } from "solid-js";
import { text } from "../core/access";
import { openPiece } from "../core/agentPieces";
import { openAt, pictureOf } from "../core/agents";
import { cutWords, lastPart, linesOf, type Piece, type Shot } from "../core/agentText";
import { isPasted, sizeOf } from "../core/attach";
import { notify } from "../core/notify";
import { openWeb } from "../core/os";
import { FileIcon } from "../kit/fileIcons";
import { Icon } from "../kit/icons";
import { loaded } from "../kit/loaded";
import { fileKind } from "./fileKinds";

/** The kind of the file a piece is of, or what else it is. */
export function PieceIcon(props: { p: Piece }) {
  const kind = () => props.p.at?.kind;
  const file = () =>
    props.p.at?.path ? lastPart(props.p.at.path) : /^[^\s,]+\.\w+/.exec(props.p.title)?.[0];
  return (
    <Switch fallback={<Icon name="page" size={13} />}>
      <Match when={kind() === "folder"}>
        <Icon name="folder" size={13} />
      </Match>
      <Match when={kind() === "skill"}>
        <Icon name="skill" size={13} />
      </Match>
      <Match when={kind() === "answer"}>
        <Icon name="markup" size={13} />
      </Match>
      <Match when={file()}>{(f) => <FileIcon kind={fileKind(f())} size={14} />}</Match>
    </Switch>
  );
}

/** One thing that goes along: a click shows it, the cross leaves it out. */
export function PieceChip(props: {
  p: Piece;
  drop?: () => void;
  /** Its text is open below. */
  open?: boolean;
  press?: () => void;
}) {
  const at = () => props.p.at;
  const title = () =>
    (isSkill() && `The agent works by the skill ${props.p.title}`) ||
    [at()?.path, linesOf(props.p) && `lines ${linesOf(props.p)}`].filter(Boolean).join(", ") ||
    props.p.text.slice(0, 1500);
  const isSkill = () => at()?.kind === "skill";
  const press = () => {
    if (isSkill()) return void import("../core/skills").then((m) => m.openSkill(props.p.title));
    return at()?.path ? openPiece(props.p) : props.press?.();
  };
  const face = (
    <>
      <PieceIcon p={props.p} />
      <span class="truncate">{props.p.title}</span>
      <Show when={at()?.kind === "method" && at()?.path}>
        {(f) => <span class="meta truncate">{lastPart(f())}</span>}
      </Show>
      <Show when={isPasted(props.p)}>
        <span class="meta num">{sizeOf(props.p.text)}</span>
      </Show>
      <Show when={linesOf(props.p)}>{(l) => <span class="meta num">{l()}</span>}</Show>
    </>
  );
  return (
    <span class="say-piece" title={title()}>
      <Show when={at()?.path || isSkill() || props.press} fallback={face}>
        <button
          type="button"
          class="say-piece-open"
          aria-expanded={at()?.path ? undefined : props.open}
          onClick={press}
        >
          {face}
        </button>
      </Show>
      <Show when={props.drop}>
        {(drop) => (
          <button
            type="button"
            class="say-piece-x"
            title="Leave it out"
            aria-label={`Leave out ${props.p.title}`}
            onClick={() => drop()()}
          >
            <Icon name="close" size={10} />
          </button>
        )}
      </Show>
    </span>
  );
}

/** A picture that was sent; a click makes it large and small again. */
export function SentPicture(props: { chat: string; shot: Shot }) {
  const [large, setLarge] = createSignal(false);
  const p = loaded(
    () => props.shot.file,
    (f) => pictureOf(props.chat, f),
  );
  return (
    <Show
      when={p()}
      fallback={
        <span class="say-piece" title="The picture is not kept">
          <Icon name="page" size={13} />
          <span class="truncate">{props.shot.name}</span>
        </span>
      }
    >
      {(x) => (
        <button
          type="button"
          class="sent-pic"
          classList={{ large: large() }}
          title={props.shot.name}
          aria-label={`${props.shot.name}, ${large() ? "make it small" : "make it large"}`}
          onClick={() => setLarge(!large())}
        >
          <img src={`data:${x().mime};base64,${x().data}`} alt={props.shot.name} />
        </button>
      )}
    </Show>
  );
}

const web = (url: string) =>
  void openWeb(url).catch((e) => notify({ kind: "error", text: text(e) }));
/** The person's words, with commands, files, code and addresses as such. */
export function PersonWords(props: { text: string; chat: string }): JSX.Element {
  return (
    <For each={cutWords(props.text)}>
      {(w) => (
        <Switch fallback={w.text}>
          <Match when={w.kind === "command"}>
            <span class="word-command">{w.text}</span>
          </Match>
          <Match when={w.kind === "code"}>
            <code class="word-code">{w.text}</code>
          </Match>
          <Match when={w.kind === "block"}>
            <pre class="word-block">{w.text}</pre>
          </Match>
          <Match when={w.kind === "link"}>
            <button type="button" class="word-link" title={w.text} onClick={() => web(w.text)}>
              {w.text}
            </button>
          </Match>
          <Match when={w.kind === "file"}>
            <button
              type="button"
              class="word-file"
              title={w.text}
              onClick={() => openAt(props.chat, w.text)}
            >
              <FileIcon kind={fileKind(lastPart(w.text))} size={13} />
              {lastPart(w.text)}
            </button>
          </Match>
        </Switch>
      )}
    </For>
  );
}
