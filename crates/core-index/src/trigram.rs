//! Content-addressed trigram index.
//!
//! Every distinct file content (by blob id) is one document, shared by all
//! worktrees of a repository that contain it. For each byte trigram
//! (ASCII case-folded, not spanning a line break) the index keeps the
//! sorted list of documents containing it, delta- and varint-encoded.
//! Documents are only appended; dropped documents become tombstones that
//! [`ContentIndex::compact`] removes by renumbering.

use std::collections::HashMap;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

use crate::IndexError;
use crate::oid::Oid;
use crate::plan::Plan;

pub(crate) type DocId = u32;

#[derive(Debug, Clone)]
pub(crate) struct DocMeta {
    pub(crate) oid: Oid,
    pub(crate) refs: u32,
    pub(crate) alive: bool,
    /// Trigrams were extracted (false for binary or oversized content).
    pub(crate) text: bool,
}

#[derive(Debug, Default, Clone)]
struct Posting {
    last: u32,
    data: Vec<u8>,
}

impl Posting {
    fn push(&mut self, doc: DocId) {
        let mut delta = doc - self.last;
        self.last = doc;
        loop {
            let byte = (delta & 0x7f) as u8;
            delta >>= 7;
            if delta == 0 {
                self.data.push(byte);
                break;
            }
            self.data.push(byte | 0x80);
        }
    }

    fn decode(&self) -> Vec<DocId> {
        let mut out = Vec::with_capacity(self.data.len());
        let (mut cur, mut acc, mut shift) = (0u32, 0u32, 0u32);
        for &b in &self.data {
            acc |= u32::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                cur += acc;
                out.push(cur);
                acc = 0;
                shift = 0;
            } else {
                shift += 7;
            }
        }
        out
    }
}

