//! Disjoint sets — what is joined to what.
//!
//! Two copies of this already lived inside `rig.rs` as free functions over a
//! `&mut [usize]`; connectivity wants a third. One place, before it becomes a
//! family.

/// Union–find over `0..n`, with path compression.
#[derive(Debug, Clone)]
pub struct Sets {
    parent: Vec<usize>,
}

impl Sets {
    pub fn new(n: usize) -> Self {
        Self { parent: (0..n).collect() }
    }

    pub fn len(&self) -> usize {
        self.parent.len()
    }

    pub fn is_empty(&self) -> bool {
        self.parent.is_empty()
    }

    pub fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }

    /// Join two sets. The **lower** index wins, always — so the same input
    /// gives the same roots on every run, which is what keeps anything built
    /// on top of this deterministic.
    pub fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            self.parent[ra.max(rb)] = ra.min(rb);
        }
    }

    /// The members of each set, largest first, and within a set in order.
    ///
    /// Ties go to the set with the smaller first member, so two runs list the
    /// groups the same way.
    pub fn groups(&mut self) -> Vec<Vec<usize>> {
        let mut by_root: std::collections::HashMap<usize, Vec<usize>> =
            std::collections::HashMap::new();
        for i in 0..self.parent.len() {
            let root = self.find(i);
            by_root.entry(root).or_default().push(i);
        }
        let mut out: Vec<Vec<usize>> = by_root.into_values().collect();
        out.sort_by_key(|g| (std::cmp::Reverse(g.len()), g[0]));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_starts_apart() {
        let mut s = Sets::new(4);
        assert_eq!(s.groups().len(), 4);
    }

    #[test]
    fn joining_makes_one_group_of_the_joined() {
        let mut s = Sets::new(5);
        s.union(0, 1);
        s.union(1, 2);
        let groups = s.groups();
        assert_eq!(groups[0], vec![0, 1, 2], "largest first, in order");
        assert_eq!(groups.len(), 3);
    }

    #[test]
    fn the_answer_does_not_depend_on_the_order_things_were_joined() {
        let mut a = Sets::new(6);
        for (x, y) in [(0, 1), (2, 3), (1, 2), (4, 5)] {
            a.union(x, y);
        }
        let mut b = Sets::new(6);
        for (x, y) in [(4, 5), (1, 2), (2, 3), (0, 1)] {
            b.union(x, y);
        }
        assert_eq!(a.groups(), b.groups());
    }
}
