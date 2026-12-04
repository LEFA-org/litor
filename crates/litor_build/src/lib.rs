//! BUILD workspace: placement, collision, undoable edits, analysis.
//!
//! [`Workspace`] owns the [`Model`] (the single source of truth of v0.2 §9.1)
//! and keeps the occupancy index in step with it. Nothing here touches the GPU
//! — the renderer is a leaf that receives instance data (v0.2 §15).

pub mod analyze;
pub mod assistant;
pub mod autostep;
pub mod bend;
pub mod bom;
pub mod carry;
pub mod clip;
pub mod connect;
pub mod coverage;
pub mod cost;
pub mod decisions;
pub mod demo;
pub mod rig;
pub mod edit;
mod group;
pub mod export;
pub mod flex;
pub mod ik;
pub mod import;
pub mod inspect;
pub mod instructions;
mod link;
pub mod load;
mod lock;
pub mod measure;
pub mod occupancy;
pub mod part_checks;
pub mod pivot;
pub mod pick;
pub mod posed;
pub mod project;
pub mod recolour;
pub mod mirror;
pub mod model_textures;
pub mod recommend;
pub mod replace;
pub mod report;
pub mod revision;
pub mod select;
pub mod settle;
pub mod stability;
pub mod surface;
pub mod turn;
pub mod unionfind;

pub use analyze::{Analysis, Balance, Connection, PartMetrics};
pub use edit::{Edit, History};
pub use occupancy::Occupancy;
pub use pick::{Hit, Placement, Ray, camera_ray, resolve_placement};

use litor_model::{
    Extent, Model, Orientation, PartId, PartInstance, PartInstanceId, Pos, StepId,
};
use litor_parts::Catalog;

impl PartMetrics for Catalog {
    fn extent(&self, part: PartId) -> Extent {
        Catalog::size(self, part).extent()
    }
    fn weight_g(&self, part: PartId) -> f32 {
        self.part(part).weight_g
    }
    fn has_top_studs(&self, part: PartId) -> bool {
        self.part(part).has_top_studs
    }
    fn centre(&self, part: PartId) -> Option<[f32; 3]> {
        let (lo, hi) = self.mesh(part).bounds();
        Some([0, 1, 2].map(|k| (lo[k] + hi[k]) * 0.5))
    }
    fn description(&self, part: PartId) -> &str {
        Catalog::description(self, part)
    }
}

/// How far a turn that makes a Technic joint is from how the part was held,
/// lowest best, compared in order: whether its length stays where it was
/// (as far as the joint, along `joint`, leaves it free to), whether it lies
/// flat rather than standing up, and how much turning it takes.
///
/// A part's length is the longest side of its box, `lo` to `hi`, when one
/// side is longest; a pin turned about itself has none to keep.
fn turn_kept(held: Option<Orientation>, lo: glam::Vec3, hi: glam::Vec3) -> impl Fn(Orientation, glam::Vec3) -> (f32, f32, f32) {
    let size = hi - lo;
    let longest = size.max_element();
    let length = [glam::Vec3::X, glam::Vec3::Y, glam::Vec3::Z]
        .into_iter()
        .zip(size.to_array())
        .filter(|(_, s)| *s >= longest - 1.0)
        .map(|(axis, _)| axis)
        .collect::<Vec<_>>();
    let length = (length.len() == 1).then(|| length[0]);
    move |turn: Orientation, joint: glam::Vec3| {
        let Some(held) = held else { return (0.0, 0.0, 0.0) };
        let (kept, flat) = match length {
            Some(length) => {
                let now = turn.apply_f32(length);
                let was = held.apply_f32(length);
                let free = was - joint * joint.dot(was);
                let kept = if free.length() > 0.5 { -now.dot(free.normalize()) } else { 0.0 };
                (kept, now.y.abs())
            }
            None => (0.0, 0.0),
        };
        let turned = 3.0 - [glam::Vec3::X, glam::Vec3::Y, glam::Vec3::Z].iter().map(|e| held.apply_f32(*e).dot(turn.apply_f32(*e))).sum::<f32>();
        (kept, flat, turned)
    }
}

/// A placement the connection engine proposed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapPlacement {
    pub pos: Pos,
    pub orient: Orientation,
    /// `false` when the part would intersect something already placed.
    pub valid: bool,
    /// How many connectors seat at once — eight for a brick landing square.
    pub joints: usize,
    /// What the joint can still do: a pin turns, an axle slides.
    pub freedom: litor_snap::Freedom,
    /// The joint the part makes: its own connector's kind, then the kind it
    /// goes onto or into, and whose that is. For the note beside the part:
    /// "Pin into pin hole".
    pub joint: Option<SnapJoint>,
    /// Where the part goes exactly. `pos` is that to the nearest LDU, which
    /// is where it is when its connectors are on whole LDU, as most are;
    /// a part with a connector off them — a clip or a bar at a slant, a
    /// wheel's pins, an axle pin's quarter-LDU shoulder, on 5,372 parts
    /// of the library — is seated by a fraction, and rounded it was up to
    /// half an LDU off its seat. On the grid when it is whole, a free
    /// placement when it is not; [`Workspace::add_part_placed`] puts it.
    pub exact: litor_model::Placement,
}

/// The joint a [`SnapPlacement`] makes, as the builder would name it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapJoint {
    /// The placed part's connector.
    pub mine: litor_ldraw::ConnectorKind,
    /// What it goes onto or into.
    pub theirs: litor_ldraw::ConnectorKind,
    /// Whose that is.
    pub onto: PartInstanceId,
    /// Which way the part slides along an axle from here, in world space,
    /// when it does; [`Workspace::resolve_snap_turning`] moves it along this
    /// in half studs.
    pub slide_axis: Option<glam::Vec3>,
}

/// Why a placement was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildError {
    /// A submodel cannot go there; see [`litor_model::ReparentError`].
    Reparent(litor_model::ReparentError),
    /// These parts are locked against editing; see [`litor_model::Locks`].
    Locked(Vec<PartInstanceId>),
    /// The first part would move and the second stay, and the builder
    /// locked the connection between them.
    HeldTogether(PartInstanceId, PartInstanceId),
    /// The footprint intersects these parts.
    Collision(Vec<PartInstanceId>),
    /// No such instance.
    NotFound(PartInstanceId),
    /// No such assembly, or the model itself where an assembly was wanted.
    NoSubmodel,
    /// Nothing the part is joined to lets it slide that far: it is on no
    /// axle, or the slide would take it off the end.
    DoesNotSlide(PartInstanceId),
}

impl std::fmt::Display for BuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Collision(ids) => write!(f, "blocked by {} part(s)", ids.len()),
            Self::NotFound(id) => write!(f, "no part with id {}", id.0),
            Self::NoSubmodel => write!(f, "pick an assembly first"),
            Self::DoesNotSlide(id) => write!(f, "#P-{:04} does not slide that way: it is on no axle, or that is off the end", id.0),
            Self::Reparent(e) => write!(f, "{e}"),
            Self::Locked(ids) if ids.len() == 1 => write!(f, "#P-{:04} is locked: unlock it to edit it", ids[0].0),
            Self::Locked(ids) => write!(f, "{} parts are locked: unlock them to edit them", ids.len()),
            Self::HeldTogether(a, b) => write!(
                f,
                "#P-{:04} has a locked connection to #P-{:04}: move both, or unlock the connection",
                a.0, b.0
            ),
        }
    }
}

impl std::error::Error for BuildError {}

/// A weight that cannot be a part's: zero, negative, or not a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidWeight;

impl std::fmt::Display for InvalidWeight {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a weight is a number of grams above zero")
    }
}

impl std::error::Error for InvalidWeight {}

/// Two parts in each other's space, and by how much.
#[derive(Debug, Clone, PartialEq)]
pub struct Collision {
    pub parts: (PartInstanceId, PartInstanceId),
    /// LDU along the axis where they go in least.
    pub depth: f32,
    pub reason: String,
}

/// What a planned change would collide with. See [`Workspace::add_clashes`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Clashes {
    /// Parts already in the model that are in the way.
    pub blockers: Vec<PartInstanceId>,
    /// Indices of the planned parts that hit something.
    pub clashing: Vec<usize>,
    /// Whether the change would be refused: collisions are not allowed.
    pub blocked: bool,
}

pub struct Workspace {
    model: Model,
    occ: Occupancy,
    /// Every connector in the model, in world space, for the snap engine.
    sockets: litor_snap::Index,
    /// The assembly new parts join, when one is in focus.
    building_into: Option<litor_model::SubmodelId>,
    /// Whether a part may be placed where something already is.
    ///
    /// Real bricks cannot overlap, and refusing is the right default. A model
    /// in progress is not a real model, though, and a builder who wants the
    /// room should be able to have it — so this is a setting rather than a law.
    allow_overlap: bool,
    history: History,
    /// Bumped on every mutation so the renderer knows when to re-upload.
    ///
    /// A cache key, not a version: it counts *changes since this `Workspace`
    /// was made*, and it starts again at zero on load. See
    /// [`Workspace::journal`] for the thing that is a version.
    revision: u64,
    /// What actually happened, in order, since the last time it was drained.
    ///
    /// Kept in [`Workspace::apply`] — the one funnel every mutation passes
    /// through, undo included. An undo appends its *inverse*, which is right:
    /// a history of a document is what happened to it, not what is left on
    /// the undo stack.
    journal: Vec<Edit>,
    /// The connections the builder locked, by the two parts' ids. A move
    /// that would carry one end and not the other is refused; see `lock.rs`.
    held: std::collections::BTreeSet<decisions::Pair>,
    /// What picking looks through instead of the whole model; told about
    /// every edit in [`Workspace::apply`]. Behind a lock because picking is
    /// a question (`&self`) that keeps the tree up to date as it asks.
    picking: std::sync::Mutex<pick::PickCache>,
    /// What the contact and floor passes of the analysis worked out last.
    /// The analysis is asked again for a hover or a selection, which moves
    /// no part; these two are a third of what it costs on the sample.
    floor: std::sync::Mutex<FloorCache>,
    /// Every part's body as faces, for whether a part placed where boxes
    /// overlap really runs into what is there; see
    /// [`Workspace::spare_untouched`]. By the catalog's address.
    bodies: std::sync::Mutex<BodyCache>,
}

/// The faces every part is drawn with, and what was found of two parts
/// where they stood — a hover asks the same few every frame.
#[derive(Default)]
struct BodyCache {
    catalog: usize,
    shapes: inspect::Shapes,
    /// By the two parts and where each is; never stale, only bounded.
    met: std::collections::HashMap<u64, bool>,
}

/// See [`Workspace::floor`]: one answer of each kind, by what it was asked of.
#[derive(Default)]
struct FloorCache {
    /// The catalog the faces came from, by address.
    catalog: usize,
    /// Every part's whole mesh, studs and all, as faces.
    whole: inspect::Shapes,
    touching: Option<(u64, std::collections::HashSet<PartInstanceId>)>,
    settled: Option<(u64, Option<settle::Settled>)>,
}

/// What a model's geometry is, as a key: every part and where it is.
fn placements_key(model: &Model, more: impl std::hash::Hash) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for inst in model.iter() {
        (inst.id, inst.part).hash(&mut h);
        for x in inst.transform().to_mat4() {
            x.to_bits().hash(&mut h);
        }
    }
    more.hash(&mut h);
    h.finish()
}

/// How many edits the journal holds before it gives up and lets the next save
/// work the delta out by comparison instead.
///
/// Correctness never depends on the journal being complete — see
/// [`revision::diff`] — so this is a memory bound and nothing more.
const JOURNAL_LIMIT: usize = 20_000;

/// Whether a part's connector is a Technic one: a pin, an axle or a hole.
fn technic_joint(kind: litor_ldraw::ConnectorKind) -> bool {
    litor_snap::technic::is_technic(kind)
}

/// The largest pattern of pins or holes a part is looked at as a whole for,
/// by [`Workspace::resolve_snap_turning`]: a hub's three pins, a knuckle's
/// four holes. A beam's row of fifteen is seated by sliding along it, and
/// asking the turned search of every beam would cost the hover.
const PATTERN_MAX: usize = 6;

/// How many parallel lines of connectors of `kind` a part has, in the most
/// there are, apart from one another: the pins a hub has to put into a
/// wheel, the holes the wheel has for them.
fn pattern_size(catalog: &Catalog, part: PartId, kind: litor_ldraw::ConnectorKind) -> usize {
    let mut groups: Vec<(glam::Vec3, Vec<glam::Vec3>)> = Vec::new();
    for c in catalog.connectors(part).iter().filter(|c| c.kind == kind) {
        let axis = c.axis.normalize_or(glam::Vec3::Y);
        let at = if matches!(kind, litor_ldraw::ConnectorKind::Pin | litor_ldraw::ConnectorKind::Axle) { c.position } else { c.position + c.axis * c.middle };
        let foot = at - axis * at.dot(axis);
        match groups.iter_mut().find(|(a, _)| a.dot(axis).abs() > 0.99) {
            Some((_, feet)) => {
                if !feet.iter().any(|f| f.distance(foot) < 0.5) {
                    feet.push(foot);
                }
            }
            None => groups.push((axis, vec![foot])),
        }
    }
    groups.iter().map(|(_, feet)| feet.len()).max().unwrap_or(0)
}

impl Default for Workspace {
    fn default() -> Self {
        Self::new()
    }
}

impl Workspace {
    pub fn new() -> Self {
        Self {
            model: Model::new(),
            occ: Occupancy::new(),
            sockets: litor_snap::Index::new(),
            history: History::new(),
            revision: 0,
            journal: Vec::new(),
            building_into: None,
            allow_overlap: false,
            held: std::collections::BTreeSet::new(),
            picking: Default::default(),
            floor: Default::default(),
            bodies: Default::default(),
        }
    }

    /// Take out of `blockers` every part whose body `inst`'s body does not
    /// run into where both stand, by the faces [`Workspace::collisions`]
    /// asks: a box is a poor fit for most parts. A wheel's box takes in
    /// the beam its hub sits flush on, and a fairing's or a motor's the
    /// pin it goes on and the beam that pin stands in; boxes were all a
    /// placement was asked about, and a seat the snap made was refused
    /// for parts the new one does not touch. `except` are left as they
    /// are: parts whose place in the model is not where they will be.
    pub(crate) fn spare_untouched(&self, catalog: &Catalog, inst: &PartInstance, except: &[PartInstanceId], blockers: &mut Vec<PartInstanceId>) {
        if blockers.is_empty() {
            return;
        }
        self.with_bodies(catalog, inst, |meets| blockers.retain(|b| except.contains(b) || meets(*b)));
    }

    /// Whether any of `blockers` is still one after [`Workspace::spare_untouched`]:
    /// the same answer, which stops at the first part whose body is run
    /// into rather than working out the rest. A placement that is refused,
    /// and most of those asked about are, is told so by the first.
    fn any_unspared(&self, catalog: &Catalog, inst: &PartInstance, blockers: &[PartInstanceId]) -> bool {
        let mut any = false;
        if !blockers.is_empty() {
            self.with_bodies(catalog, inst, |meets| any = blockers.iter().any(|b| meets(*b)));
        }
        any
    }

    /// `body` with the question "does `inst`'s body run into the part's it
    /// is asked of", answered from the cache of faces and pairs.
    fn with_bodies(
        &self,
        catalog: &Catalog,
        inst: &PartInstance,
        body: impl FnOnce(&mut dyn FnMut(PartInstanceId) -> bool),
    ) {
        let mut guard = self.bodies.lock().unwrap_or_else(|poisoned| {
            let mut guard = poisoned.into_inner();
            *guard = Default::default();
            guard
        });
        /// How many answers are kept before they are let go.
        const KEPT: usize = 4096;
        let key = catalog as *const Catalog as usize;
        if guard.catalog != key {
            *guard = BodyCache { catalog: key, ..Default::default() };
        }
        if guard.met.len() > KEPT {
            guard.met.clear();
        }
        let cache = &mut *guard;
        let mine = inspect::shape(&mut cache.shapes, catalog, inst.part);
        let mut meets = |b: PartInstanceId| {
            let Some(other) = self.model.get(b) else { return true };
            let pair = {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                for i in [inst, other] {
                    i.part.hash(&mut h);
                    i.transform().to_mat4().map(f32::to_bits).hash(&mut h);
                }
                h.finish()
            };
            if let Some(met) = cache.met.get(&pair) {
                return *met;
            }
            let theirs = inspect::shape(&mut cache.shapes, catalog, other.part);
            // A part drawn with no faces — a stand-in box without the
            // library — is its box.
            let met = mine.is_empty() || theirs.is_empty() || inspect::bodies_meet(&mine, inst, &theirs, other);
            cache.met.insert(pair, met);
            met
        };
        body(&mut meets);
    }

    /// How far along `ray`, in the ray's own units, the builder sees into the
    /// part `id`: where it first meets a face of its body — the box the pick
    /// goes by says nothing of a part that is hollow — or, when it meets
    /// none and goes through the part's box all the same, where it leaves
    /// the box. `None` when the ray misses the part's box. By the part's
    /// faces in [`BodyCache`], through their tree: a few boxes and faces
    /// whatever the part's size.
    pub fn sight_depth(&self, catalog: &Catalog, ray: &pick::Ray, id: PartInstanceId) -> Option<f32> {
        let inst = self.model.get(id)?;
        let body = {
            let mut guard = self.bodies.lock().unwrap_or_else(|poisoned| {
                let mut guard = poisoned.into_inner();
                *guard = Default::default();
                guard
            });
            let key = catalog as *const Catalog as usize;
            if guard.catalog != key {
                *guard = BodyCache { catalog: key, ..Default::default() };
            }
            inspect::shape(&mut guard.shapes, catalog, inst.part)
        };
        let inverse = glam::Mat4::from_cols_array(&inst.transform().to_mat4()).inverse();
        if !inverse.is_finite() {
            return None;
        }
        body.sees_to(inverse.transform_point3(ray.origin), inverse.transform_vector3(ray.dir))
    }