/// Extracts the sorted, distinct trigrams of `content`.
pub(crate) fn trigrams(content: &[u8]) -> Vec<u32> {
    let mut out = Vec::with_capacity(content.len());
    let fold = |b: u8| u32::from(b.to_ascii_lowercase());
    for w in content.windows(3) {
        if w.iter().any(|b| *b == b'\n' || *b == b'\r') {
            continue;
        }
        out.push((fold(w[0]) << 16) | (fold(w[1]) << 8) | fold(w[2]));
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The trigram index of one repository pool.
#[derive(Debug, Default)]
pub(crate) struct ContentIndex {
    pub(crate) docs: Vec<DocMeta>,
    by_oid: HashMap<Oid, DocId>,
    postings: HashMap<u32, Posting>,
    dead: usize,
    pub(crate) dirty: bool,
}

const MAGIC: &[u8; 8] = b"IDXTRI01";

impl ContentIndex {
    pub(crate) fn lookup(&self, oid: &Oid) -> Option<DocId> {
        self.by_oid.get(oid).copied()
    }

    pub(crate) fn doc(&self, id: DocId) -> Option<&DocMeta> {
        self.docs.get(id as usize)
    }

    pub(crate) fn len_alive(&self) -> usize {
        self.docs.len() - self.dead
    }

    pub(crate) fn trigram_count(&self) -> usize {
        self.postings.len()
    }

    pub(crate) fn posting_bytes(&self) -> usize {
        self.postings.values().map(|p| p.data.len()).sum()
    }

    /// Adds a document; `trigrams` is `None` for content that is not text.
    pub(crate) fn add(&mut self, oid: Oid, trigrams: Option<&[u32]>) -> DocId {
        if let Some(id) = self.lookup(&oid) {
            return id;
        }
        let id = DocId::try_from(self.docs.len()).unwrap_or(DocId::MAX);
        if let Some(tris) = trigrams {
            for t in tris {
                self.postings.entry(*t).or_default().push(id);
            }
        }
        self.docs.push(DocMeta {
            oid,
            refs: 0,
            alive: true,
            text: trigrams.is_some(),
        });
        self.by_oid.insert(oid, id);
        self.dirty = true;
        id
    }

    pub(crate) fn retain(&mut self, oid: &Oid) {
        if let Some(id) = self.lookup(oid)
            && let Some(d) = self.docs.get_mut(id as usize)
        {
            d.refs += 1;
        }
    }

    /// Drops one reference; returns the blob id when the document died.
    pub(crate) fn release(&mut self, oid: &Oid) -> Option<Oid> {
        let id = self.lookup(oid)?;
        let d = self.docs.get_mut(id as usize)?;
        d.refs = d.refs.saturating_sub(1);
        if d.refs == 0 && d.alive {
            d.alive = false;
            self.dead += 1;
            self.by_oid.remove(oid);
            self.dirty = true;
            return Some(*oid);
        }
        None
    }

    /// Kills documents nobody references (after all worktrees are loaded);
    /// returns their ids.
    pub(crate) fn sweep(&mut self) -> Vec<Oid> {
        let mut gone = Vec::new();
        for d in &mut self.docs {
            if d.alive && d.refs == 0 {
                d.alive = false;
                self.dead += 1;
                gone.push(d.oid);
            }
        }
        for oid in &gone {
            self.by_oid.remove(oid);
        }
        if !gone.is_empty() {
            self.dirty = true;
        }
        gone
    }

    /// Documents that may match `plan`; `None` means every text document.
    pub(crate) fn eval(&self, plan: &Plan) -> Option<Vec<DocId>> {
        match plan {
            Plan::All => None,
            Plan::Tri(t) => Some(
                self.postings
                    .get(t)
                    .map(Posting::decode)
                    .unwrap_or_default(),
            ),
            Plan::And(parts) => {
                let mut lists: Vec<Vec<DocId>> =
                    parts.iter().filter_map(|p| self.eval(p)).collect();
                if lists.is_empty() {
                    return None;
                }
                lists.sort_by_key(Vec::len);
                let mut acc = lists.swap_remove(0);
                for l in lists {
                    if acc.is_empty() {
                        break;
                    }
                    acc = intersect(&acc, &l);
                }
                Some(acc)
            }
            Plan::Or(parts) => {
                let mut acc: Vec<DocId> = Vec::new();
                for p in parts {
                    let l = self.eval(p)?;
                    acc = union(&acc, &l);
                }
                Some(acc)
            }
        }
    }

    /// Renumbers documents to drop tombstones when they pass a quarter of
    /// the index. Returns whether it compacted.
    pub(crate) fn compact_if_needed(&mut self) -> bool {
        if self.dead < 256 || self.dead * 4 < self.docs.len() {
            return false;
        }
        self.compact();
        true
    }

    pub(crate) fn compact(&mut self) {
        let mut remap: Vec<Option<DocId>> = Vec::with_capacity(self.docs.len());
        let mut docs = Vec::with_capacity(self.len_alive());
        for d in self.docs.drain(..) {
            if d.alive {
                remap.push(DocId::try_from(docs.len()).ok());
                docs.push(d);
            } else {
                remap.push(None);
            }
        }
        let mut postings = HashMap::with_capacity(self.postings.len());
        for (t, p) in self.postings.drain() {
            let mut np = Posting::default();
            for id in p.decode() {
                if let Some(Some(n)) = remap.get(id as usize) {
                    np.push(*n);
                }
            }
            if !np.data.is_empty() {
                postings.insert(t, np);
            }
        }
        self.by_oid = docs
            .iter()
            .enumerate()
            .filter_map(|(i, d)| DocId::try_from(i).ok().map(|i| (d.oid, i)))
            .collect();
        self.docs = docs;
        self.postings = postings;
        self.dead = 0;
        self.dirty = true;
    }

    /// Writes the index atomically.
    pub(crate) fn save(&mut self, path: &Path) -> Result<(), IndexError> {
        let io = |e| IndexError::io(path, e);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        let tmp = path.with_extension("tmp");
        {
            let f = std::fs::File::create(&tmp).map_err(io)?;
            let mut w = BufWriter::new(f);
            w.write_all(MAGIC).map_err(io)?;
            let alive: Vec<&DocMeta> = self.docs.iter().collect();
            w.write_all(&u32_le(alive.len())).map_err(io)?;
            for d in &alive {
                w.write_all(&d.oid.0).map_err(io)?;
                w.write_all(&[u8::from(d.alive) | (u8::from(d.text) << 1)])
                    .map_err(io)?;
            }
            let mut keys: Vec<&u32> = self.postings.keys().collect();
            keys.sort_unstable();
            w.write_all(&u32_le(keys.len())).map_err(io)?;
            for k in keys {
                if let Some(p) = self.postings.get(k) {
                    w.write_all(&k.to_le_bytes()).map_err(io)?;
                    w.write_all(&p.last.to_le_bytes()).map_err(io)?;
                    w.write_all(&u32_le(p.data.len())).map_err(io)?;
                    w.write_all(&p.data).map_err(io)?;
                }
            }
            w.flush().map_err(io)?;
        }
        std::fs::rename(&tmp, path).map_err(io)?;
        self.dirty = false;
        Ok(())
    }

    /// Loads an index; a missing, corrupt or old file gives an empty one
    /// (it is a cache).
    pub(crate) fn load(path: &Path) -> Self {
        match Self::try_load(path) {
            Ok(Some(idx)) => idx,
            Ok(None) => Self::default(),
            Err(e) => {
                tracing::warn!(path = %path.display(), error = %e, "trigram index unreadable; rebuilding");
                Self::default()
            }
        }
    }

    fn try_load(path: &Path) -> std::io::Result<Option<Self>> {
        let f = match std::fs::File::open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let mut r = BufReader::new(f);
        let mut magic = [0u8; 8];
        r.read_exact(&mut magic)?;
        if &magic != MAGIC {
            return Ok(None);
        }
        let mut idx = Self::default();
        let n = read_u32(&mut r)?;
        for i in 0..n {
            let mut oid = [0u8; 20];
            r.read_exact(&mut oid)?;
            let mut flags = [0u8; 1];
            r.read_exact(&mut flags)?;
            let alive = flags[0] & 1 == 1;
            let oid = Oid(oid);
            idx.docs.push(DocMeta {
                oid,
                refs: 0,
                alive,
                text: flags[0] & 2 == 2,
            });
            if alive {
                idx.by_oid.insert(oid, i);
            } else {
                idx.dead += 1;
            }
        }
        let n = read_u32(&mut r)?;
        for _ in 0..n {
            let t = read_u32(&mut r)?;
            let last = read_u32(&mut r)?;
            let len = read_u32(&mut r)? as usize;
            let mut data = vec![0u8; len];
            r.read_exact(&mut data)?;
            idx.postings.insert(t, Posting { last, data });
        }
        Ok(Some(idx))
    }
}

fn u32_le(n: usize) -> [u8; 4] {
    u32::try_from(n).unwrap_or(u32::MAX).to_le_bytes()
}

fn read_u32(r: &mut impl Read) -> std::io::Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn intersect(a: &[DocId], b: &[DocId]) -> Vec<DocId> {
    let (mut i, mut j, mut out) = (0, 0, Vec::with_capacity(a.len().min(b.len())));
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                out.push(a[i]);
                i += 1;
                j += 1;
            }
        }
    }
    out
}

