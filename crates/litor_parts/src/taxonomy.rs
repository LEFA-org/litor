//! The parts browser's tree: LDraw's ninety-odd categories, gathered into
//! seventeen groups a builder looks in, each split a second time where it is
//! big enough to want it.
//!
//! **One table, here, and nowhere else.** The groups and their leaves are
//! [`Group`] and [`Leaf`]; where a part goes is [`RULES`], read top to bottom,
//! the first rule that fits winning. A rule names the LDraw categories it
//! takes (`!CATEGORY`, or the description's first word — LDraw's own rule,
//! see `litor_ldraw::ScannedPart::category_or_inferred`), how the
//! description starts, and words it has. The browser, the search's scope and
//! its suggestions all read [`Catalog::leaf`]; nothing in the interface
//! decides what a part is.
//!
//! Why a second classification at all: LDraw's categories are flat and
//! uneven. `Minifig` holds 3,000 parts — torsos, heads, legs — and `Technic`
//! 1,100, beams beside gears beside pneumatics, while `Clikits` holds three.
//! A builder looks for "Technic, gears", not for the `Technic` category and
//! then the word. The description says what LDraw's category does not:
//! every Technic gear is named `Technic Gear …`, every torso `Minifig Torso …`.
//!
//! Three things are decided before the table:
//!
//! * **A sticker shortcut is the part it is stuck on.** `Sticker Shortcut`
//!   is LDraw's category for "Slope Brick 45 2 x 2 with … Sticker": a slope,
//!   which a builder looks for among the slopes. Its description's first
//!   word is tried as its category; only what that does not place stays
//!   with the stickers.
//! * **A part another library brought, Unsorted, is tried by its first
//!   word too**, the way LDraw infers a category.
//! * **Another building system goes by its name wherever LDraw filed it**:
//!   `Duplo Brick 2 x 4` has `!CATEGORY Brick`, and is not a brick.
//!
//! Coverage, measured on the official library (`tests` below): all but a
//! handful of the 20,000-odd browsable parts land in a group other than
//! Other — 3 of 20,435 when this was written. The test holds it to 98%.

use serde::{Deserialize, Serialize};

use crate::{Catalog, CategoryId};
use litor_model::PartId;

macro_rules! groups {
    ($($group:ident => $name:literal;)*) => {
        /// A first level of the tree.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        pub enum Group { $($group),* }

        impl Group {
            /// In the order the tree lists them.
            pub const ALL: &'static [Group] = &[$(Group::$group),*];

            /// Its name, in English: the key the interface translates.
            pub fn name(self) -> &'static str {
                match self { $(Group::$group => $name),* }
            }

            /// A name that stays put across releases, for the preferences.
            pub fn key(self) -> &'static str {
                match self { $(Group::$group => stringify!($group)),* }
            }

            /// Its leaves, in order.
            pub fn leaves(self) -> impl Iterator<Item = Leaf> {
                Leaf::ALL.iter().copied().filter(move |l| l.group() == self)
            }
        }
    };
}

macro_rules! leaves {
    ($($leaf:ident in $group:ident => $name:literal;)*) => {
        /// A second level of the tree: where a part is.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        pub enum Leaf { $($leaf),* }

        impl Leaf {
            /// In the order the tree lists them, group by group.
            pub const ALL: &'static [Leaf] = &[$(Leaf::$leaf),*];

            pub fn group(self) -> Group {
                match self { $(Leaf::$leaf => Group::$group),* }
            }

            /// Its name, in English: the key the interface translates.
            pub fn name(self) -> &'static str {
                match self { $(Leaf::$leaf => $name),* }
            }

            /// A name that stays put across releases, for the preferences.
            pub fn key(self) -> &'static str {
                match self { $(Leaf::$leaf => stringify!($leaf)),* }
            }

            fn index(self) -> usize {
                self as usize
            }
        }
    };
}

