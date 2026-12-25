//! Kafka operations over librdkafka (ADR-0029).
//!
//! Everything here blocks and runs on the blocking pool. Browsing never
//! joins a consumer group: partitions are assigned directly and nothing is
//! committed, so looking at a topic cannot move anyone's offsets. Client
//! errors and log lines are collected so a failed connection says why
//! (a TLS handshake, a refused sign-in) instead of only timing out.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rdkafka::admin::{AdminClient, AdminOptions, NewTopic, ResourceSpecifier, TopicReplication};
use rdkafka::config::{ClientConfig, RDKafkaLogLevel};
use rdkafka::consumer::{BaseConsumer, CommitMode, Consumer, ConsumerContext};
use rdkafka::error::KafkaError;
use rdkafka::message::{Header, Headers, Message, OwnedHeaders};
use rdkafka::producer::{BaseProducer, BaseRecord, DeliveryResult, Producer, ProducerContext};
use rdkafka::topic_partition_list::{Offset, TopicPartitionList};
use rdkafka::{ClientContext, Timestamp};
use serde::Serialize;
use serde_json::{Value, json};

/// Settings for one client, from a cluster profile.
#[derive(Debug, Clone)]
pub struct Conn {
    pub label: String,
    pub settings: BTreeMap<String, String>,
    pub timeout: Duration,
}

/// Collects what librdkafka reports, for error messages.
/// Where a sent message landed (partition, offset), or why it failed.
pub type Landed = Result<(i32, i64), String>;

/// Earliest and next offset per topic partition.
type Bounds = BTreeMap<(String, i32), (i64, i64)>;

#[derive(Debug, Default)]
pub struct Ctx {
    problems: Mutex<VecDeque<String>>,
    deliveries: Mutex<Vec<(usize, Landed)>>,
}

impl Ctx {
    fn note(&self, s: &str) {
        let s = without_address(s);
        if let Ok(mut p) = self.problems.lock() {
            if p.contains(&s) {
                return;
            }
            if p.len() >= 8 {
                // What says the least goes, so that many tries of a dead
                // address do not push out a refused password.
                let least = (0..p.len()).min_by_key(|i| p.get(*i).map(|x| telling(x)));
                p.remove(least.unwrap_or(0));
            }
            p.push_back(s);
        }
    }

    fn problems(&self) -> Vec<String> {
        self.problems
            .lock()
            .map(|p| p.iter().cloned().collect())
            .unwrap_or_default()
    }
}

impl ClientContext for Ctx {
    fn log(&self, level: RDKafkaLogLevel, fac: &str, msg: &str) {
        tracing::debug!(target: "kafka", fac, "{msg}");
        if (level as i32) <= (RDKafkaLogLevel::Warning as i32) {
            self.note(msg);
        }
    }

    fn error(&self, error: KafkaError, reason: &str) {
        tracing::debug!(target: "kafka", %error, "{reason}");
        self.note(reason);
    }
}

impl ConsumerContext for Ctx {}

impl ProducerContext for Ctx {
    type DeliveryOpaque = Box<usize>;

    fn delivery(&self, r: &DeliveryResult<'_>, i: Box<usize>) {
        let out = match r {
            Ok(m) => Ok((m.partition(), m.offset())),
            Err((e, _)) => Err(e.to_string()),
        };
        if let Ok(mut d) = self.deliveries.lock() {
            d.push((*i, out));
        }
    }
}

type Cons = BaseConsumer<Ctx>;

fn config(conn: &Conn) -> ClientConfig {
    let mut c = ClientConfig::new();
    for (k, v) in &conn.settings {
        c.set(k, v);
    }
    c.set_log_level(RDKafkaLogLevel::Warning);
    c
}

/// A failure, with what the client reported along the way.
/// librdkafka queues its logs and errors for the client's own poll, so a
/// call that failed without polling (metadata, offsets) has not seen them
/// yet. Serving the queue first lets the error say why (a certificate, a
/// password).
trait Served {
    fn served(&self) -> &Ctx;
}

impl Served for BaseConsumer<Ctx> {
    fn served(&self) -> &Ctx {
        // One report is served for each call, which then gives nothing: a
        // `None` does not say that there are no more.
        for _ in 0..64 {
            let _ = self.poll(Duration::ZERO);
        }
        self.context()
    }
}

impl Served for BaseProducer<Ctx> {
    fn served(&self) -> &Ctx {
        for _ in 0..64 {
            self.poll(Duration::ZERO);
        }
        self.context()
    }
}

fn explain(conn: &Conn, what: &str, e: &KafkaError, ctx: &Ctx) -> String {
    let mut msg = format!("{what} on `{}` failed: {e}", conn.label);
    // The most telling one, and of equals the last.
    if let Some(p) = ctx.problems().iter().max_by_key(|p| telling(p)) {
        msg.push_str(": ");
        msg.push_str(p);
    }
    msg
}

