/** A mark for each message of the person, beside a wide conversation. */
import { createEffect, createMemo, createSignal, on, onCleanup, onMount, Show } from "solid-js";
import { type Pass, passAt, passesOf } from "../core/agentPasses";
import type { Step } from "../core/agentText";
import { Rows } from "../kit/Rows";

export function Passes(props: {
  steps: readonly Step[];
  list: HTMLElement;
  go: (n: number) => void;
}) {
  let nav: HTMLElement | undefined;
  const passes = createMemo(() => passesOf(props.steps));
  const [here, setHere] = createSignal<number>();
  const [over, setOver] = createSignal<{ n: number; y: number }>();
  const told = (): Pass | undefined => passes().find((p) => p.n === over()?.n);

  let frame = 0;
  const look = () => {
    frame = 0;
    const el = props.list;
    const from = el.getBoundingClientRect().top;
    const tops = [...el.querySelectorAll<HTMLElement>("[data-pass]")].map((m) => ({
      n: Number(m.dataset.pass),
      top: m.getBoundingClientRect().top - from,
    }));
    const end = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
    setHere(end ? passes().at(-1)?.n : passAt(tops, el.clientHeight / 3));
  };
  const soon = () => {
    frame ||= requestAnimationFrame(look);
  };
  onMount(() => {
    props.list.addEventListener("scroll", soon, { passive: true });
    onCleanup(() => {
      props.list.removeEventListener("scroll", soon);
      cancelAnimationFrame(frame);
    });
  });
  createEffect(on(() => passes().length, soon));
  // The mark of where one is stays in sight where there are very many.
  createEffect(
    on(here, () =>
      nav?.querySelector("[aria-current]")?.scrollIntoView({ block: "nearest", inline: "nearest" }),
    ),
  );

  const point = (n: number, el: HTMLElement) => {
    const r = el.getBoundingClientRect();
    const box = (nav?.parentElement ?? el).getBoundingClientRect();
    setOver({ n, y: r.top + r.height / 2 - box.top });
  };
  const step = (e: KeyboardEvent & { currentTarget: HTMLElement }) => {
    const by = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    const all = [...e.currentTarget.querySelectorAll<HTMLElement>("button")];
    const to = e.key === "Home" ? 0 : e.key === "End" ? all.length - 1 : undefined;
    if (by === undefined && to === undefined) return;
    e.preventDefault();
    const at = all.indexOf(document.activeElement as HTMLElement);
    all[to ?? Math.max(0, Math.min(all.length - 1, at + (by ?? 0)))]?.focus();
  };
  return (
    <Show when={passes().length > 1}>
      <div class="passes">
        <nav
          ref={nav}
          aria-label="Your messages"
          onKeyDown={step}
          onMouseLeave={() => setOver(undefined)}
          onFocusOut={() => setOver(undefined)}
        >
          <Rows each={passes()} by={(p) => String(p.n)}>
            {(p) => (
              <button
                type="button"
                aria-label={p().words}
                aria-current={here() === p().n ? "true" : undefined}
                tabIndex={(here() ?? passes()[0]?.n) === p().n ? 0 : -1}
                onMouseEnter={(e) => point(p().n, e.currentTarget)}
                onFocus={(e) =>
                  e.currentTarget.matches(":focus-visible") && point(p().n, e.currentTarget)
                }
                onClick={() => props.go(p().n)}
              />
            )}
          </Rows>
        </nav>
        <Show when={told()}>
          {(p) => (
            <div class="pass-card" aria-hidden="true" style={{ top: `${over()?.y ?? 0}px` }}>
              <p>{p().words}</p>
              <Show when={p().answer}>
                <p class="meta">{p().answer}</p>
              </Show>
            </div>
          )}
        </Show>
      </div>
    </Show>
  );
}
