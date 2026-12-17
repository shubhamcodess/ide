/**
 * Stand-in data for the look-and-feel shell (phase UD). Replaced by daemon
 * projections over JSON-RPC from U0/U1 on; nothing here is business logic.
 */
import type { LayoutNode, ViewInst, Workspace } from "./layout";

const id = () => Math.random().toString(36).slice(2, 9);
const view = (type: string, props?: Record<string, string>): ViewInst => ({
  id: id(),
  type,
  props,
});
const stack = (sid: string, views: ViewInst[], hidden = false): LayoutNode => ({
  kind: "stack",
  id: sid,
  views: views.map((v) => v.id),
  active: views[0]?.id ?? null,
  hidden,
});

export const GATEWAY = "payment-gateway/src/main/java/com/example/refund";
export const FILES = [
  `${GATEWAY}/RefundRetryPolicy.java`,
  `${GATEWAY}/RefundService.java`,
  `${GATEWAY}/RefundController.java`,
  `${GATEWAY}/RefundEvent.java`,
  "payment-gateway/src/main/resources/application.yml",
  "payment-gateway/src/test/java/com/example/refund/RefundRetryPolicyTest.java",
  "payment-gateway/build.gradle.kts",
  "ledger-service/src/main/java/com/example/ledger/LedgerConsumer.java",
  "ledger-service/src/main/java/com/example/ledger/JournalEntry.java",
  "notification-consumer/src/main/kotlin/com/example/notify/RefundNotifier.kt",
];

export function seedWorkspaces(): Workspace[] {
  const rail = view("rail");
  const files = view("files");
  const e1 = view("editor", { path: `${GATEWAY}/RefundRetryPolicy.java` });
  const e2 = view("editor", { path: `${GATEWAY}/RefundService.java` });
  const agent = view("agent");
  const trail = view("trail");
  const outline = view("outline");
  const term = view("terminal", { title: "gradle test" });
  const svc = view("services");
  const probs = view("problems");
  const all = [rail, files, e1, e2, agent, trail, outline, term, svc, probs];

  const payments: Workspace = {
    id: "payments",
    name: "Refund retries",
    projects: [
      { id: "payment-gateway", name: "payment-gateway", branch: "feat/refund-retry", dirty: 3 },
      { id: "ledger-service", name: "ledger-service", branch: "feat/refund-retry", dirty: 0 },
      { id: "notification-consumer", name: "notification-consumer", branch: "main", dirty: 1 },
    ],
    activeProject: "payment-gateway",
    views: Object.fromEntries(all.map((v) => [v.id, v])),
    layout: {
      kind: "split",
      id: "root",
      dir: "row",
      sizes: [256, null],
      children: [
        stack("left", [rail, files]),
        {
          kind: "split",
          id: "center",
          dir: "col",
          sizes: [null, 212],
          children: [
            {
              kind: "split",
              id: "upper",
              dir: "row",
              sizes: [null, 360],
              children: [stack("main", [e1, e2]), stack("right", [agent, trail, outline])],
            },
            stack("bottom", [term, svc, probs]),
          ],
        },
      ],
    },
    focus: "main",
    lens: false,
  };

  const r2 = view("rail");
  const k1 = view("editor", { path: "kyc-service/src/main/java/com/example/kyc/KycCheck.java" });
  const t2 = view("terminal", { title: "kyc-service" });
  const onboarding: Workspace = {
    id: "onboarding",
    name: "KYC onboarding",
    projects: [
      { id: "kyc-service", name: "kyc-service", branch: "fix/doc-expiry", dirty: 2 },
      { id: "onboarding-bff", name: "onboarding-bff", branch: "main", dirty: 0 },
    ],
    activeProject: "kyc-service",
    views: Object.fromEntries([r2, k1, t2].map((v) => [v.id, v])),
    layout: {
      kind: "split",
      id: "root",
      dir: "row",
      sizes: [256, null],
      children: [
        stack("left", [r2]),
        {
          kind: "split",
          id: "center",
          dir: "col",
          sizes: [null, 200],
          children: [
            {
              kind: "split",
              id: "upper",
              dir: "row",
              sizes: [null, 340],
              children: [stack("main", [k1]), stack("right", [])],
            },
            stack("bottom", [t2]),
          ],
        },
      ],
    },
    focus: "main",
    lens: false,
  };
  return [payments, onboarding];
}

/** Lines 22–28 are the agent's pending insert in the editor mock. */
export const SAMPLE_CODE = `package com.example.refund;

import java.time.Duration;
import java.util.Optional;
import org.springframework.kafka.annotation.KafkaListener;
import org.springframework.stereotype.Component;

/**
 * Decides whether a failed refund is retried, and when.
 */
@Component
public final class RefundRetryPolicy {

    private static final int MAX_ATTEMPTS = 5;
    private final RefundService refunds;

    public RefundRetryPolicy(RefundService refunds) {
        this.refunds = refunds;
    }

    public Optional<Duration> nextDelay(RefundEvent event) {
        if (event.attempt() >= MAX_ATTEMPTS) {
            refunds.moveToDeadLetter(event, "max attempts");
            return Optional.empty();
        }
        long base = 200L << event.attempt();
        long jitter = (long) (Math.random() * base * 0.2);
        return Optional.of(Duration.ofMillis(base + jitter));
    }

    @KafkaListener(topics = "refunds.failed", groupId = "refund-retry")
    void onFailed(RefundEvent event) {
        nextDelay(event).ifPresent(d -> refunds.schedule(event, d));
    }
}
`;
export const AGENT_LINES = { from: 22, to: 28, cursor: 27 };

/** Symbols of the open file and of the workspace (stand-ins for nav.* results). */
export const FILE_SYMBOLS = [
  { kind: "class", name: "RefundRetryPolicy", line: 12 },
  { kind: "field", name: "MAX_ATTEMPTS", line: 14 },
  { kind: "field", name: "refunds", line: 15 },
  { kind: "method", name: "RefundRetryPolicy(RefundService)", line: 17 },
  { kind: "method", name: "nextDelay(RefundEvent)", line: 21 },
  { kind: "method", name: "onFailed(RefundEvent)", line: 32 },
];
export const WORKSPACE_SYMBOLS = [
  { kind: "class", name: "RefundService", where: "payment-gateway" },
  { kind: "class", name: "RefundRetryPolicy", where: "payment-gateway" },
  { kind: "record", name: "RefundEvent", where: "payment-gateway" },
  { kind: "class", name: "LedgerConsumer", where: "ledger-service" },
  { kind: "record", name: "JournalEntry", where: "ledger-service" },
  { kind: "class", name: "RefundNotifier", where: "notification-consumer" },
  { kind: "method", name: "moveToDeadLetter(RefundEvent, String)", where: "payment-gateway" },
];
