//! Avro: schema parsing, decoding to JSON and encoding from JSON (ADR-0029).
//!
//! Messages are decoded with the writer's schema from the Schema Registry,
//! so no schema resolution is needed. JSON output keeps values readable: a
//! union shows its value (not `{"type": value}`), bytes and fixed are
//! base64, and logical types become text (`date` as `2026-12-16`,
//! timestamps as RFC 3339 in UTC, decimals as exact decimal strings).
//! Encoding takes the same JSON back, so a decoded message can be edited
//! and produced again.

use std::collections::HashMap;

use serde_json::{Map, Value, json};

/// The deepest nesting decoded (guards against hostile recursive data).
const MAX_DEPTH: usize = 64;
/// The longest array, map, string or bytes value decoded.
const MAX_LEN: i64 = 16 * 1024 * 1024;

/// An Avro schema.
#[derive(Debug, Clone, PartialEq)]
pub enum Schema {
    Null,
    Boolean,
    Int,
    Long,
    Float,
    Double,
    Bytes,
    String,
    Record {
        name: String,
        fields: Vec<Field>,
    },
    Enum {
        name: String,
        symbols: Vec<String>,
    },
    Array(Box<Schema>),
    Map(Box<Schema>),
    Union(Vec<Schema>),
    Fixed {
        name: String,
        size: usize,
    },
    /// A logical type over its underlying type.
    Logical {
        kind: Logical,
        base: Box<Schema>,
    },
    /// A reference to a named type defined elsewhere in the schema.
    Ref(String),
}

/// A record field.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub name: String,
    pub schema: Schema,
    pub default: Option<Value>,
}

/// Logical types shown as text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Logical {
    Date,
    TimeMillis,
    TimeMicros,
    TimestampMillis,
    TimestampMicros,
    LocalTimestampMillis,
    LocalTimestampMicros,
    Uuid,
    Decimal { precision: u32, scale: u32 },
}

/// A parsed schema with its named types.
#[derive(Debug, Clone, PartialEq)]
pub struct Parsed {
    pub root: Schema,
    names: HashMap<String, Schema>,
}

/// Parses a schema from its JSON text.
///
/// # Errors
/// Malformed JSON or an invalid schema.
pub fn parse(text: &str) -> Result<Parsed, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("schema is not JSON: {e}"))?;
    let mut names = HashMap::new();
    let root = parse_value(&v, "", &mut names)?;
    Ok(Parsed { root, names })
}

fn full_name(name: &str, namespace: &str) -> String {
    if name.contains('.') || namespace.is_empty() {
        name.to_owned()
    } else {
        format!("{namespace}.{name}")
    }
}

fn parse_value(v: &Value, ns: &str, names: &mut HashMap<String, Schema>) -> Result<Schema, String> {
    match v {
        Value::String(s) => parse_name(s, ns, names),
        Value::Array(items) => {
            let branches = items
                .iter()
                .map(|i| parse_value(i, ns, names))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Schema::Union(branches))
        }
        Value::Object(o) => parse_object(o, ns, names),
        other => Err(format!("unexpected schema element {other}")),
    }
}

fn parse_name(s: &str, ns: &str, names: &HashMap<String, Schema>) -> Result<Schema, String> {
    Ok(match s {
        "null" => Schema::Null,
        "boolean" => Schema::Boolean,
        "int" => Schema::Int,
        "long" => Schema::Long,
        "float" => Schema::Float,
        "double" => Schema::Double,
        "bytes" => Schema::Bytes,
        "string" => Schema::String,
        other => {
            let full = full_name(other, ns);
            if names.contains_key(&full) {
                Schema::Ref(full)
            } else if names.contains_key(other) {
                Schema::Ref(other.to_owned())
            } else {
                return Err(format!("unknown type `{other}`"));
            }
        }
    })
}