groups! {
    Bricks => "Bricks";
    Plates => "Plates";
    Tiles => "Tiles";
    Slopes => "Slopes & wedges";
    Technic => "Technic";
    Minifig => "Minifig";
    Figures => "Figures & animals";
    Vehicles => "Wheels & vehicles";
    Building => "Doors, windows & walls";
    Mechanisms => "Hinges & mechanisms";
    Baseplates => "Baseplates";
    Flexible => "Flexible";
    Electric => "Electric";
    Scenery => "Scenery";
    Stickers => "Stickers";
    OtherSystems => "Other systems";
    Other => "Other";
}

leaves! {
    BasicBricks in Bricks => "Basic bricks";
    ModifiedBricks in Bricks => "Modified bricks";
    RoundBricks in Bricks => "Round bricks & cones";
    Arches in Bricks => "Arches";
    PrintedBricks in Bricks => "Printed bricks";

    BasicPlates in Plates => "Basic plates";
    ModifiedPlates in Plates => "Modified plates";
    RoundPlates in Plates => "Round plates & dishes";
    Brackets in Plates => "Brackets";
    WedgePlates in Plates => "Wedge plates";

    BasicTiles in Tiles => "Basic tiles";
    ModifiedTiles in Tiles => "Modified tiles";
    RoundTiles in Tiles => "Round tiles";
    PrintedTiles in Tiles => "Printed tiles";

    BasicSlopes in Slopes => "Slopes";
    CurvedSlopes in Slopes => "Curved slopes";
    InvertedSlopes in Slopes => "Inverted slopes";
    Wedges in Slopes => "Wedges";
    PrintedSlopes in Slopes => "Printed slopes";

    Beams in Technic => "Beams";
    TechnicBricks in Technic => "Technic bricks & plates";
    Axles in Technic => "Axles";
    Pins in Technic => "Pins";
    Connectors in Technic => "Connectors & bushes";
    Gears in Technic => "Gears";
    TechnicPanels in Technic => "Technic panels";
    Pneumatics in Technic => "Pneumatics & shocks";
    Steering in Technic => "Steering & suspension";
    OtherTechnic in Technic => "Other Technic";

    Heads in Minifig => "Heads";
    Torsos in Minifig => "Torsos";
    Legs in Minifig => "Legs & hips";
    Arms in Minifig => "Arms & hands";
    Headwear in Minifig => "Headwear & hair";
    MinifigAccessories in Minifig => "Minifig accessories";
    OtherMinifig in Minifig => "Other minifig parts";

    Figures in Figures => "Figures";
    Animals in Figures => "Animals";

    WheelsTyres in Vehicles => "Wheels & tyres";
    VehicleParts in Vehicles => "Vehicle parts";
    Windscreens in Vehicles => "Windscreens";
    Trains in Vehicles => "Trains";
    Boats in Vehicles => "Boats";
    Aircraft in Vehicles => "Aircraft";

    Doors in Building => "Doors";
    Windows in Building => "Windows & glass";
    Panels in Building => "Panels";
    Fences in Building => "Fences, ladders & stairs";
    Supports in Building => "Supports & girders";

    Hinges in Mechanisms => "Hinges";
    Turntables in Mechanisms => "Turntables";
    Bars in Mechanisms => "Bars & antennas";
    Machinery in Mechanisms => "Cranes, winches & magnets";

    Baseplates in Baseplates => "Baseplates";

    Hoses in Flexible => "Hoses, cables & strings";
    Chains in Flexible => "Chains, treads & belts";
    Sheets in Flexible => "Cloth & sheets";

    Electric in Electric => "Electric";

    Plants in Scenery => "Plants";
    Rocks in Scenery => "Rocks";
    Containers in Scenery => "Containers";
    FlagsSigns in Scenery => "Flags & signs";
    Furniture in Scenery => "Furniture";

    Stickers in Stickers => "Stickers";

    Duplo in OtherSystems => "Duplo & Primo";
    Constraction in OtherSystems => "Bionicle & Constraction";
    OtherSystemParts in OtherSystems => "Znap, Modulex, Scala & more";

    Other in Other => "Other";
}

/// A place in the tree: a whole group, or one leaf of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Node {
    Group(Group),
    Leaf(Leaf),
}

impl Node {
    /// Whether a part in `leaf` is under this node.
    pub fn contains(self, leaf: Leaf) -> bool {
        match self {
            Node::Group(g) => leaf.group() == g,
            Node::Leaf(l) => l == leaf,
        }
    }

