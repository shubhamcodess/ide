/** The lists of the Kubernetes window by keys alone: move, go deeper, come back, one letter for each part. */
import { createMemo, createSignal, For, type JSX } from "solid-js";
import { revealRow } from "../kit/VirtualList";
import { type Part, setPart } from "./kubeSide";

/** The letter that opens a part beside the list. */
export const LETTERS: Record<string, Part> = {
  l: "log",
  p: "pods",
  e: "events",
  d: "about",
  n: "network",
  r: "limits",
  m: "yaml",
  t: "describe",
};
export const letterOf = (part: Part) =>
  Object.entries(LETTERS)
    .find(([, p]) => p === part)?.[0]
    ?.toUpperCase();

const ROW = 26;

export function createKeys<T>(o: {
  rows: () => T[];
  id: (t: T) => string;
  /** The row one stands on. */
  at: () => string;
  go: (id: string) => void;
  /** Whether something stands beside the list. */
  open: () => boolean;
  setOpen: (open: boolean) => void;
  /** What lies in a row; false when it has nothing deeper. */
  deeper?: (t: T) => boolean;
  /** Back to what a row lies in; false when it lies in nothing. */
  back?: (t: T) => boolean;
  /** Letters of this list alone. */
  more?: (key: string, t: T) => boolean;
}) {
  let list: HTMLDivElement | undefined;
  const index = createMemo(() => o.rows().findIndex((r) => o.id(r) === o.at()));
  const to = (i: number) => {
    const n = Math.max(0, Math.min(o.rows().length - 1, i));
    const row = o.rows()[n];
    if (!row) return;
    o.go(o.id(row));
    revealRow(list, n, ROW);
  };
  const focus = () => list?.focus({ preventScroll: true });
  const beside = () => list?.parentElement?.querySelector<HTMLElement>(".box-side");
  /** What works in the list and beside it. */
  const shared = (e: KeyboardEvent): boolean => {
    const row = o.rows()[index()];
    if (e.key === "/") {
      list?.closest(".kube-view")?.querySelector<HTMLInputElement>(".kube-filter")?.focus();
      return true;
    }
    if (!row) return false;
    const part = LETTERS[e.key.toLowerCase()];
    if (part && !e.shiftKey) {
      setPart(part);
      o.setOpen(true);
      return true;
    }
    return !!o.more?.(e.key.toLowerCase(), row);
  };
  const typed = (e: KeyboardEvent) =>
    e.metaKey ||
    e.ctrlKey ||
    e.altKey ||
    /^(INPUT|TEXTAREA|SELECT)$/.test((e.target as HTMLElement).tagName);
  return {
    focus,
    index,
    list: {
      ref: (el: HTMLDivElement) => {
        list = el;
        // The list has the keys as soon as it is there, unless one is at work elsewhere.
        requestAnimationFrame(() => {
          const on = document.activeElement;
          if (!on || on === document.body || on.closest(".kafka-tabs, .dock, [role=tab]")) focus();
        });
      },
      get activeId() {
        return index() >= 0 ? `kube-row-${index()}` : undefined;
      },
      onKeyDown: (e: KeyboardEvent) => {
        if (typed(e)) return;
        const i = index();
        const row = o.rows()[i];
        const page = Math.max(1, Math.floor((list?.clientHeight ?? 0) / ROW) - 1);
        if (e.key === "ArrowDown") to(i + 1);
        else if (e.key === "ArrowUp") to(i < 0 ? 0 : i - 1);
        else if (e.key === "Home") to(0);
        else if (e.key === "End") to(o.rows().length - 1);
        else if (e.key === "PageDown") to(i + page);
        else if (e.key === "PageUp") to(i - page);
        else if (e.key === "Escape" && o.open()) o.setOpen(false);
        else if (e.key === "Enter" && row) {
          if (o.open()) beside()?.querySelector<HTMLElement>(".find-toggle.on")?.focus();
          else o.setOpen(true);
        } else if (e.key === "ArrowRight" && row) {
          if (!o.deeper?.(row)) o.setOpen(true);
        } else if (e.key === "ArrowLeft" && row) {
          if (!o.back?.(row)) o.setOpen(false);
        } else if (!shared(e)) return;
        e.preventDefault();
        e.stopPropagation();
      },
    },
    /** For what stands beside the list. */
    side: (e: KeyboardEvent) => {
      if (typed(e) || e.defaultPrevented) return;
      const on = e.target as HTMLElement;
      if (e.key === "Escape") focus();
      else if (
        (e.key === "ArrowLeft" || e.key === "ArrowRight") &&
        on.matches(".kube-parts .find-toggle")
      ) {
        const next = (
          e.key === "ArrowLeft" ? on.previousElementSibling : on.nextElementSibling
        ) as HTMLElement | null;
        if (!next) return;
        next.focus();
        next.click();
      } else if (!shared(e)) return;
      e.preventDefault();
      e.stopPropagation();
    },
  };
}
export type KubeKeys = ReturnType<typeof createKeys>;

/** The filter keeps its words when one goes on into the list with the arrow. */
export const intoList = (keys: { focus: () => void }, clear: () => void) => (e: KeyboardEvent) => {
  if (e.key === "Escape") clear();
  else if (e.key !== "ArrowDown" && e.key !== "Enter") return;
  e.preventDefault();
  e.stopPropagation();
  keys.focus();
};

/** The row one stands on, a moment after it stands still: nothing is asked for each row passed by. */
export function createSettled(at: () => string) {
  const [still, setStill] = createSignal(at());
  let wait = 0;
  return {
    still,
    /** By a click, at once. */
    now: (id: string) => {
      clearTimeout(wait);
      setStill(id);
    },
    soon: (id: string) => {
      clearTimeout(wait);
      wait = window.setTimeout(() => setStill(id), 160);
    },
    end: () => clearTimeout(wait),
  };
}

/** One quiet line that tells the keys. */
export function KeyLine(props: { of: [string, string][] }): JSX.Element {
  return (
    <div class="kube-keys" aria-hidden="true">
      <For each={props.of}>
        {([keys, what]) => (
          <span>
            <kbd>{keys}</kbd>
            {what}
          </span>
        )}
      </For>
    </div>
  );
}