fn parse_object(
    o: &Map<String, Value>,
    ns: &str,
    names: &mut HashMap<String, Schema>,
) -> Result<Schema, String> {
    let ty = o.get("type").ok_or("a schema object needs a `type`")?;
    let base = match ty.as_str() {
        Some("record" | "error") => {
            let name = o
                .get("name")
                .and_then(Value::as_str)
                .ok_or("a record needs a `name`")?;
            let own_ns = o.get("namespace").and_then(Value::as_str).unwrap_or(ns);
            let full = full_name(name, own_ns);
            let inner_ns = full.rsplit_once('.').map_or("", |(n, _)| n).to_owned();
            // Registered first so fields can refer to the record itself.
            names.insert(
                full.clone(),
                Schema::Record {
                    name: full.clone(),
                    fields: Vec::new(),
                },
            );
            let mut fields = Vec::new();
            for f in o
                .get("fields")
                .and_then(Value::as_array)
                .ok_or("a record needs `fields`")?
            {
                let fname = f
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or("a field needs a `name`")?;
                let fty = f
                    .get("type")
                    .ok_or_else(|| format!("field `{fname}` needs a `type`"))?;
                fields.push(Field {
                    name: fname.to_owned(),
                    schema: parse_value(fty, &inner_ns, names)?,
                    default: f.get("default").cloned(),
                });
            }
            let rec = Schema::Record {
                name: full.clone(),
                fields,
            };
            names.insert(full, rec.clone());
            rec
        }
        Some("enum") => {
            let name = o
                .get("name")
                .and_then(Value::as_str)
                .ok_or("an enum needs a `name`")?;
            let full = full_name(
                name,
                o.get("namespace").and_then(Value::as_str).unwrap_or(ns),
            );
            let symbols = o
                .get("symbols")
                .and_then(Value::as_array)
                .ok_or("an enum needs `symbols`")?
                .iter()
                .map(|s| {
                    s.as_str()
                        .map(str::to_owned)
                        .ok_or("enum symbols are strings")
                })
                .collect::<Result<Vec<_>, _>>()?;
            let e = Schema::Enum {
                name: full.clone(),
                symbols,
            };
            names.insert(full, e.clone());
            e
        }
        Some("fixed") => {
            let name = o
                .get("name")
                .and_then(Value::as_str)
                .ok_or("a fixed needs a `name`")?;
            let full = full_name(
                name,
                o.get("namespace").and_then(Value::as_str).unwrap_or(ns),
            );
            let size = o
                .get("size")
                .and_then(Value::as_u64)
                .and_then(|n| usize::try_from(n).ok())
                .ok_or("a fixed needs a `size`")?;
            let f = Schema::Fixed {
                name: full.clone(),
                size,
            };
            names.insert(full, f.clone());
            f
        }
        Some("array") => Schema::Array(Box::new(parse_value(
            o.get("items").ok_or("an array needs `items`")?,
            ns,
            names,
        )?)),
        Some("map") => Schema::Map(Box::new(parse_value(
            o.get("values").ok_or("a map needs `values`")?,
            ns,
            names,
        )?)),
        _ => parse_value(ty, ns, names)?,
    };
    let Some(logical) = o.get("logicalType").and_then(Value::as_str) else {
        return Ok(base);
    };
    let kind = match (logical, &base) {
        ("date", Schema::Int) => Logical::Date,
        ("time-millis", Schema::Int) => Logical::TimeMillis,
        ("time-micros", Schema::Long) => Logical::TimeMicros,
        ("timestamp-millis", Schema::Long) => Logical::TimestampMillis,
        ("timestamp-micros", Schema::Long) => Logical::TimestampMicros,
        ("local-timestamp-millis", Schema::Long) => Logical::LocalTimestampMillis,
        ("local-timestamp-micros", Schema::Long) => Logical::LocalTimestampMicros,
        ("uuid", Schema::String) => Logical::Uuid,
        ("decimal", Schema::Bytes | Schema::Fixed { .. }) => Logical::Decimal {
            precision: o
                .get("precision")
                .and_then(Value::as_u64)
                .map_or(0, |p| u32::try_from(p).unwrap_or(0)),
            scale: o
                .get("scale")
                .and_then(Value::as_u64)
                .map_or(0, |p| u32::try_from(p).unwrap_or(0)),
        },
        // Unknown logical types fall back to the underlying type (spec).
        _ => return Ok(base),
    };
    Ok(Schema::Logical {
        kind,
        base: Box::new(base),
    })
}

