/** Every bookmark of what is open, by file: go to one, describe it, take it away. */

import { createMemo, createSignal, For, Show } from "solid-js";
import { type Bookmark, dropBookmark, dropBookmarks, inOrder, sameFile } from "../core/bookmarks";
import { goToMark, marksHere } from "../core/handCommands";
import { openContextMenu } from "../core/menu";
import { repoName } from "../core/running";
import { has } from "../core/wild";
import { askNote } from "../editor/bookmarkMarks";
import { FileIcon } from "../kit/fileIcons";
import { Icon } from "../kit/icons";
import { fileKind } from "./fileKinds";

interface Group {
  root: string;
  path: string;
  list: Bookmark[];
}
export function groupsOf(list: Bookmark[], words: string): Group[] {
  const w = words.trim().toLowerCase();
  const out: Group[] = [];
  for (const b of inOrder(list)) {
    const says = `${b.key ?? ""} ${b.note ?? ""} ${b.text} ${b.path}`.toLowerCase();
    if (w && !has(says, w)) continue;
    const last = out.at(-1);
    if (last && sameFile(last, b)) last.list.push(b);
    else out.push({ root: b.root, path: b.path, list: [b] });
  }
  return out;
}

export function BookmarksView() {
  let box: HTMLDivElement | undefined;
  const [words, setWords] = createSignal("");
  const groups = createMemo(() => groupsOf(marksHere(), words()));
  const several = createMemo(() => new Set(marksHere().map((b) => b.root)).size > 1);
  const move = (e: KeyboardEvent, b: Bookmark) => {
    const all = [...(box?.querySelectorAll<HTMLElement>(".bookmark-row") ?? [])];
    const i = all.indexOf(e.currentTarget as HTMLElement);
    if (e.key === "ArrowDown") all[i + 1]?.focus();
    else if (e.key === "ArrowUp") all[i - 1]?.focus();
    else if (e.key === "Delete" || e.key === "Backspace") {
      dropBookmark(b);
      queueMicrotask(() =>
        [...(box?.querySelectorAll<HTMLElement>(".bookmark-row") ?? [])]
          .at(Math.min(i, all.length - 2))
          ?.focus(),
      );
    } else return;
    e.preventDefault();
    e.stopPropagation();
  };
  const menu = (e: MouseEvent, b: Bookmark) => {
    e.preventDefault();
    openContextMenu(e.clientX, e.clientY, [
      { label: "Go to the line", run: () => goToMark(b) },
      { label: b.note ? "Change the words…" : "Describe…", run: () => askNote(b) },
      "-",
      { label: "Remove the bookmark", run: () => dropBookmark(b) },
      {
        label: "Remove those of this file",
        run: () => dropBookmarks(marksHere().filter((x) => sameFile(x, b))),
      },
      { label: "Remove all", run: () => dropBookmarks(marksHere()) },
    ]);
  };
  return (
    <div class="spring todo bookmarks">
      <Show
        when={marksHere().length}
        fallback={
          <div class="view-empty">
            No bookmarks yet. Right-click a line of code and choose Bookmark.
          </div>
        }
      >
        <div class="hier-head spring-head">
          <input
            class="input grow"
            value={words()}
            placeholder="Filter"
            aria-label="Filter"
            onInput={(e) => setWords(e.currentTarget.value)}
          />
        </div>
        <div class="grow scroll" ref={box}>
          <For each={groups()} fallback={<div class="view-empty">Nothing matches the filter.</div>}>
            {(g) => (
              <>
                <div class="row spring-group" title={g.path}>
                  <FileIcon kind={fileKind(g.path)} />
                  <span class="truncate">{g.path.split("/").pop()}</span>
                  <span class="meta truncate grow">
                    {[several() ? repoName(g.root) : "", g.path.split("/").slice(0, -1).join("/")]
                      .filter(Boolean)
                      .join("  ·  ")}
                  </span>
                </div>
                <For each={g.list}>
                  {(b) => (
                    <button
                      type="button"
                      class="row spring-row bookmark-row"
                      title={b.text}
                      onClick={() => goToMark(b)}
                      onKeyDown={(e) => move(e, b)}
                      onContextMenu={(e) => menu(e, b)}
                    >
                      <span class="bookmark-key">
                        <Show when={b.key} fallback={<Icon name="bookmark" size={12} />}>
                          {b.key}
                        </Show>
                      </span>
                      <span class="truncate grow" classList={{ mono: !b.note }}>
                        {b.note ?? b.text}
                      </span>
                      <span class="meta mono num">{b.line}</span>
                    </button>
                  )}
                </For>
              </>
            )}
          </For>
        </div>
      </Show>
    </div>
  );
}
