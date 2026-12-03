//! The id map: an org-bound target's opaque id, a pure fold over the registry's chain (CONNECTOR.md §6b; D m/66083).
//!
//! The first `Mapped` record for a `(host, key)` wins, so two holders racing across a failover agree without a lock.
//! A later record for the same key, or one reusing an id, is a duplicate: folded away and counted, never a second id.
//! A moved vendor key keeps its id. An unanswered append is settled by value against the fold (rule 5).

use std::collections::BTreeMap;

/// One record on the chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Record {
    Mapped {
        id: String,
        host: String,
        key: String,
        binding: String,
    },
    /// The vendor key moved (a renamed repo, a moved issue): the id stays.
    Moved {
        id: String,
        key: String,
    },
}

/// What a read found for an append whose answer never came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Settled {
    /// Our id is the key's: it landed.
    Ours,
    /// The key has no id: append again with the same id.
    Absent,
    /// Another holder minted first: adopt its id.
    Theirs { id: String },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IdMap {
    by_key: BTreeMap<(String, String), String>,
    by_id: BTreeMap<String, (String, String)>,
    duplicates: u64,
}

impl IdMap {
    /// The map the chain's records give, in order.
    pub fn fold<'a>(records: impl IntoIterator<Item = &'a Record>) -> IdMap {
        let mut map = IdMap::default();
        for record in records {
            map.apply(record);
        }
        map
    }

    /// One record, folded.
    pub fn apply(&mut self, record: &Record) {
        match record {
            Record::Mapped { id, host, key, .. } => {
                let at = (host.clone(), key.clone());
                if self.by_key.contains_key(&at) || self.by_id.contains_key(id) {
                    self.duplicates += 1;
                } else {
                    self.by_key.insert(at.clone(), id.clone());
                    self.by_id.insert(id.clone(), at);
                }
            }
            Record::Moved { id, key } => {
                let Some((host, old)) = self.by_id.get(id).cloned() else {
                    self.duplicates += 1;
                    return;
                };
                let to = (host.clone(), key.clone());
                if self.by_key.contains_key(&to) {
                    self.duplicates += 1;
                    return;
                }
                self.by_key.remove(&(host, old));
                self.by_key.insert(to.clone(), id.clone());
                self.by_id.insert(id.clone(), to);
            }
        }
    }

    pub fn id_of(&self, host: &str, key: &str) -> Option<&str> {
        self.by_key.get(&(host.to_owned(), key.to_owned())).map(String::as_str)
    }

    pub fn key_of(&self, id: &str) -> Option<(&str, &str)> {
        self.by_id.get(id).map(|(h, k)| (h.as_str(), k.as_str()))
    }

    /// Records folded away as duplicates: said in Health, never an error.
    pub fn duplicates(&self) -> u64 {
        self.duplicates
    }

    /// An unanswered `Mapped { id: ours, .. }` for `(host, key)`, settled by value against this fold.
    pub fn settle(&self, host: &str, key: &str, ours: &str) -> Settled {
        match self.id_of(host, key) {
            Some(id) if id == ours => Settled::Ours,
            Some(id) => Settled::Theirs { id: id.to_owned() },
            None => Settled::Absent,
        }
    }

    /// The invariant: the two indexes are one map, read both ways.
    pub fn check(&self) -> Result<(), String> {
        if self.by_key.len() != self.by_id.len() {
            return Err(format!("{} keys but {} ids", self.by_key.len(), self.by_id.len()));
        }
        for (at, id) in &self.by_key {
            if self.by_id.get(id) != Some(at) {
                return Err(format!("{id} isn't read back as {at:?}"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "idmap_tests.rs"]
mod tests;