    pub fn group(self) -> Group {
        match self {
            Node::Group(g) => g,
            Node::Leaf(l) => l.group(),
        }
    }

    /// Its own name, in English.
    pub fn name(self) -> &'static str {
        match self {
            Node::Group(g) => g.name(),
            Node::Leaf(l) => l.name(),
        }
    }

    /// `Technic/Gears`-like, for the preferences: survives a leaf being
    /// renamed, not one being removed — and then [`Node::from_key`] says
    /// `None` and the browser shows every part.
    pub fn key(self) -> String {
        match self {
            Node::Group(g) => g.key().to_owned(),
            Node::Leaf(l) => format!("{}/{}", l.group().key(), l.key()),
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key.split_once('/') {
            Some((_, leaf)) => Leaf::ALL.iter().find(|l| l.key() == leaf).map(|l| Node::Leaf(*l)),
            None => Group::ALL.iter().find(|g| g.key() == key).map(|g| Node::Group(*g)),
        }
    }
}

/// How many browsable parts each leaf holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counts {
    leaves: Vec<usize>,
}

impl Counts {
    pub fn leaf(&self, leaf: Leaf) -> usize {
        self.leaves[leaf.index()]
    }

    pub fn group(&self, group: Group) -> usize {
        group.leaves().map(|l| self.leaf(l)).sum()
    }

    pub fn node(&self, node: Node) -> usize {
        match node {
            Node::Group(g) => self.group(g),
            Node::Leaf(l) => self.leaf(l),
        }
    }

    pub fn total(&self) -> usize {
        self.leaves.iter().sum()
    }
}

/// One line of the table.
pub struct Rule {
    /// LDraw categories it takes; empty for any.
    pub categories: &'static [&'static str],
    /// How the description starts (lower case, whole words), any of; empty
    /// for any.
    pub starts: &'static [&'static str],
    /// Words the description has (lower case, whole words), any of; empty
    /// for any. `printed` stands for a printed or stickered part, by its
    /// name or its number.
    pub has: &'static [&'static str],
    pub leaf: Leaf,
}

const fn rule(categories: &'static [&'static str], starts: &'static [&'static str], has: &'static [&'static str], leaf: Leaf) -> Rule {
    Rule { categories, starts, has, leaf }
}

/// What a printed part's name says. The number says it too: see
/// `search::index::is_printed`.
const PRINTED: &[&str] = &["printed"];

