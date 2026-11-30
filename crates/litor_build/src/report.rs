//! The analysis results, written down to keep: JSON, CSV and Markdown.
//!
//! A number from ANALYZE means something only beside what it was worked out
//! for and from — the model revision, the pose or the model as built, the
//! tolerances — and beside what was missing when it was. So every export
//! carries those, whichever results it holds, and says plainly what it
//! could not look at. It is written on this machine and nothing else: what
//! LEFA would take, and in what shape, is not decided, and nothing here
//! sends anything anywhere.

use serde::Serialize;

use litor_model::PartInstanceId;

use crate::Collision;
use crate::analyze::{Analysis, MM_PER_LDU};
use crate::coverage::Coverage;

/// What this file format is, written into every JSON export.
pub const SCHEMA: &str = "litor.analysis/1";

/// Said in every export, in every format.
pub const LOCAL_ONLY: &str = "Written on this machine only. Nothing is sent to LEFA or anywhere else.";

/// The file formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Json,
    Csv,
    Markdown,
}

impl Format {
    pub const ALL: [Self; 3] = [Self::Json, Self::Csv, Self::Markdown];

    pub fn extension(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Csv => "csv",
            Self::Markdown => "md",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Json => "JSON",
            Self::Csv => "CSV",
            Self::Markdown => "Markdown",
        }
    }
}

/// Which results go in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sections {
    pub collisions: bool,
    /// Parts with nothing under them, and parts held by contact only.
    pub support: bool,
    pub balance: bool,
    /// Which parts have connectors to read.
    pub coverage: bool,
}

impl Sections {
    pub const ALL: Self = Self { collisions: true, support: true, balance: true, coverage: true };

    pub fn any(&self) -> bool {
        self.collisions || self.support || self.balance || self.coverage
    }
}

/// Where a model's weights came from, as ANALYZE counts them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct WeightData {
    pub parts: usize,
    pub measured: usize,
    pub estimated: usize,
    /// In the model with no weight at all.
    pub missing: usize,
    /// Named by the file, not in the library here, left out of the model.
    pub absent: usize,
    /// Weighed at a figure the builder set.
    pub set: usize,
}

/// Everything an export is made from, worked out by the caller for the
/// revision and the state being exported.
pub struct Input<'a> {
    pub model: &'a str,
    pub revision: u64,
    /// "As built", or the pose's name.
    pub state: &'a str,
    /// How many parts the pose moved; 0 as built.
    pub posed_parts: usize,
    /// Litor's version.
    pub litor: &'a str,
    /// The parts library's release, when it is known.
    pub library: Option<&'a str>,
    pub analysis: &'a Analysis,
    /// The collisions in the state exported, or `None` when the check has
    /// not run for this revision.
    pub collisions: Option<&'a [Collision]>,
    /// In a pose, the collisions as built, to say which the pose made.
    pub built: Option<&'a [Collision]>,
    pub coverage: &'a Coverage,
    pub weights: WeightData,
}