// ---------------------------------------------------------------- decoding

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn byte(&mut self) -> Result<u8, String> {
        let b = *self.buf.get(self.pos).ok_or("the message ends early")?;
        self.pos += 1;
        Ok(b)
    }

    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|e| *e <= self.buf.len())
            .ok_or("the message ends early")?;
        let s = &self.buf[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    fn long(&mut self) -> Result<i64, String> {
        let mut n: u64 = 0;
        for shift in (0..64).step_by(7) {
            let b = self.byte()?;
            n |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                // Zig-zag.
                return Ok((n >> 1) as i64 ^ -((n & 1) as i64));
            }
        }
        Err("a number is too long".to_owned())
    }

    fn len(&mut self) -> Result<usize, String> {
        let n = self.long()?;
        if !(0..=MAX_LEN).contains(&n) {
            return Err(format!("bad length {n}"));
        }
        usize::try_from(n).map_err(|e| e.to_string())
    }
}

impl Parsed {
    fn named<'a>(&'a self, s: &'a Schema) -> Result<&'a Schema, String> {
        match s {
            Schema::Ref(n) => self
                .names
                .get(n)
                .ok_or_else(|| format!("unknown type `{n}`")),
            other => Ok(other),
        }
    }

    /// Decodes one value written with this schema, to JSON.
    ///
    /// # Errors
    /// The data does not match the schema, or has bytes left over.
    pub fn decode(&self, data: &[u8]) -> Result<Value, String> {
        let mut r = Reader { buf: data, pos: 0 };
        let v = self.read(&self.root, &mut r, 0)?;
        if r.pos != data.len() {
            return Err(format!("{} bytes left after the value", data.len() - r.pos));
        }
        Ok(v)
    }

    fn read(&self, s: &Schema, r: &mut Reader<'_>, depth: usize) -> Result<Value, String> {
        if depth > MAX_DEPTH {
            return Err("the value is nested too deeply".to_owned());
        }
        Ok(match self.named(s)? {
            Schema::Null => Value::Null,
            Schema::Boolean => Value::Bool(r.byte()? != 0),
            Schema::Int | Schema::Long => json!(r.long()?),
            Schema::Float => {
                let b: [u8; 4] = r.take(4)?.try_into().map_err(|_| "bad float")?;
                float(f64::from(f32::from_le_bytes(b)))
            }
            Schema::Double => {
                let b: [u8; 8] = r.take(8)?.try_into().map_err(|_| "bad double")?;
                float(f64::from_le_bytes(b))
            }
            Schema::Bytes => {
                let n = r.len()?;
                Value::String(crate::base64::encode(r.take(n)?))
            }
            Schema::String => {
                let n = r.len()?;
                Value::String(String::from_utf8_lossy(r.take(n)?).into_owned())
            }
            Schema::Record { fields, .. } => {
                let mut o = Map::new();
                for f in fields {
                    o.insert(f.name.clone(), self.read(&f.schema, r, depth + 1)?);
                }
                Value::Object(o)
            }
            Schema::Enum { symbols, .. } => {
                let i = r.long()?;
                let s = usize::try_from(i)
                    .ok()
                    .and_then(|i| symbols.get(i))
                    .ok_or_else(|| format!("enum index {i} out of range"))?;
                Value::String(s.clone())
            }
            Schema::Array(items) => {
                let mut out = Vec::new();
                loop {
                    let mut n = r.long()?;
                    if n == 0 {
                        break;
                    }
                    if n < 0 {
                        n = -n;
                        r.long()?; // block size in bytes
                    }
                    if n > MAX_LEN || out.len() as i64 + n > MAX_LEN {
                        return Err("an array is too long".to_owned());
                    }
                    for _ in 0..n {
                        out.push(self.read(items, r, depth + 1)?);
                    }
                }
                Value::Array(out)
            }
            Schema::Map(values) => {
                let mut out = Map::new();
                loop {
                    let mut n = r.long()?;
                    if n == 0 {
                        break;
                    }
                    if n < 0 {
                        n = -n;
                        r.long()?;
                    }
                    if n > MAX_LEN {
                        return Err("a map is too long".to_owned());
                    }
                    for _ in 0..n {
                        let kl = r.len()?;
                        let k = String::from_utf8_lossy(r.take(kl)?).into_owned();
                        out.insert(k, self.read(values, r, depth + 1)?);
                    }
                }
                Value::Object(out)
            }
            Schema::Union(branches) => {
                let i = r.long()?;
                let b = usize::try_from(i)
                    .ok()
                    .and_then(|i| branches.get(i))
                    .ok_or_else(|| format!("union branch {i} out of range"))?;
                self.read(b, r, depth + 1)?
            }
            Schema::Fixed { size, .. } => Value::String(crate::base64::encode(r.take(*size)?)),
            Schema::Logical { kind, base } => {
                let raw = match (kind, self.named(base)?) {
                    (Logical::Decimal { .. }, Schema::Fixed { size, .. }) => {
                        r.take(*size)?.to_vec()
                    }
                    (Logical::Decimal { .. }, _) => {
                        let n = r.len()?;
                        r.take(n)?.to_vec()
                    }
                    _ => {
                        let v = self.read(base, r, depth + 1)?;
                        return Ok(show_logical(*kind, &v));
                    }
                };
                let Logical::Decimal { scale, .. } = kind else {
                    return Err("unreachable logical type".to_owned());
                };
                Value::String(decimal_text(&raw, *scale))
            }
            Schema::Ref(n) => return Err(format!("unresolved type `{n}`")),
        })
    }
}