/// Where a part goes: the first rule that fits.
pub const RULES: &[Rule] = &[
    // A sheet of stickers is a sheet of stickers, whatever it is for.
    rule(&["Sticker"], &[], &[], Leaf::Stickers),
    // Other systems, by name, wherever LDraw filed them.
    rule(&[], &[], &["duplo", "primo", "quatro"], Leaf::Duplo),
    rule(&["Constraction", "Constraction Accessory"], &[], &[], Leaf::Constraction),
    rule(&[], &["technic bionicle", "bionicle"], &[], Leaf::Constraction),
    rule(&["Znap", "Modulex", "Scala", "Clikits", "Belville"], &[], &[], Leaf::OtherSystemParts),
    rule(&[], &[], &["znap", "modulex", "scala", "clikits", "belville", "fabuland"], Leaf::OtherSystemParts),
    // Flexible, before Technic takes its hoses and chains.
    rule(&["Hose", "String"], &[], &[], Leaf::Hoses),
    rule(&[], &["technic flex-system", "technic ribbed hose", "hose", "cable", "string"], &[], Leaf::Hoses),
    rule(&[], &["technic chain", "technic tread", "rubber belt", "technic rubber belt", "chain", "tread"], &[], Leaf::Chains),
    rule(&["Sheet Cardboard", "Sheet Fabric", "Sheet Plastic"], &[], &[], Leaf::Sheets),
    // Technic, by what its name says it is.
    rule(&[], &["technic beam", "technic liftarm"], &[], Leaf::Beams),
    rule(&[], &["technic brick", "technic plate"], &[], Leaf::TechnicBricks),
    rule(&[], &["technic axle"], &[], Leaf::Axles),
    rule(&[], &["technic pin"], &[], Leaf::Pins),
    rule(
        &[],
        &["technic connector", "technic cross block", "technic angle connector", "technic bush", "technic link", "technic universal joint"],
        &[],
        Leaf::Connectors,
    ),
    rule(
        &[],
        &[
            "technic gear",
            "technic worm",
            "technic differential",
            "technic turntable",
            "technic sprocket",
            "technic gearbox",
            "technic clutch",
            "technic transmission",
            "technic changeover",
        ],
        &[],
        Leaf::Gears,
    ),
    rule(&[], &["technic panel", "technic fairing"], &[], Leaf::TechnicPanels),
    rule(&[], &["technic pneumatic", "technic shock", "technic linear"], &[], Leaf::Pneumatics),
    rule(&[], &["technic steering", "technic suspension"], &[], Leaf::Steering),
    rule(&[], &["technic wheel", "technic tyre"], &[], Leaf::WheelsTyres),
    rule(&["Technic"], &[], &[], Leaf::OtherTechnic),
    // Minifig, by the body part its name begins with.
    rule(&["Minifig Head"], &[], &[], Leaf::Heads),
    rule(&[], &["minifig head"], &[], Leaf::Heads),
    rule(&["Minifig Torso", "Minifig Upper"], &[], &[], Leaf::Torsos),
    rule(&[], &["minifig torso"], &[], Leaf::Torsos),
    rule(&["Minifig Hips", "Minifig Leg", "Minifig Lower", "Minifig Hipwear", "Minifig Footwear"], &[], &[], Leaf::Legs),
    rule(&[], &["minifig hips", "minifig leg", "minifig legs"], &[], Leaf::Legs),
    rule(&[], &["minifig arm", "minifig hand", "minifig mechanical arm"], &[], Leaf::Arms),
    rule(&["Minifig Headwear"], &[], &[], Leaf::Headwear),
    rule(&[], &["minifig helmet", "minifig hat", "minifig hair", "minifig cap"], &[], Leaf::Headwear),
    rule(&["Minifig Accessory", "Minifig Neckwear"], &[], &[], Leaf::MinifigAccessories),
    rule(&["Minifig"], &[], &[], Leaf::OtherMinifig),
    rule(&["Figure", "Figure Accessory"], &[], &[], Leaf::Figures),
    rule(&["Animal"], &[], &[], Leaf::Animals),
    // Bricks.
    rule(&["Arch"], &[], &[], Leaf::Arches),
    rule(&["Brick"], &[], PRINTED, Leaf::PrintedBricks),
    rule(&["Cylinder", "Cone", "Sphere"], &[], &[], Leaf::RoundBricks),
    rule(&["Brick"], &[], &["round"], Leaf::RoundBricks),
    rule(&["Brick"], &[], &["with"], Leaf::ModifiedBricks),
    rule(&["Brick"], &[], &[], Leaf::BasicBricks),
    // Plates.
    rule(&["Bracket"], &[], &[], Leaf::Brackets),
    rule(&["Dish"], &[], &[], Leaf::RoundPlates),
    rule(&["Plate"], &[], &["round"], Leaf::RoundPlates),
    rule(&["Plate"], &[], &["with"], Leaf::ModifiedPlates),
    rule(&["Plate"], &[], &[], Leaf::BasicPlates),
    rule(&["Wedge"], &["wedge plate"], &[], Leaf::WedgePlates),
    // Tiles. "with Groove" is how LDraw names every current tile, and says
    // nothing (see `tidy`).
    rule(&["Tile"], &[], PRINTED, Leaf::PrintedTiles),
    rule(&["Tile"], &[], &["round"], Leaf::RoundTiles),
    rule(&["Tile"], &[], &["with"], Leaf::ModifiedTiles),
    rule(&["Tile"], &[], &[], Leaf::BasicTiles),
    // Slopes and wedges.
    rule(&["Slope"], &[], PRINTED, Leaf::PrintedSlopes),
    rule(&["Slope"], &[], &["curved"], Leaf::CurvedSlopes),
    rule(&["Slope"], &[], &["inverted"], Leaf::InvertedSlopes),
    rule(&["Slope"], &[], &[], Leaf::BasicSlopes),
    rule(&["Wedge"], &[], &[], Leaf::Wedges),
    // Wheels and vehicles.
    rule(&["Wheel", "Tyre"], &[], &[], Leaf::WheelsTyres),
    rule(&["Windscreen"], &[], &[], Leaf::Windscreens),
    rule(&["Train", "Monorail"], &[], &[], Leaf::Trains),
    rule(&["Boat"], &[], &[], Leaf::Boats),
    rule(&["Plane", "Propeller", "Wing", "Tail"], &[], &[], Leaf::Aircraft),
    rule(&["Car", "Vehicle", "Tractor", "Trailer", "Tipper", "Cockpit", "Exhaust"], &[], &[], Leaf::VehicleParts),
    // Doors, windows and walls.
    rule(&["Door", "Garage"], &[], &[], Leaf::Doors),
    rule(&["Window", "Glass"], &[], &[], Leaf::Windows),
    rule(&["Panel"], &[], &[], Leaf::Panels),
    rule(&["Fence", "Ladder", "Staircase"], &[], &[], Leaf::Fences),
    rule(&["Support"], &[], &[], Leaf::Supports),
    // Hinges and mechanisms.
    rule(&["Hinge"], &[], &[], Leaf::Hinges),
    rule(&["Turntable"], &[], &[], Leaf::Turntables),
    rule(&["Bar", "Antenna"], &[], &[], Leaf::Bars),
    rule(&["Arm", "Crane", "Winch", "Conveyor", "Rack", "Tap", "Magnet"], &[], &[], Leaf::Machinery),
    rule(&["Baseplate", "Platform"], &[], &[], Leaf::Baseplates),
    rule(&["Electric"], &[], &[], Leaf::Electric),
    // Scenery.
    rule(&["Plant"], &[], &[], Leaf::Plants),
    rule(&["Rock"], &[], &[], Leaf::Rocks),
    rule(&["Container"], &[], &[], Leaf::Containers),
    rule(&["Flag", "Roadsign"], &[], &[], Leaf::FlagsSigns),
    rule(&["Homemaker"], &[], &[], Leaf::Furniture),
];