/// A report without the thread and the way of the connection in front: in
/// `[thrd:sasl_ssl://host:9092/1]: sasl_ssl://host:9092/1: Connect failed`
/// the way would read as a trouble with the sign-in.
fn without_address(s: &str) -> String {
    let s = if s.starts_with("[thrd:") {
        s.split_once("]: ").map_or(s, |(_, rest)| rest)
    } else {
        s
    };
    ["sasl_plaintext://", "sasl_ssl://", "plaintext://", "ssl://"]
        .iter()
        .fold(s.to_owned(), |s, way| s.replace(way, ""))
}

/// How much a report tells: a refused sign-in or certificate more than an
/// address that does not answer (`localhost` is tried as `::1` as well).
fn telling(s: &str) -> u8 {
    let l = s.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| l.contains(w));
    if has(&[
        "ssl",
        "sasl",
        "auth",
        "certificate",
        "handshake",
        "token",
        "denied",
    ]) {
        2
    } else {
        u8::from(has(&["resolve", "refused"]))
    }
}

/// A browsing consumer: no group membership, no commits.
fn consumer(conn: &Conn, group: Option<&str>) -> Result<Cons, String> {
    let mut c = config(conn);
    let suffix = crate::now_ms();
    c.set(
        "group.id",
        group.map_or_else(|| format!("kafka-explorer-{suffix}"), str::to_owned),
    );
    c.set("enable.auto.commit", "false");
    c.set("enable.auto.offset.store", "false");
    c.set("auto.offset.reset", "earliest");
    // The end of a partition is told, also where its last record is no message
    // (the mark of a transaction): without it a read would wait for nothing.
    c.set("enable.partition.eof", "true");
    c.set("fetch.wait.max.ms", "100");
    c.set("allow.auto.create.topics", "false");
    c.create_with_context(Ctx::default())
        .map_err(|e| format!("cannot set up a client for `{}`: {e}", conn.label))
}

/// One broker.
#[derive(Debug, Clone, Serialize)]
pub struct Broker {
    pub id: i32,
    pub host: String,
    pub port: i32,
}