    /// The floor and contact cache, emptied for a different catalog, and
    /// started again if a thread panicked holding it.
    fn floor(&self, catalog: &Catalog) -> std::sync::MutexGuard<'_, FloorCache> {
        let mut guard = match self.floor.lock() {
            Ok(guard) => guard,
            Err(poisoned) => {
                let mut guard = poisoned.into_inner();
                *guard = FloorCache::default();
                guard
            }
        };
        let key = catalog as *const Catalog as usize;
        if guard.catalog != key {
            *guard = FloorCache { catalog: key, ..Default::default() };
        }
        guard
    }

    /// The picking cache, started again if a pick panicked holding it.
    fn picking(&self) -> std::sync::MutexGuard<'_, pick::PickCache> {
        self.picking.lock().unwrap_or_else(|poisoned| {
            let mut guard = poisoned.into_inner();
            guard.reset();
            guard
        })
    }

    /// The same, for an edit. A poisoned lock stays poisoned, so the next
    /// pick still starts the cache again.
    fn picking_mut(&mut self) -> &mut pick::PickCache {
        self.picking.get_mut().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The part under the cursor, by its geometry: [`pick::pick_exact_where`]
    /// over this workspace's model, through a [`pick::PickTree`] kept up to
    /// date with it — the same answer, without testing every part.
    pub fn pick_exact_where(
        &self,
        catalog: &Catalog,
        ray: &pick::Ray,
        allow: impl Fn(&PartInstance) -> bool,
    ) -> Option<pick::Hit> {
        self.picking().pick_exact_where(
            &self.model,
            |p| catalog.size(p).extent(),
            |p| Some(catalog.mesh(p)),
            ray,
            allow,
        )
    }

    /// The part a ray meets first, by box: [`pick::pick`], through the tree.
    pub fn pick_box(&self, catalog: &Catalog, ray: &pick::Ray) -> Option<pick::Hit> {
        self.picking().pick(&self.model, |p| catalog.size(p).extent(), |p| Some(catalog.mesh(p)), ray)
    }

    /// [`resolve_placement`] for this workspace, finding what the ray hits
    /// through the tree.
    pub fn resolve_placement(
        &self,
        catalog: &Catalog,
        ray: &pick::Ray,
        part: PartId,
        orient: Orientation,
    ) -> Option<Placement> {
        let extent_of = |p| catalog.size(p).extent();
        pick::placement_on(&self.model, &self.occ, extent_of, ray, self.pick_box(catalog, ray), part, orient)
    }

    pub fn model(&self) -> &Model {
        &self.model
    }

    pub fn occupancy(&self) -> &Occupancy {
        &self.occ
    }

    /// The model's connectors, in world space.
    pub fn sockets(&self) -> &litor_snap::Index {
        &self.sockets
    }

    /// Build into this assembly from now on.
    pub fn set_building_into(&mut self, into: Option<litor_model::SubmodelId>) {
        self.building_into = into;
    }

    pub fn set_allow_overlap(&mut self, allow: bool) {
        self.allow_overlap = allow;
    }

    /// What a placement would run into, without attempting it. A part it
    /// would be joined to is not in the way: see [`Workspace::joined_at`].
    pub fn blockers(
        &self,
        catalog: &Catalog,
        part: PartId,
        pos: Pos,
        orient: Orientation,
    ) -> Vec<PartInstanceId> {
        let probe =
            PartInstance::on_grid(PartInstanceId(u64::MAX), part, 0, pos, orient, StepId::FIRST);
        self.blockers_of(catalog, &probe)
    }

    /// What a part put exactly at `placement` would run into: the same as
    /// [`Workspace::blockers`] for a seat a snap made off the grid.
    pub fn blockers_placed(&self, catalog: &Catalog, part: PartId, placement: litor_model::Placement) -> Vec<PartInstanceId> {
        let mut probe = PartInstance::on_grid(PartInstanceId(u64::MAX), part, 0, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST);
        probe.placement = placement;
        self.blockers_of(catalog, &probe)
    }

    /// Whether `inst` would run into anything where it is, leaving out what
    /// it would be joined to: [`Workspace::blockers_of`] empty, asked so that
    /// it stops at the first part in the way.
    fn is_blocked(&self, catalog: &Catalog, inst: &PartInstance) -> bool {
        let mut blockers = self.occ.blockers(inst, catalog.size(inst.part).extent());
        if blockers.is_empty() {
            return false;
        }
        let joined = self.joined_at(catalog, inst);
        blockers.retain(|b| !joined.contains(b) && !self.threaded(catalog, inst, &joined, *b));
        self.any_unspared(catalog, inst, &blockers)
    }

    /// What `inst` would run into where it is, leaving out what it would be
    /// joined to.
    fn blockers_of(&self, catalog: &Catalog, inst: &PartInstance) -> Vec<PartInstanceId> {
        let mut blockers = self.occ.blockers(inst, catalog.size(inst.part).extent());
        if !blockers.is_empty() {
            let joined = self.joined_at(catalog, inst);
            blockers.retain(|b| !joined.contains(b) && !self.threaded(catalog, inst, &joined, *b));
        }
        self.spare_untouched(catalog, inst, &[], &mut blockers);
        blockers
    }

    /// Whether `inst` only touches `other` where both are on one pin or one
    /// axle, face to face: a beam put over a pin standing in another beam,
    /// a bush pushed along an axle against the beam it goes through.
    ///
    /// Occupancy's boxes are whole plates tall, and a beam is two and a half:
    /// its box is a plate taller than the beam, and two beams on one pin
    /// overlap by the difference. That overlap is not the parts running into
    /// each other, and a seat the snap made was refused for it. Anything
    /// more than that slack still counts — a beam sunk into another is.
    fn threaded(&self, catalog: &Catalog, inst: &PartInstance, joined: &[PartInstanceId], other: PartInstanceId) -> bool {
        /// Half a plate: what rounding a part's height to plates adds to it,
        /// once for each of the two.
        const SLACK: i32 = 6;
        let Some(o) = self.model.get(other) else { return false };
        let (lo, hi) = inst.bounds(catalog.size(inst.part).extent());
        let (olo, ohi) = o.bounds(catalog.size(o.part).extent());
        let overlap = (hi.x.min(ohi.x) - lo.x.max(olo.x))
            .min(hi.y.min(ohi.y) - lo.y.max(olo.y))
            .min(hi.z.min(ohi.z) - lo.z.max(olo.z));
        if overlap > SLACK {
            return false;
        }
        let threads = |m: &connect::Mate| matches!(m.male.1, litor_ldraw::ConnectorKind::Pin | litor_ldraw::ConnectorKind::Axle);
        let theirs: Vec<litor_snap::Socket> = self.sockets.of_owner(other).map(|(_, s)| *s).collect();
        connect::joins(&self.sockets, &theirs).iter().filter(|m| threads(m)).any(|m| {
            let partner = if m.male.0 == other { m.female.0 } else { m.male.0 };
            joined.contains(&partner)
        })
    }

    /// The parts `inst` would be joined to by a connector, where it is: a
    /// clip on a bar, a pin in a beam's hole, a brick on studs.
    ///
    /// **Joined is not in the way.** A clip's box takes in the bar it grips
    /// and a pin's the beam it is in, and boxes are all occupancy sees; a
    /// placement the snap seated used to be refused for the joint it made.
    /// The pair is exempt as [`Workspace::collisions`] exempts a confirmed
    /// relation, and anything else the part runs into still counts.
    pub fn joined_at(&self, catalog: &Catalog, inst: &PartInstance) -> Vec<PartInstanceId> {
        let local = connect::PartConnectors::connectors(catalog, inst.part);
        let sockets = connect::world_sockets(inst, &local);
        let mut out: Vec<PartInstanceId> = connect::joins(&self.sockets, &sockets)
            .into_iter()
            .flat_map(|m| [m.male.0, m.female.0])
            .filter(|id| *id != inst.id)
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Where a part would go if it were snapped onto what is already there.
    ///
    /// This is the connection engine's answer rather than the grid's: it seats
    /// connectors against connectors, so it can put a pin in a hole or a brick
    /// on a bracket, neither of which the grid can express. `None` means
    /// nothing in reach would take the part — the caller falls back to
    /// [`resolve_placement`], which drops it on the nearest surface.
    pub fn resolve_snap(
        &self,
        catalog: &Catalog,
        ray: &pick::Ray,
        part: PartId,
        allow: litor_snap::Allowed,
    ) -> Option<SnapPlacement> {
        self.resolve_snap_with(catalog, ray, part, allow, None, 0)
    }

    /// Where a part held as `held` would snap: held that way first, and only
    /// when nothing in reach takes it so, turned to meet a joint — when
    /// `may_turn`, which is Settings › Build's to say. This is what the
    /// pointer does in BUILD.
    ///
    /// Turned, a pin or a beam keeps as much of how it was held as the joint
    /// leaves it: of the turns that make the same joint equally well, the
    /// one that runs least into the model, then the one that keeps its
    /// length where it was, then the one that lies flat rather than stands
    /// up, then the least turn from `held`. A beam put onto a pin sticking
    /// out of a brick's side lies along the brick, not up into the air.
    ///
    /// `slide` is half studs along an axle from where the seat would be — an
    /// axle in a hole, a part on an axle; the arrow keys, while placing.
    ///
    /// **Held, but not off what is pointed at.** Held as it is, a part takes
    /// whatever in reach it fits — and a plate held flat, pointed at a stud
    /// on a brick's side, fitted the studs on top beside it; a handle held
    /// along X, pointed at a clip standing up, went onto the clip's plate by
    /// its studs. When what it fits held is not on the pointer — more than
    /// `ON_POINTER` off its line — the part is turned to see what it fits
    /// then, and turned is what is meant when that is on what the pointer
    /// is on ([`litor_snap::AIM_LDU`]) and `NEARER` nearer it. A stud a
    /// 1 x 1 brick has on top is a stud's width from the one on its side,
    /// and both are near a pointer on either: nearer is what tells them.
    ///
    /// The turned search costs a lattice's 24 turns: 13 ms for a 2 x 4
    /// brick over the Voltron sample at its usual reach, against 0.3 held.
    /// Asked only because held is off the pointer, for a part of studs and
    /// tubes alone — the dear one, a brick's sixteen connectors turned 24
    /// ways — it is not asked when no stud or tube is about the pointer,
    /// and looks no further than `TURNED_REACH` from it when one is: only a
    /// joint about there could win. A pin's, an axle's, a bar's seats are
    /// along lines that run out of that, and are few.
    pub fn resolve_snap_turning(
        &self,
        catalog: &Catalog,
        ray: &pick::Ray,
        part: PartId,
        held: Orientation,
        may_turn: bool,
        slide: i32,
    ) -> Option<SnapPlacement> {
        /// What the pointer is on, held: a stud's radius off its line.
        const ON_POINTER: f32 = 6.0;
        /// How much nearer the pointer turned must be than held to win.
        const NEARER: f32 = 4.0;
        /// How far from the cursor the turned search looks when held fits
        /// something already: a joint further off is no nearer the pointer.
        const TURNED_REACH: f32 = 30.0;
        let as_held = self.resolve_snap_aimed(catalog, ray, part, litor_snap::Allowed::Only(held), Some(held), slide, None);
        // A pin held so that it can only go into the hole pointed at from
        // the hole's far face — a tile's pin pointing down, aimed at a
        // beam's hole from underneath — went in from the top, the tile on
        // the far side of the beam from the builder. Turned, it goes in
        // from the face pointed at, and that is what is meant.
        let far = may_turn && as_held.as_ref().is_some_and(|(p, _)| self.pin_from_far_face(catalog, part, p, ray.origin));
        // A part with an axle, held so that the axle cannot go into the hole
        // pointed at: what it fits held is not by the axle — the studs of a
        // hollow stud that has the cross in it, a pin at the other end of an
        // axle pin, a bar read off its shaft — and the pointer is as much on
        // the axle hole, or more. Held is not the answer the pointer asks for
        // while the part, turned, has its axle in the hole the pointer is on.
        if may_turn && !far && as_held.as_ref().is_some_and(|(p, aimed)| *aimed <= ON_POINTER && p.joint.is_some_and(|j| j.mine != litor_ldraw::ConnectorKind::Axle)) {
            let axle = |p: &SnapPlacement| p.joint.is_some_and(|j| (j.mine, j.theirs) == (litor_ldraw::ConnectorKind::Axle, litor_ldraw::ConnectorKind::AxleHole));
            if connect::PartConnectors::connectors(catalog, part).iter().any(|c| c.kind == litor_ldraw::ConnectorKind::Axle) {
                let turned = self.resolve_snap_aimed(catalog, ray, part, litor_snap::Allowed::Any, Some(held), slide, None);
                if let (Some((_, held_aim)), Some((turned, turned_aim))) = (&as_held, turned) {
                    if axle(&turned) && turned_aim <= litor_snap::AIM_LDU && turned_aim < *held_aim {
                        return Some(turned);
                    }
                }
            }
        }
        // A Technic seat held as it is, on the pointer, and refused under
        // Prevent: the part rolled about the same joint, or put in by
        // another of its holes, may fit where this does not. Turned is the
        // answer only when it is the same joint on the same part, valid and
        // on the pointer; otherwise held stands, shown red as before.
        if may_turn && !far {
            if let Some((refused, held_aim)) = as_held.as_ref().filter(|(p, aimed)| !p.valid && *aimed <= ON_POINTER && p.joint.is_some_and(|j| technic_joint(j.mine))) {
                let joint = refused.joint;
                let turned = self.resolve_snap_aimed(catalog, ray, part, litor_snap::Allowed::Any, Some(held), slide, None);
                if let Some((turned, turned_aim)) = turned
                    && turned.valid
                    && turned_aim <= litor_snap::AIM_LDU
                    && turned_aim <= *held_aim + NEARER
                    && turned.joint.zip(joint).is_some_and(|(t, h)| (t.mine, t.theirs, t.onto) == (h.mine, h.theirs, h.onto))
                {
                    return Some(turned);
                }
            }
        }
        // A pattern of pins or holes held so that only some of them land: a
        // hub's three pins over a wheel's three pin holes, held the way up
        // that two of them fit (the pattern is its own mirror image) and
        // the third stands on the wheel's face. The seat that lands all of
        // them is the one meant, when it is the same joint on the same part
        // on the pointer, and no worse for Prevent than held is.
        if may_turn && !far {
            if let Some((held_seat, held_aim)) = as_held.as_ref().filter(|(p, aimed)| *aimed <= litor_snap::AIM_LDU && p.joint.is_some_and(|j| technic_joint(j.mine))) {
                let joint = held_seat.joint;
                let lines = joint.map_or(0, |j| pattern_size(catalog, part, j.mine));
                if (2..=PATTERN_MAX).contains(&lines) && held_seat.joints < lines {
                    let turned = self.resolve_snap_aimed(catalog, ray, part, litor_snap::Allowed::Any, Some(held), slide, None);
                    if let Some((turned, turned_aim)) = turned
                        && turned.joints > held_seat.joints
                        && (turned.valid || !held_seat.valid)
                        && turned_aim <= litor_snap::AIM_LDU
                        && turned_aim <= *held_aim + NEARER
                        && turned.joint.zip(joint).is_some_and(|(t, h)| (t.mine, t.theirs, t.onto) == (h.mine, h.theirs, h.onto))
                    {
                        return Some(turned);
                    }
                }
            }
        }
        if !may_turn || (!far && as_held.as_ref().is_some_and(|(_, aimed)| *aimed <= ON_POINTER)) {
            return as_held.map(|(p, _)| p);
        }
        if far {
            let turned = self.resolve_snap_aimed(catalog, ray, part, litor_snap::Allowed::Any, Some(held), slide, None);
            let near = |(p, aimed): &(SnapPlacement, f32)| {
                *aimed <= litor_snap::AIM_LDU && p.joint.is_some_and(|j| j.mine == litor_ldraw::ConnectorKind::Pin) && !self.pin_from_far_face(catalog, part, p, ray.origin)
            };
            return match (as_held, turned) {
                (held, Some(turned)) if near(&turned) && (turned.0.valid || !held.is_some_and(|(h, _)| h.valid)) => Some(turned.0),
                (held, turned) => held.or(turned).map(|(p, _)| p),
            };
        }
        let studs_only = connect::PartConnectors::connectors(catalog, part)
            .iter()
            .all(|c| matches!(c.kind, litor_ldraw::ConnectorKind::Stud | litor_ldraw::ConnectorKind::StudTube));
        let reach = as_held.as_ref().and(studs_only.then_some(TURNED_REACH));
        if reach.is_some() {
            let cursor = match self.pick_box(catalog, ray) {
                Some(hit) => ray.origin + ray.dir * hit.t,
                None => pick::ground_hit(ray)?,
            };
            if self.sockets.near(cursor, litor_snap::AIM_LDU).is_empty() {
                return as_held.map(|(p, _)| p);
            }
        }
        let turned = self.resolve_snap_aimed(catalog, ray, part, litor_snap::Allowed::Any, Some(held), slide, reach);
        match (as_held, turned) {
            (Some((held, held_aim)), Some((turned, turned_aim))) => {
                // Turned is what is meant when it is on the pointer and
                // nearer it than held, refused under Prevent or not: held
                // is off the pointer by more than `ON_POINTER` here, or it
                // would have been returned above, and a seat that fits
                // somewhere else is no answer to where the pointer is — a
                // cannon's beam holes held beside the pin it was aimed at,
                // a part's tubes on the studs a stud and a half off it.
                // The seat the pointer is on is shown, red if Prevent
                // refuses it. (The wheel with pin holes round its hub,
                // aimed at an axle in a beam, is not turned onto it by one
                // of them: that is the engine's, which tries the part's
                // other holes and the roll about the joint before it gives
                // a seat up.)
                let nearer = turned_aim <= litor_snap::AIM_LDU && turned_aim + NEARER < held_aim;
                // Held refused, the same joint on the same part turned
                // fits: that is the seat, as for a pointer on held.
                let same_joint = held.joint.zip(turned.joint).is_some_and(|(h, t)| technic_joint(h.mine) && (h.mine, h.theirs, h.onto) == (t.mine, t.theirs, t.onto));
                let fits_turned = !held.valid && turned.valid && same_joint && turned_aim <= litor_snap::AIM_LDU && turned_aim <= held_aim + NEARER;
                Some(if nearer || fits_turned { turned } else { held })
            }
            (held, turned) => held.or(turned).map(|(p, _)| p),
        }
    }

    fn resolve_snap_with(
        &self,
        catalog: &Catalog,
        ray: &pick::Ray,
        part: PartId,
        allow: litor_snap::Allowed,
        held: Option<Orientation>,
        slide: i32,
    ) -> Option<SnapPlacement> {
        self.resolve_snap_aimed(catalog, ray, part, allow, held, slide, None).map(|(p, _)| p)
    }

    /// The same, with how far the joint made is from what the pointer is
    /// on: see [`litor_snap::Snap::aimed`]. `reach` narrows how far from
    /// the cursor it looks, from the engine's own default.
    #[allow(clippy::too_many_arguments)]
    fn resolve_snap_aimed(
        &self,
        catalog: &Catalog,
        ray: &pick::Ray,
        part: PartId,
        allow: litor_snap::Allowed,
        held: Option<Orientation>,
        slide: i32,
        reach: Option<f32>,
    ) -> Option<(SnapPlacement, f32)> {
        let extent_of = |p| catalog.size(p).extent();
        let under = self.pick_box(catalog, ray);
        let cursor = match under {
            Some(hit) => ray.origin + ray.dir * hit.t,
            None => pick::ground_hit(ray)?,
        };
        // What the faces of the part the cursor is on say, when the engine
        // asks: how far in the line first meets one. In the line's own length
        // along the ray, as the engine measures. Only that part is asked:
        // what lies behind it is hidden by it.
        let surface = |owner: PartInstanceId| {
            if under.map(|h| h.id) != Some(owner) {
                return None;
            }
            self.sight_depth(catalog, ray, owner).map(|t| t * ray.dir.length())
        };

        let local = connect::PartConnectors::connectors(catalog, part);
        let (lo, hi) = catalog.mesh(part).bounds();
        let (lo, hi) = (glam::Vec3::from(lo), glam::Vec3::from(hi));
        let params = litor_snap::Params {
            allow,
            sight: Some((ray.origin, ray.dir)),
            centre: Some((lo + hi) * 0.5),
            slide,
            ..Default::default()
        };
        let params = litor_snap::Params { radius: reach.unwrap_or(params.radius), ..params };
        let found = litor_snap::candidates_through(&local, &self.sockets, cursor, params, &surface);
        let best = found.first()?;

        // With how far into what is already there it runs: the volume its box
        // shares with theirs, in cubic LDU.
        // Whether it is valid is asked only when `check`: it is the dear
        // part, and of the ties only the one chosen needs it.
        let place = |snap: &litor_snap::Snap, check: bool| {
            // Most connectors sit on the lattice, and a seated placement is a
            // whole number of LDU: rounding turns float arithmetic back into
            // the position the model stores. A part with one off it is put
            // where the joint puts it, off the grid; see `exact`. Whether it
            // fits is asked of where it will be.
            let pos = Pos::new(
                snap.translation.x.round() as i32,
                snap.translation.y.round() as i32,
                snap.translation.z.round() as i32,
            );
            let turned = match snap.rotation {
                // Off the lattice: the rotation as it is, exact for the joint
                // it was worked out for.
                Some(m) => litor_model::Transform { cols: [m.x_axis.to_array(), m.y_axis.to_array(), m.z_axis.to_array(), [0.0; 3]] },
                None => litor_model::Transform::from_grid(Pos::new(0, 0, 0), snap.orientation),
            };
            let exact = litor_model::Placement::from_transform(turned.translated(snap.translation));
            let mut probe = PartInstance::on_grid(
                PartInstanceId(u64::MAX),
                part,
                0,
                pos,
                snap.orientation,
                StepId::FIRST,
            );
            probe.placement = exact;
            let blockers = self.occ.blockers(&probe, extent_of(part));
            let (lo, hi) = probe.bounds(extent_of(part));
            let into: i64 = blockers
                .iter()
                .filter_map(|b| self.model.get(*b))
                .map(|other| {
                    let (olo, ohi) = other.bounds(extent_of(other.part));
                    let span = |a0: i32, a1: i32, b0: i32, b1: i32| i64::from((a1.min(b1) - a0.max(b0)).max(0));
                    span(lo.x, hi.x, olo.x, ohi.x) * span(lo.y, hi.y, olo.y, ohi.y) * span(lo.z, hi.z, olo.z, ohi.z)
                })
                .sum();
            // Valid when all it runs into is what it is joined to; the
            // volume above still counts that, which is what tells a hinge
            // folded into its fork from one laid out flat.
            let valid = blockers.is_empty() || (check && !self.is_blocked(catalog, &probe));
            let placement = SnapPlacement {
                pos,
                orient: snap.orientation,
                exact,
                valid,
                joints: snap.joints,
                freedom: snap.freedom,
                joint: self.sockets.get(snap.primary.1).map(|theirs| SnapJoint {
                    mine: snap.kinds.0,
                    theirs: snap.kinds.1,
                    onto: theirs.owner,
                    slide_axis: snap.slide_axis,
                }),
            };
            (placement, into)
        };
        // What ties with the best is the same joint made another way: a
        // hinge's half rolled about its line, a bar put in by its other end.
        // The engine cannot tell those apart; the one of them that runs least
        // into what is there is the one a builder means — the hinge laid out
        // flat, not folded into its other half. A clip and a pin run into
        // their part's box whichever way, so it is the least, not the none.
        let technic = litor_snap::technic::is_technic(best.kinds.0);
        let ties = found
            .iter()
            .take_while(|s| s.joints == best.joints && (s.score - best.score).abs() < if technic { 1e-3 } else { 1e-4 });
        let ranked: Vec<&litor_snap::Snap> = if technic {
            // Then, a Technic joint being turned to be made: what keeps
            // most of how the part was held.
            let keep = turn_kept(held, lo, hi);
            let mut ranked: Vec<_> = ties
                .map(|s| {
                    let (_, into) = place(s, false);
                    let joint = s.orientation.apply_f32(local[s.primary.0].axis);
                    (s, into, keep(s.orientation, joint))
                })
                .collect();
            ranked.sort_by(|a, b| a.1.cmp(&b.1).then(a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal)));
            ranked.into_iter().map(|(s, ..)| s).collect()
        } else {
            let mut ranked: Vec<_> = ties.map(|s| (s, place(s, false).1)).collect();
            ranked.sort_by_key(|(_, into)| *into);
            ranked.into_iter().map(|(s, _)| s).collect()
        };
        let first = *ranked.first()?;
        let aimed = first.aimed;
        let chosen = place(first, true).0;
        if chosen.valid {
            return Some((chosen, aimed));
        }
        // A hole put over a pin sits flush on the collar, and a pin goes in
        // collar flush on the face — by where the library says the hole's
        // mouths are. A wheel's hub, a motor's or a panel's face round the
        // hole often stands a little proud of that mouth, and seated by the
        // mouth it is a couple of LDU into the beam the pin stands in, and
        // refused. It goes on as far as its body lets it: held off the face
        // by what stands proud, a LDU at a time. And when it runs into
        // something there, the same joint made rolled about the pin — a
        // tie — may fit where the first did not.
        //
        // Each place is asked of the boxes first, which is nearly free, and
        // only where they overlap of what the part would be joined to and
        // of the parts' faces, which is not: a few such questions in all,
        // as the pointer moves: three off a face, ten along an axle, where
        // every place beside the beam the axle is in overlaps its box.
        let mut checks: usize = if best.slide_axis.is_some() { 10 } else { 3 };
        let mut fits = |s: &litor_snap::Snap| -> Option<SnapPlacement> {
            let boxes = place(s, false).0;
            if boxes.valid {
                return Some(boxes);
            }
            if checks == 0 {
                return None;
            }
            checks -= 1;
            Some(place(s, true).0).filter(|p| p.valid)
        };
        if technic && best.slide_axis.is_none() {
            /// How far off the face the first is held at most: what a hub
            /// stands proud of its mouth by, as the library draws it, less
            /// what a fit allows.
            const PROUD: i32 = 3;
            if let Some(out) = self.off_the_face(first, &local) {
                for k in 1..=PROUD {
                    let moved = litor_snap::Snap { translation: first.translation + out * k as f32, ..*first };
                    if let Some(p) = fits(&moved) {
                        return Some((p, aimed));
                    }
                }
            }
            for s in ranked.iter().skip(1).filter(|s| s.orientation != first.orientation) {
                if let Some(p) = fits(s) {
                    return Some((p, s.aimed));
                }
            }
        }
        // A part on an axle that would run into something there slides
        // along it, to the nearest place it fits: what is meant by aiming at
        // the axle beside the beam it is in.
        if best.slide_axis.is_some() {
            /// How many places along it are looked at: every half stud of
            /// a 12L axle.
            const ALONG: usize = 24;
            let along = found
                .iter()
                .filter(|s| s.primary.1 == best.primary.1 && s.orientation == best.orientation && s.joints == best.joints)
                .take(ALONG)
                .find_map(&mut fits);
            if let Some(fits) = along {
                return Some((fits, aimed));
            }
        }
        // Still refused: the same thing in the model taken another way —
        // by another of the part's holes, or the part turned another way
        // about the joint — no worse by more than a joint. A wheel with pin
        // holes round its hub went onto the axle turned, by one of those,
        // into the beam; by its hub it fits.
        let others = found
            .iter()
            .filter(|s| s.primary.1 == best.primary.1 && s.score >= best.score - 10.0 && !std::ptr::eq(*s, first))
            .take(32)
            .find_map(&mut fits);
        if let Some(p) = others {
            return Some((p, aimed));
        }
        if technic && let Some(p) = self.seat_further(catalog, part, &found, best, first, &local, &place) {
            return Some((p, aimed));
        }
        Some((chosen, aimed))
    }

    /// Every seat of a Technic joint tried so far is refused: look past the
    /// ones nearest the best before giving up, as far as a hover can afford
    /// (`FACE_TESTS` of the parts' faces in all; the boxes, which cost next
    /// to nothing, are asked of every seat).
    ///
    /// * **Another seat of the same joint** — the part's other holes, the
    ///   part rolled about the joint — in the order the engine ranked them,
    ///   whatever of the budget the first look left.
    /// * **A part on an axle slid** along it to where it fits: the places
    ///   nearest the first look at first, then a gallop out along the axle
    ///   (1, 2, 4, 8 places on) and a bisection back to the nearest that
    ///   fits — where a long part's body takes in many places beside the
    ///   beam before it is clear.
    /// * **A hub stood proud**: a pin hole over a pin, or a pin in a hole,
    ///   lifted off the face along the joint by as little as clears what it
    ///   runs into, up to `LIFT` LDU and as far as the model still counts it
    ///   joined — a wheel's hub, a chain tread's, a panel's boss stand out
    ///   past the hole's mouth by more than `PROUD`.
    ///
    /// None of it asks less of the faces than a placement is asked: a seat
    /// that runs into a part is refused whatever else is tried.
    fn seat_further(
        &self,
        catalog: &Catalog,
        part: PartId,
        found: &[litor_snap::Snap],
        best: &litor_snap::Snap,
        first: &litor_snap::Snap,
        local: &[litor_snap::LocalSocket],
        place: &dyn Fn(&litor_snap::Snap, bool) -> (SnapPlacement, i64),
    ) -> Option<SnapPlacement> {
        /// How many face tests are made, in all.
        const FACE_TESTS: usize = 18;
        /// Of them, how many go on other holes and other rolls.
        const ALTERNATIVES: usize = 8;
        /// How far a hub may stand proud of the hole's mouth, LDU.
        const LIFT: i32 = 12;
        let mut tests = FACE_TESTS;
        let mut asked = |s: &litor_snap::Snap, tests: &mut usize| -> Option<SnapPlacement> {
            let boxes = place(s, false).0;
            if boxes.valid {
                return Some(boxes);
            }
            if *tests == 0 {
                return None;
            }
            *tests -= 1;
            Some(place(s, true).0).filter(|p| p.valid)
        };
        let mut same: Vec<(&litor_snap::Snap, i64)> = found
            .iter()
            .filter(|s| s.primary.1 == best.primary.1 && s.kinds == best.kinds && s.score >= best.score - 10.0)
            .take(256)
            .map(|s| (s, 0))
            .collect();
        // The boxes of every seat first: free. What each runs into by box,
        // for the order they are asked of the faces in: the least first.
        for (s, into) in &mut same {
            let (boxes, volume) = place(s, false);
            if boxes.valid {
                return Some(boxes);
            }
            *into = volume;
        }
        // Each way round once, the least by box first, before any is tried
        // by another of the part's holes: a roll about the pin changes
        // what the body runs into far more than a hole a stud along does,
        // and what a box overlaps is no sure sign of what the faces do.
        {
            let mut seen: Vec<(litor_model::Orientation, usize)> = Vec::new();
            let mut round: Vec<usize> = Vec::with_capacity(same.len());
            for (s, _) in &same {
                match seen.iter_mut().find(|(o, _)| *o == s.orientation) {
                    Some((_, n)) => {
                        round.push(*n);
                        *n += 1;
                    }
                    None => {
                        seen.push((s.orientation, 1));
                        round.push(0);
                    }
                }
            }
            let mut keyed: Vec<_> = same.drain(..).zip(round).collect();
            // A part on an axle has a seat at every place along it: the least
            // by box first, which is the furthest off the beam; a pin's seats
            // are the part's ways round and its holes.
            if best.slide_axis.is_some() {
                keyed.sort_by_key(|((_, into), round)| (*into, *round));
            } else {
                keyed.sort_by_key(|((_, into), round)| (*round, *into));
            }
            same.extend(keyed.into_iter().map(|(s, _)| s));
        }
        let same_seat = |a: &litor_snap::Snap, b: &litor_snap::Snap| a.orientation == b.orientation && a.translation.distance(b.translation) < 0.01;
        if let Some(axis) = best.slide_axis {
            // Along the axle, nearest the first look at first.
            let mut along: Vec<&litor_snap::Snap> = same.iter().map(|(s, _)| *s).filter(|s| s.orientation == first.orientation).collect();
            along.sort_by(|a, b| {
                let (da, db) = ((a.translation - first.translation).dot(axis).abs(), (b.translation - first.translation).dot(axis).abs());
                da.total_cmp(&db)
            });
            let mut hit: Option<(usize, SnapPlacement)> = None;
            let mut failed = 0;
            let mut at = 1;
            while at < along.len() && tests > 0 {
                if let Some(p) = asked(along[at], &mut tests) {
                    hit = Some((at, p));
                    break;
                }
                failed = at;
                at = if at < 3 { at + 1 } else { at * 2 };
            }
            if let Some((mut found_at, mut found_p)) = hit {
                // Back towards the nearest that fits.
                let mut lo = failed;
                while found_at > lo + 1 && tests > 0 {
                    let mid = (lo + found_at) / 2;
                    match asked(along[mid], &mut tests) {
                        Some(p) => (found_at, found_p) = (mid, p),
                        None => lo = mid,
                    }
                }
                return Some(found_p);
            }
        }
        // Another hole, another roll: the seats that run into the least by
        // box first.
        let mut spent = 0;
        for (s, _) in same.iter().filter(|(s, _)| !same_seat(s, first)) {
            if spent >= ALTERNATIVES.min(tests) {
                break;
            }
            let before = tests;
            if let Some(p) = asked(s, &mut tests) {
                return Some(p);
            }
            spent += before - tests;
        }
        // A hub stood proud: of the first seat, then of the two the boxes
        // like most.
        if best.slide_axis.is_none()
            && let Some(theirs) = self.sockets.get(first.primary.1).map(|t| t.owner)
        {
            let seats = std::iter::once(first).chain(same.iter().map(|(s, _)| *s).filter(|s| !same_seat(s, first)).take(2));
            for seat in seats {
                let Some(out) = self.off_the_face(seat, local) else { continue };
                let moved = |k: i32| litor_snap::Snap { translation: seat.translation + out * k as f32, ..*seat };
                let joined = |k: i32| {
                    let p = place(&moved(k), false).0;
                    let mut probe = PartInstance::on_grid(PartInstanceId(u64::MAX), part, 0, p.pos, p.orient, StepId::FIRST);
                    probe.placement = p.exact;
                    self.joined_at(catalog, &probe).contains(&theirs)
                };
                // Furthest it can be lifted and still be on the pin.
                let Some(top) = (1..=LIFT).rev().find(|k| joined(*k)) else { continue };
                if tests == 0 {
                    break;
                }
                // The face test at the top first: when it is refused there
                // no lift in between fits, as a lift only clears more.
                let Some(mut got) = asked(&moved(top), &mut tests) else { continue };
                let (mut lo, mut hi) = (0, top);
                while hi > lo + 1 && tests > 0 {
                    let mid = (lo + hi) / 2;
                    match asked(&moved(mid), &mut tests) {
                        Some(p) => (hi, got) = (mid, p),
                        None => lo = mid,
                    }
                }
                return Some(got);
            }
        }
        None
    }

    /// Whether `placement` puts a pin of `part` into a hole of what it
    /// goes into from the face away from `eye`: the pin pointing towards
    /// the builder out of the hole it is in, which it went into from the
    /// other side.
    fn pin_from_far_face(&self, catalog: &Catalog, part: PartId, placement: &SnapPlacement, eye: glam::Vec3) -> bool {
        use litor_ldraw::ConnectorKind::{AxleHole, Pin, PinHole};
        let Some(joint) = placement.joint.filter(|j| j.mine == Pin && matches!(j.theirs, PinHole | AxleHole)) else { return false };
        let at = placement.pos.to_vec3();
        let pins: Vec<(glam::Vec3, glam::Vec3)> = connect::PartConnectors::connectors(catalog, part)
            .iter()
            .filter(|c| c.kind == Pin)
            .map(|c| (placement.orient.apply_f32(c.pos) + at, placement.orient.apply_f32(c.axis).normalize_or_zero()))
            .collect();
        self.sockets.of_owner(joint.onto).filter(|(_, s)| matches!(s.kind, PinHole | AxleHole)).find_map(|(_, hole)| {
            let middle = hole.pos + hole.axis * hole.middle;
            pins.iter().find_map(|(start, axis)| {
                // The hole's middle on the half, from its collar: a thin
                // beam's hole is half as deep as the half that goes
                // through it.
                let d = middle - *start;
                let along = d.dot(*axis);
                let in_it = axis.dot(hole.axis).abs() > 0.98
                    && (d - *axis * along).length() <= 1.5
                    && (0.5..=litor_snap::technic::PIN_HALF).contains(&along);
                in_it.then(|| axis.dot(eye - middle) > 0.0)
            })
        })
        .unwrap_or(false)
    }

    /// Which way a part seated by a Technic joint comes off the face it is
    /// flush on, along the joint: a hole over a pin up the pin, from its
    /// collar to its tip; a pin in a hole back out of it, the way it went
    /// in. `None` for any other joint — an axle slides instead.
    fn off_the_face(&self, snap: &litor_snap::Snap, local: &[litor_snap::LocalSocket]) -> Option<glam::Vec3> {
        use litor_ldraw::ConnectorKind::{AxleHole, Pin, PinHole};
        match snap.kinds {
            (PinHole | AxleHole, Pin) => self.sockets.get(snap.primary.1).map(|pin| pin.axis),
            (Pin, PinHole | AxleHole) => local.get(snap.primary.0).map(|pin| -snap.orientation.apply_f32(pin.axis)),
            _ => None,
        }
    }

    /// Slide a part `steps` half studs along the axle it is on, or the axle
    /// through the hole it is in: the arrow keys on a part that slides.
    ///
    /// Refused, as a move is, when it would run into anything it is not
    /// joined to — and when it would come off what it slides on, which a
    /// slide never does: past the end, it is a move, and the Move tool's.
    pub fn slide_part(&mut self, catalog: &Catalog, id: PartInstanceId, steps: i32) -> Result<(), BuildError> {
        let inst = self.model.get(id).ok_or(BuildError::NotFound(id))?.clone();
        let (axis, partner) = self.slide_of(catalog, &inst).ok_or(BuildError::DoesNotSlide(id))?;
        let by = axis * steps as f32 * litor_snap::technic::SLIDE_STEP;
        let to = litor_model::Placement::from_transform(inst.transform().translated(by));
        let moved = PartInstance { placement: to, ..inst.clone() };
        if !self.joined_at(catalog, &moved).contains(&partner) {
            return Err(BuildError::DoesNotSlide(id));
        }
        self.transform_many(catalog, &[(id, to)])
    }

    /// The axle a part slides along where it is, and the part it slides on:
    /// a world direction on the lattice and that part. `None` when nothing
    /// it is joined to lets it slide.
    pub fn slide_of(&self, catalog: &Catalog, inst: &PartInstance) -> Option<(glam::Vec3, PartInstanceId)> {
        let local = connect::PartConnectors::connectors(catalog, inst.part);
        let sockets = connect::world_sockets(inst, &local);
        connect::joins(&self.sockets, &sockets)
            .into_iter()
            .filter(|m| m.freedom.slides() && m.male.1 == litor_ldraw::ConnectorKind::Axle)
            .filter_map(|m| {
                let other = if m.male.0 == inst.id { m.female.0 } else { m.male.0 };
                (other != inst.id).then_some((m.axis.normalize_or_zero(), other))
            })
            .find(|(axis, _)| axis.length() > 0.5)
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Everything that has happened since this was last called.
    ///
    /// Empty when the journal overflowed, which the caller is expected to
    /// handle by diffing instead rather than by treating it as "nothing
    /// changed".
    pub fn take_journal(&mut self) -> Vec<Edit> {
        std::mem::take(&mut self.journal)
    }

    /// Whether the journal is still a complete account.
    pub fn journal_is_whole(&self) -> bool {
        self.journal.len() < JOURNAL_LIMIT
    }

    /// Write a pose into the parts.
    ///
    /// Posing is non-destructive until this is called; after it, the model
    /// *is* the posed model — which is what makes a pose exportable, savable
    /// and analysable. Every posed part becomes a free placement, because an
    /// arm bent 23 degrees is not on the build grid any more and pretending
    /// otherwise would round it silently.
    pub fn apply_pose(
        &mut self,
        catalog: &Catalog,
        posed: &std::collections::HashMap<PartInstanceId, litor_model::Transform>,
    ) {
        if posed.is_empty() {
            return;
        }
        // The same function the viewport, ANALYZE and PHOTO look through, so
        // baking is "adopt the view as the model" rather than a second way of
        // applying a pose that could drift from the first.
        let model = posed::posed_model(&self.model, posed);
        // Straight through `load_model`: the occupancy grid and the connector
        // index are both keyed on where the parts are, and every posed part
        // has moved.
        self.load_model(catalog, model);
    }

    /// Parts joined to nothing that a small move would join. See
    /// [`connect::seatings`].
    /// Every pair of parts with connectors between them, and what was
    /// decided about each. See [`connect::relations`].
    pub fn relations(&self) -> Vec<connect::Relation> {
        connect::relations(&connect::mates(&self.sockets))
    }

    /// Every pair of parts that run into each other.
    ///
    /// Boxes first, then the faces of the parts' bodies ([`surface`]): a box
    /// is a poor fit for a ball joint or a pin, and on a real model most box
    /// overlaps are parts that do not touch — so is a convex hull, for any
    /// part with a corner something else is built into.
    ///
    /// **Connected parts are exempt**, and so is anything in `exempt` — the
    /// rig's joints, say. A pin goes inside the beam it holds and a ball
    /// inside its socket: their shapes overlap because that is what a
    /// connection is, not because anything is wrong.
    pub fn collisions(
        &self,
        catalog: &Catalog,
        exempt: &std::collections::HashSet<(PartInstanceId, PartInstanceId)>,
    ) -> Vec<Collision> {
        let connected: std::collections::HashSet<(PartInstanceId, PartInstanceId)> = self
            .relations()
            .into_iter()
            .filter(|r| r.state == connect::RelationState::Confirmed)
            .map(|r| r.parts)
            .collect();
        let mut shapes = inspect::Shapes::new();
        let flex = self.model.flex_index();
        // By id once, rather than a search of the model per pair: that search
        // was most of what this cost at ten thousand parts.
        let by_id: std::collections::HashMap<PartInstanceId, &PartInstance> =
            self.model.iter().map(|i| (i.id, i)).collect();
        self.occ
            .overlapping_pairs()
            .into_iter()
            .filter(|(a, b, _)| !connected.contains(&(*a, *b)) && !exempt.contains(&(*a, *b)) && !flex.exempts(*a, *b))
            .filter_map(|(a, b, depth)| {
                let (ia, ib) = (*by_id.get(&a)?, *by_id.get(&b)?);
                let sa = inspect::shape(&mut shapes, catalog, ia.part);
                let sb = inspect::shape(&mut shapes, catalog, ib.part);
                inspect::bodies_meet(&sa, ia, &sb, ib).then(|| inspect::collision((a, b), depth))
            })
            .collect()
    }

    pub fn seatings(&self) -> Vec<connect::Seating> {
        connect::seatings(&self.sockets)
    }

    /// The same, honouring the builder's decisions: a rejected pair is not
    /// offered. See [`connect::seatings_except`].
    pub fn seatings_with(&self, decisions: &decisions::Decisions) -> Vec<connect::Seating> {
        connect::seatings_except(&self.sockets, decisions)
    }

    /// Move those parts into their connections, leaving rejected pairs
    /// alone. Returns how many moved.
    pub fn seat_loose(&mut self, catalog: &Catalog, decisions: &decisions::Decisions) -> usize {
        let moves = self.seatings_with(decisions);
        let mut posed = std::collections::HashMap::new();
        for s in &moves {
            if let Some(inst) = self.model.get(s.part) {
                let mut t = inst.transform();
                t.cols[3][0] += s.by.x;
                t.cols[3][1] += s.by.y;
                t.cols[3][2] += s.by.z;
                posed.insert(s.part, t);
            }
        }
        let n = posed.len();
        self.apply_pose(catalog, &posed);
        n
    }

    /// Move apart: the smallest move, in whole lattice steps along one axis,
    /// that takes `id` out of `other`. World LDU, or `None` when no move
    /// within reach does it.
    ///
    /// Six directions — a stud at a time across, a plate at a time up and
    /// down — each walked out until the two boxes no longer overlap. A move
    /// that leaves the part clear of everything wins over a shorter one that
    /// runs it into a third part; between equals, up comes first, because
    /// lifting a part off is what a builder's hand does.
    pub fn apart_move(&self, catalog: &Catalog, id: PartInstanceId, other: PartInstanceId) -> Option<glam::Vec3> {
        use litor_model::{LDU_PER_PLATE, LDU_PER_STUD};
        const REACH: i32 = 24;
        let inst = self.model.get(id)?;
        self.model.get(other)?;
        let extent = catalog.size(inst.part).extent();
        // Y is up.
        let steps = [
            glam::Vec3::new(0.0, LDU_PER_PLATE, 0.0),
            glam::Vec3::new(0.0, -LDU_PER_PLATE, 0.0),
            glam::Vec3::new(LDU_PER_STUD, 0.0, 0.0),
            glam::Vec3::new(-LDU_PER_STUD, 0.0, 0.0),
            glam::Vec3::new(0.0, 0.0, LDU_PER_STUD),
            glam::Vec3::new(0.0, 0.0, -LDU_PER_STUD),
        ];
        // (blocked by a third part, distance, move)
        let mut best: Option<(bool, f32, glam::Vec3)> = None;
        for step in steps {
            for k in 1..=REACH {
                let by = step * k as f32;
                let moved = PartInstance {
                    placement: litor_model::Placement::from_transform(inst.transform().translated(by)),
                    ..inst.clone()
                };
                let blockers = self.occ.blockers(&moved, extent);
                if blockers.contains(&other) {
                    continue;
                }
                let candidate = (!blockers.is_empty(), by.length(), by);
                let better = best.is_none_or(|(b, d, _)| (candidate.0, candidate.1) < (b, d));
                if better {
                    best = Some(candidate);
                }
                break;
            }
        }
        best.map(|(_, _, by)| by)
    }

    /// Disconnect: the move that takes `id` off `other` along the studs that
    /// join them, one lattice step clear. World LDU.
    ///
    /// Only for studs. A pin or an axle is joined along its whole length and
    /// has to be slid out by hand, so for those — and for two parts that are
    /// not joined, or joined along axes that disagree — this is `None`.
    pub fn disconnect_move(&self, id: PartInstanceId, other: PartInstanceId) -> Option<glam::Vec3> {
        use litor_model::{LDU_PER_PLATE, LDU_PER_STUD};
        use litor_ldraw::ConnectorKind;
        let joined: Vec<connect::Mate> = connect::mates(&self.sockets)
            .into_iter()
            .filter(|m| m.verdict == connect::Verdict::Confirmed)
            .filter(|m| (m.male.0 == id && m.female.0 == other) || (m.male.0 == other && m.female.0 == id))
            .collect();
        if joined.is_empty() || joined.iter().any(|m| m.male.1 != ConnectorKind::Stud) {
            return None;
        }
        // A stud points out of its part: the stud's part backs away against
        // it, the receiving part away along it.
        let out = |m: &connect::Mate| if m.male.0 == id { -m.axis } else { m.axis };
        let first = out(&joined[0]).normalize_or_zero();
        if first == glam::Vec3::ZERO || joined.iter().any(|m| out(m).normalize_or_zero().dot(first) < connect::MIN_ALIGNMENT) {
            return None;
        }
        // A plate along the height, a stud across.
        let step = if first.y.abs() >= connect::MIN_ALIGNMENT { LDU_PER_PLATE } else { LDU_PER_STUD };
        Some(first * step)
    }

    /// Work out where this model bends. See [`crate::rig`].
    pub fn rig(&self, catalog: &Catalog) -> rig::Rig {
        self.rig_held(catalog, None)
    }

    /// The same, with one part named as the piece that must not move.
    pub fn rig_held(&self, catalog: &Catalog, held: Option<PartInstanceId>) -> rig::Rig {
        self.rig_edited(catalog, held, &rig::RigEdits::default())
    }

    /// The same, with the builder's corrections to what auto-rigging found.
    pub fn rig_edited(
        &self,
        catalog: &Catalog,
        held: Option<PartInstanceId>,
        edits: &rig::RigEdits,
    ) -> rig::Rig {
        // Matched once, and read three ways.
        let mates = connect::mates(&self.sockets);
        let inserted: Vec<(PartInstanceId, PartInstanceId)> =
            connect::insertions_given(&self.model, &self.sockets, catalog, &mates)
                .iter()
                .map(|i| (i.stud, i.into))
                .collect();
        rig::auto_rig_connected(
            &self.model,
            catalog,
            &connect::welded_pairs_of(&mates),
            &inserted,
            &connect::turning_pairs_of(&mates),
            &connect::joint_pairs_of(&mates),
            held,
            edits,
        )
    }

    pub fn analyze(&self, catalog: &Catalog) -> Analysis {
        let mut out = analyze::analyze(&self.model, &self.occ, catalog);
        if out.ground_contacts > 0 {
            self.settle_onto_floor(catalog, &self.model, &mut out);
        }
        out
    }

    /// Weigh and balance the model **as a pose makes it look**.
    ///
    /// The view carries its own model and occupancy index, so this is the same
    /// measurement on different geometry rather than a second kind of
    /// analysis; a view built from an empty pose gives exactly what
    /// [`Workspace::analyze`] gives, and there is a test saying so.
    pub fn analyze_posed(&self, catalog: &Catalog, view: &posed::View) -> Analysis {
        self.analyze_posed_with(catalog, view, &[])
    }

    /// The same, plus what the rig knows.
    ///
    /// Balls, clips, bars and sockets are connectors only where a part draws
    /// them with the library's round primitives — see [`analyze::Joined`].
    /// The rig finds the rest by measuring pairs rather than parts, so a
    /// caller that already has a rig hands the pairs in and the connection
    /// graph is the better for it.
    pub fn analyze_posed_with(
        &self,
        catalog: &Catalog,
        view: &posed::View,
        also: &[analyze::Joined],
    ) -> Analysis {
        // The connector index this workspace keeps is for the model as built.
        // A posed view has moved parts, so it gets its own — connectivity on
        // a posed model is a question about where the parts are *now*.
        let sockets = connect::index_of(&view.model, catalog);
        let mut out = analyze::analyze_connected(
            &view.model,
            &view.occ,
            &sockets,
            catalog,
            &view.moved,
            also,
        );
        // Joined to nothing is not the same as touching nothing. A part
        // touching the model is held by contact — by a clip, a bar, a hole
        // the library does not mark — and only a part touching nothing at all
        // has nothing under it.
        let touching = {
            let mut cache = self.floor(catalog);
            let key = placements_key(&view.model, &out.floating);
            match &cache.touching {
                Some((at, found)) if *at == key => found.clone(),
                _ => {
                    let found = inspect::touching(catalog, &view.model, &out.floating, &mut cache.whole);
                    cache.touching = Some((key, found.clone()));
                    found
                }
            }
        };
        let (held, floating): (Vec<_>, Vec<_>) = out.floating.iter().partition(|id| touching.contains(id));
        out.floating = floating;
        out.held_by_contact = held;
        // And the model stands on its faces, not its boxes.
        if out.ground_contacts > 0 {
            self.settle_onto_floor(catalog, &view.model, &mut out);
        }
        out
    }

    // -- mutation -----------------------------------------------------------

    /// Place a part, recording the edit. Fails if the footprint is occupied.
    pub fn add_part(
        &mut self,
        catalog: &Catalog,
        part: PartId,
        color: u16,
        pos: Pos,
        orient: Orientation,
        step: StepId,
    ) -> Result<PartInstanceId, BuildError> {
        self.add_part_placed(catalog, part, color, litor_model::Placement::Grid { pos, orient }, step)
    }

    /// The same, placed as `placement` says: off the grid, where a snap
    /// seats a part by a fraction of an LDU ([`SnapPlacement::exact`]).
    pub fn add_part_placed(
        &mut self,
        catalog: &Catalog,
        part: PartId,
        color: u16,
        placement: litor_model::Placement,
        step: StepId,
    ) -> Result<PartInstanceId, BuildError> {
        let id = self.model.allocate_id();
        // A part belongs to the step that was open when it was placed; the
        // caller owns that choice, because only the UI knows which step the
        // builder is working in.
        let step = if self.model.step(step).is_some() { step } else { self.model.first_step() };
        let mut inst = PartInstance::on_grid(id, part, color, Pos::new(0, 0, 0), Orientation::IDENTITY, step);
        inst.placement = placement;
        // A part placed while an assembly is in focus belongs to it. Without
        // this every new part landed in the model itself, so building *into*
        // an assembly was impossible.
        if let Some(into) = self.building_into
            && self.model.submodels().iter().any(|s| s.id == into)
        {
            inst.submodel = into;
        }
        // What it is joined to by a connector is not in its way.
        let blockers = self.blockers_of(catalog, &inst);
        if !blockers.is_empty() && !self.allow_overlap {
            return Err(BuildError::Collision(blockers));
        }

        self.commit(catalog, Edit::Add(inst));
        Ok(id)
    }

    /// Delete a part — and, when it is a segment of a hose, the hose: one
    /// segment gone would tear it.
    pub fn remove_part(&mut self, catalog: &Catalog, id: PartInstanceId) -> Result<(), BuildError> {
        self.model.get(id).ok_or(BuildError::NotFound(id))?;
        let ids = self.model.whole(&[id]);
        self.guard(&ids, false)?;
        let edits = ids.iter().filter_map(|i| self.model.get(*i).cloned()).map(Edit::Remove).collect();
        if let Some(e) = Edit::of(edits) {
            self.commit(catalog, e);
        }
        Ok(())
    }

    /// Move and/or rotate a part. Fails if the destination is occupied.
    pub fn transform_part(
        &mut self,
        catalog: &Catalog,
        id: PartInstanceId,
        pos: Pos,
        orient: Orientation,
    ) -> Result<(), BuildError> {
        let inst = self.model.get(id).ok_or(BuildError::NotFound(id))?.clone();
        let to = litor_model::Placement::Grid { pos, orient };
        if inst.placement == to {
            return Ok(());
        }
        self.guard(&[id], true)?;
        let extent = catalog.size(inst.part).extent();

        // Test against the grid with the part lifted out, so it never blocks
        // itself when the old and new footprints overlap.
        let mut probe = self.occ.clone();
        probe.remove(&inst, extent);
        let moved = PartInstance { placement: to, ..inst.clone() };
        let blockers = probe.blockers(&moved, extent);
        if !blockers.is_empty() && !self.allow_overlap {
            return Err(BuildError::Collision(blockers));
        }

        let e = Edit::Transform { id, from: inst.placement, to };
        self.commit(catalog, e);
        Ok(())
    }

    // -- steps --------------------------------------------------------------
    //
    // Steps are structure, not geometry, so they do not pass through the
    // collision index — but they do bump the revision, because what is drawn
    // depends on which step is open.
    //
    // They are deliberately outside the undo history for now: the operations
    // are non-destructive (deleting a step keeps its parts, see
    // `Model::remove_step`) and mixing structural and geometric edits in one
    // linear history is a design decision that should be made once, properly.

    /// Put parts out of the way, or bring them back. Returns how many changed.
    ///
    /// Deliberately **not** undoable, for the reason written above about
    /// steps: this is structure, not geometry, and a linear history that mixes
    /// them means hiding six parts and then moving a brick costs six presses
    /// of undo before the one you meant. The obligation that comes with that
    /// choice is that hidden work must never become invisible *and* forgotten
    /// — hence `View ▸ Show all` and a count in the status bar.
    pub fn set_hidden(&mut self, ids: &[PartInstanceId], hidden: bool) -> usize {
        let mut n = 0;
        for id in ids {
            if let Some(inst) = self.model.get_mut(*id)
                && inst.hidden != hidden
            {
                inst.hidden = hidden;
                n += 1;
            }
        }
        if n > 0 {
            self.revision += 1;
        }
        n
    }

    /// Bring everything back. Returns how many were hidden.
    pub fn show_all(&mut self) -> usize {
        let ids: Vec<PartInstanceId> =
            self.model.iter().filter(|i| i.hidden).map(|i| i.id).collect();
        self.set_hidden(&ids, false)
    }

    pub fn hidden_count(&self) -> usize {
        self.model.iter().filter(|i| i.hidden).count()
    }

    // -- assemblies ----------------------------------------------------------
    //
    // Structure, like steps, and outside the undo history for the same reason.
    // Unlike steps, these had no way in at all: `Model::add_submodel` existed
    // and nothing called it, so an assembly could only ever arrive from a file.

    /// Make a new assembly, optionally inside another.
    pub fn add_submodel(
        &mut self,
        name: impl Into<String>,
        parent: Option<litor_model::SubmodelId>,
    ) -> litor_model::SubmodelId {
        let id = self.model.add_submodel(name, parent);
        self.revision += 1;
        id
    }

    pub fn rename_submodel(
        &mut self,
        id: litor_model::SubmodelId,
        name: impl Into<String>,
    ) -> bool {
        let done = self.model.rename_submodel(id, name);
        self.revision += u64::from(done);
        done
    }

    /// Move an assembly, with everything inside it, to sit inside another
    /// — or in the model itself, `SubmodelId::ROOT`. One undo step. A move
    /// that would put it inside itself is refused and changes nothing.
    pub fn reparent_submodel(
        &mut self,
        id: litor_model::SubmodelId,
        to: litor_model::SubmodelId,
    ) -> Result<(), BuildError> {
        self.model.can_reparent(id, to).map_err(BuildError::Reparent)?;
        let from = self.model.submodel(id).and_then(|s| s.parent);
        if from == Some(to) {
            return Ok(());
        }
        self.record_structural(Edit::SetSubmodelParent { id, from, to: Some(to) });
        Ok(())
    }

    /// Put parts into an assembly. Returns how many moved.
    pub fn set_part_submodel(
        &mut self,
        ids: &[PartInstanceId],
        to: litor_model::SubmodelId,
    ) -> usize {
        let moved = self.model.set_part_submodel(ids, to);
        if moved > 0 {
            self.revision += 1;
        }
        moved
    }

    /// Add a step to the end of the build.
    pub fn add_step(&mut self, name: impl Into<String>) -> StepId {
        // The id is minted here rather than inside `apply`, so a redo puts
        // *the same* step back — otherwise a part placed into it before the
        // undo would come back naming a step nothing has.
        let id = StepId(self.model.next_step_id());
        self.record_structural(Edit::AddStep {
            step: litor_model::Step { id, name: name.into(), note: String::new(), camera: None },
            at: self.model.steps().len(),
        });
        id
    }

    pub fn rename_step(&mut self, id: StepId, name: impl Into<String>) {
        let name = name.into();
        let Some(step) = self.model.steps().iter().find(|s| s.id == id) else { return };
        if step.name == name {
            return;
        }
        let from = step.name.clone();
        self.record_structural(Edit::RenameStep { id, from, to: name });
    }

    /// Remove a step. Its parts move to the neighbouring step; nothing is lost.
    pub fn remove_step(&mut self, id: StepId) -> bool {
        // A refused edit must not reach the history: there would be nothing
        // to undo, and the redo stack would have been cleared for nothing.
        if self.model.steps().len() < 2 {
            return false;
        }
        let Some(at) = self.model.step_index(id) else { return false };
        let Some(step) = self.model.steps().get(at).cloned() else { return false };
        // Captured *before* the removal, because the heir rule — parts go to
        // the step before, or the one after when the first step goes — cannot
        // be run backwards from the result.
        let moved: Vec<(PartInstanceId, StepId)> =
            self.model.iter().filter(|i| i.step == id).map(|i| (i.id, i.step)).collect();
        self.record_structural(Edit::RemoveStep { step, at, moved });
        true
    }

    pub fn move_step(&mut self, id: StepId, to: usize) -> bool {
        let Some(from) = self.model.step_index(id) else { return false };
        let to = to.min(self.model.steps().len().saturating_sub(1));
        if from == to {
            return false;
        }
        self.record_structural(Edit::MoveStep { id, from, to });
        true
    }

    /// Write a step's note. Undoable.
    pub fn set_step_note(&mut self, id: StepId, note: &str) -> bool {
        let Some(step) = self.model.step(id) else { return false };
        if step.note == note {
            return false;
        }
        let from = step.note.clone();
        self.record_structural(Edit::SetStepNote { id, from, to: note.to_owned() });
        true
    }

    /// Remember where a step is looked at from, or forget it. Undoable.
    pub fn set_step_camera(&mut self, id: StepId, camera: Option<[f32; 6]>) -> bool {
        let Some(step) = self.model.step(id) else { return false };
        let from = step.camera;
        if from == camera {
            return false;
        }
        self.record_structural(Edit::SetStepCamera { id, from, to: camera });
        true
    }

    /// Set what a part definition weighs in this model, in grams, or with
    /// `None` go back to the catalog's figure. Every instance of the part
    /// weighs it, and the change is one undo.
    ///
    /// `Ok(false)` when the weight is already that; an error, and nothing
    /// recorded, when the number is not a weight — zero, negative or not
    /// finite.
    pub fn set_part_weight(&mut self, part: PartId, grams: Option<f32>) -> Result<bool, InvalidWeight> {
        if grams.is_some_and(|g| !litor_model::is_weight(g)) {
            return Err(InvalidWeight);
        }
        let from = self.model.weight_override(part);
        if from == grams {
            return Ok(false);
        }
        self.record_structural(Edit::SetWeight { part, from, to: grams });
        Ok(true)
    }

    /// Move a part into another step.
    pub fn set_part_step(&mut self, id: PartInstanceId, step: StepId) -> bool {
        let Some(inst) = self.model.get(id) else { return false };
        if inst.step == step || self.model.step(step).is_none() {
            return false;
        }
        let from = inst.step;
        self.record_structural(Edit::SetPartStep { id, from, to: step });
        true
    }

    /// Split a step: `moving` — parts of it — go to a new step right after
    /// it. One edit, so one undo puts the step back whole. Refused unless
    /// some but not all of the step's parts move: a split that leaves either
    /// side empty is an empty step, not a split.
    pub fn split_step(&mut self, id: StepId, moving: &[PartInstanceId], name: impl Into<String>) -> Option<StepId> {
        let at = self.model.step_index(id)?;
        let in_step = self.model.parts_in_step(id).count();
        let moving: Vec<PartInstanceId> =
            moving.iter().copied().filter(|p| self.model.get(*p).is_some_and(|i| i.step == id)).collect();
        if moving.is_empty() || moving.len() >= in_step {
            return None;
        }
        let new = StepId(self.model.next_step_id());
        let mut edits = vec![Edit::AddStep {
            step: litor_model::Step { id: new, name: name.into(), note: String::new(), camera: None },
            at: at + 1,
        }];
        edits.extend(moving.into_iter().map(|p| Edit::SetPartStep { id: p, from: id, to: new }));
        // Each applied as itself, so the journal holds the plain edits and
        // not a batch on top of them; the history holds the one gesture.
        for edit in edits.clone() {
            self.apply_structural(edit);
        }
        self.history.record(Edit::Batch(edits));
        Some(new)
    }

    /// Apply an edit that has already happened somewhere else.
    ///
    /// For replaying a delta: the edit is a record of a change that was
    /// already made and checked, so it goes straight onto the model without
    /// being offered to the placement rules a second time. It does not touch
    /// the undo history — replaying a history is not itself an edit.
    pub fn apply_recorded(&mut self, catalog: &Catalog, edit: Edit) {
        self.apply(catalog, edit);
    }

    /// Apply a structural edit and remember it.
    ///
    /// Structure needs no catalog — nothing here moves a part in space — so
    /// these do not have to thread one through every caller the way the
    /// geometric edits do.
    fn record_structural(&mut self, edit: Edit) {
        self.apply_structural(edit.clone());
        self.history.record(edit);
    }

    fn apply_structural(&mut self, edit: Edit) {
        self.note(&edit);
        match edit {
            Edit::SetPartStep { id, to, .. } => {
                self.model.set_part_step(id, to);
            }
            Edit::AddStep { step, at } => {
                self.model.insert_step_at(step, at);
            }
            Edit::RemoveStep { step, .. } => {
                self.model.remove_step(step.id);
            }
            Edit::RenameStep { id, to, .. } => {
                self.model.rename_step(id, to);
            }
            Edit::MoveStep { id, to, .. } => {
                self.model.move_step(id, to);
            }
            Edit::SetSlot { id, to, .. } => {
                if let Some(inst) = self.model.get_mut(id) {
                    inst.slot = to;
                }
            }
            Edit::SetStepNote { id, to, .. } => {
                self.model.set_step_note(id, to);
            }
            Edit::SetStepCamera { id, to, .. } => {
                self.model.set_step_camera(id, to);
            }
            Edit::AddSubmodel(sub) => {
                self.model.insert_submodel(sub);
            }
            Edit::RemoveSubmodel(sub) => {
                self.model.remove_submodel(sub.id);
            }
            Edit::SetLink { submodel, to, .. } => {
                self.model.set_submodel_link(submodel, to);
            }
            Edit::SetSubmodelParent { id, to, .. } => {
                // Already checked when the edit was made; replaying it, an
                // undo or a redo, puts back a tree that was a tree.
                if let Some(to) = to {
                    let _ = self.model.set_submodel_parent(id, to);
                }
            }
            Edit::SetGroups { to, .. } => {
                self.model.set_groups(to);
            }
            Edit::SetLocks { to, .. } => {
                self.model.set_locks(to);
            }
            Edit::SetWeight { part, to, .. } => {
                self.model.set_weight_override(part, to);
            }
            Edit::SetFlexible { to, .. } => {
                self.model.replace_flexible(*to);
            }
            Edit::Batch(edits) => {
                for e in edits {
                    self.apply_structural(e);
                }
            }
            // Geometry never arrives here.
            _ => {}
        }
        self.revision += 1;
    }

    /// The model as it stands at the end of a step, for analysis or rendering.
    ///
    /// Rebuilding the occupancy index for the subset is the honest way to do
    /// it: connections and the support polygon depend on what is *there*, and
    /// counting a part that has not been placed yet would report a model that
    /// stands up before it does.
    pub fn analyze_through(&self, catalog: &Catalog, step: StepId) -> Analysis {
        let Some(index) = self.model.step_index(step) else {
            return self.analyze(catalog);
        };
        let mut subset = Model::new();
        let mut occ = Occupancy::new();
        for inst in self.model.parts_through(index) {
            occ.insert(inst, catalog.size(inst.part).extent());
            subset.insert(inst.clone());
        }
        subset.set_weight_overrides(self.model.weight_overrides().clone());
        analyze::analyze(&subset, &occ, catalog)
    }

    /// Shift a part by a whole number of LDU, wherever it sits.
    ///
    /// A part on the grid stays on it; one carrying a free transform — an
    /// imported model's — keeps the transform and moves with it, because
    /// snapping it to the grid on the first arrow key would silently undo the
    /// angle it was built at.
    pub fn move_part(
        &mut self,
        catalog: &Catalog,
        id: PartInstanceId,
        delta: Pos,
    ) -> Result<(), BuildError> {
        let inst = self.model.get(id).ok_or(BuildError::NotFound(id))?.clone();
        let by = glam::Vec3::new(delta.x as f32, delta.y as f32, delta.z as f32);
        // A segment of a hose moves the hose: one alone would tear it.
        let whole = self.model.whole(&[id]);
        if whole.len() > 1 {
            let moves: Vec<_> = whole
                .iter()
                .filter_map(|m| self.model.get(*m))
                .map(|m| (m.id, litor_model::Placement::from_transform(m.transform().translated(by))))
                .collect();
            return self.transform_many(catalog, &moves);
        }
        let to = match inst.placement {
            litor_model::Placement::Grid { pos, orient } => {
                litor_model::Placement::Grid { pos: pos + delta, orient }
            }
            litor_model::Placement::Free(t) => litor_model::Placement::Free(
                t.translated(glam::Vec3::new(delta.x as f32, delta.y as f32, delta.z as f32)),
            ),
        };
        self.replace_placement(catalog, inst, to)
    }

    /// Turn a part about its own origin by a lattice rotation.
    pub fn turn_part(
        &mut self,
        catalog: &Catalog,
        id: PartInstanceId,
        turn: Orientation,
    ) -> Result<(), BuildError> {
        let inst = self.model.get(id).ok_or(BuildError::NotFound(id))?.clone();
        // A segment of a hose turns the hose, about the segment.
        let whole = self.model.whole(&[id]);
        if whole.len() > 1 {
            let pivot = inst.origin();
            let moves: Vec<_> = whole
                .iter()
                .filter_map(|m| self.model.get(*m))
                .map(|m| {
                    let mut t = m.transform();
                    for axis in 0..3 {
                        t.cols[axis] = turn.apply_f32(glam::Vec3::from(t.cols[axis])).to_array();
                    }
                    t.cols[3] = (pivot + turn.apply_f32(glam::Vec3::from(t.cols[3]) - pivot)).to_array();
                    (m.id, litor_model::Placement::from_transform(t))
                })
                .collect();
            return self.transform_many(catalog, &moves);
        }
        let to = match inst.placement {
            litor_model::Placement::Grid { pos, orient } => {
                litor_model::Placement::Grid { pos, orient: turn.compose(orient) }
            }
            litor_model::Placement::Free(t) => litor_model::Placement::Free(t.rotated(turn)),
        };
        self.replace_placement(catalog, inst, to)
    }

    fn replace_placement(
        &mut self,
        catalog: &Catalog,
        inst: PartInstance,
        to: litor_model::Placement,
    ) -> Result<(), BuildError> {
        if inst.placement == to {
            return Ok(());
        }
        self.guard(&[inst.id], true)?;
        let extent = catalog.size(inst.part).extent();
        let mut probe = self.occ.clone();
        probe.remove(&inst, extent);
        let moved = PartInstance { placement: to, ..inst.clone() };
        let mut blockers = probe.blockers(&moved, extent);
        self.spare_joints(catalog, &inst, &moved, extent, &[inst.id], false, &mut blockers);
        if !blockers.is_empty() && !self.allow_overlap {
            return Err(BuildError::Collision(blockers));
        }

        let e = Edit::Transform { id: inst.id, from: inst.placement, to };
        self.commit(catalog, e);
        Ok(())
    }

    /// Move several parts at once, as one undoable gesture.
    ///
    /// **Not `move_part` in a loop.** Two things go wrong that way and both
    /// are invisible until they bite:
    ///
    /// * *A stack blocks itself.* [`Workspace::replace_placement`] lifts **one**
    ///   part out of the occupancy grid before testing, so sliding a two-brick
    ///   stack sideways finds the upper brick blocked by the lower one, which
    ///   has not moved yet. Every mover has to come out of the grid first.
    /// * *A failure leaves half a move.* A loop that stops on the fifth part
    ///   has already moved four, and there is no way to see which four. Either
    ///   the whole gesture lands or none of it does.
    ///
    /// Two movers landing on the same cells are still refused — they are
    /// tested against each other as each one goes back into the probe grid.
    pub fn transform_many(
        &mut self,
        catalog: &Catalog,
        moves: &[(PartInstanceId, litor_model::Placement)],
    ) -> Result<(), BuildError> {
        self.transform_many_as(catalog, moves, false)
    }

    /// The same move, as a turn: what each part already ran into where it
    /// stood, and what it is joined to where it lands, are not in its way.
    /// See [`Workspace::spare_joints`].
    pub fn turn_many(
        &mut self,
        catalog: &Catalog,
        moves: &[(PartInstanceId, litor_model::Placement)],
    ) -> Result<(), BuildError> {
        self.transform_many_as(catalog, moves, true)
    }

    fn transform_many_as(
        &mut self,
        catalog: &Catalog,
        moves: &[(PartInstanceId, litor_model::Placement)],
        turning: bool,
    ) -> Result<(), BuildError> {
        let mut edits = Vec::with_capacity(moves.len());
        let mut probe = self.occ.clone();
        let mut pending: Vec<(PartInstance, litor_model::Placement)> =
            Vec::with_capacity(moves.len());
        for (id, to) in moves {
            let inst = self.model.get(*id).ok_or(BuildError::NotFound(*id))?.clone();
            if inst.placement == *to {
                continue;
            }
            probe.remove(&inst, catalog.size(inst.part).extent());
            pending.push((inst, *to));
        }
        let moving: Vec<PartInstanceId> = pending.iter().map(|(inst, _)| inst.id).collect();
        self.guard(&moving, true)?;
        let flex = self.model.flex_index();
        for (inst, to) in &pending {
            let extent = catalog.size(inst.part).extent();
            let moved = PartInstance { placement: *to, ..inst.clone() };
            let mut blockers = probe.blockers(&moved, extent);
            self.spare_flexible(&flex, inst, extent, &mut blockers);
            self.spare_joints(catalog, inst, &moved, extent, &moving, turning, &mut blockers);
            if !blockers.is_empty() && !self.allow_overlap {
                return Err(BuildError::Collision(blockers));
            }
            probe.insert(&moved, extent);
            edits.push(Edit::Transform { id: inst.id, from: inst.placement, to: *to });
        }
        let Some(e) = Edit::of(edits) else { return Ok(()) };
        self.commit(catalog, e);
        Ok(())
    }


    /// Take out of what a moving part runs into what a hose is: its own
    /// segments lying in each other, and what a segment's box already took
    /// in where it was — its ends in what they are plugged into, and a
    /// stretched segment's box, far larger than the segment.
    pub(crate) fn spare_flexible(
        &self,
        flex: &litor_model::FlexIndex,
        inst: &PartInstance,
        extent: litor_model::Extent,
        blockers: &mut Vec<PartInstanceId>,
    ) {
        if flex.is_empty() || blockers.is_empty() {
            return;
        }
        let was = if flex.member_of(inst.id).is_some() { self.occ.blockers(inst, extent) } else { Vec::new() };
        blockers.retain(|b| !flex.same(inst.id, *b) && !was.contains(b));
    }

    /// Take out of what a moved or turned part runs into what its joints
    /// put there, as [`Workspace::add_part`] does for a new one: what it is
    /// joined to where it lands, and what shares a pin or an axle with it
    /// face to face (see [`Workspace::threaded`]). When `turning`, also
    /// what it already ran into where it stood, which the turn did not
    /// bring it into.
    ///
    /// **A joint is not in its own way.** A beam turning on a pin has the
    /// pin inside its hole, an axle slid along has its box in its beam's, and
    /// two beams stacked on one pin have boxes a little deeper than the
    /// beams, which overlap where the beams only touch; boxes are all
    /// occupancy sees, and under Prevent every turn about a Technic joint and
    /// every slide along an axle used to be refused for the joint itself. A
    /// third part the move or the turn runs into is still in the way.
    ///
    /// A part moving with it stays: the index still has it where it was, and
    /// what it is joined to there says nothing about where it goes.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn spare_joints(
        &self,
        catalog: &Catalog,
        was: &PartInstance,
        moved: &PartInstance,
        extent: litor_model::Extent,
        moving: &[PartInstanceId],
        turning: bool,
        blockers: &mut Vec<PartInstanceId>,
    ) {
        if blockers.is_empty() {
            return;
        }
        if turning {
            let already = self.occ.blockers(was, extent);
            blockers.retain(|b| !already.contains(b));
            if blockers.is_empty() {
                return;
            }
        }
        let joined = self.joined_at(catalog, moved);
        blockers.retain(|b| {
            moving.contains(b) || (!joined.contains(b) && !self.threaded(catalog, moved, &joined, *b))
        });
    }

    /// The same move, previewed: applied to the model, kept out of the
    /// history.
    ///
    /// A gizmo drag re-places its parts every frame, and a frame is not a
    /// gesture. The caller applies as often as it likes and calls
    /// [`Workspace::record_transform`] once when the mouse comes up.
    pub fn preview_transform(
        &mut self,
        catalog: &Catalog,
        moves: &[(PartInstanceId, litor_model::Placement)],
    ) -> Result<(), BuildError> {
        self.preview_as(catalog, moves, false)
    }

    /// A turn, previewed: [`Workspace::preview_transform`] held to what
    /// [`Workspace::turn_many`] lets through.
    pub fn preview_turn(
        &mut self,
        catalog: &Catalog,
        moves: &[(PartInstanceId, litor_model::Placement)],
    ) -> Result<(), BuildError> {
        self.preview_as(catalog, moves, true)
    }

    fn preview_as(
        &mut self,
        catalog: &Catalog,
        moves: &[(PartInstanceId, litor_model::Placement)],
        turning: bool,
    ) -> Result<(), BuildError> {
        let depth = self.history.depth();
        let result = self.transform_many_as(catalog, moves, turning);
        // `transform_many` records; a preview must not. Taking it straight
        // back off is cheaper and less error-prone than a second copy of the
        // collision logic that could drift from it.
        if self.history.depth() > depth {
            self.history.forget_last();
        }
        result
    }

    /// Write one gesture's worth of movement into the history, after however
    /// many previews put the parts where they now are.
    pub fn record_transform(&mut self, from: &[(PartInstanceId, litor_model::Placement)]) {
        let edits: Vec<Edit> = from
            .iter()
            .filter_map(|(id, was)| {
                let now = self.model.get(*id)?.placement;
                (now != *was).then_some(Edit::Transform { id: *id, from: *was, to: now })
            })
            .collect();
        if let Some(e) = Edit::of(edits) {
            // The previews already carried the move to any linked copies;
            // what is written down is the whole of it.
            let e = self.with_links(e, true);
            self.history.record(e);
        }
    }

    /// Make the last `n` entries of the history one undo step: a copy made
    /// by a drag and the drag that put it where it is, say.
    pub fn fold_history(&mut self, n: usize) {
        self.history.fold_last(n);
    }

    /// Take the last edit back as if it had never been made: undone, with
    /// nothing left to redo. For a gesture abandoned half way — a copy whose
    /// drag never left the original.
    pub fn retract(&mut self, catalog: &Catalog) -> bool {
        let undone = self.undo(catalog);
        if undone {
            self.history.forget_redo();
        }
        undone
    }

    /// What a planned [`Self::add_parts`] would run into, without making
    /// it: the parts already there that are in the way, and which of the
    /// planned parts hit something. A preview says so before Apply does.
    pub fn add_clashes(&self, catalog: &Catalog, parts: &[PartInstance]) -> Clashes {
        let mut probe = self.occ.clone();
        let mut out = Clashes::default();
        for (i, part) in parts.iter().enumerate() {
            let extent = catalog.size(part.part).extent();
            // An id nothing has, so the probe does not mistake it for its source.
            let inst = PartInstance { id: PartInstanceId(u64::MAX - i as u64), ..part.clone() };
            let blockers = probe.blockers(&inst, extent);
            if !blockers.is_empty() {
                out.clashing.push(i);
                for b in blockers {
                    if !out.blockers.contains(&b) && self.model.get(b).is_some() {
                        out.blockers.push(b);
                    }
                }
            }
            probe.insert(&inst, extent);
        }
        out.blockers.sort();
        out.blocked = !out.clashing.is_empty() && !self.allow_overlap;
        out
    }

    /// The same for a planned [`Self::replace_parts`].
    pub fn replace_clashes(&self, catalog: &Catalog, swaps: &[PartInstance]) -> Clashes {
        let mut probe = self.occ.clone();
        let mut out = Clashes::default();
        let mut changed = Vec::new();
        for (i, new) in swaps.iter().enumerate() {
            let Some(old) = self.model.get(new.id) else { continue };
            if old == new {
                continue;
            }
            probe.remove(old, catalog.size(old.part).extent());
            changed.push(i);
        }
        for i in changed {
            let new = &swaps[i];
            let extent = catalog.size(new.part).extent();
            let blockers = probe.blockers(new, extent);
            if !blockers.is_empty() {
                out.clashing.push(i);
                for b in blockers {
                    if !out.blockers.contains(&b) {
                        out.blockers.push(b);
                    }
                }
            }
            probe.insert(new, extent);
        }
        out.blockers.sort();
        out.blocked = !out.clashing.is_empty() && !self.allow_overlap;
        out
    }

    /// Place several parts at once — a paste, or a duplicate.
    ///
    /// Ids are handed out fresh: the caller's instances say what to make, not
    /// which parts they are.
    pub fn add_parts(
        &mut self,
        catalog: &Catalog,
        parts: Vec<PartInstance>,
    ) -> Result<Vec<PartInstanceId>, BuildError> {
        let mut probe = self.occ.clone();
        let mut made = Vec::with_capacity(parts.len());
        let mut edits = Vec::with_capacity(parts.len());
        for part in parts {
            let extent = catalog.size(part.part).extent();
            let inst = PartInstance { id: self.model.allocate_id(), ..part };
            let blockers = probe.blockers(&inst, extent);
            if !blockers.is_empty() && !self.allow_overlap {
                return Err(BuildError::Collision(blockers));
            }
            probe.insert(&inst, extent);
            made.push(inst.id);
            edits.push(Edit::Add(inst));
        }
        if let Some(e) = Edit::of(edits) {
            self.commit(catalog, e);
        }
        Ok(made)
    }

    /// Swap parts for others **under the same ids** — a replace, or a mirror
    /// made in place.
    ///
    /// The id is the part's identity: poses, rig corrections and shots all
    /// name it, so a brick swapped for a different brick in the same spot is
    /// still the brick they meant. One gesture, one undo, and either every
    /// swap lands or none does.
    pub fn replace_parts(&mut self, catalog: &Catalog, swaps: &[PartInstance]) -> Result<usize, BuildError> {
        let mut probe = self.occ.clone();
        let mut olds = Vec::with_capacity(swaps.len());
        for new in swaps {
            let old = self.model.get(new.id).ok_or(BuildError::NotFound(new.id))?.clone();
            if old == *new {
                continue;
            }
            probe.remove(&old, catalog.size(old.part).extent());
            olds.push((old, new.clone()));
        }
        let swapping: Vec<PartInstanceId> = olds.iter().map(|(old, _)| old.id).collect();
        self.guard(&swapping, false)?;
        for (_, new) in &olds {
            let extent = catalog.size(new.part).extent();
            let blockers = probe.blockers(new, extent);
            if !blockers.is_empty() && !self.allow_overlap {
                return Err(BuildError::Collision(blockers));
            }
            probe.insert(new, extent);
        }
        let n = olds.len();
        // Every removal before any addition, so two parts trading places do
        // not meet in the middle.
        let mut edits: Vec<Edit> = olds.iter().map(|(old, _)| Edit::Remove(old.clone())).collect();
        edits.extend(olds.into_iter().map(|(_, new)| Edit::Add(new)));
        if let Some(e) = Edit::of(edits) {
            self.commit(catalog, e);
        }
        Ok(n)
    }

    /// Delete several parts at once. A locked one is left where it is; the
    /// count says how many went.
    pub fn remove_parts(&mut self, catalog: &Catalog, ids: &[PartInstanceId]) -> usize {
        let edits: Vec<Edit> = ids
            .iter()
            .filter(|id| !self.model.is_locked(**id))
            .filter_map(|id| self.model.get(*id).cloned().map(Edit::Remove))
            .collect();
        let n = edits.len();
        if let Some(e) = Edit::of(edits) {
            self.commit(catalog, e);
        }
        n
    }

    /// Repaint several parts at once, leaving any locked one as it is.
    pub fn paint_many(&mut self, catalog: &Catalog, ids: &[PartInstanceId], color: u16) -> usize {
        let edits: Vec<Edit> = ids
            .iter()
            .filter(|id| !self.model.is_locked(**id))
            .filter_map(|id| {
                let inst = self.model.get(*id)?;
                (inst.color != color).then_some(Edit::Paint {
                    id: *id,
                    from: inst.color,
                    to: color,
                })
            })
            .collect();
        let n = edits.len();
        if let Some(e) = Edit::of(edits) {
            self.commit(catalog, e);
        }
        n
    }

    pub fn paint_part(
        &mut self,
        catalog: &Catalog,
        id: PartInstanceId,
        color: u16,
    ) -> Result<(), BuildError> {
        self.model.get(id).ok_or(BuildError::NotFound(id))?;
        // A segment of a hose is painted with the rest of it.
        let ids = self.model.whole(&[id]);
        let edits: Vec<Edit> = ids
            .iter()
            .filter_map(|i| self.model.get(*i))
            .filter(|inst| inst.color != color)
            .map(|inst| Edit::Paint { id: inst.id, from: inst.color, to: color })
            .collect();
        if edits.is_empty() {
            return Ok(());
        }
        self.guard(&ids, false)?;
        if let Some(e) = Edit::of(edits) {
            self.commit(catalog, e);
        }
        Ok(())
    }

    pub fn undo(&mut self, catalog: &Catalog) -> bool {
        let Some(e) = self.history.take_undo() else { return false };
        self.apply(catalog, e.inverse());
        true
    }

    pub fn redo(&mut self, catalog: &Catalog) -> bool {
        let Some(e) = self.history.take_redo() else { return false };
        self.apply(catalog, e);
        true
    }

    pub fn clear(&mut self) {
        self.model.clear();
        self.occ.clear();
        self.sockets = litor_snap::Index::new();
        self.picking_mut().reset();
        self.history.clear();
        self.journal.clear();
        self.revision += 1;
    }

    /// Replace the model wholesale (used by project load). Clears history.
    pub fn load_model(&mut self, catalog: &Catalog, model: Model) {
        self.model = model;
        self.picking_mut().reset();
        self.occ.clear();
        for inst in self.model.iter() {
            self.occ.insert(inst, catalog.size(inst.part).extent());
        }
        self.sockets = connect::index_of(&self.model, catalog);
        self.history.clear();
        self.journal.clear();
        self.revision += 1;
    }

    /// The one place the model and the occupancy index change together.
    /// Add an edit to the journal, dropping the lot once it is too long.
    fn note(&mut self, edit: &Edit) {
        if self.journal.len() >= JOURNAL_LIMIT {
            self.journal.clear();
            // Left empty on purpose: a partial journal would produce a delta
            // that claims to be the whole story.
            return;
        }
        self.journal.push(edit.clone());
    }

    fn apply(&mut self, catalog: &Catalog, edit: Edit) {
        // Structural edits note themselves in `apply_structural`.
        if !matches!(
            edit,
            Edit::SetPartStep { .. }
                | Edit::AddStep { .. }
                | Edit::RemoveStep { .. }
                | Edit::RenameStep { .. }
                | Edit::MoveStep { .. }
                | Edit::SetSlot { .. }
                | Edit::SetStepNote { .. }
                | Edit::SetStepCamera { .. }
                | Edit::AddSubmodel(_)
                | Edit::RemoveSubmodel(_)
                | Edit::SetLink { .. }
                | Edit::SetSubmodelParent { .. }
                | Edit::SetLocks { .. }
                | Edit::SetGroups { .. }
                | Edit::SetWeight { .. }
                | Edit::SetFlexible { .. }
        ) {
            self.note(&edit);
        }
        match edit {
            Edit::Add(inst) => {
                self.occ.insert(&inst, catalog.size(inst.part).extent());
                connect::insert(&mut self.sockets, &inst, catalog);
                self.picking_mut().touch(inst.id);
                self.model.insert(inst);
            }
            Edit::Remove(inst) => {
                self.occ.remove(&inst, catalog.size(inst.part).extent());
                connect::remove(&mut self.sockets, inst.id);
                self.picking_mut().removed();
                self.model.remove(inst.id);
            }
            Edit::Transform { id, to, .. } => {
                self.picking_mut().touch(id);
                if let Some(inst) = self.model.get(id).cloned() {
                    let extent = catalog.size(inst.part).extent();
                    self.occ.remove(&inst, extent);
                    let moved = PartInstance { placement: to, ..inst };
                    self.occ.insert(&moved, extent);
                    connect::remove(&mut self.sockets, id);
                    connect::insert(&mut self.sockets, &moved, catalog);
                    if let Some(slot) = self.model.get_mut(id) {
                        *slot = moved;
                    }
                }
            }
            Edit::Paint { id, to, .. } => {
                if let Some(inst) = self.model.get_mut(id) {
                    inst.color = to;
                }
            }
            // Structure. None of these touch the occupancy grid or the
            // connector index; all of them change what is drawn.
            e @ (Edit::SetPartStep { .. }
            | Edit::AddStep { .. }
            | Edit::RemoveStep { .. }
            | Edit::RenameStep { .. }
            | Edit::MoveStep { .. }
            | Edit::SetSlot { .. }
            | Edit::SetStepNote { .. }
            | Edit::SetStepCamera { .. }
            | Edit::AddSubmodel(_)
            | Edit::RemoveSubmodel(_)
            | Edit::SetLink { .. }
            | Edit::SetSubmodelParent { .. }
            | Edit::SetLocks { .. }
            | Edit::SetGroups { .. }
            | Edit::SetWeight { .. }
            | Edit::SetFlexible { .. }) => {
                self.apply_structural(e);
                // `apply_structural` already counted it.
                self.revision -= 1;
            }
            // In order. `Edit::inverse` already reversed a batch it is undoing,
            // so applying forwards is right in both directions.
            Edit::Batch(edits) => {
                for e in edits {
                    self.apply(catalog, e);
                }
            }
        }
        self.revision += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (Workspace, Catalog, PartId) {
        let catalog = Catalog::new();
        let brick = catalog.find("3001").unwrap();
        (Workspace::new(), catalog, brick)
    }

    #[test]
    fn a_split_step_is_one_undo() {
        let (mut ws, catalog, brick) = setup();
        let ids: Vec<PartInstanceId> = (0..4)
            .map(|i| {
                ws.add_part(&catalog, brick, 4, Pos::new(i * 80, 0, 0), Orientation::IDENTITY, StepId::FIRST)
                    .expect("room")
            })
            .collect();
        let second = ws.add_step("Step 2");
        assert!(ws.split_step(StepId::FIRST, &ids, "All").is_none(), "moving everything is not a split");
        assert!(ws.split_step(StepId::FIRST, &[], "None").is_none());
        let new = ws.split_step(StepId::FIRST, &ids[2..], "Step 1b").expect("splits");
        let order: Vec<StepId> = ws.model().steps().iter().map(|s| s.id).collect();
        assert_eq!(order, vec![StepId::FIRST, new, second], "right after the step it came from");
        assert_eq!(ws.model().parts_in_step(new).count(), 2);
        assert!(ws.undo(&catalog));
        assert_eq!(ws.model().steps().len(), 2);
        assert_eq!(ws.model().parts_in_step(StepId::FIRST).count(), 4);
        assert!(ws.redo(&catalog));
        assert_eq!(ws.model().parts_in_step(new).count(), 2);
    }

    #[test]
    fn a_submodel_moved_inside_another_is_one_undo_and_its_parts_stay_put() {
        let (mut ws, catalog, brick) = setup();
        let id = ws.add_part(&catalog, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, first()).expect("room");
        let wing = ws.add_submodel("Wing", None);
        let flap = ws.add_submodel("Flap", Some(wing));
        let body = ws.add_submodel("Body", None);
        ws.set_part_submodel(&[id], flap);
        let placed = ws.model().get(id).cloned();
        let depth = ws.history().depth();

        ws.reparent_submodel(wing, body).expect("a tree is still a tree");
        assert_eq!(ws.history().depth(), depth + 1, "one step");
        assert_eq!(ws.model().submodel(wing).and_then(|s| s.parent), Some(body));
        assert!(ws.model().submodel_contains(body, flap));
        assert_eq!(ws.model().get(id).cloned(), placed, "the part keeps its id, place and assembly");

        assert!(ws.undo(&catalog));
        assert_eq!(ws.model().submodel(wing).and_then(|s| s.parent), Some(litor_model::SubmodelId::ROOT));
        assert!(ws.redo(&catalog));
        assert_eq!(ws.model().submodel(wing).and_then(|s| s.parent), Some(body));
    }

    #[test]
    fn a_submodel_is_never_moved_inside_itself() {
        let (mut ws, _catalog, _) = setup();
        let wing = ws.add_submodel("Wing", None);
        let flap = ws.add_submodel("Flap", Some(wing));
        let depth = ws.history().depth();
        let revision = ws.revision();
        for to in [wing, flap] {
            assert_eq!(
                ws.reparent_submodel(wing, to),
                Err(BuildError::Reparent(litor_model::ReparentError::Cycle))
            );
        }
        assert_eq!(ws.history().depth(), depth, "nothing recorded");
        assert_eq!(ws.revision(), revision, "nothing changed");
        assert_eq!(ws.model().submodel(wing).and_then(|s| s.parent), Some(litor_model::SubmodelId::ROOT));
        // Where it already is is no edit at all.
        assert_eq!(ws.reparent_submodel(flap, wing), Ok(()));
        assert_eq!(ws.history().depth(), depth);
    }

    /// The step every test builds into unless it says otherwise.
    const fn first() -> StepId {
        StepId::FIRST
    }

    /// A stack of `n` 2x4 bricks, one on top of the other.
    fn stack(w: &mut Workspace, c: &Catalog, brick: PartId, n: i32) -> Vec<PartInstanceId> {
        (0..n)
            .map(|y| {
                // A brick is three plates tall, and `from_cells` counts plates.
                w.add_part(c, brick, 4, Pos::from_cells(0, y * 3, 0), Orientation::IDENTITY, first())
                    .expect("stacks")
            })
            .collect()
    }

    #[test]
    fn move_apart_ends_without_overlap_in_whole_lattice_steps() {
        let (mut w, c, brick) = setup();
        let a = w.add_part(&c, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        w.set_allow_overlap(true);
        let b = w.add_part(&c, brick, 4, Pos::new(10, 8, 20), Orientation::IDENTITY, first()).unwrap();
        w.set_allow_overlap(false);
        assert!(!w.collisions(&c, &Default::default()).is_empty(), "they start overlapping");
        let depth = w.history().depth();

        let by = w.apart_move(&c, b, a).expect("a move within reach");
        assert_eq!(by.x % 20.0, 0.0, "{by}");
        assert_eq!(by.z % 20.0, 0.0, "{by}");
        assert_eq!(by.y % 8.0, 0.0, "{by}");
        assert_eq!([by.x != 0.0, by.y != 0.0, by.z != 0.0].iter().filter(|m| **m).count(), 1, "one axis: {by}");
        // The shortest way out: two plates up clears a brick that went in two
        // plates from its top, where across would take a whole stud or more.
        assert_eq!(by, glam::Vec3::new(0.0, 16.0, 0.0));

        let inst = w.model().get(b).unwrap();
        let to = litor_model::Placement::from_transform(inst.transform().translated(by));
        w.transform_many(&c, &[(b, to)]).expect("clear of everything");
        assert_eq!(w.history().depth(), depth + 1, "one undo step");
        assert!(w.collisions(&c, &Default::default()).is_empty());
        assert!(w.blockers(&c, brick, w.model().get(b).unwrap().grid().unwrap().0, Orientation::IDENTITY).iter().all(|id| *id == b));
        assert!(w.undo(&c));
        assert_eq!(w.model().get(b).unwrap().origin(), glam::Vec3::new(10.0, 8.0, 20.0));
    }

    #[test]
    fn a_stack_moves_as_one_without_blocking_itself() {
        // Moving them one at a time finds the upper brick blocked by the lower
        // one, which has not moved yet. Every mover comes out of the grid
        // before any of them is tested.
        let (mut w, c, brick) = setup();
        let ids = stack(&mut w, &c, brick, 3);
        let moves: Vec<_> = ids
            .iter()
            .enumerate()
            .map(|(y, id)| {
                (*id, litor_model::Placement::Grid {
                    pos: Pos::from_cells(4, y as i32 * 3, 0),
                    orient: Orientation::IDENTITY,
                })
            })
            .collect();
        w.transform_many(&c, &moves).expect("the stack moves as one");
        for (id, to) in &moves {
            assert_eq!(w.model().get(*id).expect("still there").placement, *to);
        }
    }

    #[test]
    fn a_refused_group_move_leaves_every_part_where_it_was() {
        // A half-applied group move is unrecoverable by eye, so it must not
        // be possible to get one.
        let (mut w, c, brick) = setup();
        let ids = stack(&mut w, &c, brick, 2);
        let wall = w
            .add_part(&c, brick, 4, Pos::from_cells(4, 0, 0), Orientation::IDENTITY, first())
            .expect("places");
        let before: Vec<_> =
            ids.iter().map(|id| w.model().get(*id).expect("there").placement).collect();
        let moves: Vec<_> = ids
            .iter()
            .enumerate()
            .map(|(y, id)| {
                (*id, litor_model::Placement::Grid {
                    pos: Pos::from_cells(4, y as i32 * 3, 0),
                    orient: Orientation::IDENTITY,
                })
            })
            .collect();
        assert!(w.transform_many(&c, &moves).is_err(), "the wall is in the way");
        for (id, was) in ids.iter().zip(&before) {
            assert_eq!(w.model().get(*id).expect("still there").placement, *was);
        }
        assert!(w.model().get(wall).is_some());
    }

    #[test]
    fn two_parts_cannot_be_moved_onto_the_same_cells() {
        // The movers are tested against each other, not only against what
        // stayed still.
        let (mut w, c, brick) = setup();
        let ids = stack(&mut w, &c, brick, 2);
        let same = litor_model::Placement::Grid { pos: Pos::from_cells(6, 0, 0), orient: Orientation::IDENTITY };
        assert!(w.transform_many(&c, &[(ids[0], same), (ids[1], same)]).is_err());
    }

    #[test]
    fn undoing_a_group_move_is_one_press() {
        let (mut w, c, brick) = setup();
        let ids = stack(&mut w, &c, brick, 3);
        let depth = w.history().depth();
        let moves: Vec<_> = ids
            .iter()
            .enumerate()
            .map(|(y, id)| {
                (*id, litor_model::Placement::Grid {
                    pos: Pos::from_cells(4, y as i32 * 3, 0),
                    orient: Orientation::IDENTITY,
                })
            })
            .collect();
        w.transform_many(&c, &moves).expect("moves");
        assert_eq!(w.history().depth(), depth + 1, "one gesture, one entry");
        assert!(w.undo(&c));
        for (y, id) in ids.iter().enumerate() {
            let back = litor_model::Placement::Grid {
                pos: Pos::from_cells(0, y as i32 * 3, 0),
                orient: Orientation::IDENTITY,
            };
            assert_eq!(w.model().get(*id).expect("still there").placement, back);
        }
    }

    #[test]
    fn a_copy_dragged_into_place_is_one_undo_and_one_abandoned_leaves_nothing() {
        let (mut w, c, brick) = setup();
        let ids = stack(&mut w, &c, brick, 2);
        let depth = w.history().depth();
        let clip = clip::Clip::capture(w.model(), ids.iter().copied());
        // The copy lands on the originals, as a drag starts it, and is
        // dragged off them.
        w.set_allow_overlap(true);
        let at = clip::Landing { offset: glam::Vec3::ZERO, step: first(), submodel: litor_model::SubmodelId::ROOT };
        let copies = w.paste(&c, &clip, at).expect("pasted");
        w.set_allow_overlap(false);
        let from: Vec<_> = copies.iter().map(|id| (*id, w.model().get(*id).unwrap().placement)).collect();
        let moves: Vec<_> = from
            .iter()
            .map(|(id, was)| match *was {
                litor_model::Placement::Grid { pos, orient } => {
                    (*id, litor_model::Placement::Grid { pos: pos + Pos::from_cells(4, 0, 0), orient })
                }
                other => (*id, other),
            })
            .collect();
        w.preview_transform(&c, &moves).expect("clear of the originals");
        w.record_transform(&from);
        w.fold_history(2);
        assert_eq!(w.history().depth(), depth + 1, "the copy and its drag, one entry");
        assert_eq!(w.model().len(), 4);
        assert!(w.undo(&c));
        assert_eq!(w.model().len(), 2, "one undo takes the copies away");
        for id in &ids {
            assert!(w.model().get(*id).is_some(), "the originals stay");
        }
        assert!(w.redo(&c));
        assert_eq!(w.model().len(), 4, "and one redo brings them back where they were dragged");

        // A copy that never left the originals is taken back whole.
        let depth = w.history().depth();
        w.set_allow_overlap(true);
        w.paste(&c, &clip, at).expect("pasted");
        w.set_allow_overlap(false);
        assert!(w.retract(&c));
        assert_eq!(w.model().len(), 4);
        assert_eq!(w.history().depth(), depth);
        assert!(!w.history().can_redo(), "nothing to redo");
    }

    #[test]
    fn a_preview_moves_the_parts_and_records_nothing() {
        let (mut w, c, brick) = setup();
        let ids = stack(&mut w, &c, brick, 2);
        let depth = w.history().depth();
        let from: Vec<_> = ids
            .iter()
            .map(|id| (*id, w.model().get(*id).expect("there").placement))
            .collect();
        for step in 1..=3 {
            let moves: Vec<_> = ids
                .iter()
                .enumerate()
                .map(|(y, id)| {
                    (*id, litor_model::Placement::Grid {
                        pos: Pos::from_cells(step, y as i32 * 3, 0),
                        orient: Orientation::IDENTITY,
                    })
                })
                .collect();
            w.preview_transform(&c, &moves).expect("previews");
        }
        assert_eq!(w.history().depth(), depth, "a drag in progress is not history");
        w.record_transform(&from);
        assert_eq!(w.history().depth(), depth + 1, "and one gesture when it ends");
        assert!(w.undo(&c));
        for (id, was) in &from {
            assert_eq!(w.model().get(*id).expect("still there").placement, *was);
        }
    }

    #[test]
    fn deleting_and_painting_several_parts_are_one_gesture_each() {
        let (mut w, c, brick) = setup();
        let ids = stack(&mut w, &c, brick, 3);
        assert_eq!(w.paint_many(&c, &ids, 1), 3);
        assert!(w.model().iter().all(|i| i.color == 1));
        assert!(w.undo(&c));
        assert!(w.model().iter().all(|i| i.color == 4), "one press puts all three back");

        assert_eq!(w.remove_parts(&c, &ids), 3);
        assert_eq!(w.model().len(), 0);
        assert!(w.undo(&c));
        assert_eq!(w.model().len(), 3, "and one press brings all three back");
    }

    #[test]
    fn the_journal_is_what_happened_including_the_undo() {
        // Not what is left on the undo stack: a document's history records
        // that somebody undid something, because they did.
        let (mut w, c, brick) = setup();
        w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        assert!(w.undo(&c));
        let journal = w.take_journal();
        assert_eq!(journal.len(), 2, "the add and the taking-back");
        assert!(matches!(journal[0], Edit::Add(_)));
        assert!(matches!(journal[1], Edit::Remove(_)));
        assert!(w.take_journal().is_empty(), "draining empties it");
    }

    #[test]
    fn a_journal_of_a_session_replays_to_the_same_model() {
        let (mut w, c, brick) = setup();
        for x in 0..4 {
            w.add_part(&c, brick, 4, Pos::from_cells(x * 5, 0, 0), Orientation::IDENTITY, first())
                .unwrap();
        }
        let ids: Vec<_> = w.model().iter().map(|i| i.id).collect();
        w.paint_many(&c, &ids[..2], 1);
        w.remove_parts(&c, &ids[3..]);

        let name = |_: PartId| "3001".to_owned();
        let ops: Vec<_> = w
            .take_journal()
            .iter()
            .flat_map(|e| crate::revision::to_delta(e, &name))
            .collect();
        assert!(!ops.is_empty());

        // Replaying those ops onto an empty workspace gives the same model.
        let mut replay = Workspace::new();
        let lookup = |_: &str| Some(brick);
        for op in &ops {
            if let Some(edit) = crate::revision::from_delta(op, &lookup) {
                replay.apply(&c, edit);
            }
        }
        let mut theirs: Vec<u64> = replay.model().iter().map(|i| i.id.0).collect();
        let mut ours: Vec<u64> = w.model().iter().map(|i| i.id.0).collect();
        theirs.sort_unstable();
        ours.sort_unstable();
        assert_eq!(theirs, ours);
    }

    #[test]
    fn every_step_edit_inverts_to_itself() {
        let (mut w, c, brick) = setup();
        w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        let before: Vec<String> = w.model().steps().iter().map(|s| s.name.clone()).collect();

        let second = w.add_step("Two");
        w.rename_step(second, "Renamed");
        w.move_step(second, 0);
        let part = w.model().iter().next().expect("a part").id;
        assert!(w.set_part_step(part, second));

        for _ in 0..4 {
            assert!(w.undo(&c));
        }
        let after: Vec<String> = w.model().steps().iter().map(|s| s.name.clone()).collect();
        assert_eq!(before, after, "four edits, four presses, back where it started");
    }

    #[test]
    fn undoing_a_step_removal_puts_its_parts_back_where_they_were() {
        // The heir rule is not invertible from the result, so the edit has to
        // carry what it moved.
        let (mut w, c, brick) = setup();
        let second = w.add_step("Two");
        let id = w
            .add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, second)
            .unwrap();
        assert_eq!(w.model().get(id).expect("there").step, second);

        assert!(w.remove_step(second));
        assert_ne!(w.model().get(id).expect("still there").step, second, "it went to the heir");

        assert!(w.undo(&c));
        assert_eq!(w.model().get(id).expect("there").step, second, "and came back");
        assert_eq!(w.model().steps().len(), 2);
    }

    #[test]
    fn redo_reuses_the_step_id_it_minted() {
        // Otherwise a part placed into the step before the undo comes back
        // naming an id nothing has.
        let (mut w, c, _brick) = setup();
        let made = w.add_step("Two");
        assert!(w.undo(&c));
        assert!(w.redo(&c));
        assert!(w.model().step(made).is_some(), "the same step, not a new one");
    }

    #[test]
    fn the_last_step_cannot_be_removed_and_nothing_is_recorded() {
        let (mut w, _c, _brick) = setup();
        let depth = w.history().depth();
        assert!(!w.remove_step(w.model().first_step()));
        assert_eq!(w.history().depth(), depth, "a refused edit is not history");
    }

    #[test]
    fn adding_a_part_grows_the_model_and_the_grid() {
        let (mut w, c, brick) = setup();
        w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        assert_eq!(w.model().len(), 1);
        assert_eq!(w.occupancy().occupied_cells(), 4 * 3 * 2);
    }

    #[test]
    fn overlapping_placement_is_refused_and_changes_nothing() {
        let (mut w, c, brick) = setup();
        w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        let before = w.revision();
        let err = w
            .add_part(&c, brick, 4, Pos::from_cells(2, 0, 0), Orientation::IDENTITY, first())
            .unwrap_err();
        assert!(matches!(err, BuildError::Collision(_)));
        assert_eq!(w.model().len(), 1);
        assert_eq!(w.revision(), before, "a refused edit must not bump the revision");
    }

    #[test]
    fn undo_restores_the_part_with_its_original_id() {
        let (mut w, c, brick) = setup();
        let id = w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        w.remove_part(&c, id).unwrap();
        assert!(w.model().get(id).is_none());

        assert!(w.undo(&c));
        let restored = w.model().get(id).expect("same id comes back");
        assert_eq!(restored.grid().map(|(pos, _)| pos), Some(Pos::from_cells(0, 0, 0)));
        assert_eq!(w.occupancy().occupied_cells(), 4 * 3 * 2);
    }

    #[test]
    fn a_part_weight_is_one_undo_and_redo_puts_it_back() {
        let (mut w, c, brick) = setup();
        w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        w.add_part(&c, brick, 4, Pos::from_cells(0, 3, 0), Orientation::IDENTITY, first()).unwrap();
        let catalog_total = w.analyze(&c).total_weight_g;

        assert_eq!(w.set_part_weight(brick, Some(5.0)), Ok(true));
        assert_eq!(w.history().undo_label(), Some("Set part weight"));
        assert!((w.analyze(&c).total_weight_g - 10.0).abs() < 1e-4, "both bricks weigh what was set");
        assert_eq!(w.set_part_weight(brick, Some(5.0)), Ok(false), "the same weight is not an edit");

        assert_eq!(w.set_part_weight(brick, Some(6.0)), Ok(true));
        assert!(w.undo(&c));
        assert_eq!(w.model().weight_override(brick), Some(5.0), "undo restores the old weight");
        assert!(w.undo(&c));
        assert_eq!(w.model().weight_override(brick), None);
        assert_eq!(w.analyze(&c).total_weight_g, catalog_total);
        assert!(w.redo(&c));
        assert_eq!(w.model().weight_override(brick), Some(5.0));

        // Back to the catalog's is an edit too.
        assert_eq!(w.set_part_weight(brick, None), Ok(true));
        assert_eq!(w.model().weight_override(brick), None);
        assert!(w.undo(&c));
        assert_eq!(w.model().weight_override(brick), Some(5.0));
    }

    #[test]
    fn a_weight_that_is_not_a_weight_is_refused_and_not_recorded() {
        let (mut w, _, brick) = setup();
        let (depth, revision) = (w.history().depth(), w.revision());
        for bad in [0.0, -2.0, f32::NAN, f32::INFINITY] {
            assert_eq!(w.set_part_weight(brick, Some(bad)), Err(InvalidWeight), "{bad}");
        }
        assert_eq!((w.history().depth(), w.revision()), (depth, revision));
        assert_eq!(w.model().weight_override(brick), None);
    }

    #[test]
    fn a_step_and_a_pose_weigh_what_the_builder_set() {
        let (mut w, c, brick) = setup();
        w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        w.set_part_weight(brick, Some(7.0)).unwrap();
        assert!((w.analyze_through(&c, first()).total_weight_g - 7.0).abs() < 1e-4);
        let view = posed::View::of(&c, w.model(), &Default::default(), Some(first()));
        assert!((w.analyze_posed(&c, &view).total_weight_g - 7.0).abs() < 1e-4);
    }

    #[test]
    fn undo_redo_walks_a_multi_step_history() {
        let (mut w, c, brick) = setup();
        w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        w.add_part(&c, brick, 4, Pos::from_cells(0, 3, 0), Orientation::IDENTITY, first()).unwrap();
        w.add_part(&c, brick, 4, Pos::from_cells(0, 6, 0), Orientation::IDENTITY, first()).unwrap();
        assert_eq!(w.model().len(), 3);

        for expected in [2, 1, 0] {
            assert!(w.undo(&c));
            assert_eq!(w.model().len(), expected);
        }
        assert!(!w.undo(&c));

        for expected in [1, 2, 3] {
            assert!(w.redo(&c));
            assert_eq!(w.model().len(), expected);
        }
        assert!(!w.redo(&c));
    }

    #[test]
    fn a_part_can_move_onto_cells_it_already_occupies() {
        let (mut w, c, brick) = setup();
        let id = w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        // Shift by one stud — the old and new footprints overlap heavily.
        w.transform_part(&c, id, Pos::from_cells(1, 0, 0), Orientation::IDENTITY)
            .expect("a part must not block itself");
        assert_eq!(
            w.model().get(id).unwrap().grid().map(|(pos, _)| pos),
            Some(Pos::from_cells(1, 0, 0))
        );
        assert_eq!(w.occupancy().occupied_cells(), 4 * 3 * 2);
    }

    #[test]
    fn rotation_is_blocked_when_the_new_footprint_collides() {
        let (mut w, c, brick) = setup();
        let id = w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        // Flat, the brick spans z = -20..20 LDU; turned, z = -40..40. Park a
        // blocker in the strip only the turned one reaches.
        w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 2), Orientation::IDENTITY, first()).unwrap();
        assert!(matches!(
            w.transform_part(&c, id, Pos::from_cells(0, 0, 0), Orientation::IDENTITY.yaw_cw()),
            Err(BuildError::Collision(_))
        ));
        assert_eq!(
            w.model().get(id).unwrap().grid().map(|(_, orient)| orient),
            Some(Orientation::IDENTITY)
        );
    }

    #[test]
    fn undoing_a_move_puts_the_grid_back() {
        let (mut w, c, brick) = setup();
        let id = w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        w.transform_part(&c, id, Pos::from_cells(6, 0, 0), Orientation::IDENTITY.yaw_cw()).unwrap();
        w.undo(&c);
        let inst = w.model().get(id).unwrap();
        assert_eq!(
            inst.grid(),
            Some((Pos::from_cells(0, 0, 0), Orientation::IDENTITY))
        );
        assert_eq!(w.occupancy().occupied_cells(), 4 * 3 * 2);
        assert_eq!(w.occupancy().at(Pos::from_cells(0, 0, 0)), Some(id));
    }

    #[test]
    fn paint_is_undoable() {
        let (mut w, c, brick) = setup();
        let id = w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        w.paint_part(&c, id, 14).unwrap();
        assert_eq!(w.model().get(id).unwrap().color, 14);
        w.undo(&c);
        assert_eq!(w.model().get(id).unwrap().color, 4);
    }

    #[test]
    fn a_loaded_model_rebuilds_the_occupancy_grid() {
        let (mut w, c, brick) = setup();
        w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        let json = project::to_json(w.model(), "t", |p| c.designation(p).to_string());

        let (loaded, _) = project::from_json(&json, |d| c.find(d), |p| c.size(p).extent()).unwrap();
        let mut fresh = Workspace::new();
        fresh.load_model(&c, loaded);
        assert_eq!(fresh.occupancy().occupied_cells(), 4 * 3 * 2);
        assert!(!fresh.history().can_undo(), "loading is not an undoable edit");
    }

    #[test]
    fn analysis_sees_a_two_brick_stack() {
        let (mut w, c, brick) = setup();
        w.add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        w.add_part(&c, brick, 4, Pos::from_cells(0, 3, 0), Orientation::IDENTITY, first()).unwrap();
        let a = w.analyze(&c);
        assert_eq!(a.part_count, 2);
        assert!((a.total_weight_g - 4.6).abs() < 1e-3);
        assert_eq!(a.connections.len(), 1);
        assert_eq!(a.balance, Balance::Stable);
    }
}