fn union(a: &[DocId], b: &[DocId]) -> Vec<DocId> {
    let mut out = Vec::with_capacity(a.len() + b.len());
    out.extend_from_slice(a);
    out.extend_from_slice(b);
    out.sort_unstable();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oid(n: u8) -> Oid {
        Oid([n; 20])
    }

    #[test]
    fn add_query_compact_persist() {
        let mut idx = ContentIndex::default();
        let docs: Vec<(Oid, &[u8])> = vec![
            (oid(1), b"PaymentRouter route"),
            (oid(2), b"payment gateway"),
            (oid(3), b"nothing here"),
        ];
        for (o, c) in &docs {
            idx.add(*o, Some(&trigrams(c)));
            idx.retain(o);
        }
        let pay = Plan::And(vec![
            Plan::Tri(u32::from_be_bytes([0, b'p', b'a', b'y'])),
            Plan::Tri(u32::from_be_bytes([0, b'm', b'e', b'n'])),
        ]);
        assert_eq!(idx.eval(&pay), Some(vec![0, 1]));
        assert_eq!(idx.eval(&Plan::All), None);
        let or = Plan::Or(vec![
            Plan::Tri(u32::from_be_bytes([0, b'h', b'e', b'r'])),
            pay.clone(),
        ]);
        assert_eq!(idx.eval(&or), Some(vec![0, 1, 2]));

        assert_eq!(idx.release(&oid(1)), Some(oid(1)));
        idx.compact();
        assert_eq!(idx.eval(&pay), Some(vec![0]));
        assert_eq!(idx.lookup(&oid(2)), Some(0));

        let dir = tempfile::tempdir().unwrap_or_else(|e| unreachable!("{e}"));
        let path = dir.path().join("t.bin");
        assert!(idx.save(&path).is_ok());
        let back = ContentIndex::load(&path);
        assert_eq!(back.eval(&pay), Some(vec![0]));
        assert_eq!(back.lookup(&oid(3)), Some(1));
        // Varint deltas over 127.
        let mut big = ContentIndex::default();
        for i in 0..300u32 {
            let mut o = [0u8; 20];
            o[..4].copy_from_slice(&i.to_le_bytes());
            let tris: &[u32] = if i % 150 == 0 { &[7] } else { &[] };
            big.add(Oid(o), Some(tris));
        }
        assert_eq!(big.eval(&Plan::Tri(7)), Some(vec![0, 150]));
    }
}