/// One partition's placement.
#[derive(Debug, Clone, Serialize)]
pub struct Part {
    pub id: i32,
    pub leader: i32,
    pub replicas: Vec<i32>,
    pub isr: Vec<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// One topic.
#[derive(Debug, Clone, Serialize)]
pub struct Topic {
    pub name: String,
    pub partitions: Vec<Part>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Topic {
    #[must_use]
    pub fn internal(&self) -> bool {
        self.name.starts_with("__")
            || self.name.starts_with("_confluent")
            || self.name.starts_with("_schemas")
    }
}

/// What the cluster says about itself.
#[derive(Debug, Clone, Serialize)]
pub struct Meta {
    pub brokers: Vec<Broker>,
    pub topics: Vec<Topic>,
    pub elapsed_ms: u64,
}

fn meta_of(c: &Cons, conn: &Conn, topic: Option<&str>) -> Result<Meta, String> {
    let t0 = Instant::now();
    let m = c
        .fetch_metadata(topic, conn.timeout)
        .map_err(|e| explain(conn, "reading the cluster", &e, c.served()))?;
    let brokers = m
        .brokers()
        .iter()
        .map(|b| Broker {
            id: b.id(),
            host: b.host().to_owned(),
            port: b.port(),
        })
        .collect();
    let mut topics: Vec<Topic> = m
        .topics()
        .iter()
        .map(|t| Topic {
            name: t.name().to_owned(),
            partitions: {
                let mut ps: Vec<Part> = t
                    .partitions()
                    .iter()
                    .map(|p| Part {
                        id: p.id(),
                        leader: p.leader(),
                        replicas: p.replicas().to_vec(),
                        isr: p.isr().to_vec(),
                        error: p
                            .error()
                            .map(|e| format!("{:?}", rdkafka::types::RDKafkaErrorCode::from(e))),
                    })
                    .collect();
                ps.sort_by_key(|p| p.id);
                ps
            },
            error: t
                .error()
                .map(|e| format!("{:?}", rdkafka::types::RDKafkaErrorCode::from(e))),
        })
        .collect();
    topics.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(Meta {
        brokers,
        topics,
        elapsed_ms: u64::try_from(t0.elapsed().as_millis()).unwrap_or(u64::MAX),
    })
}

/// Brokers and topics.
///
/// # Errors
/// The cluster cannot be reached (the message says why when the client knows).
pub fn metadata(conn: &Conn, topic: Option<&str>) -> Result<Meta, String> {
    let c = consumer(conn, None)?;
    meta_of(&c, conn, topic)
}

fn one_topic(c: &Cons, conn: &Conn, topic: &str) -> Result<Topic, String> {
    let m = meta_of(c, conn, Some(topic))?;
    let t = m
        .topics
        .into_iter()
        .find(|t| t.name == topic)
        .ok_or_else(|| format!("no topic `{topic}` on `{}`", conn.label))?;
    if t.error.is_some() || t.partitions.is_empty() {
        return Err(format!("no topic `{topic}` on `{}`", conn.label));
    }
    Ok(t)
}

/// Earliest and next offsets of partitions, in one round trip where the
/// broker allows (per partition otherwise).
fn bounds(c: &Cons, conn: &Conn, parts: &[(String, i32)]) -> Result<Bounds, String> {
    let ask = |o: Offset| -> Option<BTreeMap<(String, i32), i64>> {
        let mut tpl = TopicPartitionList::new();
        for (t, p) in parts {
            tpl.add_partition_offset(t, *p, o).ok()?;
        }
        let r = c.offsets_for_times(tpl, conn.timeout).ok()?;
        let mut out = BTreeMap::new();
        for e in r.elements() {
            let Offset::Offset(n) = e.offset() else {
                return None;
            };
            out.insert((e.topic().to_owned(), e.partition()), n);
        }
        (out.len() == parts.len()).then_some(out)
    };
    let until = Instant::now() + SETTLE.min(conn.timeout);
    loop {
        if let (Some(lo), Some(hi)) = (ask(Offset::Beginning), ask(Offset::End)) {
            return Ok(parts.iter().map(|k| (k.clone(), (lo[k], hi[k]))).collect());
        }
        let one_by_one: Result<Bounds, KafkaError> = parts
            .iter()
            .map(|(t, p)| {
                c.fetch_watermarks(t, *p, conn.timeout)
                    .map(|w| ((t.clone(), *p), w))
            })
            .collect();
        match one_by_one {
            Ok(out) => return Ok(out),
            Err(e) if passing(&e) && Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(explain(conn, "reading offsets", &e, c.served())),
        }
    }
}

/// Whether a partition has no broker that answers for it just now, as right
/// after its topic was made and while it moves to another broker.
fn passing(e: &KafkaError) -> bool {
    use rdkafka::types::RDKafkaErrorCode as C;
    matches!(
        e.rdkafka_error_code(),
        Some(
            C::UnknownPartition
                | C::UnknownTopicOrPartition
                | C::NotLeaderForPartition
                | C::LeaderNotAvailable
        )
    )
}

/// Topic names with partition counts, and message counts when asked.
///
/// # Errors
/// The cluster cannot be reached.
pub fn topics(
    conn: &Conn,
    internal: bool,
    counts: bool,
    query: Option<&str>,
) -> Result<Value, String> {
    let c = consumer(conn, None)?;
    let m = meta_of(&c, conn, None)?;
    let q = query.map(str::to_lowercase);
    let list: Vec<&Topic> = m
        .topics
        .iter()
        .filter(|t| internal || !t.internal())
        .filter(|t| {
            q.as_ref()
                .is_none_or(|q| t.name.to_lowercase().contains(q.as_str()))
        })
        .collect();
    let sizes = if counts {
        let parts: Vec<(String, i32)> = list
            .iter()
            .flat_map(|t| t.partitions.iter().map(|p| (t.name.clone(), p.id)))
            .collect();
        Some(bounds(&c, conn, &parts)?)
    } else {
        None
    };
    let out: Vec<Value> = list
        .iter()
        .map(|t| {
            let rf = t.partitions.first().map_or(0, |p| p.replicas.len());
            let under = t
                .partitions
                .iter()
                .filter(|p| p.isr.len() < p.replicas.len())
                .count();
            let mut v = json!({
                "name": t.name,
                "partitions": t.partitions.len(),
                "replication": rf,
                "under_replicated": under,
                "internal": t.internal(),
            });
            if let Some(s) = &sizes {
                let n: i64 = t
                    .partitions
                    .iter()
                    .filter_map(|p| s.get(&(t.name.clone(), p.id)))
                    .map(|(lo, hi)| (hi - lo).max(0))
                    .sum();
                v["messages"] = json!(n);
            }
            v
        })
        .collect();
    Ok(json!({ "topics": out, "brokers": m.brokers, "elapsed_ms": m.elapsed_ms }))
}

/// A topic's partitions with offsets.
///
/// # Errors
/// No such topic, or the cluster cannot be reached.
pub fn describe(conn: &Conn, topic: &str) -> Result<Value, String> {
    let c = consumer(conn, None)?;
    let t = one_topic(&c, conn, topic)?;
    let parts: Vec<(String, i32)> = t
        .partitions
        .iter()
        .map(|p| (topic.to_owned(), p.id))
        .collect();
    let b = bounds(&c, conn, &parts)?;
    let ps: Vec<Value> = t
        .partitions
        .iter()
        .map(|p| {
            let (lo, hi) = b.get(&(topic.to_owned(), p.id)).copied().unwrap_or((0, 0));
            json!({"partition": p.id, "leader": p.leader, "replicas": p.replicas, "isr": p.isr,
                   "low": lo, "high": hi, "messages": (hi - lo).max(0)})
        })
        .collect();
    let total: i64 = ps.iter().filter_map(|p| p["messages"].as_i64()).sum();
    Ok(json!({ "topic": topic, "partitions": ps, "messages": total }))
}

fn admin(conn: &Conn) -> Result<AdminClient<Ctx>, String> {
    config(conn)
        .create_with_context(Ctx::default())
        .map_err(|e| format!("cannot set up a client for `{}`: {e}", conn.label))
}

fn admin_opts(conn: &Conn) -> AdminOptions {
    AdminOptions::new()
        .request_timeout(Some(conn.timeout))
        .operation_timeout(Some(conn.timeout))
}

async fn bounded<F: std::future::Future>(
    conn: &Conn,
    what: &str,
    f: F,
) -> Result<F::Output, String> {
    tokio::time::timeout(conn.timeout + Duration::from_secs(2), f)
        .await
        .map_err(|_| {
            format!(
                "{what} on `{}` timed out (the cluster may not allow it)",
                conn.label
            )
        })
}

/// A topic's settings (non-default ones first).
///
/// # Errors
/// The cluster refuses or cannot be reached.
pub async fn configs(conn: &Conn, topic: &str) -> Result<Value, String> {
    let a = admin(conn)?;
    let spec = [ResourceSpecifier::Topic(topic)];
    let r = bounded(
        conn,
        "reading topic settings",
        a.describe_configs(&spec, &admin_opts(conn)),
    )
    .await?
    .map_err(|e| explain(conn, "reading topic settings", &e, a.inner().context()))?;
    let res = r
        .into_iter()
        .next()
        .ok_or("no answer")?
        .map_err(|e| format!("reading the settings of `{topic}`: {e:?}"))?;
    let mut entries: Vec<Value> = res
        .entries
        .iter()
        .map(|e| {
            json!({
                "name": e.name,
                "value": if e.is_sensitive { None } else { e.value.clone() },
                "default": e.is_default,
                "read_only": e.is_read_only,
                "sensitive": e.is_sensitive,
                "source": format!("{:?}", e.source),
            })
        })
        .collect();
    entries.sort_by_key(|e| {
        (
            e["default"].as_bool().unwrap_or(true),
            e["name"].as_str().unwrap_or("").to_owned(),
        )
    });
    Ok(Value::Array(entries))
}

/// Creates a topic.
///
/// # Errors
/// The cluster refuses (for example, the topic exists).
pub async fn create_topic(
    conn: &Conn,
    topic: &str,
    partitions: i32,
    replication: i32,
    settings: &BTreeMap<String, String>,
) -> Result<(), String> {
    let a = admin(conn)?;
    let mut nt = NewTopic::new(topic, partitions, TopicReplication::Fixed(replication));
    for (k, v) in settings {
        nt = nt.set(k, v);
    }
    let r = bounded(
        conn,
        "creating a topic",
        a.create_topics(&[nt], &admin_opts(conn)),
    )
    .await?
    .map_err(|e| explain(conn, "creating a topic", &e, a.inner().context()))?;
    for x in r {
        x.map_err(|(t, e)| format!("creating `{t}` failed: {e:?}"))?;
    }
    Ok(())
}

/// Deletes a topic.
///
/// # Errors
/// The cluster refuses.
pub async fn delete_topic(conn: &Conn, topic: &str) -> Result<(), String> {
    let a = admin(conn)?;
    let r = bounded(
        conn,
        "deleting a topic",
        a.delete_topics(&[topic], &admin_opts(conn)),
    )
    .await?
    .map_err(|e| explain(conn, "deleting a topic", &e, a.inner().context()))?;
    for x in r {
        x.map_err(|(t, e)| format!("deleting `{t}` failed: {e:?}"))?;
    }
    Ok(())
}

/// Waits a little until the brokers tell of a topic that was just made, each
/// partition with its leader, or no longer tell of one that was deleted. They
/// say yes to either before they show it. The change itself is done, so that
/// it takes longer is no failure.
pub fn settle(conn: &Conn, topic: &str, there: bool) {
    let Ok(c) = consumer(conn, None) else { return };
    let until = Instant::now() + SETTLE;
    while Instant::now() < until {
        let Ok(m) = meta_of(&c, conn, None) else {
            return;
        };
        let t = m.topics.iter().find(|t| t.name == topic);
        let ready = t.is_some_and(|t| {
            t.error.is_none()
                && !t.partitions.is_empty()
                && t.partitions.iter().all(|p| p.leader >= 0)
        });
        if ready == there && (there || t.is_none()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(60));
    }
}

/// How long [`settle`] waits.
const SETTLE: Duration = Duration::from_secs(5);

// ------------------------------------------------------------------ consume

/// Where reading starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum From {
    Beginning,
    /// Only new messages, waiting for them.
    End,
    Offset(i64),
    /// Milliseconds since the epoch.
    Timestamp(i64),
    /// The last N of each partition, newest kept overall.
    Latest(i64),
    /// Where an earlier read ended ([`Ask::starts`]).
    Next,
}

/// What to read, and when it is enough.
#[derive(Debug, Clone)]
pub struct Ask {
    pub from: From,
    /// The next offset of each partition, for [`From::Next`].
    pub starts: BTreeMap<i32, i64>,
    /// Wait for new messages and give them as soon as some are there.
    pub follow: bool,
    pub limit: usize,
    pub max_scan: u64,
    /// Bytes of kept messages after which a read ends.
    pub max_bytes: usize,
    pub wait: Duration,
}

/// A raw message.
#[derive(Debug, Clone)]
pub struct Raw {
    pub partition: i32,
    pub offset: i64,
    pub timestamp: Option<i64>,
    pub ts_type: &'static str,
    pub key: Option<Vec<u8>>,
    pub value: Option<Vec<u8>>,
    pub headers: Vec<(String, Option<Vec<u8>>)>,
}

/// How a read ended.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ReadStats {
    pub scanned: u64,
    pub reached_end: bool,
    pub timed_out: bool,
    /// The person stopped it.
    pub stopped: bool,
    /// It held as much as one answer may.
    pub full: bool,
    pub partitions: Vec<Value>,
}

