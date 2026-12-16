# ADR-0029: Kafka module

- Status: Accepted
- Date: 2026-12-16
- Principles: no JVM for tooling; read-only unless asked; secrets in the keychain; nothing pinned that the team must choose

## Context
§13 asks for a Kafka client inside the IDE: several clusters per workspace
with the enterprise ways in (TLS with a corporate CA, mTLS, SASL PLAIN,
SCRAM, OAUTHBEARER, Kerberos), topics, consume and produce with Schema
Registry decoding, consumer group lag and guarded offset resets, a Streams
topology view, a local broker, and links from topics to the code that uses
them. Non-local clusters must be read-only by default, and production
clusters marked. The exit criteria are Avro from a secured cluster through
a corporate CA, a production cluster that refuses produce without opt-in,
and the topology of a running Streams app.

## Decision
- **One built-in module, `mod-kafka` (`dev.core.kafka`, `kafka.*`), on
  `rdkafka` 0.40 (librdkafka 2.16).** librdkafka is built from source with
  its own OpenSSL, zlib, zstd and curl (for the OAuth token fetch), so no
  system library is needed on any platform. Kerberos (GSSAPI) needs the
  platform's SASL library and is not built: a profile asking for it is
  refused with a clear message. Clients are created per command and
  dropped after; nothing stays connected while idle.
- **Profiles in the ledger, secrets in the keychain.** `kafka.cluster.save`
  records the profile (bootstrap, security, SASL mechanism and user, TLS
  file paths, registry, writes, production, colour, extra properties from an
  allow-list that keeps out anything that runs a program). Passwords, key
  passphrases and registry credentials are set with `kafka.secret.set`
  under `kafka/<ws>/<cluster>/<kind>` and never come back from any command.
- **Trust.** A profile's CA file is used for the broker and, unless the
  registry names its own, for the registry. With no CA file the broker
  trusts the system store (`ssl.ca.location=probe`, on Windows librdkafka's
  own store reader). Hostname checking is on unless the profile turns it
  off. When a call fails, librdkafka's queued logs are read first, so the
  error names the cause (for example `certificate verify failed`).
- **The write guard.** A cluster whose brokers are all on loopback and not
  marked production is local and writes freely. Any other cluster refuses
  produce, replay, topic create and offset resets until the profile has
  `writes: true`, and then each action needs `confirm`; for a production
  cluster `confirm` must be the cluster's name. Topic delete on a production
  cluster is refused outright, and elsewhere needs the topic's name. An org
  can lock `kafka.remote_writes` to false. Writes to non-local clusters and
  every applied offset reset are in the ledger.
- **Reading without joining.** Consuming assigns partitions to a fresh
  group id with no commits, so browsing never moves a team's offsets or
  triggers a rebalance. Reads stop at the end offsets seen at the start
  (or wait a bounded time for new messages), scan at most a set number of
  records, and keep at most 5,000.
- **Decoding.** Auto detection tries the Schema Registry frame, then JSON,
  then UTF-8 text, then base64. Avro is decoded and encoded in the module
  (a small reader for the spec, logical types shown as text: timestamps as
  RFC 3339, decimals exactly). JSON Schema is shown as JSON. Protobuf is
  shown as base64 with a note until descriptors are supported. Producing
  Avro takes JSON, fills record defaults, and frames it with the subject's
  latest schema id.
- **Offset resets** are dry runs unless `apply` is set, clamp to the
  partition bounds, and refuse while the group has members.
- **Topology** is parsed from `TopologyDescription` text: given directly,
  read from a run's log (`run.logs` through a module call, plugin API 1.5),
  or fetched from a loopback URL (JSON-wrapped text is unwrapped). It comes
  back as nodes, edges, sources, sinks and stores, plus Mermaid text for the
  UI.
- **Topic-to-code links** scan worktrees for `@KafkaListener`, `subscribe`,
  Streams `stream`/`table`/`to`/`through`/`repartition`, `KafkaTemplate.send`,
  `ProducerRecord` and Spring Cloud Stream bindings, resolving Java and
  Kotlin constants and `${…}` placeholders from `application*` YAML and
  properties. It is a direct scan, not yet the Tier 0 index.
- **Local broker.** No broker version is pinned. The user points
  `kafka.broker.home` at a Kafka distribution, or sets
  `kafka.broker.download` to a version, an HTTPS URL and a SHA-256 for
  `kafka.broker.install`. `kafka.broker.start` runs it as a supervised
  single-node KRaft broker on 127.0.0.1 with a small heap and serial GC,
  formats its storage once, waits for the port, and keeps a `local` profile
  pointing at it. A JVM cannot run under an address-space cap, so the heap
  flag is the bound. Redpanda and a containerised broker come with the
  containers module (Phase 8).

## Testing
librdkafka's in-process mock cluster runs produce, fetch, offsets and group
commits with no broker, so consume, produce, filters, export and replay,
Avro through a stand-in registry, lag, offset resets and the write guard
are tested through the kernel. It has no TLS, SASL or admin API. TLS is
tested against `openssl s_server` with a generated corporate CA: the broker
handshake fails with an unrelated CA and passes with the right one, and a
registry served over HTTPS behind that CA decodes Avro consumed from the
mock cluster. The topology is read from a running `javac`-built program that
logs one, and the broker runner is tested with a stand-in distribution
built the same way.

A real broker check (`tests/real_broker.rs`) runs when `KAFKA_TEST_HOME`
points at a Kafka distribution: it starts the module's local broker and a
second broker with SASL PLAIN and SCRAM over TLS from a generated CA and an
mTLS listener, all on loopback, and runs topic admin, groups, produce and
consume through the kernel. It passed against Kafka 3.9.1 on Linux.

## Consequences
- The build compiles OpenSSL, curl and librdkafka from source (a few
  minutes the first time). Windows and macOS builds are not checked yet.
- OAuth against a real identity provider is not tested; the team's real
  clusters are on the pre-UI smoke-test list.
- Kerberos and Protobuf decoding are follow-ups.
