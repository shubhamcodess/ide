/** What the status line shows about the focused editor. */
import { createSignal } from "solid-js";
import type { Cursor, EditorSurface } from "./surface";

export const [cursor, setCursor] = createSignal<Cursor | null>(null);
export const [docInfo, setDocInfo] = createSignal<{
  language: string | null;
  crlf: boolean;
} | null>(null);

/** The editor that last had focus, for commands that act on it. */
export const [activeSurface, setActiveSurface] = createSignal<EditorSurface | null>(null);
