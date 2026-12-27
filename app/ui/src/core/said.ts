/**
 * The person's earlier messages in the message box, as in a terminal: Up goes
 * to older ones, Down back to newer ones and at last to what was being typed.
 */
export interface Walk {
  /** The one shown, counted from the newest. */
  at: number;
  /** What stood in the box before. */
  draft: string;
}

/** Newest first, each once, without what is empty. */
export function pastOf(said: { at: number; text: string }[]): string[] {
  const all = [...said].sort((a, b) => b.at - a.at).map((s) => s.text.trim());
  return [...new Set(all)].filter(Boolean);
}

/**
 * Where a key leads, or null when it only moves the cursor: in words of one's
 * own Up counts at their very beginning, in a message brought back anywhere.
 */
export function walkOn(
  key: string,
  now: { text: string; caret: number; walk: Walk | null },
  past: string[],
): { text: string; walk: Walk | null } | null {
  const walk = now.walk && past[now.walk.at] === now.text ? now.walk : null;
  if (key === "ArrowUp") {
    if (!walk && now.caret > 0) return null;
    const at = walk ? walk.at + 1 : 0;
    const text = past[at];
    if (text === undefined) return walk ? { text: now.text, walk } : null;
    return { text, walk: { at, draft: walk ? walk.draft : now.text } };
  }
  if (key !== "ArrowDown" || !walk) return null;
  const text = past[walk.at - 1];
  return text === undefined
    ? { text: walk.draft, walk: null }
    : { text, walk: { ...walk, at: walk.at - 1 } };
}
