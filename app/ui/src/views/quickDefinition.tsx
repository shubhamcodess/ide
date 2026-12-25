/** The panel of Quick definition (editor/quickDefinition.ts): read only, one place at a time. */
import { createMemo, createSignal, onCleanup, onMount, Show } from "solid-js";
import { contextMenu } from "../core/menu";
import { goTo } from "../editor/goto";
import { type Quick, quick, setQuick } from "../editor/quickDefinition";
import { activeSurface } from "../editor/state";
import { FileIcon } from "../kit/fileIcons";
import { Icon } from "../kit/icons";
import { SearchPreview } from "../shell/SearchPreview";
import { fileKind } from "./fileKinds";

export function QuickDefinition() {
  return (
    <Show when={quick()} keyed>
      {(q) => <Panel q={q} />}
    </Show>
  );
}

function Panel(props: { q: Quick }) {
  let box!: HTMLDivElement;
  const [n, setN] = createSignal(0);
  const at = createMemo(() => props.q.list[n()]);
  const count = () => props.q.list.length;
  const close = () => {
    setQuick(null);
    activeSurface()?.focus();
  };
  const open = () => {
    const p = at();
    setQuick(null);
    if (p) goTo(p.root, p.path, p.line, p.from + 1);
  };
  const step = (by: number) => setN((n() + by + count()) % count());
  onMount(() => {
    const r = box.getBoundingClientRect();
    const { x, y } = props.q;
    box.style.left = `${Math.max(8, Math.min(x, window.innerWidth - r.width - 8))}px`;
    // Above the line when there is more room.
    if (window.innerHeight - y < r.height + 8 && y > window.innerHeight - y)
      box.style.bottom = `${window.innerHeight - y + 26}px`;
    else box.style.top = `${y}px`;
    box.focus();
    const press = (e: MouseEvent) => {
      if (!contextMenu() && !box.contains(e.target as Node)) setQuick(null);
    };
    window.addEventListener("mousedown", press, true);
    onCleanup(() => window.removeEventListener("mousedown", press, true));
  });
  return (
    <div
      class="pop quick-def"
      role="dialog"
      aria-label={`Definition of ${props.q.name}`}
      tabIndex={-1}
      ref={box}
      onKeyDown={(e) => {
        const by = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
        if (e.key === "Escape") close();
        else if (e.key === "Enter" && e.target === box) open();
        else if (by && count() > 1) step(by);
        else return;
        e.preventDefault();
        e.stopPropagation();
      }}
    >
      <Show when={at()}>
        {(p) => (
          <>
            <header class="quick-head">
              <FileIcon kind={fileKind(p().path)} />
              <span class="truncate" title={p().path}>
                {p().path.split("/").pop()}
              </span>
              <span class="meta truncate grow">
                {p().library ? "library" : p().path.split("/").slice(0, -1).join("/")}
              </span>
              <Show when={count() > 1}>
                <button
                  type="button"
                  class="icon-btn"
                  aria-label="Previous"
                  title="Previous (←)"
                  onClick={() => step(-1)}
                >
                  <Icon name="chevron" class="turn-left" />
                </button>
                <span class="meta num">
                  {n() + 1} of {count()}
                </span>
                <button
                  type="button"
                  class="icon-btn"
                  aria-label="Next"
                  title="Next (→)"
                  onClick={() => step(1)}
                >
                  <Icon name="chevron" class="turn-right" />
                </button>
              </Show>
              <button type="button" class="btn sm" onClick={open}>
                Open
              </button>
            </header>
            <SearchPreview at={p()} fresh lead />
          </>
        )}
      </Show>
    </div>
  );
}
