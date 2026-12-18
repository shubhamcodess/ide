/**
 * Change signature (mock `docs/mocks/refactor.html`, step 2): reads the
 * method's signature from the server (`lsp.change_signature`), lets the person
 * edit it in a sheet, and applies the edit set (Refactor) or shows it first
 * (Preview).
 */
import { createStore } from "solid-js/store";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import { applyEditSet, type EditSet } from "./apply";
import { openPreview } from "./preview";
import { activeSurface } from "./state";

export interface SigParam {
  type: string;
  name: string;
  /** Value existing callers pass; only for new parameters. */
  value: string;
  /** Index in the old signature; null for a new parameter. */
  original: number | null;
}
export interface SigState {
  path: string;
  line: number;
  character: number;
  name: string;
  modifier: string;
  returnType: string;
  params: SigParam[];
  exceptions: string;
  delegate: boolean;
  selected: number;
  busy: boolean;
  /** The old signature, to tell whether anything changed. */
  before: string;
}

interface ServerSig {
  name: string;
  modifier: string;
  return_type: string;
  parameters: { type: string; name: string; original_index: number }[];
  exceptions: string[];
}

const [state, setState] = createStore<{ s: SigState | null }>({ s: null });
export const sig = () => state.s;
export { setState as setSig };

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** The signature as Java text. */
export function render(
  s: Pick<SigState, "modifier" | "returnType" | "name" | "params" | "exceptions">,
) {
  const params = s.params.map((p) => `${p.type || "?"} ${p.name || "?"}`).join(", ");
  const thrown = s.exceptions
    .split(",")
    .map((t) => t.trim())
    .filter(Boolean);
  const mod = s.modifier ? `${s.modifier} ` : "";
  return `${mod}${s.returnType} ${s.name}(${params})${thrown.length ? ` throws ${thrown.join(", ")}` : ""}`;
}

/** What is wrong with the signature, or null. */
export function problem(s: SigState): string | null {
  const ident = /^[A-Za-z_$][\w$]*$/;
  if (!ident.test(s.name.trim())) return "The method needs a valid name";
  if (!s.returnType.trim()) return "The method needs a return type";
  const names = new Set<string>();
  for (const [i, p] of s.params.entries()) {
    if (!p.type.trim()) return `Parameter ${i + 1} needs a type`;
    if (!ident.test(p.name.trim())) return `Parameter ${i + 1} needs a valid name`;
    if (names.has(p.name.trim())) return `Two parameters are called ${p.name.trim()}`;
    names.add(p.name.trim());
    if (p.original === null && !p.value.trim())
      return `${p.name.trim()} is new: give the value existing callers pass`;
  }
  return null;
}

/** Opens the sheet for the method at the cursor. */
export async function changeSignature() {
  const s = activeSurface();
  const lsp = s?.lsp();
  if (!s || !lsp?.ready) {
    notify({ kind: "info", text: "Start the Java language server first (status line)." });
    return;
  }
  await lsp.flush();
  const at = s.at();
  try {
    const r = await call<{ signature: ServerSig }>("lsp.change_signature", {
      path: lsp.path,
      line: at.line,
      character: at.col,
    });
    const g = r.signature;
    const base = {
      name: g.name,
      modifier: g.modifier ?? "",
      returnType: g.return_type,
      params: g.parameters.map((p) => ({
        type: p.type,
        name: p.name,
        value: "",
        original: p.original_index,
      })),
      exceptions: g.exceptions.join(", "),
    };
    setState("s", {
      path: lsp.path,
      line: at.line,
      character: at.col,
      ...base,
      delegate: false,
      selected: 0,
      busy: false,
      before: render(base),
    });
  } catch (e) {
    notify({ kind: "info", text: `Change signature: ${message(e)}` });
  }
}

export const closeSignature = () => setState("s", null);

/** Asks the server for the edit set and applies it, or shows it in the preview. */
export async function submitSignature(preview: boolean) {
  const s = state.s;
  if (!s || s.busy) return;
  const bad = problem(s);
  if (bad) {
    notify({ kind: "error", text: bad });
    return;
  }
  setState("s", "busy", true);
  try {
    const r = await call<{ edit: EditSet }>("lsp.change_signature", {
      path: s.path,
      line: s.line,
      character: s.character,
      change: {
        name: s.name.trim(),
        modifier: s.modifier,
        return_type: s.returnType.trim(),
        parameters: s.params.map((p) => ({
          type: p.type.trim(),
          name: p.name.trim(),
          ...(p.original === null
            ? { default_value: p.value.trim() }
            : { original_index: p.original }),
        })),
        exceptions: s.exceptions
          .split(",")
          .map((t) => t.trim())
          .filter(Boolean),
        delegate: s.delegate,
      },
    });
    closeSignature();
    if (preview) await openPreview(r.edit, `Change signature of ${s.name.trim()}`);
    else await applyEditSet(r.edit, `Change signature of ${s.name.trim()}`);
  } catch (e) {
    setState("s", "busy", false);
    notify({ kind: "error", text: `Change signature failed: ${message(e)}` });
  }
}
