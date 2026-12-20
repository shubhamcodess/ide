/** Node 25+ has its own `localStorage` global, unset without a flag, which hides jsdom's. */
if (!globalThis.localStorage) {
  const kept = new Map<string, string>();
  Object.defineProperty(globalThis, "localStorage", {
    value: {
      getItem: (k: string) => kept.get(k) ?? null,
      setItem: (k: string, v: string) => void kept.set(k, v),
      removeItem: (k: string) => void kept.delete(k),
    },
  });
}
