/** A row of local history and what can be done with it, for its page and for the Git panel. */
import { Show } from "solid-js";
import { ago } from "../core/estate";
import type { MenuEntry } from "../core/menu";
import { notify } from "../core/notify";
import { call } from "../core/rpc";
import { said } from "../editor/branches";
import {
  backBefore,
  backTo,
  bringBack,
  causeOf,
  nameOf,
  openLocalHistory,
  type Row,
  type Version,
} from "../editor/localHistory";
import { relative } from "../editor/navigate";
import { FileIcon } from "../kit/fileIcons";
import { Icon } from "../kit/icons";
import { fileKind } from "./fileKinds";

export const time = (at: number) =>
  new Date(at).toLocaleString([], { dateStyle: "medium", timeStyle: "medium" });
const place = (p: string) => (relative(p)?.path ?? p).split("/").slice(0, -1).join("/");
const sizeOf = (n: number) => (n < 1024 ? `${n} bytes` : `${Math.round(n / 1024)} KB`);

/** The file as it was then. */
export async function bringVersion(v: Version, again: () => void) {
  if (v.gone) return;
  const t = new Date(v.at).toLocaleTimeString([], { timeStyle: "short" });
  if (
    await bringBack(
      [{ path: v.path, id: v.id }],
      "Bring a version back",
      `${nameOf(v.path)} is as it was at ${t}.`,
    )
  )
    again();
}

export function pastMenu(
  r: Row,
  at: { path: string; dir: boolean; compare: () => void; again: () => void },
): MenuEntry[] {
  if (r.kind === "label")
    return [
      { label: "Bring all back to this label", run: () => void backTo(at.path, r.at) },
      {
        label: "Remove the label",
        run: () =>
          void call("localhistory.unlabel", { id: r.label.id }).then(at.again, (e) =>
            notify({ kind: "error", text: said(e) }),
          ),
      },
    ];
  const v = (r.kind === "version" ? r.v : r.of[0]) as Version;
  const one = r.kind === "version" || !at.dir;
  return [
    ...(one
      ? [
          {
            label: "Bring this version back",
            disabled: v.gone,
            reason: "The file was deleted here; take the version before",
            run: () => void bringVersion(v, at.again),
          },
          { label: "Compare with the file as it is now", run: at.compare },
        ]
      : []),
    ...(v.action
      ? [
          {
            label: `Take back all of “${causeOf(v)}”`,
            run: () => void backBefore(v.action ?? "", causeOf(v)),
          },
        ]
      : []),
    ...(at.dir
      ? [
          { label: "Bring the folder back to this time", run: () => void backTo(at.path, r.at) },
          ...(one
            ? [{ label: "Local history of the file", run: () => openLocalHistory(v.path) }]
            : []),
        ]
      : []),
  ];
}

export function RowText(props: { r: Row; dir: boolean; toggle: () => void }) {
  const when = () => (
    <span class="num" title={time(props.r.at)}>
      {ago(new Date(props.r.at).toISOString())}
    </span>
  );
  const r = props.r;
  if (r.kind === "label")
    return (
      <>
        <span class="hist-top">
          <Icon name="bookmark" size={14} />
          <span class="grow truncate strong">{r.label.name}</span>
        </span>
        <span class="hist-by meta">
          <span class="grow">Label</span>
          {when()}
        </span>
      </>
    );
  if (r.kind === "group") {
    const count = new Set(r.of.map((v) => v.path)).size;
    const first = r.of[0] as Version;
    return (
      <>
        <span class="hist-top">
          {/* biome-ignore lint/a11y/noStaticElementInteractions: the arrow keys do the same */}
          {/* biome-ignore lint/a11y/useKeyWithClickEvents: the arrow keys do the same */}
          <span
            class="hist-twist"
            onClick={(e) => {
              e.stopPropagation();
              props.toggle();
            }}
          >
            <Icon name="chevron" size={12} class={r.open ? "" : "turn-right"} />
          </span>
          <span class="grow truncate">{causeOf(first)}</span>
        </span>
        <span class="hist-by meta">
          <span class="grow">{props.dir ? `${count} files` : `${r.of.length} times`}</span>
          {when()}
        </span>
      </>
    );
  }
  const v = r.v;
  return (
    <>
      <span class="hist-top">
        <Show when={props.dir}>
          <FileIcon kind={fileKind(v.path)} />
        </Show>
        <span class="grow truncate">{props.dir ? nameOf(v.path) : causeOf(v)}</span>
      </span>
      <span class="hist-by meta">
        <span class="grow truncate">
          {props.dir
            ? [causeOf(v), place(v.path)].filter(Boolean).join(", ")
            : v.gone
              ? ""
              : sizeOf(v.size)}
        </span>
        {when()}
      </span>
    </>
  );
}
