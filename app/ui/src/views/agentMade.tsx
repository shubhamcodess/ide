/** What a turn of an agent left to look at: pictures as such, other files as a row. */
import { Show } from "solid-js";
import { text } from "../core/access";
import { isPicture, type Made, madeIn, pictureAt } from "../core/agentFiles";
import { openAt, session } from "../core/agents";
import { lastPart } from "../core/agentText";
import { type MenuEntry, openContextMenu } from "../core/menu";
import { notify } from "../core/notify";
import {
  copyToClipboard,
  fileManager,
  inShell,
  openFile,
  opensOutside,
  showFile,
} from "../core/os";
import { bytes } from "../core/units";
import { FileIcon } from "../kit/fileIcons";
import { Icon } from "../kit/icons";
import { loaded } from "../kit/loaded";
import { Rows } from "../kit/Rows";
import { fileKind } from "./fileKinds";

const failed = (e: unknown) => notify({ kind: "error", text: text(e) });
/** The ways to a file. */
export function fileWays(chat: string, path: string): MenuEntry[] {
  return [
    { label: "Open", run: () => openAt(chat, path) },
    ...(inShell()
      ? [
          ...(opensOutside(path)
            ? [
                {
                  label: /\.html?$/i.test(path) ? "Open in the browser" : "Open in its default app",
                  run: () => void openFile(path).catch(failed),
                },
              ]
            : []),
          { label: `Show in ${fileManager()}`, run: () => void showFile(path).catch(failed) },
        ]
      : []),
    { label: "Copy path", run: () => void copyToClipboard(path).catch(failed) },
  ];
}

export function MadeFiles(props: {
  chat: string;
  turn: { since: number; words: string; did: readonly string[] };
}) {
  const files = loaded(
    () => ({ root: session(props.chat)?.root ?? "", turn: props.turn }),
    (q) => madeIn(q.root, q.turn),
  );
  const shown = () => (files() ?? []).slice(0, 12);
  return (
    <Show when={shown().length}>
      <ul class="made" aria-label="Files of this turn">
        <Rows each={shown()} by={(f) => f.path}>
          {(f) => <OneFile chat={props.chat} f={f()} />}
        </Rows>
      </ul>
    </Show>
  );
}

function OneFile(props: { chat: string; f: Made }) {
  const name = () => lastPart(props.f.path);
  const data = loaded(
    () => (isPicture(props.f.path) ? props.f : null),
    (f) => pictureAt(f.path, f.modified),
  );
  const menu = (e: MouseEvent) => {
    e.preventDefault();
    openContextMenu(e.clientX, e.clientY, fileWays(props.chat, props.f.path));
  };
  return (
    <li class="made-file" classList={{ pic: !!data() }} onContextMenu={menu}>
      <Show when={data()}>
        {(d) => (
          <button
            type="button"
            class="made-pic"
            aria-label={`Open ${name()}`}
            onClick={() => openAt(props.chat, props.f.path)}
          >
            <img src={d()} alt={name()} />
          </button>
        )}
      </Show>
      <div class="made-row">
        <button
          type="button"
          class="made-name"
          title={props.f.path}
          onClick={() => openAt(props.chat, props.f.path)}
        >
          <FileIcon kind={fileKind(name())} size={14} />
          <span class="truncate">{name()}</span>
          <span class="meta num">{bytes(props.f.size)}</span>
        </button>
        <button
          type="button"
          class="icon-btn"
          title="More ways to open it"
          aria-label={`More for ${name()}`}
          onClick={menu}
        >
          <Icon name="more" size={13} />
        </button>
      </div>
    </li>
  );
}
