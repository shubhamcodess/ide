/**
 * The address of something that runs here: open it, copy it, copy it so that
 * others on the network reach it, or send it a request.
 */
import { copyText } from "../editor/gitActions";
import { type MenuEntry, openContextMenu } from "./menu";
import { openWeb } from "./os";
import { call } from "./rpc";

/** An address of this computer in a network. */
export interface Near {
  ip: string;
  /** The system's name for the connection. */
  name: string;
  vpn: boolean;
  /** The application listens there, not on localhost alone. */
  answers: boolean;
}

/** Where others reach this port; nothing when it cannot be told. */
export const nearOf = (port: number): Promise<Near[]> =>
  call<{ addresses: Near[] }>("run.address", { port }, 3000).then(
    (r) => r.addresses,
    () => [],
  );

export interface Reach {
  port: number;
  /** A run, for the request window; else the port alone is asked. */
  run?: string;
  /** Speaks HTTP. A database has no page and takes no request. */
  page?: boolean;
}

export function addressEntries(to: Reach, near: Near[]): MenuEntry[] {
  const page = to.page ?? true;
  const link = (host: string) => `${page ? "http://" : ""}${host}:${to.port}`;
  const what = page ? "link" : "address";
  const others = near.map((n): MenuEntry => {
    const url = link(n.ip);
    return {
      label: `Copy ${what} for ${n.vpn ? "the VPN" : "the network"}`,
      meta: `${n.ip}:${to.port}`,
      disabled: !n.answers,
      reason:
        "It listens on this computer only. Spring: remove server.address, or set it to 0.0.0.0",
      run: () =>
        void copyText(url, `${url}. Others on ${n.vpn ? "the VPN" : "your network"} can use it`),
    };
  });
  return [
    ...(page
      ? [
          {
            label: "Open in the browser",
            meta: `localhost:${to.port}`,
            run: () => void openWeb(link("localhost")),
          },
          {
            label: "Send a request…",
            run: () => void import("./http").then((v) => v.askAt(to.run, to.port)),
          },
          "-" as const,
        ]
      : []),
    {
      label: `Copy ${what}`,
      meta: `localhost:${to.port}`,
      run: () => void copyText(link("localhost"), link("localhost")),
    },
    ...(others.length
      ? others
      : [
          {
            label: `Copy ${what} for the network`,
            disabled: true,
            reason: "This computer is in no network now",
          },
        ]),
  ];
}

/** The menu of an address, under the button it belongs to. */
export async function openAddress(el: HTMLElement, to: Reach, more: MenuEntry[] = []) {
  const near = await nearOf(to.port);
  if (!el.isConnected) return;
  const r = el.getBoundingClientRect();
  openContextMenu(r.left, r.bottom + 3, [...addressEntries(to, near), ...more], { back: el });
}