/// The description as the rules read it: lower case, the neutral "with
/// Groove" taken out, and its words.
fn tidy(description: &str) -> (String, Vec<String>) {
    let lower = description.trim_start_matches(['~', '=', '_']).to_lowercase().replace(" with groove", "");
    let words = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
    (lower, words)
}

fn starts_with_words(text: &str, start: &str) -> bool {
    text.strip_prefix(start).is_some_and(|rest| rest.is_empty() || rest.starts_with(|c: char| !c.is_alphanumeric() && c != '-'))
}

fn first_rule(category: &str, lower: &str, words: &[String], printed: bool) -> Option<Leaf> {
    RULES
        .iter()
        .find(|r| {
            (r.categories.is_empty() || r.categories.contains(&category))
                && (r.starts.is_empty() || r.starts.iter().any(|s| starts_with_words(lower, s)))
                && (r.has.is_empty()
                    || r.has.iter().any(|h| if *h == "printed" { printed } else { words.iter().any(|w| w == h) }))
        })
        .map(|r| r.leaf)
}

/// Where a part goes, from its LDraw category, its number and its
/// description. See the module's notes for the order things are tried in.
pub fn classify(category: &str, designation: &str, description: &str) -> Leaf {
    let (lower, words) = tidy(description);
    let printed = crate::search::is_printed(designation, &words);
    if let Some(leaf) = first_rule(category, &lower, &words, printed) {
        return leaf;
    }
    // A shortcut, or a part filed nowhere: its first word, as LDraw would
    // infer a category.
    let first = description.trim_start_matches(['~', '=', '_']).split_whitespace().next().unwrap_or("");
    if first != category
        && let Some(leaf) = first_rule(first, &lower, &words, printed)
    {
        return leaf;
    }
    if category == "Sticker Shortcut" { Leaf::Stickers } else { Leaf::Other }
}

/// Each listed part's leaf, and how many each leaf has.
pub(crate) struct Tree {
    leaves: Vec<Leaf>,
    counts: Counts,
}