/// How long a read that follows collects before it gives what is there.
const GATHER: Duration = Duration::from_millis(800);

/// Reads messages and hands each to `keep`, which returns whether it
/// counted towards `limit`.
///
/// # Errors
/// No such topic, or the cluster cannot be reached.
pub fn read(
    conn: &Conn,
    topic: &str,
    only: Option<&[i32]>,
    ask: &Ask,
    stop: &AtomicBool,
    keep: &mut dyn FnMut(Raw) -> bool,
) -> Result<ReadStats, String> {
    let from = ask.from;
    let c = consumer(conn, None)?;
    let t = one_topic(&c, conn, topic)?;
    let ids: Vec<i32> = t
        .partitions
        .iter()
        .map(|p| p.id)
        .filter(|id| only.is_none_or(|o| o.contains(id)))
        .collect();
    if ids.is_empty() {
        return Err(format!("`{topic}` has none of those partitions"));
    }
    let keys: Vec<(String, i32)> = ids.iter().map(|p| (topic.to_owned(), *p)).collect();
    let b = bounds(&c, conn, &keys)?;
    let mut starts: BTreeMap<i32, i64> = BTreeMap::new();
    if let From::Timestamp(ts) = from {
        let mut tpl = TopicPartitionList::new();
        for p in &ids {
            tpl.add_partition_offset(topic, *p, Offset::Offset(ts))
                .map_err(|e| e.to_string())?;
        }
        let r = c
            .offsets_for_times(tpl, conn.timeout)
            .map_err(|e| explain(conn, "finding offsets by time", &e, c.served()))?;
        for e in r.elements() {
            if let Offset::Offset(n) = e.offset() {
                starts.insert(e.partition(), n);
            }
        }
    }
    let follow = ask.follow || from == From::End;
    let mut stats = ReadStats::default();
    let mut spans: Vec<(i32, i64, i64, i64)> = Vec::new();
    let mut tpl = TopicPartitionList::new();
    let mut ends: BTreeMap<i32, i64> = BTreeMap::new();
    for p in &ids {
        let (lo, hi) = b.get(&(topic.to_owned(), *p)).copied().unwrap_or((0, 0));
        let start = match from {
            From::Beginning => lo,
            From::End => hi,
            From::Offset(n) => n.clamp(lo, hi),
            From::Timestamp(_) => starts.get(p).copied().unwrap_or(hi).clamp(lo, hi),
            From::Latest(n) => (hi - n.max(0)).max(lo),
            From::Next => ask.starts.get(p).copied().unwrap_or(hi).clamp(lo, hi),
        };
        spans.push((*p, lo, hi, start));
        if follow || start < hi {
            tpl.add_partition_offset(topic, *p, Offset::Offset(start))
                .map_err(|e| e.to_string())?;
            ends.insert(*p, hi);
        }
    }
    // Where a later read goes on: after the last message that was looked at.
    let mut next: BTreeMap<i32, i64> = spans.iter().map(|(p, _, _, s)| (*p, *s)).collect();
    let told = |mut stats: ReadStats, next: &BTreeMap<i32, i64>| {
        stats.partitions = spans
            .iter()
            .map(|(p, lo, hi, start)| {
                json!({"partition": p, "low": lo, "high": hi, "start": start,
                       "next": next.get(p).copied().unwrap_or(*start)})
            })
            .collect();
        stats
    };
    if ends.is_empty() {
        stats.reached_end = true;
        return Ok(told(stats, &next));
    }
    c.assign(&tpl)
        .map_err(|e| explain(conn, "reading", &e, c.served()))?;
    let deadline = Instant::now() + ask.wait;
    let mut kept = 0usize;
    let mut bytes = 0usize;
    let mut first_kept: Option<Instant> = None;
    let mut trouble: Option<KafkaError> = None;
    let mut pending: std::collections::BTreeSet<i32> = ends.keys().copied().collect();
    loop {
        if stop.load(Ordering::Relaxed) {
            stats.stopped = true;
            break;
        }
        if kept >= ask.limit || stats.scanned >= ask.max_scan {
            break;
        }
        if bytes >= ask.max_bytes {
            stats.full = true;
            break;
        }
        if follow && first_kept.is_some_and(|t| t.elapsed() >= GATHER) {
            break;
        }
        if !follow && pending.is_empty() {
            stats.reached_end = true;
            break;
        }
        let now = Instant::now();
        if now >= deadline {
            stats.timed_out = !follow;
            break;
        }
        let Some(r) = c.poll((deadline - now).min(Duration::from_millis(200))) else {
            // What came is shown now rather than with what may still come.
            if follow && first_kept.is_some() {
                break;
            }
            continue;
        };
        if let Err(KafkaError::PartitionEOF(p)) = r {
            pending.remove(&p);
            continue;
        }
        let m = match r {
            Ok(m) => m,
            // The client goes on by itself: with the next address of the
            // same name, or when the broker is back.
            Err(e) if connecting(&e) => {
                trouble = Some(e);
                continue;
            }
            Err(e) => return Err(explain(conn, "reading", &e, c.served())),
        };
        stats.scanned += 1;
        let p = m.partition();
        if !follow && ends.get(&p).is_some_and(|end| m.offset() + 1 >= *end) {
            pending.remove(&p);
        }
        if !follow && ends.get(&p).is_some_and(|end| m.offset() >= *end) {
            continue;
        }
        next.insert(p, m.offset() + 1);
        let (timestamp, ts_type) = match m.timestamp() {
            Timestamp::NotAvailable => (None, "none"),
            Timestamp::CreateTime(t) => (Some(t), "create"),
            Timestamp::LogAppendTime(t) => (Some(t), "log_append"),
        };
        let headers = m
            .headers()
            .map(|h| {
                h.iter()
                    .map(|x| (x.key.to_owned(), x.value.map(<[u8]>::to_vec)))
                    .collect()
            })
            .unwrap_or_default();
        let raw = Raw {
            partition: p,
            offset: m.offset(),
            timestamp,
            ts_type,
            key: m.key().map(<[u8]>::to_vec),
            value: m.payload().map(<[u8]>::to_vec),
            headers,
        };
        let size = raw.key.as_ref().map_or(0, Vec::len) + raw.value.as_ref().map_or(0, Vec::len);
        if keep(raw) {
            kept += 1;
            bytes += size;
            first_kept.get_or_insert_with(Instant::now);
        }
    }
    if let (Some(e), true, Some(p)) = (trouble, stats.timed_out, ends.keys().next())
        && c.fetch_watermarks(topic, *p, Duration::from_secs(2).min(conn.timeout))
            .is_err()
    {
        return Err(explain(conn, "reading", &e, c.served()));
    }
    Ok(told(stats, &next))
}

