//! How much of a model, or of the library, has connectors to read.
//!
//! The connection graph is only as good as the connectors under it, and a
//! part with none is a part every join to is guessed. This counts, for the
//! parts of a model or any set of them: how many carry each kind, which
//! carry nothing at all, and which say in their name that they articulate —
//! a clip, a ball, a hinge — without the matching connector being read.
//! The last list is where the next missing rule is.

use std::collections::BTreeMap;

use litor_ldraw::ConnectorKind;
use litor_model::{Model, PartId};
use litor_parts::Catalog;
use litor_parts::joints::Port;

/// The kinds a joint family's name promises. Pins come from connectors in
/// the first place.
pub fn kinds_of(port: Port) -> &'static [ConnectorKind] {
    match port {
        Port::Ball => &[ConnectorKind::Ball],
        Port::Socket => &[ConnectorKind::Socket],
        Port::Clip => &[ConnectorKind::Clip],
        Port::Bar => &[ConnectorKind::Bar],
        Port::Click | Port::Hinge => &[ConnectorKind::HingeFinger, ConnectorKind::HingeFork],
        Port::Pin => &[ConnectorKind::Pin, ConnectorKind::PinHole],
        Port::Turntable => &[ConnectorKind::TurntableTop, ConnectorKind::TurntableBase],
    }
}

/// One kind's share.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KindCount {
    pub kind: ConnectorKind,
    /// Different parts that carry at least one.
    pub parts: usize,
    /// Of those, how many are in the model, counting repeats.
    pub instances: usize,
}

/// A part, and how many of it the model has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Used {
    pub part: PartId,
    pub count: usize,
    /// For [`Coverage::unread_joints`]: what its name says it is.
    pub port: Option<Port>,
    /// Its number and description, as the catalog has them.
    pub designation: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Coverage {
    /// Different parts looked at.
    pub parts: usize,
    /// All of them, counting repeats.
    pub instances: usize,
    /// Every kind, in [`ConnectorKind::ALL`]'s order, carried or not.
    pub by_kind: Vec<KindCount>,
    /// Parts with no connector at all, most used first.
    pub without: Vec<Used>,
    /// Parts whose name says they are a joint half — a clip, a ball, a
    /// hinge — and that carry none of the connectors that joint is read as.
    /// Most used first. A turntable is always here: nothing reads one.
    pub unread_joints: Vec<Used>,
}

impl Coverage {
    /// Parts with at least one connector, counting repeats.
    pub fn with_any(&self) -> usize {
        self.instances - self.without.iter().map(|u| u.count).sum::<usize>()
    }

    pub fn kind(&self, kind: ConnectorKind) -> KindCount {
        self.by_kind.iter().copied().find(|k| k.kind == kind).unwrap_or(KindCount { kind, parts: 0, instances: 0 })
    }
}

/// The coverage of these parts, each with how many of it there are.
pub fn of_parts(catalog: &Catalog, counts: impl IntoIterator<Item = (PartId, usize)>) -> Coverage {
    let mut by_kind: BTreeMap<u8, KindCount> = ConnectorKind::ALL
        .iter()
        .map(|&kind| (kind as u8, KindCount { kind, parts: 0, instances: 0 }))
        .collect();
    let mut out = Coverage::default();
    for (part, count) in counts {
        out.parts += 1;
        out.instances += count;
        let connectors = catalog.connectors(part);
        let mut carried: Vec<ConnectorKind> = connectors.iter().map(|c| c.kind).collect();
        carried.sort_by_key(|k| *k as u8);
        carried.dedup();
        for kind in &carried {
            let entry = by_kind.get_mut(&(*kind as u8)).expect("every kind is listed");
            entry.parts += 1;
            entry.instances += count;
        }
        let port = catalog.port(part);
        let used = || Used {
            part,
            count,
            port,
            designation: catalog.designation(part).to_owned(),
            name: catalog.description(part).to_owned(),
        };
        if carried.is_empty() {
            out.without.push(used());
        }
        if let Some(p) = port
            && !kinds_of(p).iter().any(|k| carried.contains(k))
        {
            out.unread_joints.push(used());
        }
    }
    let order = |list: &mut Vec<Used>| list.sort_by(|a, b| b.count.cmp(&a.count).then(a.part.cmp(&b.part)));
    order(&mut out.without);
    order(&mut out.unread_joints);
    out.by_kind = by_kind.into_values().collect();
    out
}

/// The coverage of a model's parts.
pub fn of_model(catalog: &Catalog, model: &Model) -> Coverage {
    let mut counts: BTreeMap<PartId, usize> = BTreeMap::new();
    for inst in model.iter() {
        *counts.entry(inst.part).or_default() += 1;
    }
    of_parts(catalog, counts)
}

/// A plain-text table of it, for a probe or a log: one line per kind, then
/// the parts with nothing read.
pub fn report(coverage: &Coverage, limit: usize) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{} parts ({} placed), {} with a connector, {} without",
        coverage.parts,
        coverage.instances,
        coverage.with_any(),
        coverage.instances - coverage.with_any()
    );
    for k in &coverage.by_kind {
        let _ = writeln!(out, "  {:14} {:6} parts {:7} placed", k.kind.label(), k.parts, k.instances);
    }
    let name = |u: &Used| format!("{} {} ×{}", u.designation, u.name, u.count);
    let _ = writeln!(out, "no connector read ({}):", coverage.without.len());
    for u in coverage.without.iter().take(limit) {
        let _ = writeln!(out, "  {}", name(u));
    }
    let _ = writeln!(out, "named a joint, its connector not read ({}):", coverage.unread_joints.len());
    for u in coverage.unread_joints.iter().take(limit) {
        let _ = writeln!(out, "  {} [{}]", name(u), u.port.map_or("", Port::label));
    }
    out
}
