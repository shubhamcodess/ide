/** What is said of an agent's account. No state here, so it can be tested. */
import { type Connection, goesTo } from "./ownText";
import { tidy } from "./places";

export interface Signed {
  /** None when the program does not say. */
  signed_in: boolean | null;
  as?: string | null;
  plan?: string | null;
  said?: string;
  /** Where a settings file sends it, when that is not its maker's own address. */
  address?: { host: string; from: string } | null;
}
interface Known {
  own_sign_in: boolean;
  /** False where a maker keeps one sign-in on a computer. */
  several?: boolean;
  id: string;
  vendor: string;
  /** It asks a model of one's own. */
  connection?: Connection | null;
}

/** "Signed in as a@b.c, pro". */
export function signedAs(w: Signed): string {
  return `Signed in${w.as ? ` as ${w.as}` : ""}${w.plan ? `, ${w.plan}` : ""}`;
}
/** One line for a list to choose from. */
export function standing(a: Known, w?: Signed): string {
  const c = a.connection;
  if (c) {
    if (c.why) return c.why;
    const where = c.stays ? "on this computer" : `goes ${goesTo(c)}`;
    return [c.stays ? "" : "Own key", c.usual, where].filter(Boolean).join(", ");
  }
  const whose = a.own_sign_in ? "A sign-in of its own" : "The one your terminal uses";
  if (!w) return whose;
  if (w.address) return `${whose}. Goes to ${w.address.host}, set in ${tidy(w.address.from)}`;
  if (w.signed_in) return `${whose}. ${signedAs(w)}`;
  return w.signed_in === false ? `${whose}. Not signed in` : whose;
}