fn float(f: f64) -> Value {
    serde_json::Number::from_f64(f).map_or_else(|| Value::String(f.to_string()), Value::Number)
}

fn show_logical(kind: Logical, v: &Value) -> Value {
    let Some(n) = v.as_i64() else {
        return v.clone();
    };
    let text = match kind {
        Logical::Date => time::Date::from_julian_day(2_440_588 + i32::try_from(n).unwrap_or(0))
            .ok()
            .map(|d| d.to_string()),
        Logical::TimeMillis => Some(clock(n * 1_000)),
        Logical::TimeMicros => Some(clock(n)),
        Logical::TimestampMillis | Logical::LocalTimestampMillis => {
            rfc3339(i128::from(n) * 1_000_000, kind == Logical::TimestampMillis)
        }
        Logical::TimestampMicros | Logical::LocalTimestampMicros => {
            rfc3339(i128::from(n) * 1_000, kind == Logical::TimestampMicros)
        }
        Logical::Uuid | Logical::Decimal { .. } => None,
    };
    text.map_or_else(|| v.clone(), Value::String)
}

fn clock(micros: i64) -> String {
    let s = micros.div_euclid(1_000_000);
    let frac = micros.rem_euclid(1_000_000);
    let base = format!("{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60);
    if frac == 0 {
        base
    } else {
        format!("{base}.{:03}", frac / 1_000)
    }
}

fn rfc3339(nanos: i128, utc: bool) -> Option<String> {
    let t = time::OffsetDateTime::from_unix_timestamp_nanos(nanos).ok()?;
    let f = time::format_description::well_known::Rfc3339;
    let s = t.format(&f).ok()?;
    Some(if utc {
        s
    } else {
        s.trim_end_matches('Z').to_owned()
    })
}

/// Two's-complement big-endian bytes scaled down by `scale`, as text.
fn decimal_text(raw: &[u8], scale: u32) -> String {
    if raw.is_empty() {
        return "0".to_owned();
    }
    let negative = raw[0] & 0x80 != 0;
    // Magnitude as decimal digits (works for any length).
    let mut bytes: Vec<u8> = raw.to_vec();
    if negative {
        // Two's complement negate.
        for b in &mut bytes {
            *b = !*b;
        }
        for b in bytes.iter_mut().rev() {
            let (v, carry) = b.overflowing_add(1);
            *b = v;
            if !carry {
                break;
            }
        }
    }
    let mut digits: Vec<u8> = vec![0];
    for b in bytes {
        let mut carry = u32::from(b);
        for d in &mut digits {
            let v = u32::from(*d) * 256 + carry;
            *d = (v % 10) as u8;
            carry = v / 10;
        }
        while carry > 0 {
            digits.push((carry % 10) as u8);
            carry /= 10;
        }
    }
    while digits.len() > 1 && digits.last() == Some(&0) {
        digits.pop();
    }
    let scale = scale as usize;
    while digits.len() <= scale {
        digits.push(0);
    }
    let mut s: String = digits.iter().rev().map(|d| char::from(b'0' + d)).collect();
    if scale > 0 {
        s.insert(s.len() - scale, '.');
    }
    if negative && s.chars().any(|c| c.is_ascii_digit() && c != '0') {
        s.insert(0, '-');
    }
    s
}

// ---------------------------------------------------------------- encoding

fn put_long(out: &mut Vec<u8>, n: i64) {
    let mut z = ((n << 1) ^ (n >> 63)) as u64;
    loop {
        if z < 0x80 {
            out.push(z as u8);
            return;
        }
        out.push((z as u8 & 0x7f) | 0x80);
        z >>= 7;
    }
}

fn put_bytes(out: &mut Vec<u8>, b: &[u8]) {
    put_long(out, i64::try_from(b.len()).unwrap_or(i64::MAX));
    out.extend_from_slice(b);
}

impl Parsed {
    /// Encodes JSON (as `decode` writes it) with this schema.
    ///
    /// # Errors
    /// The JSON does not fit the schema; the message names the field.
    pub fn encode(&self, v: &Value) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        self.write(&self.root, v, &mut out, "", 0)?;
        Ok(out)
    }

    fn write(
        &self,
        s: &Schema,
        v: &Value,
        out: &mut Vec<u8>,
        at: &str,
        depth: usize,
    ) -> Result<(), String> {
        if depth > MAX_DEPTH {
            return Err("the value is nested too deeply".to_owned());
        }
        let here = || {
            if at.is_empty() {
                "the value".to_owned()
            } else {
                format!("`{at}`")
            }
        };
        let want = |what: &str| format!("{} should be {what}, not {v}", here());
        match self.named(s)? {
            Schema::Null => v.is_null().then_some(()).ok_or_else(|| want("null"))?,
            Schema::Boolean => {
                out.push(u8::from(v.as_bool().ok_or_else(|| want("true or false"))?))
            }
            Schema::Int => {
                let n = v
                    .as_i64()
                    .filter(|n| i32::try_from(*n).is_ok())
                    .ok_or_else(|| want("a 32-bit integer"))?;
                put_long(out, n);
            }
            Schema::Long => put_long(out, v.as_i64().ok_or_else(|| want("an integer"))?),
            Schema::Float => {
                let f = v.as_f64().ok_or_else(|| want("a number"))?;
                out.extend_from_slice(&(f as f32).to_le_bytes());
            }
            Schema::Double => {
                out.extend_from_slice(&v.as_f64().ok_or_else(|| want("a number"))?.to_le_bytes())
            }
            Schema::Bytes => {
                let b = v
                    .as_str()
                    .and_then(crate::base64::decode)
                    .ok_or_else(|| want("base64 text"))?;
                put_bytes(out, &b);
            }
            Schema::String => put_bytes(out, v.as_str().ok_or_else(|| want("text"))?.as_bytes()),
            Schema::Record { fields, .. } => {
                let o = v.as_object().ok_or_else(|| want("an object"))?;
                for f in fields {
                    let path = if at.is_empty() {
                        f.name.clone()
                    } else {
                        format!("{at}.{}", f.name)
                    };
                    let fv = match (o.get(&f.name), &f.default) {
                        (Some(x), _) => x,
                        (None, Some(d)) => d,
                        (None, None) => return Err(format!("`{path}` is missing")),
                    };
                    self.write(&f.schema, fv, out, &path, depth + 1)?;
                }
            }
            Schema::Enum { symbols, .. } => {
                let t = v.as_str().ok_or_else(|| want("a symbol"))?;
                let i = symbols
                    .iter()
                    .position(|x| x == t)
                    .ok_or_else(|| format!("{} should be one of {}", here(), symbols.join(", ")))?;
                put_long(out, i64::try_from(i).unwrap_or(0));
            }
            Schema::Array(items) => {
                let a = v.as_array().ok_or_else(|| want("an array"))?;
                if !a.is_empty() {
                    put_long(out, i64::try_from(a.len()).unwrap_or(0));
                    for (i, x) in a.iter().enumerate() {
                        self.write(items, x, out, &format!("{at}[{i}]"), depth + 1)?;
                    }
                }
                out.push(0);
            }
            Schema::Map(values) => {
                let o = v.as_object().ok_or_else(|| want("an object"))?;
                if !o.is_empty() {
                    put_long(out, i64::try_from(o.len()).unwrap_or(0));
                    for (k, x) in o {
                        put_bytes(out, k.as_bytes());
                        self.write(values, x, out, &format!("{at}.{k}"), depth + 1)?;
                    }
                }
                out.push(0);
            }
            Schema::Union(branches) => {
                let mut last = String::new();
                for (i, b) in branches.iter().enumerate() {
                    let mut tmp = Vec::new();
                    match self.write(b, v, &mut tmp, at, depth + 1) {
                        Ok(()) => {
                            put_long(out, i64::try_from(i).unwrap_or(0));
                            out.extend(tmp);
                            return Ok(());
                        }
                        Err(e) => last = e,
                    }
                }
                return Err(format!("{} fits no branch of its union ({last})", here()));
            }
            Schema::Fixed { size, .. } => {
                let b = v
                    .as_str()
                    .and_then(crate::base64::decode)
                    .filter(|b| b.len() == *size)
                    .ok_or_else(|| want(&format!("base64 of {size} bytes")))?;
                out.extend(b);
            }
            Schema::Logical { kind, base } => self.write_logical(*kind, base, v, out, at, depth)?,
            Schema::Ref(n) => return Err(format!("unresolved type `{n}`")),
        }
        Ok(())
    }

    fn write_logical(
        &self,
        kind: Logical,
        base: &Schema,
        v: &Value,
        out: &mut Vec<u8>,
        at: &str,
        depth: usize,
    ) -> Result<(), String> {
        let text = v.as_str();
        let n: Option<i64> = match (kind, text) {
            (_, None) => None,
            (Logical::Date, Some(t)) => {
                parse_date(t).map(|d| i64::from(d.to_julian_day() - 2_440_588))
            }
            (Logical::TimestampMillis | Logical::LocalTimestampMillis, Some(t)) => {
                parse_time(t).map(|ns| (ns / 1_000_000) as i64)
            }
            (Logical::TimestampMicros | Logical::LocalTimestampMicros, Some(t)) => {
                parse_time(t).map(|ns| (ns / 1_000) as i64)
            }
            (Logical::TimeMillis, Some(t)) => parse_clock(t).map(|us| us / 1_000),
            (Logical::TimeMicros, Some(t)) => parse_clock(t),
            (Logical::Decimal { scale, .. }, Some(t)) => {
                let raw = decimal_bytes(t, scale).ok_or_else(|| {
                    format!("`{at}` should be a decimal with at most {scale} places")
                })?;
                return match self.named(base)? {
                    Schema::Fixed { size, .. } => {
                        if raw.len() > *size {
                            return Err(format!("`{at}` is too large for {size} bytes"));
                        }
                        let pad = if raw.first().is_some_and(|b| b & 0x80 != 0) {
                            0xff
                        } else {
                            0
                        };
                        out.extend(std::iter::repeat_n(pad, size - raw.len()));
                        out.extend(raw);
                        Ok(())
                    }
                    _ => {
                        put_bytes(out, &raw);
                        Ok(())
                    }
                };
            }
            (Logical::Uuid, Some(_)) => None,
        };
        match n {
            Some(n) => self.write(base, &json!(n), out, at, depth + 1),
            None => self.write(base, v, out, at, depth + 1),
        }
    }
}

