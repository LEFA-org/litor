//! What the builder decided about connections, as against what the engine
//! worked out.
//!
//! The connection engine reads joins off the geometry and offers candidates
//! it is not sure of. The builder answers some of those: *no, these two do not
//! go together* (a rejected candidate), or *yes, and keep it* (a locked
//! connection). Those answers are the builder's, saved with the project, and
//! the engine honours them: a rejected pair is never offered again.
//!
//! Keyed by the two parts' stable instance ids, smaller first. Connectors have
//! no stable identity of their own — they are recomputed from the part every
//! time — so a decision is about a pair of parts, not a pair of studs.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use litor_model::PartInstanceId;

/// Two parts, smaller id first.
pub type Pair = (PartInstanceId, PartInstanceId);

/// Put a pair in that order.
pub fn pair(a: PartInstanceId, b: PartInstanceId) -> Pair {
    if a <= b { (a, b) } else { (b, a) }
}

/// The builder's answers about connections.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Decisions {
    /// Candidate pairs the builder said no to, with when: Unix seconds.
    pub rejected: BTreeMap<Pair, u64>,
    /// Confirmed connections the builder locked.
    pub locked: BTreeSet<Pair>,
}

impl Decisions {
    pub fn is_empty(&self) -> bool {
        self.rejected.is_empty() && self.locked.is_empty()
    }

    /// No: stop suggesting these two go together. `at` is Unix seconds.
    pub fn reject(&mut self, a: PartInstanceId, b: PartInstanceId, at: u64) {
        if a != b {
            self.rejected.insert(pair(a, b), at);
        }
    }

    /// Take a rejection back. Whether there was one.
    pub fn restore(&mut self, a: PartInstanceId, b: PartInstanceId) -> bool {
        self.rejected.remove(&pair(a, b)).is_some()
    }

    pub fn is_rejected(&self, a: PartInstanceId, b: PartInstanceId) -> bool {
        self.rejected.contains_key(&pair(a, b))
    }

    /// When the pair was rejected, Unix seconds.
    pub fn rejected_at(&self, a: PartInstanceId, b: PartInstanceId) -> Option<u64> {
        self.rejected.get(&pair(a, b)).copied()
    }

    /// Lock or unlock a connection.
    pub fn set_locked(&mut self, a: PartInstanceId, b: PartInstanceId, locked: bool) {
        if locked && a != b {
            self.locked.insert(pair(a, b));
        } else {
            self.locked.remove(&pair(a, b));
        }
    }

    pub fn is_locked(&self, a: PartInstanceId, b: PartInstanceId) -> bool {
        self.locked.contains(&pair(a, b))
    }

    /// Every rejection that names `id`, with the other part and when.
    pub fn rejected_with(&self, id: PartInstanceId) -> impl Iterator<Item = (PartInstanceId, u64)> + '_ {
        self.rejected.iter().filter_map(move |(&(a, b), &at)| {
            if a == id {
                Some((b, at))
            } else if b == id {
                Some((a, at))
            } else {
                None
            }
        })
    }

    /// Drop decisions about parts that are gone.
    pub fn retain_parts(&mut self, present: &HashSet<PartInstanceId>) {
        let keep = |(a, b): &Pair| present.contains(a) && present.contains(b);
        self.rejected.retain(|k, _| keep(k));
        self.locked.retain(keep);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pair_is_the_same_pair_either_way_round() {
        let mut d = Decisions::default();
        d.reject(PartInstanceId(9), PartInstanceId(2), 100);
        assert!(d.is_rejected(PartInstanceId(2), PartInstanceId(9)));
        assert_eq!(d.rejected_at(PartInstanceId(9), PartInstanceId(2)), Some(100));
        assert_eq!(d.rejected_with(PartInstanceId(9)).collect::<Vec<_>>(), vec![(PartInstanceId(2), 100)]);
        assert!(d.restore(PartInstanceId(2), PartInstanceId(9)));
        assert!(d.is_empty());

        d.set_locked(PartInstanceId(4), PartInstanceId(1), true);
        assert!(d.is_locked(PartInstanceId(1), PartInstanceId(4)));
        d.set_locked(PartInstanceId(1), PartInstanceId(4), false);
        assert!(d.is_empty());
    }

    #[test]
    fn a_part_is_never_paired_with_itself() {
        let mut d = Decisions::default();
        d.reject(PartInstanceId(3), PartInstanceId(3), 1);
        d.set_locked(PartInstanceId(3), PartInstanceId(3), true);
        assert!(d.is_empty());
    }
}
