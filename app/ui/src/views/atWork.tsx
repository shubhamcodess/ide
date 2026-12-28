/**
 * Our own sign of an agent at work: a caret between two brackets that does
 * what the agent does. It looks about while the agent thinks, goes along the
 * lines when it reads, writes them when it edits, ticks them off when it
 * tests, and the brackets turn into a prompt when it runs a command. Only
 * places and opacity move, so the page is never laid out again for it.
 */
export type Mood = "think" | "read" | "edit" | "run" | "test";

const MOODS: readonly string[] = ["read", "edit", "run", "test"];
export const moodOf = (now: string | undefined): Mood =>
  now && MOODS.includes(now) ? (now as Mood) : "think";

export function AtWork(props: { mood: Mood }) {
  return (
    <span class={`mate ${props.mood}`} aria-hidden="true">
      <i class="mate-open" />
      <i class="mate-line" />
      <i class="mate-line" />
      <i class="mate-line" />
      <i class="mate-caret" />
      <i class="mate-close" />
    </span>
  );
}