/// A part in the model, as an export names it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PartRef {
    pub id: u64,
    pub part: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pair {
    pub a: PartRef,
    pub b: PartRef,
    pub depth_ldu: f32,
    pub depth_mm: f32,
    /// Not there as built: the pose made it.
    pub new_in_pose: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Collisions {
    pub count: usize,
    /// In a pose, how many there are as built.
    pub as_built: Option<usize>,
    pub pairs: Vec<Pair>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Support {
    pub connections: usize,
    pub groups: usize,
    pub floating: Vec<PartRef>,
    pub held_by_contact: Vec<PartRef>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BalanceOut {
    pub verdict: String,
    pub margin_mm: f32,
    pub centre_of_mass_ldu: [f32; 3],
    pub ground_contacts: usize,
    pub support_area_mm2: f32,
    pub lean_deg: f32,
    pub total_weight_g: f32,
    pub weights: WeightData,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct KindOut {
    pub kind: String,
    pub parts: usize,
    pub placed: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UsedOut {
    pub part: String,
    pub name: String,
    pub count: usize,
    /// What its name says it is, for a joint part whose connector is unread.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub joint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CoverageOut {
    pub kinds_of_part: usize,
    pub placed: usize,
    pub placed_with_a_connector: usize,
    pub by_kind: Vec<KindOut>,
    pub without_connectors: Vec<UsedOut>,
    pub joints_unread: Vec<UsedOut>,
}

/// One export, before it is written in a format.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    pub schema: &'static str,
    pub local_only: &'static str,
    pub model: String,
    pub revision: u64,
    pub state: String,
    pub posed_parts: usize,
    pub litor: String,
    pub library: Option<String>,
    pub parts: usize,
    pub assumptions: Vec<String>,
    pub missing: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collisions: Option<Collisions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub support: Option<Support>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub balance: Option<BalanceOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coverage: Option<CoverageOut>,
}

/// The assumptions every number rests on, worded once.
fn assumptions(input: &Input<'_>, sections: Sections) -> Vec<String> {
    let mut out = vec![if input.posed_parts > 0 {
        format!("State: {}, a pose that moves {} of {} parts", input.state, input.posed_parts, input.analysis.part_count)
    } else {
        format!("State: {}", input.state)
    }];
    if sections.collisions {
        out.push(format!(
            "Collisions: the parts' bodies, studs and tubes left out, face against face. Faces through each other by up to {:.2} LDU ({:.1} mm) are a press fit; faces within {:.1} LDU lie on each other. Joined parts are not checked against each other.",
            crate::surface::PRESS_FIT,
            crate::surface::PRESS_FIT * MM_PER_LDU,
            crate::occupancy::NEAR_TOUCH,
        ));
        if input.posed_parts > 0 {
            out.push("Collisions in a pose: pairs the pose moves against each other are checked again; the rest are as built.".into());
        }
    }
    if sections.support || sections.coverage {
        out.push(format!(
            "Joined: a connector within {:.0} LDU of its mate and its axis within {:.0}° of the mate's; a pin, axle or bar anywhere along a hole's line. Joints the rig finds (balls, clips, hinges) count as joined.",
            crate::connect::TOLERANCE_LDU,
            crate::connect::MIN_ALIGNMENT.acos().to_degrees(),
        ));
        out.push(format!(
            "Held by contact: joined to nothing read, but touching another part within {:.1} LDU.",
            crate::occupancy::NEAR_TOUCH
        ));
    }
    if sections.coverage {
        out.push("Connectors: studs, pins and axles from the library's primitives; bars, bar holes, clips, balls, sockets and click hinges from the parts' round shapes. Turntables are not read.".into());
    }
    if sections.balance {
        out.push(format!(
            "Balance: rigid parts, no clutch slip, flat and level ground. Marginal within 5 mm of the support edge; the model rocks onto its lowest faces and falls over past {:.0}°.",
            crate::settle::LEAN_LIMIT
        ));
        out.push("Weights: the library's listed weight where there is one, else an estimate from size and the category's density; a weight the builder set wins.".into());
    }
    out
}

/// What was missing when the numbers were worked out.
fn missing(input: &Input<'_>, sections: Sections) -> Vec<String> {
    let mut out = Vec::new();
    let w = input.weights;
    if w.absent > 0 {
        out.push(format!("{} parts the file names are not in the parts library here and are left out of every result", w.absent));
    }
    if sections.collisions && input.collisions.is_none() {
        out.push("The collision check had not run for this revision".into());
    }
    if sections.balance {
        if w.missing > 0 {
            out.push(format!("{} parts have no weight and are left out of weight and balance", w.missing));
        }
        if w.estimated > 0 {
            out.push(format!("{} parts are weighed by estimate", w.estimated));
        }
    }
    if sections.support || sections.coverage {
        let c = input.coverage;
        if !c.without.is_empty() {
            let placed: usize = c.without.iter().map(|u| u.count).sum();
            out.push(format!("{} kinds of part ({placed} placed) have no connector read", c.without.len()));
        }
        if !c.unread_joints.is_empty() {
            let placed: usize = c.unread_joints.iter().map(|u| u.count).sum();
            out.push(format!(
                "{} kinds of part ({placed} placed) are named as a joint whose connector is not read",
                c.unread_joints.len()
            ));
        }
        if input.analysis.free_parts > 0 {
            out.push(format!("{} parts were not examined: imported, with no connector to read", input.analysis.free_parts));
        }
    }
    out.push("Joint load is not worked out".into());
    out
}

/// The export, from what was worked out.
pub fn build(input: &Input<'_>, sections: Sections, name: impl Fn(PartInstanceId) -> PartRef) -> Report {
    let a = input.analysis;
    let collisions = sections.collisions.then_some(()).and(input.collisions).map(|found| {
        let built = input.built;
        let pairs = found
            .iter()
            .map(|c| Pair {
                a: name(c.parts.0),
                b: name(c.parts.1),
                depth_ldu: c.depth,
                depth_mm: c.depth * MM_PER_LDU,
                new_in_pose: built.is_some_and(|b| !b.iter().any(|x| x.parts == c.parts)),
            })
            .collect();
        Collisions { count: found.len(), as_built: built.map(<[Collision]>::len), pairs }
    });
    let support = sections.support.then(|| Support {
        connections: a.connections.len(),
        groups: a.groups.len().max(1),
        floating: a.floating.iter().map(|id| name(*id)).collect(),
        held_by_contact: a.held_by_contact.iter().map(|id| name(*id)).collect(),
    });
    let balance = sections.balance.then(|| BalanceOut {
        verdict: a.balance.label().to_owned(),
        margin_mm: a.balance_margin_mm,
        centre_of_mass_ldu: a.centre_of_mass,
        ground_contacts: a.ground_contacts,
        support_area_mm2: a.support_area_mm2,
        lean_deg: a.lean_deg,
        total_weight_g: a.total_weight_g,
        weights: input.weights,
    });
    let coverage = sections.coverage.then(|| {
        let c = input.coverage;
        CoverageOut {
            kinds_of_part: c.parts,
            placed: c.instances,
            placed_with_a_connector: c.with_any(),
            by_kind: c.by_kind.iter().map(|k| KindOut { kind: k.kind.label().to_owned(), parts: k.parts, placed: k.instances }).collect(),
            without_connectors: c.without.iter().map(|u| used(u, false)).collect(),
            joints_unread: c.unread_joints.iter().map(|u| used(u, true)).collect(),
        }
    });
    Report {
        schema: SCHEMA,
        local_only: LOCAL_ONLY,
        model: input.model.to_owned(),
        revision: input.revision,
        state: input.state.to_owned(),
        posed_parts: input.posed_parts,
        litor: input.litor.to_owned(),
        library: input.library.map(str::to_owned),
        parts: a.part_count,
        assumptions: assumptions(input, sections),
        missing: missing(input, sections),
        collisions,
        support,
        balance,
        coverage,
    }
}

fn used(u: &crate::coverage::Used, joint: bool) -> UsedOut {
    UsedOut {
        part: u.designation.clone(),
        name: u.name.clone(),
        count: u.count,
        joint: if joint { u.port.map(|p| p.label().to_owned()) } else { None },
    }
}

/// The export as JSON, pretty-printed.
pub fn to_json(report: &Report) -> String {
    serde_json::to_string_pretty(report).expect("a report is plain data")
}

/// The export as one CSV table: a row per fact, the model's own first.
///
/// Columns: Section, Item, Part, Name, Other part, Other name, Value, Unit,
/// Note. UTF-8 with a byte-order mark and CRLF, as the parts list is.
pub fn to_csv(report: &Report) -> String {
    use crate::bom::csv_field;
    let mut out = String::from("\u{feff}");
    let mut row = |cells: [&str; 9]| {
        let fields: Vec<String> = cells.iter().map(|c| csv_field(c, true)).collect();
        out.push_str(&fields.join(","));
        out.push_str("\r\n");
    };
    row(["Section", "Item", "Part", "Name", "Other part", "Other name", "Value", "Unit", "Note"]);
    let none = "";
    row(["Model", "Name", none, none, none, none, &report.model, none, none]);
    row(["Model", "Revision", none, none, none, none, &report.revision.to_string(), none, none]);
    row(["Model", "State", none, none, none, none, &report.state, none, none]);
    row(["Model", "Parts", none, none, none, none, &report.parts.to_string(), none, none]);
    row(["Model", "Parts moved by the pose", none, none, none, none, &report.posed_parts.to_string(), none, none]);
    row(["Model", "Litor", none, none, none, none, &report.litor, none, none]);
    row(["Model", "Parts library", none, none, none, none, report.library.as_deref().unwrap_or("unknown"), none, none]);
    row(["Model", "Shared", none, none, none, none, none, none, report.local_only]);
    for a in &report.assumptions {
        row(["Assumption", none, none, none, none, none, none, none, a]);
    }
    for m in &report.missing {
        row(["Missing", none, none, none, none, none, none, none, m]);
    }
    if let Some(c) = &report.collisions {
        row(["Collisions", "Overlapping pairs", none, none, none, none, &c.count.to_string(), none, none]);
        if let Some(built) = c.as_built {
            row(["Collisions", "As built", none, none, none, none, &built.to_string(), none, none]);
        }
        for p in &c.pairs {
            let id_a = format!("{} #{}", p.a.part, p.a.id);
            let id_b = format!("{} #{}", p.b.part, p.b.id);
            row([
                "Collisions",
                "Pair",
                &id_a,
                &p.a.name,
                &id_b,
                &p.b.name,
                &format!("{:.2}", p.depth_mm),
                "mm",
                if p.new_in_pose { "new in this pose" } else { none },
            ]);
        }
    }
    if let Some(s) = &report.support {
        row(["Support", "Joined pairs", none, none, none, none, &s.connections.to_string(), none, none]);
        row(["Support", "Separate groups", none, none, none, none, &s.groups.to_string(), none, none]);
        for (item, list) in [("Nothing under it", &s.floating), ("Held by contact only", &s.held_by_contact)] {
            for p in list {
                row(["Support", item, &format!("{} #{}", p.part, p.id), &p.name, none, none, none, none, none]);
            }
        }
    }
    if let Some(b) = &report.balance {
        row(["Balance", "Verdict", none, none, none, none, &b.verdict, none, none]);
        row(["Balance", "Margin to the support edge", none, none, none, none, &format!("{:.2}", b.margin_mm), "mm", none]);
        let com = b.centre_of_mass_ldu.map(|v| v * MM_PER_LDU);
        row(["Balance", "Centre of mass x", none, none, none, none, &format!("{:.2}", com[0]), "mm", none]);
        row(["Balance", "Centre of mass height", none, none, none, none, &format!("{:.2}", com[1]), "mm", none]);
        row(["Balance", "Centre of mass z", none, none, none, none, &format!("{:.2}", com[2]), "mm", none]);
        row(["Balance", "Ground contacts", none, none, none, none, &b.ground_contacts.to_string(), none, none]);
        row(["Balance", "Support area", none, none, none, none, &format!("{:.0}", b.support_area_mm2), "mm2", none]);
        row(["Balance", "Lean", none, none, none, none, &format!("{:.2}", b.lean_deg), "deg", none]);
        row(["Balance", "Total weight", none, none, none, none, &format!("{:.1}", b.total_weight_g), "g", none]);
    }
    if let Some(c) = &report.coverage {
        row(["Connectors", "Placed with a connector", none, none, none, none, &c.placed_with_a_connector.to_string(), none, &format!("of {}", c.placed)]);
        for k in &c.by_kind {
            row(["Connectors", &k.kind, none, none, none, none, &k.placed.to_string(), "placed", &format!("{} kinds of part", k.parts)]);
        }
        for u in &c.without_connectors {
            row(["Connectors", "No connector read", &u.part, &u.name, none, none, &u.count.to_string(), "placed", none]);
        }
        for u in &c.joints_unread {
            row(["Connectors", "Joint not read", &u.part, &u.name, none, none, &u.count.to_string(), "placed", u.joint.as_deref().unwrap_or(none)]);
        }
    }
    out
}

/// A Markdown cell: one line, its pipes escaped.
fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\n', '\r'], " ")
}

/// The export as Markdown, for reading.
pub fn to_markdown(report: &Report) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let _ = writeln!(out, "# Analysis · {}\n", cell(&report.model));
    let _ = writeln!(out, "- Revision: {}", report.revision);
    let _ = writeln!(out, "- State: {}", cell(&report.state));
    let _ = writeln!(out, "- Parts: {}", report.parts);
    let _ = writeln!(out, "- Litor {} · parts library {}", cell(&report.litor), cell(report.library.as_deref().unwrap_or("unknown")));
    let _ = writeln!(out, "\n{}\n", report.local_only);
    let _ = writeln!(out, "## Assumptions\n");
    for a in &report.assumptions {
        let _ = writeln!(out, "- {}", cell(a));
    }
    let _ = writeln!(out, "\n## Missing data\n");
    for m in &report.missing {
        let _ = writeln!(out, "- {}", cell(m));
    }
    let name = |p: &PartRef| format!("{} #{} {}", cell(&p.part), p.id, cell(&p.name));
    if let Some(c) = &report.collisions {
        let _ = writeln!(out, "\n## Collisions\n");
        match c.as_built {
            Some(built) => {
                let _ = writeln!(out, "{} overlapping pairs in this state, {built} as built.\n", c.count);
            }
            None => {
                let _ = writeln!(out, "{} overlapping pairs.\n", c.count);
            }
        }
        if !c.pairs.is_empty() {
            let _ = writeln!(out, "| Part | Other part | Depth (mm) | Note |\n|---|---|---:|---|");
            for p in &c.pairs {
                let note = if p.new_in_pose { "new in this pose" } else { "" };
                let _ = writeln!(out, "| {} | {} | {:.2} | {note} |", name(&p.a), name(&p.b), p.depth_mm);
            }
        }
    }
    if let Some(s) = &report.support {
        let _ = writeln!(out, "\n## Support\n");
        let _ = writeln!(
            out,
            "{} joined pairs, {} separate groups, {} parts with nothing under them, {} held by contact only.\n",
            s.connections,
            s.groups,
            s.floating.len(),
            s.held_by_contact.len()
        );
        for (title, list) in [("Nothing under it", &s.floating), ("Held by contact only", &s.held_by_contact)] {
            if !list.is_empty() {
                let _ = writeln!(out, "{title}:\n");
                for p in list {
                    let _ = writeln!(out, "- {}", name(p));
                }
                out.push('\n');
            }
        }
    }
    if let Some(b) = &report.balance {
        let com = b.centre_of_mass_ldu.map(|v| v * MM_PER_LDU);
        let _ = writeln!(out, "\n## Balance\n");
        let _ = writeln!(out, "| Measure | Value |\n|---|---:|");
        let _ = writeln!(out, "| Verdict | {} |", cell(&b.verdict));
        let _ = writeln!(out, "| Margin to the support edge | {:.2} mm |", b.margin_mm);
        let _ = writeln!(out, "| Centre of mass | {:.1}, {:.1} up, {:.1} mm |", com[0], com[1], com[2]);
        let _ = writeln!(out, "| Ground contacts | {} |", b.ground_contacts);
        let _ = writeln!(out, "| Support area | {:.0} mm2 |", b.support_area_mm2);
        let _ = writeln!(out, "| Lean | {:.2}° |", b.lean_deg);
        let _ = writeln!(out, "| Total weight | {:.1} g |", b.total_weight_g);
    }
    if let Some(c) = &report.coverage {
        let _ = writeln!(out, "\n## Connectors\n");
        let _ = writeln!(out, "{} of {} placed parts have a connector to read.\n", c.placed_with_a_connector, c.placed);
        let _ = writeln!(out, "| Kind | Kinds of part | Placed |\n|---|---:|---:|");
        for k in &c.by_kind {
            let _ = writeln!(out, "| {} | {} | {} |", cell(&k.kind), k.parts, k.placed);
        }
        for (title, list) in [("No connector read", &c.without_connectors), ("Named a joint, its connector not read", &c.joints_unread)] {
            if !list.is_empty() {
                let _ = writeln!(out, "\n{title}:\n");
                for u in list {
                    let joint = u.joint.as_deref().map(|j| format!(" ({j})")).unwrap_or_default();
                    let _ = writeln!(out, "- {} {} ×{}{joint}", cell(&u.part), cell(&u.name), u.count);
                }
            }
        }
    }
    out
}

/// The export in a format.
pub fn write(report: &Report, format: Format) -> String {
    match format {
        Format::Json => to_json(report),
        Format::Csv => to_csv(report),
        Format::Markdown => to_markdown(report),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coverage::{KindCount, Used};
    use litor_ldraw::ConnectorKind;

    fn input<'a>(analysis: &'a Analysis, collisions: Option<&'a [Collision]>, built: Option<&'a [Collision]>, coverage: &'a Coverage) -> Input<'a> {
        Input {
            model: "Voltron, Defender",
            revision: 16,
            state: if built.is_some() { "Takeoff" } else { "As built" },
            posed_parts: if built.is_some() { 48 } else { 0 },
            litor: "0.1.0",
            library: Some("2025-03"),
            analysis,
            collisions,
            built,
            coverage,
            weights: WeightData { parts: 3, measured: 2, estimated: 1, missing: 0, absent: 2, set: 0 },
        }
    }

    fn name(id: PartInstanceId) -> PartRef {
        PartRef { id: id.0, part: format!("300{}", id.0), name: format!("Brick {}, \"red\"", id.0) }
    }

    fn collision(a: u64, b: u64, depth: f32) -> Collision {
        Collision { parts: (PartInstanceId(a), PartInstanceId(b)), depth, reason: String::new() }
    }

    fn coverage() -> Coverage {
        Coverage {
            parts: 2,
            instances: 3,
            by_kind: vec![KindCount { kind: ConnectorKind::Stud, parts: 1, instances: 2 }],
            without: vec![Used { part: litor_model::PartId(7), count: 1, port: None, designation: "30259".into(), name: "Roadsign Clip-on".into() }],
            unread_joints: Vec::new(),
        }
    }

    #[test]
    fn an_export_says_what_it_is_of_what_it_assumed_and_what_was_missing() {
        let mut analysis = Analysis::empty();
        analysis.part_count = 3;
        analysis.held_by_contact = vec![PartInstanceId(3)];
        let built = [collision(1, 2, 2.0)];
        let posed = [collision(1, 2, 2.0), collision(2, 3, 5.0)];
        let coverage = coverage();
        let report = build(&input(&analysis, Some(&posed), Some(&built), &coverage), Sections::ALL, name);
        assert_eq!(report.revision, 16);
        assert_eq!(report.state, "Takeoff");
        assert!(report.assumptions[0].contains("a pose that moves 48 of 3 parts"), "{:?}", report.assumptions);
        assert!(report.assumptions.iter().any(|a| a.contains("1.75 LDU (0.7 mm) are a press fit")), "{:?}", report.assumptions);
        assert!(report.assumptions.iter().any(|a| a.starts_with("Collisions in a pose")));
        assert!(report.missing.iter().any(|m| m.starts_with("2 parts the file names are not in the parts library")));
        assert!(report.missing.iter().any(|m| m.starts_with("1 kinds of part (1 placed) have no connector read")));
        let c = report.collisions.as_ref().unwrap();
        assert_eq!((c.count, c.as_built), (2, Some(1)));
        assert_eq!(c.pairs.iter().map(|p| p.new_in_pose).collect::<Vec<_>>(), [false, true]);
        assert!((c.pairs[1].depth_mm - 2.0).abs() < 1e-5, "5 LDU is 2 mm");
        assert_eq!(report.support.as_ref().unwrap().held_by_contact[0].part, "3003");
        assert_eq!(report.local_only, LOCAL_ONLY);
    }

    #[test]
    fn only_the_results_asked_for_go_in() {
        let analysis = Analysis::empty();
        let coverage = coverage();
        let only = Sections { collisions: false, support: false, balance: true, coverage: false };
        let report = build(&input(&analysis, None, None, &coverage), only, name);
        assert!(report.collisions.is_none() && report.support.is_none() && report.coverage.is_none());
        assert!(report.balance.is_some());
        let json = to_json(&report);
        assert!(!json.contains("\"collisions\""), "{json}");
        assert!(json.contains("\"schema\": \"litor.analysis/1\""));
        assert!(!report.missing.iter().any(|m| m.contains("connector")), "{:?}", report.missing);
        // A check that had not run is missing data, not zero collisions.
        let asked = build(&input(&analysis, None, None, &coverage), Sections::ALL, name);
        assert!(asked.collisions.is_none());
        assert!(asked.missing.iter().any(|m| m == "The collision check had not run for this revision"));
    }

    #[test]
    fn the_three_formats_carry_the_same_facts() {
        let mut analysis = Analysis::empty();
        analysis.part_count = 3;
        let posed = [collision(1, 2, 5.0)];
        let coverage = coverage();
        let report = build(&input(&analysis, Some(&posed), Some(&[]), &coverage), Sections::ALL, name);

        let json: serde_json::Value = serde_json::from_str(&to_json(&report)).expect("valid JSON");
        assert_eq!(json["revision"], 16);
        assert_eq!(json["collisions"]["pairs"][0]["a"]["part"], "3001");
        assert_eq!(json["collisions"]["pairs"][0]["new_in_pose"], true);

        let csv = to_csv(&report);
        assert!(csv.starts_with("\u{feff}Section,Item,Part,Name,"));
        assert!(csv.contains("Model,Revision,,,,,16,,\r\n"));
        // A name with a comma and quotes is quoted, the quotes doubled.
        assert!(csv.contains("Collisions,Pair,3001 #1,\"Brick 1, \"\"red\"\"\",3002 #2,"), "{csv}");
        assert!(csv.contains(",2.00,mm,new in this pose\r\n"));
        assert!(csv.contains(LOCAL_ONLY));

        let md = to_markdown(&report);
        assert!(md.starts_with("# Analysis · Voltron, Defender\n"));
        assert!(md.contains("| 3001 #1 Brick 1, \"red\" | 3002 #2 Brick 2, \"red\" | 2.00 | new in this pose |"), "{md}");
        assert!(md.contains("## Missing data"));
        assert!(md.contains(LOCAL_ONLY));
    }
}