fn parse_date(t: &str) -> Option<time::Date> {
    let mut it = t.splitn(3, '-');
    let y: i32 = it.next()?.parse().ok()?;
    let m: u8 = it.next()?.parse().ok()?;
    let d: u8 = it.next()?.parse().ok()?;
    time::Date::from_calendar_date(y, time::Month::try_from(m).ok()?, d).ok()
}

fn parse_time(t: &str) -> Option<i128> {
    let f = time::format_description::well_known::Rfc3339;
    if let Ok(d) = time::OffsetDateTime::parse(t, &f) {
        return Some(d.unix_timestamp_nanos());
    }
    // A local timestamp has no offset.
    time::OffsetDateTime::parse(&format!("{t}Z"), &f)
        .ok()
        .map(time::OffsetDateTime::unix_timestamp_nanos)
}

fn parse_clock(t: &str) -> Option<i64> {
    let (hms, frac) = t.split_once('.').unwrap_or((t, "0"));
    let parts: Vec<i64> = hms
        .split(':')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    let [h, m, s] = parts.as_slice() else {
        return None;
    };
    let frac: String = frac.chars().chain(std::iter::repeat('0')).take(6).collect();
    Some(((h * 60 + m) * 60 + s) * 1_000_000 + frac.parse::<i64>().ok()?)
}

