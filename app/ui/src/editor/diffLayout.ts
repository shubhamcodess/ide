/** Side by side or one text: one choice for every difference in the app. */
import { createSignal } from "solid-js";

const UNIFIED = "ui.diff.unified";
export const [unified, setLayout] = createSignal(localStorage.getItem(UNIFIED) === "1");

export function setUnified(one: boolean) {
  setLayout(one);
  localStorage.setItem(UNIFIED, one ? "1" : "0");
}