#[cfg(test)]
mod snap_tests {
    use super::*;
    use litor_ldraw::ConnectorKind;
    use litor_snap::Allowed;

    const fn first() -> StepId {
        StepId::FIRST
    }

    /// A ray straight down at a point on the ground.
    fn down_ray(x: f32, z: f32) -> pick::Ray {
        pick::Ray { origin: glam::Vec3::new(x, 400.0, z), dir: -glam::Vec3::Y }
    }

    fn library_catalog() -> Option<&'static Catalog> {
        let c = Catalog::shared();
        if !c.has_ldraw() {
            litor_parts::skip::no_library();
            return None;
        }
        Some(c)
    }

    #[test]
    fn snapping_seats_a_brick_on_the_studs_of_the_one_below() {
        let Some(catalog) = library_catalog() else { return };
        let brick = catalog.find("3001").expect("Brick 2 x 4");
        let mut w = Workspace::new();
        w.add_part(&catalog, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, first()).unwrap();

        // The engine gets the same question the cursor asks: a ray at the
        // middle of the brick's top face.
        let snap = w
            .resolve_snap(&catalog, &down_ray(0.0, 0.0), brick, Allowed::Upright)
            .expect("a brick should find the brick below");
        assert_eq!(snap.joints, 8, "landing square engages all eight studs");
        assert_eq!(snap.pos.y, 24, "one brick up");
        assert!(snap.valid, "resting on top is not a collision");
    }

    /// Whether a placement is blocked is asked of the first part in the way
    /// where it used to be asked of every one: the same answer, which the
    /// parts of the sample over most of the places a hover reaches say.
    #[test]
    fn the_first_part_in_the_way_is_the_answer_the_whole_list_gives() {
        let Some(library) = library_catalog() else { return };
        let sample = crate::demo::sample(library);
        let catalog = sample.catalog.as_ref().unwrap_or(library);
        let w = &sample.workspace;
        let (mut blocked, mut free) = (0, 0);
        for name in ["32524", "3001", "2780", "3705"] {
            let part = catalog.find(name).expect("in the library");
            for inst in w.model().iter().step_by(61).take(40) {
                for by in [(0, 0, 0), (0, -8, 0), (10, 0, 10), (-20, 8, 0), (0, -48, 0)] {
                    let o = inst.origin();
                    let at = Pos::new(o.x.round() as i32 + by.0, o.y.round() as i32 + by.1, o.z.round() as i32 + by.2);
                    for orient in [Orientation::IDENTITY, Orientation::ALL[7]] {
                        let probe = PartInstance::on_grid(PartInstanceId(u64::MAX), part, 0, at, orient, first());
                        let all = w.blockers_of(catalog, &probe);
                        assert_eq!(w.is_blocked(catalog, &probe), !all.is_empty(), "{name} at {at:?} {orient:?}: {all:?}");
                        if all.is_empty() { free += 1 } else { blocked += 1 }
                    }
                }
            }
        }
        assert!(blocked > 100 && free > 50, "both answers asked: {blocked} blocked, {free} free");
    }

    #[test]
    fn the_index_forgets_a_part_that_was_removed() {
        let Some(catalog) = library_catalog() else { return };
        let brick = catalog.find("3001").expect("Brick 2 x 4");
        let mut w = Workspace::new();
        let id = w.add_part(&catalog, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        assert!(!w.sockets().is_empty());

        w.remove_part(&catalog, id).unwrap();
        assert_eq!(w.sockets().len(), 0, "its connectors go with it");
        assert!(w.resolve_snap(&catalog, &down_ray(0.0, 0.0), brick, Allowed::Upright).is_none());
    }

    #[test]
    fn undo_puts_the_connectors_back() {
        let Some(catalog) = library_catalog() else { return };
        let brick = catalog.find("3001").expect("Brick 2 x 4");
        let mut w = Workspace::new();
        let id = w.add_part(&catalog, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        let before = w.sockets().len();

        w.remove_part(&catalog, id).unwrap();
        w.undo(&catalog);
        assert_eq!(w.sockets().len(), before, "a resurrected part can be built on again");
    }

    #[test]
    fn disconnect_lifts_a_brick_off_the_studs_it_sits_on() {
        let Some(catalog) = library_catalog() else { return };
        let brick = catalog.find("3001").expect("Brick 2 x 4");
        let mut w = Workspace::new();
        let low = w.add_part(&catalog, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        let high = w.add_part(&catalog, brick, 4, Pos::new(0, 24, 0), Orientation::IDENTITY, first()).unwrap();
        assert!(w.relations().iter().any(|r| r.state == connect::RelationState::Confirmed));

        let up = w.disconnect_move(high, low).expect("studs can be pulled apart");
        assert_eq!(up, glam::Vec3::new(0.0, 8.0, 0.0), "one plate, upward");
        assert_eq!(w.disconnect_move(low, high), Some(glam::Vec3::new(0.0, -8.0, 0.0)), "the lower one backs off down");

        let inst = w.model().get(high).unwrap();
        let to = litor_model::Placement::from_transform(inst.transform().translated(up));
        w.transform_many(&catalog, &[(high, to)]).expect("nothing above it");
        assert!(
            !w.relations().iter().any(|r| r.state == connect::RelationState::Confirmed),
            "no longer connected"
        );
        assert!(w.seatings().iter().all(|s| s.part != high), "and too far off to be offered back");
        assert_eq!(w.disconnect_move(high, low), None, "nothing joins them now");
    }

    #[test]
    fn a_pin_finds_a_technic_hole_the_grid_could_not() {
        let Some(catalog) = library_catalog() else { return };
        let beam = catalog.find("3894").expect("Technic Brick 1 x 6 with Holes");
        let pin = catalog.find("3673").expect("Technic Pin");
        let mut w = Workspace::new();
        w.add_part(&catalog, beam, 71, Pos::new(0, 0, 0), Orientation::IDENTITY, first()).unwrap();

        // Aim at the beam's side, where a hole is — not at its top.
        let hole_height = 14.0;
        let ray = pick::Ray {
            origin: glam::Vec3::new(0.0, hole_height, 400.0),
            dir: -glam::Vec3::Z,
        };
        let snap = w
            .resolve_snap(&catalog, &ray, pin, Allowed::Any)
            .expect("a pin should find a hole");
        assert!(snap.freedom.rotates(), "a pin turns in its hole");
        assert_ne!(snap.orient, Orientation::IDENTITY, "the pin had to be turned to fit");
    }

    /// Place what `resolve_snap` proposed, collisions prevented as they are
    /// by default — a clip's box takes in the bar it grips, and that is not
    /// in its way — and say what joins it to `to`.
    fn seat(w: &mut Workspace, catalog: &Catalog, part: PartId, snap: &SnapPlacement, to: PartInstanceId) -> (PartInstanceId, connect::Relation) {
        assert!(snap.valid, "it runs into nothing but what it is joined to");
        let id = w.add_part(catalog, part, 1, snap.pos, snap.orient, first()).expect("placed under Prevent");
        let pair = if id < to { (id, to) } else { (to, id) };
        let relation = w.relations().into_iter().find(|r| r.parts == pair).expect("the two are related");
        (id, relation)
    }

    fn x_of(w: &Workspace, id: PartInstanceId) -> i32 {
        match w.model().get(id).unwrap().placement {
            litor_model::Placement::Grid { pos, .. } => pos.x,
            litor_model::Placement::Free(_) => panic!("snapped onto the grid"),
        }
    }

    #[test]
    fn a_clip_plate_goes_on_a_handle_and_lies_out_from_it() {
        let Some(catalog) = library_catalog() else { return };
        let handle = catalog.find("60478").expect("Plate 1 x 2 with Handle on End");
        let clip = catalog.find("63868").expect("Plate 1 x 2 with Clip Horizontal on End");
        let mut w = Workspace::new();
        let held = w.add_part(&catalog, handle, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, first()).unwrap();

        // Straight down onto the handle, which runs along Z at the plate's +X
        // end. Its two studs are in reach too, and the clip plate's two tubes
        // would sit on them; pointed at the handle, the handle is meant.
        let snap = w.resolve_snap(&catalog, &down_ray(22.0, 0.0), clip, Allowed::Any).expect("a clip finds the handle");
        assert_eq!(snap.freedom, litor_snap::Freedom::SlideRotate, "it slides along the handle and turns about it");
        let (id, joined) = seat(&mut w, &catalog, clip, &snap, held);
        assert_eq!(joined.state, connect::RelationState::Confirmed, "{}", joined.explain());
        assert_eq!(joined.confirmed, vec![(ConnectorKind::Bar, 1)], "{}", joined.explain());
        // Of the ways round the clip grips the handle, the one that runs
        // least into the other plate: out past the handle, not on top of it.
        assert!(x_of(&w, id) > 22, "the clip plate lies beyond the handle, at {}", x_of(&w, id));

        // And it comes off again in one undo.
        assert!(w.undo(&catalog));
        assert!(w.model().get(id).is_none());
    }

    #[test]
    fn a_clip_that_also_runs_into_a_third_part_is_still_refused() {
        let Some(catalog) = library_catalog() else { return };
        let handle = catalog.find("60478").expect("Plate 1 x 2 with Handle on End");
        let tile = catalog.find("15712").expect("Tile 1 x 1 with Clip");
        let brick = catalog.find("3005").expect("Brick 1 x 1");
        let mut w = Workspace::new();
        w.add_part(&catalog, handle, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        let ray = down_ray(22.0, 0.0);
        let held = Allowed::Only(Orientation::IDENTITY);
        let snap = w.resolve_snap(&catalog, &ray, tile, held).expect("the clip finds the handle");
        assert_eq!(snap.freedom, litor_snap::Freedom::SlideRotate);
        assert!(snap.valid, "alone, the handle it grips is not in its way");
        let at = snap.pos;

        // A brick where the tile would hang, joined to nothing of it.
        w.set_allow_overlap(true);
        let wall = w.add_part(&catalog, brick, 1, Pos::new(at.x + 10, at.y - 16, at.z), Orientation::IDENTITY, first()).unwrap();
        w.set_allow_overlap(false);
        let again = w.resolve_snap(&catalog, &ray, tile, held).expect("still the handle");
        assert_eq!(again.pos, at);
        assert!(!again.valid, "the brick is in the way");
        match w.add_part(&catalog, tile, 1, again.pos, again.orient, first()) {
            Err(BuildError::Collision(blockers)) => assert_eq!(blockers, vec![wall], "the brick, not the handle"),
            other => panic!("refused for the brick, got {other:?}"),
        }
        assert_eq!(w.blockers(&catalog, tile, again.pos, again.orient), vec![wall], "and only it is warned of");
    }

    #[test]
    fn a_pin_goes_into_a_beam_s_hole_with_collisions_prevented() {
        let Some(catalog) = library_catalog() else { return };
        let beam = catalog.find("3894").expect("Technic Brick 1 x 6 with Holes");
        let pin = catalog.find("3673").expect("Technic Pin");
        let mut w = Workspace::new();
        let held = w.add_part(&catalog, beam, 71, Pos::new(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        let ray = pick::Ray { origin: glam::Vec3::new(0.0, 14.0, 400.0), dir: -glam::Vec3::Z };
        let snap = w.resolve_snap(&catalog, &ray, pin, Allowed::Any).expect("a pin finds a hole");
        let probe = PartInstance::on_grid(PartInstanceId(u64::MAX), pin, 0, snap.pos, snap.orient, first());
        assert_eq!(w.occ.blockers(&probe, catalog.size(pin).extent()), vec![held], "its box is in the beam's");
        let (_, joined) = seat(&mut w, &catalog, pin, &snap, held);
        assert_eq!(joined.state, connect::RelationState::Confirmed, "{}", joined.explain());
    }

    #[test]
    fn a_round_plate_with_an_open_stud_goes_onto_the_top_of_a_bar() {
        let Some(catalog) = library_catalog() else { return };
        let bar = catalog.find("87994").expect("Bar 3L");
        let round = catalog.find("85861").expect("Plate 1 x 1 Round with Open Stud");
        let mut w = Workspace::new();
        let held = w.add_part(&catalog, bar, 0, Pos::new(0, 0, 0), Orientation::IDENTITY, first()).unwrap();

        let snap = w
            .resolve_snap(&catalog, &down_ray(0.0, 0.0), round, Allowed::Only(Orientation::IDENTITY))
            .expect("its hole takes the bar");
        assert_eq!(snap.freedom, litor_snap::Freedom::SlideRotate);
        // Its hole's middle on the bar's top end, which the cursor is on.
        assert!((snap.pos.y - 52).abs() <= 1, "at {:?}", snap.pos);
        let (_, joined) = seat(&mut w, &catalog, round, &snap, held);
        assert_eq!(joined.confirmed, vec![(ConnectorKind::Bar, 1)], "{}", joined.explain());
    }

    #[test]
    fn an_arm_s_bar_goes_into_the_shoulder_by_its_tip() {
        let Some(catalog) = library_catalog() else { return };
        let torso = catalog.find("u9102").expect("Figure Fabuland Torso");
        let arm = catalog.find("u9101").expect("Figure Fabuland Arm");
        let mut w = Workspace::new();
        let held = w.add_part(&catalog, torso, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, first()).unwrap();

        // At the right shoulder, from the right.
        let ray = pick::Ray { origin: glam::Vec3::new(400.0, 35.0, 0.0), dir: -glam::Vec3::X };
        let snap = w.resolve_snap(&catalog, &ray, arm, Allowed::Only(Orientation::IDENTITY)).expect("the arm's bar finds the hole");
        assert_eq!(snap.freedom, litor_snap::Freedom::SlideRotate);
        // The bar's tip in the hole, the arm hanging outside the torso: of
        // its two ends, the one that leaves the arm least inside it.
        assert_eq!((snap.pos.x, snap.pos.y), (27, 5), "{:?}", snap.pos);
        let (_, joined) = seat(&mut w, &catalog, arm, &snap, held);
        assert_eq!(joined.confirmed, vec![(ConnectorKind::Bar, 1)], "{}", joined.explain());
    }

    #[test]
    fn a_ball_goes_into_a_socket_centre_on_centre() {
        // A Joint-8 ball into a Joint-8 socket, read at the origin of the
        // socket primitive the library draws it with.
        let Some(catalog) = library_catalog() else { return };
        let plate = catalog.find("14418").expect("Plate 1 x 2 with Socket Joint-8 with Friction");
        let ball = catalog.find("22890").expect("Plate 1 x 2 with Ball Joint-8 on End");
        let socket = catalog.connectors(plate).iter().find(|c| c.kind == ConnectorKind::Socket).copied().expect("the socket");
        let mut w = Workspace::new();
        let held = w.add_part(&catalog, plate, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, first()).unwrap();

        let snap = w
            .resolve_snap(&catalog, &down_ray(socket.position.x, socket.position.z), ball, Allowed::Any)
            .expect("the ball finds the socket");
        assert_eq!(snap.freedom, litor_snap::Freedom::Rotate);
        let (id, joined) = seat(&mut w, &catalog, ball, &snap, held);
        assert_eq!(joined.confirmed, vec![(ConnectorKind::Ball, 1)], "{}", joined.explain());
        let centre = w.sockets().of_owner(id).find(|(_, s)| s.kind == ConnectorKind::Ball).map(|(_, s)| s.pos).expect("its ball");
        assert!(centre.distance(socket.position) < 1.0, "the ball's centre on the socket's: {centre} {socket:?}");
    }

    #[test]
    fn a_click_hinge_finger_goes_between_the_fork_laid_out_flat() {
        let Some(catalog) = library_catalog() else { return };
        let fork = catalog.find("44302a").expect("Hinge Plate 1 x 2 Locking with Dual Finger on End");
        let finger = catalog.find("44301a").expect("Hinge Plate 1 x 2 Locking with Single Finger on End");
        let mut w = Workspace::new();
        let held = w.add_part(&catalog, fork, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, first()).unwrap();

        let snap = w.resolve_snap(&catalog, &down_ray(22.0, 0.0), finger, Allowed::Any).expect("the finger finds the fork");
        assert_eq!(snap.freedom, litor_snap::Freedom::Rotate);
        let (id, joined) = seat(&mut w, &catalog, finger, &snap, held);
        assert_eq!(joined.confirmed, vec![(ConnectorKind::HingeFinger, 1)], "{}", joined.explain());
        // Turned end to end: the roll that is not folded into the fork's plate.
        assert!(x_of(&w, id) > 22, "at {}", x_of(&w, id));
    }

    #[test]
    fn a_head_s_hollow_stud_does_not_take_it_off_the_stud_it_is_pointed_at() {
        // The hollow stud on top of a minifig head is drawn as a clip is, and
        // read as one. Beside the plate stands a bar the head could slide
        // down on; pointed between a stud and the bar, nearer the stud, the
        // head goes on the stud.
        let Some(catalog) = library_catalog() else { return };
        let plate = catalog.find("3022").expect("Plate 2 x 2");
        let bar = catalog.find("87994").expect("Bar 3L");
        let head = catalog.find("3626b").expect("Minifig Head with Blocked Hollow Stud");
        assert!(catalog.connectors(head).iter().any(|c| c.kind == ConnectorKind::Clip), "the false clip is still read");
        let mut w = Workspace::new();
        w.add_part(&catalog, plate, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, first()).unwrap();
        w.add_part(&catalog, bar, 0, Pos::new(30, 0, 10), Orientation::IDENTITY, first()).unwrap();

        let snap = w
            .resolve_snap(&catalog, &down_ray(17.0, 10.0), head, Allowed::Only(Orientation::IDENTITY))
            .expect("a snap");
        assert_eq!(snap.freedom, litor_snap::Freedom::Fixed, "the stud, not the bar");
        assert_eq!((snap.pos.x, snap.pos.y, snap.pos.z), (10, 8, 10));
    }
}

#[cfg(test)]
mod replace_tests {
    use super::*;
    use litor_model::{Orientation, Pos};

    #[test]
    fn clashes_are_found_before_apply_and_change_nothing() {
        let catalog = Catalog::new();
        let mut ws = Workspace::new();
        let brick = catalog.find("3001").expect("procedural brick");
        let id = ws
            .add_part(&catalog, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST)
            .expect("room");
        let here = ws.model().get(id).unwrap().clone();
        let revision = ws.revision();

        // A copy on top of it, and one well clear of it.
        let mut clear = here.clone();
        clear.placement = litor_model::Placement::Grid { pos: Pos::new(200, 0, 0), orient: Orientation::IDENTITY };
        let clashes = ws.add_clashes(&catalog, &[here.clone(), clear]);
        assert_eq!(clashes.clashing, vec![0]);
        assert_eq!(clashes.blockers, vec![id]);
        assert!(clashes.blocked);
        assert_eq!(ws.revision(), revision, "a dry run edits nothing");
        assert_eq!(ws.model().len(), 1);

        ws.set_allow_overlap(true);
        assert!(!ws.add_clashes(&catalog, &[here.clone()]).blocked, "overlap allowed: warned, not blocked");
        ws.set_allow_overlap(false);

        // Swapping a part for itself in place runs into nothing.
        assert!(ws.replace_clashes(&catalog, &[here]).clashing.is_empty());
    }

    #[test]
    fn a_step_note_and_view_undo() {
        let catalog = Catalog::new();
        let mut ws = Workspace::new();
        let step = ws.model().first_step();
        assert!(ws.set_step_note(step, "the base"));
        assert!(!ws.set_step_note(step, "the base"), "the same note is not an edit");
        assert!(ws.set_step_camera(step, Some([0.0, 0.0, 0.0, 0.5, 0.3, 400.0])));
        assert!(ws.undo(&catalog));
        assert_eq!(ws.model().step(step).unwrap().camera, None);
        assert!(ws.undo(&catalog));
        assert_eq!(ws.model().step(step).unwrap().note, "");
        assert!(ws.redo(&catalog));
        assert_eq!(ws.model().step(step).unwrap().note, "the base");
    }

    #[test]
    fn a_replace_keeps_the_id_and_undoes_in_one() {
        let catalog = Catalog::new();
        let mut ws = Workspace::new();
        let brick = catalog.find("3001").expect("procedural brick");
        let plate = catalog.find("3020").unwrap_or(brick);
        let id = ws
            .add_part(&catalog, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST)
            .expect("room");
        let mut swapped = ws.model().get(id).unwrap().clone();
        swapped.part = plate;
        swapped.color = 1;
        assert_eq!(ws.replace_parts(&catalog, &[swapped.clone()]).expect("fits"), 1);
        assert_eq!(ws.model().get(id), Some(&swapped));
        assert_eq!(ws.model().len(), 1);
        assert!(ws.undo(&catalog));
        assert_eq!(ws.model().get(id).unwrap().part, brick);
        assert!(ws.undo(&catalog), "then the add");
        assert!(ws.model().is_empty(), "two edits, two undos");
    }

    #[test]
    fn a_replace_that_would_collide_changes_nothing() {
        let catalog = Catalog::new();
        let mut ws = Workspace::new();
        let brick = catalog.find("3001").expect("procedural brick");
        let a = ws.add_part(&catalog, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST).unwrap();
        let _b = ws.add_part(&catalog, brick, 4, Pos::new(200, 0, 0), Orientation::IDENTITY, StepId::FIRST).unwrap();
        let mut moved = ws.model().get(a).unwrap().clone();
        moved.placement = litor_model::Placement::Grid { pos: Pos::new(200, 0, 0), orient: Orientation::IDENTITY };
        let before = ws.model().get(a).cloned();
        assert!(ws.replace_parts(&catalog, &[moved]).is_err());
        assert_eq!(ws.model().get(a).cloned(), before);
    }
}

#[cfg(test)]
mod collision_tests {
    use super::*;

    fn setup() -> (Workspace, Catalog, PartId) {
        let catalog = Catalog::new();
        let brick = catalog.find("3001").unwrap();
        (Workspace::new(), catalog, brick)
    }

    #[test]
    fn overlapping_is_refused_unless_it_is_allowed() {
        let (mut w, c, brick) = setup();
        let at = Pos::from_cells(0, 0, 0);
        w.add_part(&c, brick, 4, at, Orientation::IDENTITY, StepId::FIRST).unwrap();

        // The default is what the editor has always done.
        assert!(matches!(
            w.add_part(&c, brick, 4, at, Orientation::IDENTITY, StepId::FIRST),
            Err(BuildError::Collision(_))
        ));

        w.set_allow_overlap(true);
        assert!(w.add_part(&c, brick, 4, at, Orientation::IDENTITY, StepId::FIRST).is_ok());
        assert_eq!(w.model().len(), 2, "the builder asked for the room");
    }

    #[test]
    fn what_a_placement_would_hit_can_be_asked_without_attempting_it() {
        let (mut w, c, brick) = setup();
        let at = Pos::from_cells(0, 0, 0);
        let id = w.add_part(&c, brick, 4, at, Orientation::IDENTITY, StepId::FIRST).unwrap();

        assert_eq!(w.blockers(&c, brick, at, Orientation::IDENTITY), vec![id]);
        assert!(
            w.blockers(&c, brick, Pos::from_cells(0, 3, 0), Orientation::IDENTITY).is_empty(),
            "stacking on top hits nothing"
        );
        assert_eq!(w.model().len(), 1, "asking places nothing");
    }
}

/// Put the model down on a flat floor and let it settle ([`settle`]).
fn settled_on_floor(catalog: &Catalog, model: &Model, com: glam::Vec3) -> Option<settle::Settled> {
    let placed: Vec<(glam::Mat4, ([f32; 3], [f32; 3]))> = model
        .iter()
        .map(|inst| (glam::Mat4::from_cols_array(&inst.transform().to_mat4()), catalog.mesh(inst.part).bounds()))
        .collect();
    let corners = |m: glam::Mat4, (lo, hi): ([f32; 3], [f32; 3])| {
        (0..8).map(move |k| {
            m.transform_point3(glam::Vec3::new(
                if k & 1 == 0 { lo[0] } else { hi[0] },
                if k & 2 == 0 { lo[1] } else { hi[1] },
                if k & 4 == 0 { lo[2] } else { hi[2] },
            ))
        })
    };
    let (mut lo, mut hi) = (glam::Vec3::splat(f32::INFINITY), glam::Vec3::splat(f32::NEG_INFINITY));
    let mut lows = Vec::with_capacity(placed.len());
    for (m, b) in &placed {
        let low = corners(*m, *b).fold(f32::INFINITY, |y, p| y.min(p.y));
        for p in corners(*m, *b) {
            lo = lo.min(p);
            hi = hi.max(p);
        }
        lows.push(low);
    }
    // Only geometry the floor can reach before the model leans past the
    // limit: the floor rises at most that steeply across the whole model.
    let span = glam::Vec2::new(hi.x - lo.x, hi.z - lo.z).length();
    let reach = lo.y + span * settle::LEAN_LIMIT.to_radians().tan() + settle::ON_FLOOR;
    let mut points = Vec::new();
    for (i, inst) in model.iter().enumerate() {
        if lows[i] > reach {
            continue;
        }
        let mesh = catalog.mesh(inst.part);
        let m = placed[i].0;
        points.extend(
            mesh.vertices.iter().map(|v| m.transform_point3(glam::Vec3::from(v.position))).filter(|p| p.y <= reach).map(|p| (p, i)),
        );
    }
    settle::settle(&points, com)
}

impl Workspace {
    /// Put the model down on a flat floor, let it settle, and take the
    /// support, the margin and the verdict from where it comes to rest.
    fn settle_onto_floor(&self, catalog: &Catalog, model: &Model, out: &mut Analysis) {
        let com = glam::Vec3::from(out.centre_of_mass);
        let settled = {
            let mut cache = self.floor(catalog);
            let key = placements_key(model, com.to_array().map(f32::to_bits));
            match &cache.settled {
                Some((at, settled)) if *at == key => settled.clone(),
                _ => {
                    let settled = settled_on_floor(catalog, model, com);
                    cache.settled = Some((key, settled.clone()));
                    settled
                }
            }
        };
        let Some(settled) = settled else { return };
        out.support_area_mm2 = analyze::polygon_area(&settled.polygon) * analyze::MM_PER_LDU * analyze::MM_PER_LDU;
        out.ground_contacts = settled.owners.len();
        // The owners are indices into the model, in its own order.
        let ids: Vec<PartInstanceId> = model.iter().map(|i| i.id).collect();
        out.support_parts = settled.owners.iter().filter_map(|i| ids.get(*i).copied()).collect();
        out.support_polygon = settled.polygon;
        out.lean_deg = settled.lean_deg;
        // Where the floor holds the model is geometry and is always worth
        // drawing; whether it stands is not judged on a model that is mostly
        // parts nothing can be said about.
        if out.balance == analyze::Balance::Indeterminate {
            return;
        }
        out.balance_margin_mm = settled.margin * analyze::MM_PER_LDU;
        out.balance = if settled.falls { analyze::Balance::Unstable } else { analyze::grade(out.balance_margin_mm) };
    }
}
