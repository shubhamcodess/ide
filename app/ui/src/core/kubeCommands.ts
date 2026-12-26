/** Commands of the Kubernetes window. What they need comes with the window, not with the start. */
import type { Command } from "./commands";

const kube = () => import("./kube");
const KUBE = "Kubernetes";
const shell = async () => {
  const k = await kube();
  if (!k.connections()) await k.refreshConnections().catch(() => undefined);
  const c = k.current();
  if (c) await k.openShell(c);
  else k.openKube("connections");
};
export const kubeCommands: Command[] = [
  {
    id: "kube.connect",
    title: "Connect to a cluster",
    category: KUBE,
    run: () => void kube().then((k) => k.connect()),
  },
  {
    id: "kube.namespace",
    title: "Choose the namespace",
    category: KUBE,
    run: () =>
      void kube().then(async (k) => {
        if (!k.connections()) await k.refreshConnections().catch(() => undefined);
        k.openKube("work");
        await k.pickNamespace();
      }),
  },
  {
    id: "kube.terminal",
    title: "Terminal with kubectl for the cluster",
    category: KUBE,
    run: () => void shell(),
  },
  {
    id: "kube.add",
    title: "Add a connection to a cluster",
    category: KUBE,
    run: () => void import("../views/kubeConnections").then((v) => v.addConnection()),
  },
];
