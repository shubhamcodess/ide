import { For } from "solid-js";
import { Icon } from "../kit/icons";

const OUT = [
  ["fg3", "$ ./gradlew :payment-gateway:test --tests '*Refund*'"],
  ["", "> Task :payment-gateway:compileJava UP-TO-DATE"],
  ["", "> Task :payment-gateway:test"],
  ["s-ok", "RefundServiceTest > refundsSettledPayment() PASSED"],
  ["s-ok", "RefundServiceTest > rejectsDoubleRefund() PASSED"],
  ["s-danger", "RefundRetryPolicyTest > stopsAfterMaxAttempts() FAILED"],
  ["fg3", "    expected: <Optional.empty> but was: <Optional[PT3.2S]>"],
  ["", "3 tests completed, 1 failed"],
] as const;

export function Terminal() {
  return (
    <div class="term scroll mono">
      <For each={OUT}>{([k, t]) => <div class={k}>{t}</div>}</For>
      <div>
        <span class="s-accent">~/payment-gateway</span> <span class="fg3">feat/refund-retry</span> ${" "}
        <span class="term-caret" />
      </div>
    </div>
  );
}

const SVC = [
  { n: "payment-gateway", st: "running", tone: "s-ok", port: 8081, mem: 164, up: "12m" },
  { n: "ledger-service", st: "running", tone: "s-ok", port: 8082, mem: 138, up: "12m" },
  { n: "notification-consumer", st: "stopped", tone: "fg3", port: 8083, mem: 0, up: "-" },
  { n: "kafka (local)", st: "frozen", tone: "s-info", port: 9092, mem: 212, up: "1h" },
];

export function Services() {
  return (
    <div class="table scroll">
      <div class="tr th section-label">
        <span class="grow">Service</span>
        <span class="w-state">State</span>
        <span class="w-port">Port</span>
        <span class="w-mem">Memory</span>
        <span class="w-up hide-sm">Up</span>
        <span class="w-act" />
      </div>
      <For each={SVC}>
        {(s) => (
          <div class="tr">
            <span class="grow truncate">{s.n}</span>
            <span class={`w-state ${s.tone}`}>{s.st}</span>
            <span class="w-port mono num fg2">{s.port}</span>
            <span class="w-mem num fg2">{s.mem ? `${s.mem} MB` : "-"}</span>
            <span class="w-up num fg2 hide-sm">{s.up}</span>
            <span class="w-act">
              <button
                type="button"
                class="icon-btn"
                aria-label={s.st === "running" ? "Stop" : "Start"}
                title={s.st === "running" ? "Stop" : "Start"}
              >
                <Icon name={s.st === "running" ? "stop" : "play"} size={13} />
              </button>
            </span>
          </div>
        )}
      </For>
    </div>
  );
}

const PROBLEMS = [
  { s: "s-danger", k: "error", m: "Unhandled InterruptedException", f: "RefundService.java:48" },
  {
    s: "s-warn",
    k: "warning",
    m: "Math.random(): prefer ThreadLocalRandom",
    f: "RefundRetryPolicy.java:27",
  },
  { s: "s-warn", k: "warning", m: "Unused import java.util.List", f: "LedgerConsumer.java:6" },
];

export function Problems() {
  return (
    <div class="list scroll">
      <For each={PROBLEMS}>
        {(p) => (
          <button type="button" class="row">
            <span class={`meta w-kind ${p.s}`}>{p.k}</span>
            <span class="truncate grow">{p.m}</span>
            <span class="meta mono">{p.f}</span>
          </button>
        )}
      </For>
    </div>
  );
}