impl Tree {
    pub(crate) fn build(catalog: &Catalog) -> Self {
        let mut counts = vec![0usize; Leaf::ALL.len()];
        let names: Vec<&str> = catalog.categories.iter().map(|c| c.name.as_str()).collect();
        let leaves: Vec<Leaf> = catalog
            .entries
            .iter()
            .map(|e| {
                let category = names.get(e.category.0 as usize).copied().unwrap_or("Unsorted");
                let leaf = classify(category, &e.designation, &e.description);
                if !e.hidden {
                    counts[leaf.index()] += 1;
                }
                leaf
            })
            .collect();
        Self { leaves, counts: Counts { leaves: counts } }
    }
}

/// Where a search or a list looks: one of LDraw's categories, or a place in
/// the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Within {
    Category(CategoryId),
    Node(Node),
}

impl Within {
    /// Whether `part` is in it.
    pub fn admits(self, catalog: &Catalog, part: PartId) -> bool {
        match self {
            Within::Category(c) => catalog.category(part) == c,
            Within::Node(n) => n.contains(catalog.leaf(part)),
        }
    }
}

impl Catalog {
    fn tree(&self) -> &Tree {
        self.tree.get_or_init(|| Tree::build(self))
    }

    /// Where a part is in the browser's tree.
    pub fn leaf(&self, id: PartId) -> Leaf {
        self.tree().leaves.get(id.0 as usize).copied().unwrap_or(Leaf::Other)
    }