/// Whether a failure is about one connection, not about the read.
fn connecting(e: &KafkaError) -> bool {
    use rdkafka::types::RDKafkaErrorCode as C;
    matches!(
        e.rdkafka_error_code(),
        Some(C::BrokerTransportFailure | C::AllBrokersDown | C::Resolve | C::OperationTimedOut)
    )
}

// ------------------------------------------------------------------ produce

/// A message to send.
#[derive(Debug, Clone, Default)]
pub struct Out {
    pub key: Option<Vec<u8>>,
    pub value: Option<Vec<u8>>,
    pub headers: Vec<(String, Option<Vec<u8>>)>,
    pub partition: Option<i32>,
}

/// Sends messages and waits for each to be acknowledged. Returns where each
/// one landed (partition, offset) or why it failed, in order.
///
/// # Errors
/// No such topic, or the cluster cannot be reached.
pub fn produce(conn: &Conn, topic: &str, msgs: &[Out]) -> Result<Vec<Landed>, String> {
    let mut cfg = config(conn);
    cfg.set(
        "message.timeout.ms",
        conn.timeout.as_millis().max(1000).to_string(),
    );
    cfg.set("allow.auto.create.topics", "false");
    let p: BaseProducer<Ctx> = cfg
        .create_with_context(Ctx::default())
        .map_err(|e| format!("cannot set up a producer for `{}`: {e}", conn.label))?;
    let m = p
        .client()
        .fetch_metadata(Some(topic), conn.timeout)
        .map_err(|e| explain(conn, "reading the cluster", &e, p.served()))?;
    let known = m
        .topics()
        .iter()
        .any(|t| t.name() == topic && t.error().is_none() && !t.partitions().is_empty());
    if !known {
        return Err(format!("no topic `{topic}` on `{}`", conn.label));
    }
    let deadline = Instant::now() + conn.timeout + Duration::from_secs(5);
    for (i, msg) in msgs.iter().enumerate() {
        let mut headers = OwnedHeaders::new_with_capacity(msg.headers.len());
        for (k, v) in &msg.headers {
            headers = headers.insert(Header {
                key: k,
                value: v.as_deref(),
            });
        }
        loop {
            let mut rec: BaseRecord<'_, [u8], [u8], Box<usize>> =
                BaseRecord::with_opaque_to(topic, Box::new(i)).headers(headers.clone());
            if let Some(k) = &msg.key {
                rec = rec.key(k.as_slice());
            }
            if let Some(v) = &msg.value {
                rec = rec.payload(v.as_slice());
            }
            if let Some(part) = msg.partition {
                rec = rec.partition(part);
            }
            match p.send(rec) {
                Ok(()) => break,
                Err((
                    KafkaError::MessageProduction(rdkafka::types::RDKafkaErrorCode::QueueFull),
                    _,
                )) if Instant::now() < deadline => {
                    p.poll(Duration::from_millis(50));
                }
                Err((e, _)) => return Err(explain(conn, "sending", &e, p.served())),
            }
        }
        p.poll(Duration::ZERO);
    }
    let left = deadline.saturating_duration_since(Instant::now());
    if let Err(e) = p.flush(left) {
        return Err(explain(conn, "sending", &e, p.served()));
    }
    let mut got = p
        .context()
        .deliveries
        .lock()
        .map(|mut d| std::mem::take(&mut *d))
        .unwrap_or_default();
    got.sort_by_key(|(i, _)| *i);
    let mut out: Vec<Landed> = vec![Err("not acknowledged".to_owned()); msgs.len()];
    for (i, r) in got {
        if let Some(slot) = out.get_mut(i) {
            *slot = r;
        }
    }
    Ok(out)
}