/// Decimal text to minimal two's-complement big-endian bytes.
fn decimal_bytes(t: &str, scale: u32) -> Option<Vec<u8>> {
    let (neg, digits) = t.strip_prefix('-').map_or((false, t), |d| (true, d));
    let (int, frac) = digits.split_once('.').unwrap_or((digits, ""));
    if frac.len() > scale as usize
        || !int.chars().chain(frac.chars()).all(|c| c.is_ascii_digit())
        || (int.is_empty() && frac.is_empty())
    {
        return None;
    }
    let all: String = int
        .chars()
        .chain(frac.chars())
        .chain(std::iter::repeat_n('0', scale as usize - frac.len()))
        .collect();
    // Decimal string to big-endian magnitude bytes.
    let mut mag: Vec<u8> = vec![0];
    for c in all.chars() {
        let mut carry = u32::from(c as u8 - b'0');
        for b in mag.iter_mut().rev() {
            let v = u32::from(*b) * 10 + carry;
            *b = (v & 0xff) as u8;
            carry = v >> 8;
        }
        while carry > 0 {
            mag.insert(0, (carry & 0xff) as u8);
            carry >>= 8;
        }
    }
    while mag.len() > 1 && mag[0] == 0 && mag[1] & 0x80 == 0 {
        mag.remove(0);
    }
    if mag[0] & 0x80 != 0 {
        mag.insert(0, 0);
    }
    if neg && mag.iter().any(|b| *b != 0) {
        for b in &mut mag {
            *b = !*b;
        }
        for b in mag.iter_mut().rev() {
            let (v, carry) = b.overflowing_add(1);
            *b = v;
            if !carry {
                break;
            }
        }
        while mag.len() > 1 && mag[0] == 0xff && mag[1] & 0x80 != 0 {
            mag.remove(0);
        }
    }
    Some(mag)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;

    const PAYMENT: &str = r#"{
        "type": "record", "name": "Payment", "namespace": "com.acme.pay",
        "fields": [
            {"name": "id", "type": {"type": "string", "logicalType": "uuid"}},
            {"name": "amount", "type": {"type": "bytes", "logicalType": "decimal", "precision": 10, "scale": 2}},
            {"name": "currency", "type": {"type": "enum", "name": "Currency", "symbols": ["EUR", "USD", "INR"]}},
            {"name": "at", "type": {"type": "long", "logicalType": "timestamp-millis"}},
            {"name": "day", "type": {"type": "int", "logicalType": "date"}},
            {"name": "note", "type": ["null", "string"], "default": null},
            {"name": "tags", "type": {"type": "array", "items": "string"}},
            {"name": "attrs", "type": {"type": "map", "values": "long"}},
            {"name": "ratio", "type": "double"},
            {"name": "ok", "type": "boolean"},
            {"name": "refund", "type": ["null", "Payment"], "default": null},
            {"name": "hash", "type": {"type": "fixed", "name": "Hash", "size": 4}},
            {"name": "cur2", "type": "Currency"}
        ]
    }"#;

    #[test]
    fn round_trips_a_rich_record() {
        let s = parse(PAYMENT).unwrap();
        let v = json!({
            "id": "6f1c2b9e-1d2a-4f4e-9b6c-0a1b2c3d4e5f",
            "amount": "-1234.50",
            "currency": "INR",
            "at": "2026-12-16T11:53:04.123Z",
            "day": "2026-12-16",
            "note": "first",
            "tags": ["a", "b"],
            "attrs": {"x": 1, "y": -2},
            "ratio": 0.25,
            "ok": true,
            "refund": {
                "id": "00000000-0000-0000-0000-000000000000", "amount": "0.01", "currency": "EUR",
                "at": "1970-01-01T00:00:00Z", "day": "1970-01-01", "tags": [], "attrs": {},
                "ratio": 1.0, "ok": false, "hash": "AAAAAA==", "cur2": "USD"
            },
            "hash": "3q2+7w==",
            "cur2": "EUR"
        });
        let bytes = s.encode(&v).unwrap();
        let back = s.decode(&bytes).unwrap();
        assert_eq!(back["amount"], "-1234.50");
        assert_eq!(back["at"], "2026-12-16T11:53:04.123Z");
        assert_eq!(back["day"], "2026-12-16");
        assert_eq!(
            back["refund"]["note"],
            Value::Null,
            "defaults fill missing fields"
        );
        assert_eq!(back["refund"]["amount"], "0.01");
        assert_eq!(back["refund"]["at"], "1970-01-01T00:00:00Z");
        assert_eq!(back["attrs"]["y"], -2);
        assert_eq!(back["hash"], "3q2+7w==");
        let mut expect = v.clone();
        expect["refund"]["note"] = Value::Null;
        expect["refund"]["refund"] = Value::Null;
        assert_eq!(back, expect);
        // Decoding is exactly the inverse of encoding.
        assert_eq!(s.encode(&back).unwrap(), bytes);
    }

    #[test]
    fn known_bytes_from_the_spec() {
        // {"a": 27, "b": "foo"} as in the Avro specification.
        let s = parse(r#"{"type":"record","name":"test","fields":[{"name":"a","type":"long"},{"name":"b","type":"string"}]}"#).unwrap();
        let bytes = [0x36, 0x06, 0x66, 0x6f, 0x6f];
        assert_eq!(s.decode(&bytes).unwrap(), json!({"a": 27, "b": "foo"}));
        assert_eq!(s.encode(&json!({"a": 27, "b": "foo"})).unwrap(), bytes);
        // Negative block counts carry a byte size.
        let arr = parse(r#"{"type":"array","items":"int"}"#).unwrap();
        assert_eq!(
            arr.decode(&[0x03, 0x04, 0x02, 0x04, 0x00]).unwrap(),
            json!([1, 2])
        );
    }

    #[test]
    fn errors_are_specific() {
        let s = parse(PAYMENT).unwrap();
        let e = s.encode(&json!({"id": "x"})).unwrap_err();
        assert!(e.contains("`amount` is missing"), "{e}");
        let e = s
            .encode(&json!({"id": "x", "amount": "1.234", "currency": "EUR"}))
            .unwrap_err();
        assert!(e.contains("at most 2 places"), "{e}");
        assert!(
            parse(r#"{"type":"record","name":"R","fields":[{"name":"x","type":"Nope"}]}"#)
                .unwrap_err()
                .contains("Nope")
        );
        let small = parse(r#""string""#).unwrap();
        assert!(
            small
                .decode(&[0x10, b'a'])
                .unwrap_err()
                .contains("ends early")
        );
        assert!(small.decode(&[0x02, b'a', 0]).unwrap_err().contains("left"));
        // Hostile lengths are refused, not allocated.
        assert!(small.decode(&[0xff, 0xff, 0xff, 0xff, 0x0f]).is_err());
    }

    #[test]
    fn decimals_both_ways() {
        for (t, scale) in [
            ("0", 0),
            ("1", 0),
            ("-1", 0),
            ("127", 0),
            ("128", 0),
            ("-128", 0),
            ("-129", 0),
            ("12345678901234567890.12", 2),
            ("-0.05", 2),
        ] {
            let b = decimal_bytes(t, scale).unwrap();
            assert_eq!(decimal_text(&b, scale), t, "{t} -> {b:?}");
        }
        assert_eq!(decimal_bytes("128", 0).unwrap(), vec![0x00, 0x80]);
        assert_eq!(decimal_bytes("-128", 0).unwrap(), vec![0x80]);
        assert!(decimal_bytes("1.2.3", 2).is_none());
    }
}
