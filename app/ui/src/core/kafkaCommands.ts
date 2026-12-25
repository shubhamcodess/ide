/** Commands of the Kafka window. What they need comes with the window, not with the start. */
import type { Command } from "./commands";
import { notify } from "./notify";
import { openPicker } from "./palette";

const kafka = () => import("./kafka");
const at = (tab: "topics" | "groups" | "streams" | "code" | "clusters") => () =>
  void kafka().then((k) => k.openKafka(tab));

async function toTopic() {
  const k = await kafka();
  try {
    if (!k.clusters()) await k.refreshClusters();
    const c = k.current();
    if (!c) return k.openKafka("clusters");
    const { topics } = await k.ask<{ topics: { name: string; partitions: number }[] }>(
      c,
      "kafka.topics",
    );
    openPicker({
      title: `Topics of ${c.name}`,
      placeholder: "Name of a topic",
      items: () =>
        topics.map((t) => ({
          id: t.name,
          label: t.name,
          description: k.many(t.partitions, "partition"),
          icon: "topics" as const,
          run: () => k.openTopic(t.name),
        })),
    });
  } catch (e) {
    notify({ kind: "error", text: k.plainly(e).text });
  }
}

const KAFKA = "Kafka";
export const kafkaCommands: Command[] = [
  { id: "kafka.topic", title: "Go to topic", category: KAFKA, run: () => void toTopic() },
  { id: "kafka.topics", title: "Topics", category: KAFKA, run: at("topics") },
  { id: "kafka.groups", title: "Consumer groups", category: KAFKA, run: at("groups") },
  { id: "kafka.streams", title: "Draw a Streams topology", category: KAFKA, run: at("streams") },
  { id: "kafka.code", title: "Topics in the code", category: KAFKA, run: at("code") },
  {
    id: "kafka.clusters",
    title: "Clusters and the local broker",
    category: KAFKA,
    run: at("clusters"),
  },
  {
    id: "kafka.cluster.add",
    title: "Add a cluster",
    category: KAFKA,
    run: () => void import("../views/kafkaClusters").then((v) => v.editCluster()),
  },
];