    /// How many browsable parts each place in the tree holds.
    pub fn tree_counts(&self) -> &Counts {
        &self.tree().counts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_leaf_belongs_to_a_group_and_every_group_has_one() {
        for g in Group::ALL {
            assert!(g.leaves().count() >= 1, "{g:?} has no leaves");
        }
        // Leaves are listed group by group, so the tree reads in order.
        let groups: Vec<Group> = Leaf::ALL.iter().map(|l| l.group()).collect();
        let mut seen: Vec<Group> = Vec::new();
        for g in groups {
            if seen.last() != Some(&g) {
                assert!(!seen.contains(&g), "{g:?}'s leaves are not together");
                seen.push(g);
            }
        }
        assert_eq!(seen, Group::ALL);
    }

    #[test]
    fn a_node_survives_the_preferences() {
        for node in Group::ALL.iter().map(|g| Node::Group(*g)).chain(Leaf::ALL.iter().map(|l| Node::Leaf(*l))) {
            assert_eq!(Node::from_key(&node.key()), Some(node));
        }
        assert_eq!(Node::from_key("Technic/Gears"), Some(Node::Leaf(Leaf::Gears)));
        assert_eq!(Node::from_key("NoSuchGroup"), None);
        assert_eq!(Node::from_key("Technic/NoSuchLeaf"), None);
    }

    #[test]
    fn the_table_reads_names_the_way_a_builder_does() {
        let cases = [
            ("Brick", "3001", "Brick  2 x  4", Leaf::BasicBricks),
            ("Brick", "3062b", "Brick  1 x  1 Round with Hollow Stud", Leaf::RoundBricks),
            ("Brick", "3001p01", "Brick  2 x  4 with Red Stripe Pattern", Leaf::PrintedBricks),
            ("Brick", "87087", "Brick  1 x  1 with Stud on 1 Side", Leaf::ModifiedBricks),
            ("Brick", "4066", "Duplo Brick  1 x  2", Leaf::Duplo),
            ("Plate", "3022", "Plate  2 x  2", Leaf::BasicPlates),
            ("Plate", "4032a", "Plate  2 x  2 Round with Axlehole Type 1", Leaf::RoundPlates),
            ("Tile", "3069b", "Tile  1 x  2 with Groove", Leaf::BasicTiles),
            ("Tile", "3069bp01", "Tile  1 x  2 with Groove with Black Line Pattern", Leaf::PrintedTiles),
            ("Slope", "3039", "Slope Brick 45  2 x  2", Leaf::BasicSlopes),
            ("Slope", "15068", "Slope Brick Curved  2 x  2 x  0.667", Leaf::CurvedSlopes),
            ("Technic", "32524", "Technic Beam  7", Leaf::Beams),
            ("Technic", "3713", "Technic Bush", Leaf::Connectors),
            ("Technic", "3648b", "Technic Gear 24 Tooth with Single Axle Hole", Leaf::Gears),
            ("Technic", "2780", "Technic Pin with Friction Ridges Lengthwise and Center Slots", Leaf::Pins),
            ("Technic", "3705", "Technic Axle  4", Leaf::Axles),
            ("Technic", "32580", "Technic Flex-System Hose  7L", Leaf::Hoses),
            ("Minifig", "973", "Minifig Torso", Leaf::Torsos),
            ("Minifig", "3626c", "Minifig Head with Hollow Stud", Leaf::Heads),
            ("Minifig Accessory", "3957", "Minifig Antenna Whip  8H", Leaf::MinifigAccessories),
            ("Sticker Shortcut", "3039d01", "Slope Brick 45  2 x  2 with Sticker", Leaf::PrintedSlopes),
            ("Sticker", "004695a", "Sticker  0.8 x  0.8 Round", Leaf::Stickers),
            ("Unsorted", "x999", "Brick  2 x  2", Leaf::BasicBricks),
            ("Unsorted", "x998", "Something else entirely", Leaf::Other),
        ];
        for (category, number, name, want) in cases {
            assert_eq!(classify(category, number, name), want, "{name}");
        }
    }

    #[test]
    fn the_procedural_parts_are_all_in_their_groups() {
        let c = Catalog::new();
        let counts = c.tree_counts();
        assert_eq!(counts.total(), c.len());
        assert_eq!(counts.group(Group::Bricks), 9);
        assert_eq!(counts.group(Group::Plates), 7);
        assert_eq!(counts.group(Group::Tiles), 4);
        assert_eq!(c.leaf(c.find("3001").unwrap()), Leaf::BasicBricks);
    }

    /// The share of the library the table places, and the count behind the
    /// number the issue asks for.
    #[test]
    fn the_table_places_nearly_every_part_in_the_library() {
        let c = Catalog::shared();
        if !c.has_ldraw() {
            crate::skip::no_library();
            return;
        }
        let counts = c.tree_counts();
        let total = counts.total();
        let other = counts.group(Group::Other);
        let placed = total - other;
        let share = placed as f64 / total as f64;
        eprintln!("taxonomy: {placed} of {total} browsable parts placed ({:.2}%), {other} in Other", share * 100.0);
        for g in Group::ALL {
            let leaves: Vec<String> = g.leaves().map(|l| format!("{} {}", l.name(), counts.leaf(l))).collect();
            eprintln!("  {} {} — {}", g.name(), counts.group(*g), leaves.join(", "));
        }
        assert!(share >= 0.98, "only {:.2}% placed", share * 100.0);
        // No leaf of the big groups empty: an empty leaf is a rule that
        // misses.
        for leaf in Leaf::ALL {
            assert!(counts.leaf(*leaf) > 0, "{leaf:?} is empty");
        }
        // And the big flat categories are split.
        assert!(counts.leaf(Leaf::Torsos) > 1000 && counts.leaf(Leaf::Heads) > 300);
        assert!(counts.leaf(Leaf::Gears) > 40 && counts.leaf(Leaf::Beams) > 40);
    }

    #[test]
    fn a_search_in_a_node_stays_in_it() {
        let c = Catalog::shared();
        if !c.has_ldraw() {
            crate::skip::no_library();
            return;
        }
        let gears = Within::Node(Node::Leaf(Leaf::Gears));
        let found = c.find_parts_within("24 tooth", Some(gears), usize::MAX);
        assert!(!found.hits.is_empty());
        assert!(found.hits.iter().all(|h| c.leaf(h.part) == Leaf::Gears), "only gears");
        // The empty search too: the whole leaf, and only it.
        let technic = Node::Group(Group::Technic);
        let all = c.find_parts_within("", Some(Within::Node(technic)), usize::MAX);
        assert_eq!(all.total, c.tree_counts().group(Group::Technic));
        assert!(all.hits.iter().all(|h| c.leaf(h.part).group() == Group::Technic));
    }
}
