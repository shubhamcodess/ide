/** Reading and saving settings by key, for a page of settings. */
import { savePref } from "../core/prefs";

export interface Bindings {
  read: (key: string) => unknown;
  locked: (key: string) => boolean;
  again: () => void;
}
export const linked = (p: Bindings) => ({
  locked: (k: string) => p.locked(k),
  on: (k: string) => p.read(k) === true,
  text: (k: string) => {
    const v = p.read(k);
    return typeof v === "string" ? v : "";
  },
  save: async (k: string, v: unknown) => {
    const ok = await savePref(k, v);
    p.again();
    return ok;
  },
});