// ------------------------------------------------------------------- groups

/// Consumer groups with their state.
///
/// # Errors
/// The cluster refuses or cannot be reached.
pub fn groups(conn: &Conn, group: Option<&str>) -> Result<Vec<Value>, String> {
    let c = consumer(conn, None)?;
    let gl = c
        .fetch_group_list(group, conn.timeout)
        .map_err(|e| explain(conn, "listing consumer groups", &e, c.served()))?;
    let mut out: Vec<Value> = gl
        .groups()
        .iter()
        .map(|g| {
            json!({
                "group": g.name(),
                "state": g.state(),
                "protocol_type": g.protocol_type(),
                "protocol": g.protocol(),
                "members": g.members().iter().map(|m| json!({
                    "id": m.id(), "client_id": m.client_id(), "host": m.client_host()
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    out.sort_by(|a, b| a["group"].as_str().cmp(&b["group"].as_str()));
    Ok(out)
}

/// One partition of a group: where it is and how far behind.
#[derive(Debug, Clone, Serialize)]
pub struct Lag {
    pub topic: String,
    pub partition: i32,
    pub committed: Option<i64>,
    pub low: i64,
    pub high: i64,
    pub lag: Option<i64>,
}

/// Committed offsets and lag of a group over the given topics (all topics
/// it has offsets in when `topics` is empty).
///
/// # Errors
/// The cluster cannot be reached.
pub fn lag(conn: &Conn, group: &str, topics: &[String]) -> Result<Vec<Lag>, String> {
    let c = consumer(conn, Some(group))?;
    let m = meta_of(&c, conn, None)?;
    let parts: Vec<(String, i32)> = m
        .topics
        .iter()
        .filter(|t| {
            if topics.is_empty() {
                !t.internal()
            } else {
                topics.contains(&t.name)
            }
        })
        .flat_map(|t| t.partitions.iter().map(|p| (t.name.clone(), p.id)))
        .collect();
    for t in topics {
        if !m.topics.iter().any(|x| &x.name == t) {
            return Err(format!("no topic `{t}` on `{}`", conn.label));
        }
    }
    if parts.is_empty() {
        return Ok(Vec::new());
    }
    let mut tpl = TopicPartitionList::new();
    for (t, p) in &parts {
        tpl.add_partition(t, *p);
    }
    let committed = c
        .committed_offsets(tpl, conn.timeout)
        .map_err(|e| explain(conn, "reading committed offsets", &e, c.served()))?;
    let mut have: BTreeMap<(String, i32), i64> = BTreeMap::new();
    for e in committed.elements() {
        if let Offset::Offset(n) = e.offset() {
            have.insert((e.topic().to_owned(), e.partition()), n);
        }
    }
    // Only partitions the group has offsets in (or every partition of the
    // topics asked for).
    let wanted: Vec<(String, i32)> = parts
        .into_iter()
        .filter(|k| !topics.is_empty() || have.contains_key(k))
        .collect();
    let b = bounds(&c, conn, &wanted)?;
    Ok(wanted
        .into_iter()
        .map(|k| {
            let (low, high) = b.get(&k).copied().unwrap_or((0, 0));
            let committed = have.get(&k).copied();
            Lag {
                lag: committed.map(|o| (high - o).max(0)),
                topic: k.0,
                partition: k.1,
                committed,
                low,
                high,
            }
        })
        .collect())
}

/// Where a reset moves a group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum To {
    Earliest,
    Latest,
    Offset(i64),
    Timestamp(i64),
    /// Relative to the committed offset (negative replays).
    Shift(i64),
}

/// Works out new offsets for a group on one topic; with `apply`, commits
/// them. The group must have no running members (the broker refuses
/// otherwise).
///
/// # Errors
/// The group is active, or the cluster refuses.
pub fn reset(
    conn: &Conn,
    group: &str,
    topic: &str,
    only: Option<&[i32]>,
    to: To,
    apply: bool,
) -> Result<Vec<Value>, String> {
    let current = lag(conn, group, &[topic.to_owned()])?;
    let c = consumer(conn, Some(group))?;
    let rows: Vec<&Lag> = current
        .iter()
        .filter(|l| only.is_none_or(|o| o.contains(&l.partition)))
        .collect();
    let mut by_time: BTreeMap<i32, i64> = BTreeMap::new();
    if let To::Timestamp(ts) = to {
        let mut tpl = TopicPartitionList::new();
        for l in &rows {
            tpl.add_partition_offset(topic, l.partition, Offset::Offset(ts))
                .map_err(|e| e.to_string())?;
        }
        let r = c
            .offsets_for_times(tpl, conn.timeout)
            .map_err(|e| explain(conn, "finding offsets by time", &e, c.served()))?;
        for e in r.elements() {
            if let Offset::Offset(n) = e.offset() {
                by_time.insert(e.partition(), n);
            }
        }
    }
    let mut plan = Vec::new();
    let mut tpl = TopicPartitionList::new();
    for l in &rows {
        let target = match to {
            To::Earliest => l.low,
            To::Latest => l.high,
            To::Offset(n) => n,
            To::Timestamp(_) => by_time.get(&l.partition).copied().unwrap_or(l.high),
            To::Shift(d) => l.committed.unwrap_or(l.low) + d,
        }
        .clamp(l.low, l.high);
        plan.push(json!({
            "partition": l.partition, "from": l.committed, "to": target,
            "lag_after": l.high - target, "low": l.low, "high": l.high,
        }));
        tpl.add_partition_offset(topic, l.partition, Offset::Offset(target))
            .map_err(|e| e.to_string())?;
    }
    if apply {
        if let Ok(g) = groups(conn, Some(group))
            && g.first()
                .and_then(|x| x["members"].as_array())
                .is_some_and(|m| !m.is_empty())
        {
            return Err(format!(
                "`{group}` has running consumers; stop them before moving its offsets"
            ));
        }
        c.commit(&tpl, CommitMode::Sync)
            .map_err(|e| explain(conn, "moving offsets", &e, c.served()))?;
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    #[test]
    fn the_most_telling_report_is_told() {
        let conn = Conn {
            label: "stage".into(),
            settings: BTreeMap::new(),
            timeout: Duration::from_secs(1),
        };
        let e = KafkaError::Canceled;
        let at =
            "[thrd:sasl_ssl://localhost:9093/bootstrap]: sasl_ssl://localhost:9093/bootstrap: ";
        let dead = |n: u32| {
            format!("{at}Connect to ipv6#[::1]:9093 failed: Connection refused (after {n}ms)")
        };
        let c = Ctx::default();
        c.note(&dead(0));
        let told = explain(&conn, "reading", &e, &c);
        assert!(told.ends_with("(after 0ms)"), "{told}");
        assert!(!told.to_lowercase().contains("sasl"), "{told}");
        c.note(&format!(
            "{at}SASL authentication error: Authentication failed"
        ));
        for n in 1..20 {
            c.note(&dead(n));
        }
        let told = explain(&conn, "reading", &e, &c);
        assert!(told.ends_with("Authentication failed"), "{told}");
    }
}
