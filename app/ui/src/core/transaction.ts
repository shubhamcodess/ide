/** Whether a transaction is open where the program stands, asked of Spring itself. */
import type { Value } from "../editor/debug";

const M = "org.springframework.transaction.support.TransactionSynchronizationManager";
export function question(language: string): string {
  const open = `${M}.isActualTransactionActive()`;
  const about = `(${M}.isCurrentTransactionReadOnly() ? "r" : "w") + ${M}.getCurrentTransactionName()`;
  return language === "java"
    ? // A bare `? :` is no statement to the Java debugger.
      `String.valueOf(${open} ? ${about} : "-")`
    : `if (${open}) (if (${M}.isCurrentTransactionReadOnly()) "r" else "w") + ${M}.getCurrentTransactionName() else "-"`;
}
export interface Tx {
  open: boolean;
  readOnly: boolean;
  /** `OrderService.place`: the method that began it. */
  by: string;
}
export function answer(v: Value): Tx | null {
  const t = v.result.replace(/^"|"$/g, "");
  if (t === "-") return { open: false, readOnly: false, by: "" };
  if (!/^[rw]/.test(t) || /\s/.test(t)) return null;
  const name = t.slice(1);
  return {
    open: true,
    readOnly: t[0] === "r",
    by: name === "null" ? "" : name.split(".").slice(-2).join("."),
  };
}
