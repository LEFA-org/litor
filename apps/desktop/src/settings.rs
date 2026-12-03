//! Preferences: the values that are not actions.
//!
//! The rule this file exists to enforce, from
//! `litor_settings_ui_refactor.md`:
//!
//! > Actions remain visible. Preferences move out of the workspace.
//!
//! A thing belongs here when it is a default rather than a decision — how the
//! grid steps, where photos land, whether unknown colour availability hides a
//! colour. A thing stays on screen when it changes while building: the active
//! colour, Snap on or off, which step is open.
//!
//! Every field here is read by something. A preference that changes nothing is
//! worse than no preference at all, so the ones that cannot work yet are not
//! stored — they are drawn in the settings window with the same "not wired up"
//! marking the rest of the shell uses.

use serde::{Deserialize, Serialize};

/// What happens when a part is placed where something already is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Collision {
    /// Refuse the placement. What the editor has always done.
    #[default]
    Prevent,
    /// Place it and say so in the status bar.
    Warn,
    /// Place it silently. Real bricks cannot overlap, but a model in progress
    /// is not a real model, and some builders want the room.
    Allow,
}

impl Collision {
    pub const ALL: [Self; 3] = [Self::Prevent, Self::Warn, Self::Allow];

    pub fn label(self) -> &'static str {
        match self {
            Self::Prevent => crate::i18n::t("Prevent placement"),
            Self::Warn => crate::i18n::t("Show warning"),
            Self::Allow => crate::i18n::t("Allow"),
        }
    }
}

/// What to offer when nobody knows which colours a part came in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum UnknownColors {
    /// Unknown is not "none": offer everything.
    #[default]
    ShowAll,
    /// Offer nothing, on the grounds that a guess is worse than a gap.
    Hide,
}

impl UnknownColors {
    pub const ALL: [Self; 2] = [Self::ShowAll, Self::Hide];

    pub fn label(self) -> &'static str {
        match self {
            Self::ShowAll => crate::i18n::t("Show all colours"),
            Self::Hide => crate::i18n::t("Hide the palette"),
        }
    }
}

/// How the colour picker arranges what it offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ColorGrouping {
    /// The sections `LDConfig.ldr` itself uses.
    #[default]
    LdrawGroups,
    /// One wall of swatches in the file's order.
    None,
}

impl ColorGrouping {
    pub const ALL: [Self; 2] = [Self::LdrawGroups, Self::None];

    pub fn label(self) -> &'static str {
        match self {
            Self::LdrawGroups => crate::i18n::t("LDConfig groups"),
            Self::None => crate::i18n::t("No grouping"),
        }
    }
}

/// How steps after the one being reviewed are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum FutureSteps {
    #[default]
    Ghost,
    Hidden,
}

impl FutureSteps {
    pub const ALL: [Self; 2] = [Self::Ghost, Self::Hidden];

    pub fn label(self) -> &'static str {
        match self {
            Self::Ghost => crate::i18n::t("Ghost"),
            Self::Hidden => crate::i18n::t("Hidden"),
        }
    }
}

/// Which step a newly placed part joins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AddTo {
    #[default]
    CurrentStep,
    LastStep,
}

impl AddTo {
    pub const ALL: [Self; 2] = [Self::CurrentStep, Self::LastStep];

    pub fn label(self) -> &'static str {
        match self {
            Self::CurrentStep => crate::i18n::t("Add to current step"),
            Self::LastStep => crate::i18n::t("Add to last step"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Length {
    Stud,
    #[default]
    Millimetre,
    Centimetre,
    Inch,
}

impl Length {
    pub const ALL: [Self; 4] = [Self::Stud, Self::Millimetre, Self::Centimetre, Self::Inch];

    pub fn label(self) -> &'static str {
        match self {
            Self::Stud => crate::i18n::t("Studs"),
            Self::Millimetre => crate::i18n::t("Millimetres"),
            Self::Centimetre => crate::i18n::t("Centimetres"),
            Self::Inch => crate::i18n::t("Inches"),
        }
    }

    /// Convert a span in LDU, and give the unit's suffix.
    pub fn from_ldu(self, ldu: f32) -> (f32, &'static str) {
        match self {
            Self::Stud => (ldu / 20.0, " st"),
            Self::Millimetre => (ldu * 0.4, " mm"),
            Self::Centimetre => (ldu * 0.04, " cm"),
            Self::Inch => (ldu * 0.4 / 25.4, " in"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Weight {
    #[default]
    Gram,
    Kilogram,
}

impl Weight {
    pub const ALL: [Self; 2] = [Self::Gram, Self::Kilogram];

    pub fn label(self) -> &'static str {
        match self {
            Self::Gram => crate::i18n::t("Grams"),
            Self::Kilogram => crate::i18n::t("Kilograms"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Build {
    /// Seat parts on connectors rather than dropping them on the grid.
    pub snap: bool,
    /// Let a part turn itself when the chosen rotation cannot make a joint.
    pub rotate_to_connector: bool,
    /// Drop to grid placement when no connector is in reach.
    pub fallback_to_grid: bool,
    /// Horizontal step, in studs. Also how far one arrow-key press moves.
    /// One of [`Build::GRID_PRESETS`], or a custom step of any whole number
    /// of LDU from one up.
    pub grid_studs: f32,
    /// The last custom horizontal step, in studs, kept while a preset is
    /// chosen so that Custom is one click back.
    pub custom_grid_studs: Option<f32>,
    /// Vertical step, in plates: 1 plate or 1 brick. A custom step in
    /// [`Self::vertical_ldu`] stands in front of it.
    pub grid_plates: i32,
    /// A custom vertical step in LDU, when one is chosen.
    pub vertical_ldu: Option<i32>,
    /// The last custom vertical step in LDU, kept while a preset is chosen.
    pub custom_vertical_ldu: Option<i32>,
    /// Rotate's custom step in degrees, 0.1 to 180, as last typed. Which
    /// step Rotate uses is the option bar's, chosen per sitting; this is
    /// what its Custom offers.
    pub custom_turn_degrees: Option<f32>,
    pub collision: Collision,
    /// The card in the viewport's corner listing the keys Move and Rotate
    /// answer to. Its × turns this off; Preferences › Build turns it back.
    pub show_key_hints: bool,
}

/// LDU in a stud and in a plate, as the steps count them.
const STUD_LDU: f32 = 20.0;
const PLATE_LDU: i32 = 8;

/// The largest custom step across, in LDU: 64 studs.
pub const MAX_CUSTOM_ACROSS: f32 = 64.0 * STUD_LDU;
/// The largest custom step up, in LDU: 64 plates.
pub const MAX_CUSTOM_UP: f32 = 64.0 * PLATE_LDU as f32;

/// A length as a builder types it, in LDU: a number, then a unit if it is
/// not `unit_ldu`'s — "1.5", "30 ldu", "3 pl", "1 brick", "12 mm". `None`
/// for anything that is not a length above zero.
pub fn parse_length(text: &str, unit_ldu: f32) -> Option<f32> {
    let t = text.trim().replace(',', ".");
    let split = t.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '+')).unwrap_or(t.len());
    let (number, unit) = t.split_at(split);
    let value: f32 = number.trim().parse().ok()?;
    let per = match unit.trim().to_ascii_lowercase().as_str() {
        "" => unit_ldu,
        "ldu" => 1.0,
        "st" | "stud" | "studs" => STUD_LDU,
        "pl" | "plate" | "plates" => PLATE_LDU as f32,
        "br" | "brick" | "bricks" => 24.0,
        "mm" => 2.5,
        "cm" => 25.0,
        "in" | "\"" => 63.5,
        _ => return None,
    };
    let ldu = value * per;
    (ldu.is_finite() && ldu > 0.0).then_some(ldu)
}

impl Build {
    /// The horizontal steps offered with one click, in studs.
    pub const GRID_PRESETS: [f32; 6] = [0.25, 0.5, 1.0, 2.0, 4.0, 8.0];
    /// The vertical steps offered with one click, in plates.
    pub const VERTICAL_PRESETS: [i32; 2] = [1, 3];
    /// The custom rotation step's bounds, in degrees.
    pub const TURN_MIN: f32 = 0.1;
    pub const TURN_MAX: f32 = 180.0;
    /// A custom step that was never typed starts here.
    pub const TURN_FALLBACK: f32 = 15.0;

    /// How far one step goes across, in whole LDU: never less than one.
    pub fn across_ldu(&self) -> i32 {
        let ldu = (self.grid_studs * STUD_LDU).round();
        if ldu.is_finite() { (ldu as i32).max(1) } else { STUD_LDU as i32 }
    }

    /// How far one step goes up or down, in whole LDU: never less than one.
    pub fn vertical_ldu(&self) -> i32 {
        match self.vertical_ldu {
            Some(ldu) => ldu.max(1),
            None => self.grid_plates.max(1) * PLATE_LDU,
        }
    }

    /// Whether the horizontal step is none of the presets.
    pub fn grid_is_custom(&self) -> bool {
        !Self::GRID_PRESETS.iter().any(|p| (self.grid_studs - p).abs() < 1e-3)
    }

    /// A horizontal preset, chosen.
    pub fn set_grid_preset(&mut self, studs: f32) {
        self.grid_studs = studs;
    }

    /// A custom horizontal step of `ldu`, chosen and remembered. Rounded to
    /// whole LDU, since that is what a position holds, and at least one.
    pub fn set_custom_grid(&mut self, ldu: f32) {
        let ldu = if ldu.is_finite() { ldu.round().max(1.0) } else { STUD_LDU };
        self.grid_studs = ldu / STUD_LDU;
        self.custom_grid_studs = Some(self.grid_studs);
    }

    /// Back to the custom horizontal step last typed, if there is one.
    pub fn use_custom_grid(&mut self) -> bool {
        match self.custom_grid_studs {
            Some(studs) => {
                self.set_custom_grid(studs * STUD_LDU);
                true
            }
            None => false,
        }
    }

    /// A vertical preset, in plates, chosen.
    pub fn set_vertical_preset(&mut self, plates: i32) {
        self.grid_plates = plates.max(1);
        self.vertical_ldu = None;
    }

    /// A custom vertical step of `ldu`, chosen and remembered.
    pub fn set_custom_vertical(&mut self, ldu: f32) {
        let ldu = if ldu.is_finite() { (ldu.round() as i32).max(1) } else { PLATE_LDU };
        self.vertical_ldu = Some(ldu);
        self.custom_vertical_ldu = Some(ldu);
    }

    /// Back to the custom vertical step last typed, if there is one.
    pub fn use_custom_vertical(&mut self) -> bool {
        match self.custom_vertical_ldu {
            Some(ldu) => {
                self.vertical_ldu = Some(ldu.max(1));
                true
            }
            None => false,
        }
    }

    /// A typed rotation step held to its bounds and to a tenth of a degree,
    /// and remembered. `None` for a number that is no angle at all.
    pub fn set_custom_turn(&mut self, degrees: f32) -> Option<f32> {
        if !degrees.is_finite() || degrees <= 0.0 {
            return None;
        }
        let d = ((degrees * 10.0).round() / 10.0).clamp(Self::TURN_MIN, Self::TURN_MAX);
        self.custom_turn_degrees = Some(d);
        Some(d)
    }

    /// The custom rotation step Rotate's Custom turns by.
    pub fn custom_turn(&self) -> f32 {
        self.custom_turn_degrees.unwrap_or(Self::TURN_FALLBACK).clamp(Self::TURN_MIN, Self::TURN_MAX)
    }
}

impl Default for Build {
    fn default() -> Self {
        Self {
            snap: true,
            rotate_to_connector: true,
            fallback_to_grid: true,
            grid_studs: 1.0,
            custom_grid_studs: None,
            grid_plates: 1,
            vertical_ldu: None,
            custom_vertical_ldu: None,
            custom_turn_degrees: None,
            collision: Collision::default(),
            show_key_hints: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Parts {
    // `max_results` was here. The browser shows every match now: the list is
    // drawn a screenful at a time, so a hundred and fifty rows and twenty-five
    // thousand cost the same to draw, and `Catalog::search` ranked the whole
    // library either way. A preference whose only effect was to stop the
    // scroll early is not a preference. A file that still names it opens
    // fine — an unknown field is ignored.
    pub show_thumbnail: bool,
    pub show_number: bool,
    pub show_name: bool,
    /// Offer only the colours the selected part was made in.
    pub only_part_colors: bool,
    /// Put the colours already in the model at the front.
    pub prioritise_model_colors: bool,
    pub grouping: ColorGrouping,
    pub unknown_colors: UnknownColors,
    /// Where in the category tree the library is browsed: a
    /// `litor_parts::taxonomy::Node` key, or empty for every part.
    pub scope: String,
    /// The tree's groups folded open, by key.
    pub open_groups: Vec<String>,
    /// The order the grid lists parts in.
    pub sort: litor_parts::browse::Sort,
    /// Only the parts the colour list says were made in the colour in hand
    /// (or the one a search names); a part it says nothing about stays.
    pub only_made_in: bool,
    /// A part picked up comes in the colour it is most often made in, until
    /// a colour is chosen by hand. Off: the colour in hand always stays.
    pub usual_colour: bool,
    /// Where to ask which colours BrickLink sells a part in: a BrickLink
    /// store-API proxy's address. Empty is off; `LITOR_BRICKLINK_URL` wins.
    pub bricklink_server: String,
    /// The currency the parts list's prices are asked for in and shown in
    /// (an ISO code; the proxy converts). Never guessed: a list priced in
    /// one currency is not added to one in another.
    pub price_currency: String,
}

impl Default for Parts {
    fn default() -> Self {
        Self {
            show_thumbnail: true,
            show_number: true,
            show_name: true,
            only_part_colors: true,
            prioritise_model_colors: false,
            grouping: ColorGrouping::default(),
            unknown_colors: UnknownColors::default(),
            scope: String::new(),
            open_groups: Vec::new(),
            sort: litor_parts::browse::Sort::default(),
            only_made_in: false,
            usual_colour: true,
            bricklink_server: "http://127.0.0.1:4150/api/store/v1".to_owned(),
            price_currency: "KRW".to_owned(),
        }
    }
}

/// How the viewport draws the model's parts. A way of looking, not of
/// editing: picking, selecting and the ghosts work the same in all four.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DisplayStyle {
    /// Solid parts. Their outlines follow View, Edges.
    #[default]
    Shaded,
    /// Solid parts, outlines always drawn.
    ShadedEdges,
    /// Outlines only, so what is behind a part shows through it.
    Wireframe,
    /// Solid parts faint enough to see through; the selected part stays solid.
    XRay,
}

impl DisplayStyle {
    pub const ALL: [Self; 4] = [Self::Shaded, Self::ShadedEdges, Self::Wireframe, Self::XRay];

    pub fn label(self) -> &'static str {
        match self {
            Self::Shaded => crate::i18n::t("Shaded"),
            Self::ShadedEdges => crate::i18n::t("Shaded + edges"),
            Self::Wireframe => crate::i18n::t("Wireframe"),
            Self::XRay => crate::i18n::t("X-ray"),
        }
    }

    /// What it is for, in a sentence: the tip on its row.
    pub fn tip(self) -> &'static str {
        match self {
            Self::Shaded => crate::i18n::t("Solid parts · outlines as View, Edges says"),
            Self::ShadedEdges => crate::i18n::t("Solid parts with their outlines, whatever View, Edges says"),
            Self::Wireframe => crate::i18n::t("Outlines only · see how parts sit behind one another"),
            Self::XRay => crate::i18n::t("See-through parts · the selected part stays solid"),
        }
    }

    /// The renderer's mode, and whether outlines are drawn whatever the
    /// Edges switch says.
    pub fn render(self) -> (litor_render::DisplayMode, bool) {
        match self {
            Self::Shaded => (litor_render::DisplayMode::Shaded, false),
            Self::ShadedEdges => (litor_render::DisplayMode::Shaded, true),
            Self::Wireframe => (litor_render::DisplayMode::Wireframe, true),
            Self::XRay => (litor_render::DisplayMode::XRay, true),
        }
    }
}

/// How large a picture of the viewport is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ImageSize {
    /// As large as the viewport is on screen.
    #[default]
    Viewport,
    /// 1920 x 1080.
    Hd1080,
    /// 3840 x 2160.
    Uhd4K,
    /// The width and height typed in.
    Custom,
}

impl ImageSize {
    pub const ALL: [Self; 4] = [Self::Viewport, Self::Hd1080, Self::Uhd4K, Self::Custom];

    pub fn label(self) -> &'static str {
        match self {
            Self::Viewport => crate::i18n::t("Viewport size"),
            // Names that are the same in every language.
            Self::Hd1080 => "1080p",
            Self::Uhd4K => "4K",
            Self::Custom => crate::i18n::t("Custom"),
        }
    }
}

/// What Save viewport image remembers from one time to the next.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewImage {
    pub size: ImageSize,
    /// The custom size, in pixels.
    pub width: u32,
    pub height: u32,
    /// Leave the background clear instead of the viewport's dark.
    pub transparent: bool,
    pub show_grid: bool,
    /// Draw what is selected as the viewport does, in its highlight.
    pub show_selection: bool,
}

impl Default for ViewImage {
    fn default() -> Self {
        Self { size: ImageSize::Viewport, width: 1920, height: 1080, transparent: false, show_grid: false, show_selection: false }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Viewport {
    pub show_grid: bool,
    pub show_edges: bool,
    /// How the parts are drawn: solid, as outlines, or see-through. BUILD,
    /// POSE, ANALYZE and INSTRUCTIONS; PHOTO is always a photograph.
    pub display: DisplayStyle,
    /// Save viewport image's last choices.
    pub image: ViewImage,
    pub show_centre_of_mass: bool,
    /// Outline every pair of parts that run into each other.
    pub show_collisions: bool,
    /// Draw the viewport at a lower resolution while frames are slow, and
    /// back up when they are not.
    pub dynamic_resolution: bool,
    /// Draw every pixel from several samples, so a part's edge is smooth
    /// rather than a staircase. Pictures and photographs are smoothed
    /// whatever this says.
    pub smooth_edges: bool,
    pub highlight_hovered: bool,
    pub highlight_selected: bool,
    /// Opacity of the part following the cursor.
    pub ghost_opacity: f32,
    /// Opacity of steps that have not been built yet.
    pub future_opacity: f32,
    /// The line along the bottom of the viewport saying what the mouse does.
    /// Off by default.
    pub show_hints: bool,
    /// The panel on the left, where things are found (Cmd+[).
    pub show_context: bool,
    /// The panel on the right, where the selection is edited (Cmd+]).
    pub show_inspector: bool,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            show_grid: true,
            show_edges: true,
            display: DisplayStyle::default(),
            image: ViewImage::default(),
            show_centre_of_mass: false,
            show_collisions: false,
            dynamic_resolution: true,
            smooth_edges: true,
            highlight_hovered: true,
            highlight_selected: true,
            ghost_opacity: 0.55,
            future_opacity: 0.22,
            // The tools say what a click does; the line is there for anyone
            // who wants it, under View.
            show_hints: false,
            show_context: true,
            show_inspector: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Steps {
    pub future: FutureSteps,
    pub add_to: AddTo,
    pub show_part_count: bool,
    pub show_cumulative: bool,
    /// Mark what the step being reviewed adds.
    pub highlight_new: bool,
    /// Seconds a step is shown for in playback.
    pub playback_seconds: f32,
    /// Start again from the first step at the end.
    pub playback_loop: bool,
}

impl Default for Steps {
    fn default() -> Self {
        Self {
            future: FutureSteps::default(),
            add_to: AddTo::default(),
            show_part_count: true,
            show_cumulative: true,
            highlight_new: true,
            playback_seconds: 1.0,
            playback_loop: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Photo {
    /// Where photographs are written. Empty means the default below.
    pub directory: String,
    /// Ask for a path on every photograph rather than writing into the folder
    /// above with a generated name.
    ///
    /// Off by default: taking a photograph is a thing people do in bursts
    /// while nudging a light, and a dialog between every one of them is a
    /// tax on the common case. The dialog is there for the shot that is
    /// going somewhere in particular.
    pub ask_where: bool,
    /// How batch-rendered files are named. See `litor_photo::batch::file_name`.
    pub filename_template: String,
    /// Looks kept from the Real Photo panel, for any document.
    pub looks: Vec<litor_photo::real::Look>,
    /// Export presets kept from the panel.
    pub outputs: Vec<litor_photo::batch::Output>,
    /// The outputs a batch renders every shot in, by name; none renders
    /// each shot as saved.
    pub batch_outputs: Vec<String>,
    /// A batch puts each output in a folder of its own.
    pub folder_per_output: bool,
    /// The Animation tab: what moves, for how long, into what. Kept for
    /// every document, as the export settings are.
    pub animation: litor_photo::animation::Animation,
}

impl Photo {
    /// The built-in outputs, then the kept ones.
    pub fn all_outputs(kept: &[litor_photo::batch::Output]) -> Vec<litor_photo::batch::Output> {
        litor_photo::batch::ExportPreset::ALL.iter().map(|p| p.output()).chain(kept.iter().cloned()).collect()
    }

    /// The outputs ticked for a batch, in the order they are listed.
    pub fn chosen_outputs(&self) -> Vec<litor_photo::batch::Output> {
        Self::all_outputs(&self.outputs).into_iter().filter(|o| self.batch_outputs.contains(&o.name)).collect()
    }

    /// The folder to save into: the chosen one, or `~/Pictures/Litor`.
    ///
    /// Photographs used to land in the project's own `litor-scratch/`, which
    /// is a developer's folder, not a place anyone would look for their work.
    pub fn resolved_directory(&self) -> std::path::PathBuf {
        if !self.directory.trim().is_empty() {
            return std::path::PathBuf::from(self.directory.trim());
        }
        match crate::storage::home_dir() {
            Some(home) => home.join("Pictures").join("Litor"),
            None => std::path::PathBuf::from("litor-photos"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Analyze {
    pub length: Length,
    pub weight: Weight,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Advanced {
    /// Frame statistics in the status bar: draw calls, triangles, LOD,
    /// viewport size, loader state.
    pub diagnostics: bool,
    /// Tint every control by whether it is wired up yet. This used to be a
    /// switch in the title bar, which put a developer's tool in front of every
    /// user of the app.
    pub implementation_status: bool,
    /// Leave file paths whole in a copied diagnostics report. Off, a path
    /// is written `~/…/name.litor`: the name says which model, the folders
    /// say nothing anyone needs.
    pub include_paths: bool,
}

/// Where POSE's overlays start: the switches in its Rig dock begin here, and
/// changing one here changes it there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Pose {
    pub show_bodies: bool,
    pub show_joints: bool,
    pub show_links: bool,
}

/// Talking to LEFA. The account's token is **not** here: it lives in the OS
/// keychain (`litor_lefa::TokenStore`), keyed by [`Lefa::resolved_server`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lefa {
    /// The LEFA to sign in to, as a base URL. There is no production domain
    /// yet, so this is the local development server.
    pub server: String,
    /// Upload a linked document after every save (as a revision that does
    /// not change what others see). A document's own link can say so too.
    pub sync_after_save: bool,
    /// Look for new feedback on linked projects.
    pub check_feedback: bool,
    /// Say so when a sync fails: one line in the status bar, and a
    /// notification when Litor is in the background.
    pub notify_sync_failure: bool,
}

impl Lefa {
    pub const DEFAULT_SERVER: &'static str = "http://localhost:3000";

    /// The server to use: `LEFA_URL` when the environment names one, else
    /// the chosen one, else the default. Without a trailing slash.
    pub fn resolved_server(&self) -> String {
        Self::resolve(std::env::var("LEFA_URL").ok(), &self.server)
    }

    fn resolve(env: Option<String>, chosen: &str) -> String {
        let pick = env
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| chosen.to_owned());
        let pick = pick.trim().trim_end_matches('/');
        if pick.is_empty() { Self::DEFAULT_SERVER.to_owned() } else { pick.to_owned() }
    }

    /// Where tokens are kept: the OS keychain on macOS and Windows, the
    /// Secret Service on a Linux that has one, else a `0600` file in the
    /// settings directory. Never the settings file.
    pub fn token_store() -> litor_lefa::TokenStore {
        litor_lefa::TokenStore::platform(crate::storage::support_dir().as_deref())
    }

    /// A client for [`Lefa::resolved_server`], signed in with the token kept
    /// for it, if there is one. Reads the keychain: call it when the account
    /// is needed, not every frame.
    pub fn client(&self) -> litor_lefa::Client {
        let server = self.resolved_server();
        let token = Self::token_store().load(&server).ok().flatten();
        litor_lefa::Client::new(server, token)
    }
}

impl Default for Lefa {
    fn default() -> Self {
        Self { server: Self::DEFAULT_SERVER.to_owned(), sync_after_save: false, check_feedback: true, notify_sync_failure: true }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Settings {
    pub build: Build,
    pub parts: Parts,
    pub viewport: Viewport,
    pub steps: Steps,
    pub general: General,
    pub photo: Photo,
    pub analyze: Analyze,
    pub files: Files,
    pub advanced: Advanced,
    pub pose: Pose,
    /// Favourites, recent parts and named palettes. See `palettes.rs`.
    pub palettes: crate::palettes::Palettes,
    /// The keys the builder changed, by command id: `"command_palette":
    /// "cmd+shift+P"`, `"frame_model": "none"`. Only what differs from the
    /// defaults is here; a file from before the setting has none, and an id
    /// or a value this build does not know is ignored. See `app/keymap.rs`.
    pub shortcuts: crate::app::keymap::Overrides,
    /// LEFA: which server, and what happens without being asked.
    pub lefa: Lefa,
    /// Online AI: the switch (off), what is allowed, the model and the cap.
    /// Never the key: that is in the environment, a `.env` or the keychain.
    pub ai: litor_ai::Settings,
    /// Export › 3D model as it was last set: the format, meshes, units.
    pub model_export: crate::ui::export::ModelExport,
}

/// The language the interface is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Language {
    /// Whatever the machine is set to. See `i18n::system`.
    #[default]
    System,
    English,
    Korean,
}

impl Language {
    pub const ALL: [Self; 3] = [Self::System, Self::English, Self::Korean];

    /// A language is named in itself, so someone who cannot read the
    /// current one can still find theirs.
    pub fn label(self) -> &'static str {
        match self {
            Self::System => crate::i18n::t("System"),
            Self::English => crate::i18n::Lang::En.native_name(),
            Self::Korean => crate::i18n::Lang::Ko.native_name(),
        }
    }

    /// The language to draw in: `LITOR_LANG` first, then this choice, with
    /// System asking the machine.
    pub fn resolve(self) -> crate::i18n::Lang {
        use crate::i18n::{self, Lang};
        i18n::env_override().unwrap_or(match self {
            Self::System => i18n::system(),
            Self::English => Lang::En,
            Self::Korean => Lang::Ko,
        })
    }
}

/// Which theme the window is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Appearance {
    /// Follow the machine: light by day, dark by night, if it is set to.
    System,
    Light,
    /// What Litor has always looked like, and what a file from before the
    /// setting gets: nothing changes until someone asks.
    #[default]
    #[serde(other)]
    Dark,
}

impl Appearance {
    pub const ALL: [Self; 3] = [Self::System, Self::Dark, Self::Light];

    pub fn label(self) -> &'static str {
        match self {
            Self::System => crate::i18n::t("System"),
            Self::Dark => crate::i18n::t("Dark theme"),
            Self::Light => crate::i18n::t("Light theme"),
        }
    }

    /// What egui is asked to follow.
    pub fn preference(self) -> egui::ThemePreference {
        match self {
            Self::System => egui::ThemePreference::System,
            Self::Dark => egui::ThemePreference::Dark,
            Self::Light => egui::ThemePreference::Light,
        }
    }
}

/// Things that belong to no one workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct General {
    /// Dark, light, or the machine's. A file from before the setting reads
    /// Dark.
    pub appearance: Appearance,
    /// What the mouse does to the camera. A file from before the setting
    /// reads Litor's own.
    pub mouse: crate::mouse::Preset,
    /// How an orbit drag turns the view: about the vertical like a turntable,
    /// or tumbling freely. A file from before the setting reads Free tumble.
    pub orbit: crate::mouse::OrbitStyle,
    /// Where Save As starts. Empty means the documents folder.
    pub project_directory: String,
    /// Whether Home has been left once: until then it is the first-launch
    /// Home, with the welcome, the sample and the three keys.
    pub seen_welcome: bool,
    /// Everything drawn larger or smaller, in percent. 0 (a file from before
    /// the setting) means 100.
    pub ui_scale_percent: u32,
    /// Which pieces of first-run guidance have been seen. See
    /// `ui/onboarding.rs`.
    pub tips: Tips,
    /// The interface language. A file from before the setting reads System.
    pub language: Language,
    /// The folder the last Studio file was exported to, where the next one
    /// starts. Empty until one has been: beside the project, as every
    /// export starts.
    pub studio_export_directory: String,
}

/// The first-run guidance already seen: the welcome tour, and each concept
/// card. Every field defaults to unseen, so a file from before the guidance
/// shows it once, and Show tips again puts this back to its default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Tips {
    /// The tour was finished or skipped. Either ends it for good.
    pub tour_done: bool,
    /// Connected, contact and collision.
    pub connections: bool,
    /// Bodies, joints and review.
    pub rig: bool,
    /// What ANALYZE's numbers are and are not.
    pub analyze: bool,
    /// Steps are the build order.
    pub steps: bool,
    /// Save, Sync and Publish are three different things.
    pub sharing: bool,
}

impl General {
    /// The choices Preferences offers.
    pub const UI_SCALES: [u32; 5] = [90, 100, 110, 125, 150];

    /// The zoom factor to draw at.
    pub fn ui_scale(&self) -> f32 {
        match self.ui_scale_percent {
            50..=200 => self.ui_scale_percent as f32 / 100.0,
            _ => 1.0,
        }
    }

    pub fn resolved_directory(&self) -> std::path::PathBuf {
        if !self.project_directory.trim().is_empty() {
            return std::path::PathBuf::from(self.project_directory.trim());
        }
        match crate::storage::home_dir() {
            Some(home) => home.join("Documents"),
            None => std::path::PathBuf::from("."),
        }
    }
}

/// Saving and recovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Files {
    /// Keep a copy of the open document while it is unsaved, so a crash does
    /// not take the session with it.
    pub autosave: bool,
    pub interval_minutes: u32,
    /// How many recovery snapshots to keep when the builder chooses "keep for
    /// later" rather than recovering or discarding.
    pub keep_backups: u32,
    /// The LDraw library to read, when not the one found by itself. Empty
    /// means that one. Read at launch and again when it is changed;
    /// `LITOR_LDRAW_PATH` still wins.
    pub ldraw_path: String,
    /// A folder of parts no library has — unofficial ones the builder keeps
    /// — read after the library. Shaped like a library: a `parts/` folder in
    /// it. Empty means none.
    pub parts_path: String,
}

impl Default for Files {
    fn default() -> Self {
        Self { autosave: true, interval_minutes: 5, keep_backups: 10, ldraw_path: String::new(), parts_path: String::new() }
    }
}

impl Files {
    /// The autosave choices Preferences offers, in minutes; 0 is off.
    pub const AUTOSAVE_MINUTES: [u32; 4] = [0, 1, 5, 15];

    /// The library to open at launch: the chosen one when it holds parts,
    /// unless the environment names one.
    pub fn ldraw_override(&self) -> Option<std::path::PathBuf> {
        if std::env::var_os("LITOR_LDRAW_PATH").is_some() || self.ldraw_path.trim().is_empty() {
            return None;
        }
        let path = std::path::PathBuf::from(self.ldraw_path.trim());
        path.join("parts").is_dir().then_some(path)
    }

    /// The extra parts folder, when one is chosen and still holds parts.
    pub fn extra_parts(&self) -> Vec<std::path::PathBuf> {
        let path = std::path::PathBuf::from(self.parts_path.trim());
        if self.parts_path.trim().is_empty() || !path.join("parts").is_dir() { Vec::new() } else { vec![path] }
    }

    /// The catalog these settings ask for, read now: the chosen library or
    /// the one found by itself, with the extra parts folder. Slow — every
    /// part's header — so the app calls it on a thread.
    pub fn open_catalog(ldraw: Option<std::path::PathBuf>, extra: &[std::path::PathBuf]) -> litor_parts::Catalog {
        match ldraw.or_else(litor_parts::default_ldraw_path) {
            Some(root) => litor_parts::Catalog::with_ldraw_and(root, extra),
            None => litor_parts::Catalog::new(),
        }
    }

    pub fn interval(&self) -> std::time::Duration {
        std::time::Duration::from_secs(u64::from(self.interval_minutes.clamp(1, 60)) * 60)
    }
}

impl Settings {
    /// Where preferences live.
    pub fn path() -> Option<std::path::PathBuf> {
        Some(crate::storage::support_dir()?.join("settings.json"))
    }

    /// Read the saved preferences, falling back to the defaults.
    ///
    /// A file that will not parse is *not* an error worth stopping for: the
    /// defaults are all usable, and refusing to start because a preferences
    /// file has a stray comma would be absurd. The caller is told, so it can
    /// say so rather than silently discarding the file on the next save.
    pub fn load() -> (Self, Option<String>) {
        let Some(path) = Self::path() else {
            return (Self::default(), None);
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return (Self::default(), None);
        };
        match serde_json::from_str(&text) {
            Ok(settings) => (settings, None),
            Err(e) => (Self::default(), Some(format!("{} — {e}", path.display()))),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::path().ok_or("no home directory")?;
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        crate::storage::write_atomic(&path, json.as_bytes()).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_what_the_editor_did_before_there_were_settings() {
        let s = Settings::default();
        assert!(s.build.snap, "snapping was on");
        assert_eq!(s.build.collision, Collision::Prevent, "collision could not be turned off");
        assert_eq!(s.build.grid_studs, 1.0);
        assert!(s.parts.only_part_colors);
        assert_eq!(s.parts.unknown_colors, UnknownColors::ShowAll, "unknown is not none");
        assert!(!s.advanced.diagnostics, "draw calls are not a user's business");
        assert!(!s.advanced.implementation_status, "nor is the shell's own progress");
    }

    #[test]
    fn preferences_survive_a_round_trip() {
        let mut s = Settings::default();
        s.build.collision = Collision::Allow;
        s.parts.show_thumbnail = false;
        s.photo.directory = "/tmp/pics".into();
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), s);
    }

    #[test]
    fn a_length_reads_in_the_unit_typed() {
        assert_eq!(parse_length("1.5", 20.0), Some(30.0));
        assert_eq!(parse_length("30 ldu", 20.0), Some(30.0));
        assert_eq!(parse_length("3pl", 20.0), Some(24.0));
        assert_eq!(parse_length("1 brick", 1.0), Some(24.0));
        assert_eq!(parse_length("8 mm", 20.0), Some(20.0));
        assert_eq!(parse_length("0,5 st", 1.0), Some(10.0));
        assert_eq!(parse_length("0", 20.0), None);
        assert_eq!(parse_length("-2", 20.0), None);
        assert_eq!(parse_length("two", 20.0), None);
        assert_eq!(parse_length("2 parsecs", 20.0), None);
    }

    #[test]
    fn custom_steps_are_whole_ldu_at_least_one_and_are_remembered() {
        let mut b = Build::default();
        assert_eq!((b.across_ldu(), b.vertical_ldu()), (20, 8), "a stud across, a plate up");
        assert!(!b.grid_is_custom());
        b.set_custom_grid(30.4);
        assert_eq!(b.across_ldu(), 30, "whole LDU");
        assert!((b.grid_studs - 1.5).abs() < 1e-6 && b.grid_is_custom());
        b.set_custom_grid(0.2);
        assert_eq!(b.across_ldu(), 1, "never below one LDU");
        b.set_custom_grid(30.0);
        b.set_grid_preset(2.0);
        assert_eq!(b.across_ldu(), 40);
        assert!(b.use_custom_grid(), "the custom step is kept while a preset is on");
        assert_eq!(b.across_ldu(), 30);

        b.set_vertical_preset(3);
        assert_eq!(b.vertical_ldu(), 24, "a brick");
        b.set_custom_vertical(4.0);
        assert_eq!(b.vertical_ldu(), 4, "half a plate");
        b.set_vertical_preset(1);
        assert_eq!(b.vertical_ldu(), 8);
        assert!(b.use_custom_vertical());
        assert_eq!(b.vertical_ldu(), 4);
        b.set_custom_vertical(0.0);
        assert_eq!(b.vertical_ldu(), 1);

        assert_eq!(b.custom_turn(), Build::TURN_FALLBACK, "never typed");
        assert_eq!(b.set_custom_turn(7.46), Some(7.5));
        assert_eq!(b.set_custom_turn(400.0), Some(180.0));
        assert_eq!(b.set_custom_turn(0.01), Some(0.1));
        assert_eq!(b.set_custom_turn(-3.0), None);
        assert_eq!(b.set_custom_turn(f32::NAN), None);
        assert_eq!(b.custom_turn(), 0.1);

        let mut s = Settings::default();
        s.build = b.clone();
        let json = serde_json::to_string(&s).unwrap();
        let back = serde_json::from_str::<Settings>(&json).unwrap();
        assert_eq!(back.build, b, "custom steps survive a restart");
        let old: Settings = serde_json::from_str(r#"{"build":{"grid_studs":2.0,"grid_plates":3}}"#).unwrap();
        assert_eq!((old.build.across_ldu(), old.build.vertical_ldu()), (40, 24), "an older file keeps its steps");
        assert_eq!(old.build.custom_turn_degrees, None);
    }

    #[test]
    fn a_file_from_an_older_build_still_loads() {
        // Every field defaults, so a file written before a preference existed
        // opens without complaint rather than resetting everything.
        let old = r#"{"build":{"snap":false}}"#;
        let s: Settings = serde_json::from_str(old).unwrap();
        assert!(!s.build.snap, "what it did say is honoured");
        assert!(s.parts.show_thumbnail, "what it did not say falls back");
    }

    #[test]
    fn edges_are_smooth_unless_turned_off_and_an_older_file_gets_them_smooth() {
        assert!(Settings::default().viewport.smooth_edges, "on by default");
        let s: Settings = serde_json::from_str(r#"{"viewport":{"show_grid":false}}"#).unwrap();
        assert!(s.viewport.smooth_edges, "a file from before the setting is smoothed");
        let mut s = s;
        s.viewport.smooth_edges = false;
        let json = serde_json::to_string(&s).unwrap();
        assert!(!serde_json::from_str::<Settings>(&json).unwrap().viewport.smooth_edges, "off is remembered");
    }

    #[test]
    fn a_file_from_before_the_tips_shows_them_and_remembers_them() {
        let old = r#"{"general":{"seen_welcome":true}}"#;
        let mut s: Settings = serde_json::from_str(old).unwrap();
        assert!(s.general.seen_welcome);
        assert_eq!(s.general.tips, Tips::default(), "nothing seen yet");
        s.general.tips.tour_done = true;
        s.general.tips.rig = true;
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap().general.tips, s.general.tips);
    }

    #[test]
    fn display_style_and_image_choices_survive_a_round_trip_and_an_old_file_has_the_defaults() {
        let old: Settings = serde_json::from_str(r#"{"viewport":{"show_grid":false}}"#).unwrap();
        assert_eq!(old.viewport.display, DisplayStyle::Shaded, "a file from before display styles is shaded");
        assert_eq!(old.viewport.image, ViewImage::default());

        let mut s = Settings::default();
        s.viewport.display = DisplayStyle::XRay;
        s.viewport.image.size = ImageSize::Custom;
        s.viewport.image.width = 2500;
        s.viewport.image.transparent = true;
        let json = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.viewport.display, DisplayStyle::XRay);
        assert_eq!(back.viewport.image, s.viewport.image);
    }

    #[test]
    fn only_the_shaded_style_leaves_outlines_to_the_edges_switch() {
        for style in DisplayStyle::ALL {
            let (_, forced) = style.render();
            assert_eq!(forced, style != DisplayStyle::Shaded, "{style:?}");
        }
        assert_eq!(DisplayStyle::Wireframe.render().0, litor_render::DisplayMode::Wireframe);
        assert_eq!(DisplayStyle::XRay.render().0, litor_render::DisplayMode::XRay);
    }

    #[test]
    fn a_file_from_before_appearance_and_the_mouse_keeps_dark_and_litors_own() {
        let old: Settings = serde_json::from_str(r#"{"general":{"seen_welcome":true,"language":"Korean"}}"#).unwrap();
        assert_eq!(old.general.appearance, Appearance::Dark, "nobody's window turns light by itself");
        assert_eq!(old.general.mouse, crate::mouse::Preset::Litor);
        assert!(old.general.seen_welcome, "and what it did say is kept");
        assert_eq!(Settings::default().general.appearance, Appearance::Dark);
    }

    #[test]
    fn appearance_and_the_mouse_survive_a_round_trip() {
        let mut s = Settings::default();
        s.general.appearance = Appearance::Light;
        s.general.mouse = crate::mouse::Preset::Trackpad;
        let json = serde_json::to_string_pretty(&s).unwrap();
        assert!(json.contains(r#""appearance": "Light""#) && json.contains(r#""mouse": "Trackpad""#), "{json}");
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.general.appearance, Appearance::Light);
        assert_eq!(back.general.mouse, crate::mouse::Preset::Trackpad);
        assert_eq!(back, s);
        // A value this build has never heard of costs the setting, not the file.
        let odd: Settings =
            serde_json::from_str(r#"{"general":{"mouse":"Maya","appearance":"Sepia","seen_welcome":true}}"#).unwrap();
        assert_eq!(odd.general.mouse, crate::mouse::Preset::Litor);
        assert_eq!(odd.general.appearance, Appearance::Dark);
        assert!(odd.general.seen_welcome);
    }

    #[test]
    fn the_orbit_style_defaults_to_free_survives_a_round_trip_and_an_old_file_reads_free() {
        use crate::mouse::OrbitStyle;
        assert_eq!(Settings::default().general.orbit, OrbitStyle::Free);
        let old: Settings = serde_json::from_str(r#"{"general":{"mouse":"Blender","seen_welcome":true}}"#).unwrap();
        assert_eq!(old.general.orbit, OrbitStyle::Free, "a file from before the setting");
        assert_eq!(old.general.mouse, crate::mouse::Preset::Blender, "and the rest of it is kept");
        let mut s = Settings::default();
        s.general.orbit = OrbitStyle::Turntable;
        let json = serde_json::to_string_pretty(&s).unwrap();
        assert!(json.contains(r#""orbit": "Turntable""#), "{json}");
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.general.orbit, OrbitStyle::Turntable);
        assert_eq!(back, s);
        let odd: Settings = serde_json::from_str(r#"{"general":{"orbit":"Spherical"}}"#).unwrap();
        assert_eq!(odd.general.orbit, OrbitStyle::Free, "a name this build does not know");
    }

    #[test]
    fn appearance_asks_egui_for_the_theme_it_names() {
        assert_eq!(Appearance::Dark.preference(), egui::ThemePreference::Dark);
        assert_eq!(Appearance::Light.preference(), egui::ThemePreference::Light);
        assert_eq!(Appearance::System.preference(), egui::ThemePreference::System);
    }

    #[test]
    fn a_file_from_before_the_language_setting_follows_the_system() {
        let s: Settings = serde_json::from_str(r#"{"general":{"seen_welcome":true}}"#).unwrap();
        assert_eq!(s.general.language, Language::System);
        let mut s = s;
        s.general.language = Language::Korean;
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap().general.language, Language::Korean);
    }

    #[test]
    fn changed_keys_survive_a_round_trip_and_an_old_file_has_none() {
        let old: Settings = serde_json::from_str(r#"{"general":{"seen_welcome":true},"build":{"snap":false}}"#).unwrap();
        assert!(old.shortcuts.is_empty(), "every key is the default");

        let mut s = Settings::default();
        s.shortcuts.insert("command_palette".into(), "cmd+shift+P".into());
        s.shortcuts.insert("frame_model".into(), "none".into());
        let json = serde_json::to_string_pretty(&s).unwrap();
        assert!(json.contains(r#""command_palette": "cmd+shift+P""#), "{json}");
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.shortcuts, s.shortcuts);

        // A command this build does not have, or a key it cannot read, is
        // ignored rather than losing the file.
        let odd: Settings =
            serde_json::from_str(r#"{"shortcuts":{"teleport":"cmd+T","undo":"cmd+Nonsense","redo":"cmd+Y"}}"#).unwrap();
        use crate::app::command::{Command, Shortcut};
        use crate::app::keymap::keys;
        assert_eq!(keys(&odd.shortcuts, Command::Undo), vec![Shortcut::cmd(egui::Key::Z)]);
        assert_eq!(keys(&odd.shortcuts, Command::Redo), vec![Shortcut::cmd(egui::Key::Y)]);
    }

    #[test]
    fn lefa_settings_default_to_the_local_server_and_an_old_file_has_them() {
        let old: Settings = serde_json::from_str(r#"{"general":{"seen_welcome":true}}"#).unwrap();
        assert_eq!(old.lefa, Lefa::default());
        assert_eq!(old.lefa.server, "http://localhost:3000");
        assert!(!old.lefa.sync_after_save, "sync is asked for, not assumed");
        assert!(old.lefa.check_feedback);

        let mut s = Settings::default();
        s.lefa.server = "https://lefa.example/".into();
        s.lefa.sync_after_save = true;
        let json = serde_json::to_string(&s).unwrap();
        assert!(!json.contains("token"), "no secret goes in the settings file: {json}");
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap().lefa, s.lefa);
        // Half a section is the rest at its defaults.
        let half: Settings = serde_json::from_str(r#"{"lefa":{"sync_after_save":true}}"#).unwrap();
        assert_eq!(half.lefa.server, Lefa::DEFAULT_SERVER);
        assert!(half.lefa.sync_after_save && half.lefa.check_feedback && half.lefa.notify_sync_failure);
    }

    #[test]
    fn lefa_url_in_the_environment_wins_over_the_setting() {
        assert_eq!(Lefa::resolve(None, "https://lefa.example/"), "https://lefa.example");
        assert_eq!(Lefa::resolve(Some("http://127.0.0.1:4000/".into()), "https://lefa.example"), "http://127.0.0.1:4000");
        assert_eq!(Lefa::resolve(Some("  ".into()), "https://lefa.example"), "https://lefa.example", "empty is unset");
        assert_eq!(Lefa::resolve(None, ""), Lefa::DEFAULT_SERVER);
    }

    #[test]
    fn a_broken_file_is_reported_rather_than_swallowed() {
        let (_, complaint) = {
            let broken: Result<Settings, _> = serde_json::from_str("{ not json");
            (Settings::default(), broken.err())
        };
        assert!(complaint.is_some(), "the caller has to be able to say something");
    }

    #[test]
    fn photos_land_somewhere_a_person_would_look() {
        let mut photo = Photo::default();
        let default = photo.resolved_directory();
        assert!(
            default.ends_with("Pictures/Litor") || default.ends_with("litor-photos"),
            "got {default:?}"
        );
        assert!(!default.to_string_lossy().contains("litor-scratch"));

        photo.directory = "  /tmp/shots  ".into();
        assert_eq!(photo.resolved_directory(), std::path::PathBuf::from("/tmp/shots"));
    }

    #[test]
    fn lengths_convert_the_way_the_units_say() {
        // One stud is 20 LDU is 8 mm.
        assert_eq!(Length::Stud.from_ldu(20.0).0, 1.0);
        assert_eq!(Length::Millimetre.from_ldu(20.0).0, 8.0);
        assert!((Length::Centimetre.from_ldu(20.0).0 - 0.8).abs() < 1e-6);
        assert!((Length::Inch.from_ldu(20.0).0 - 0.3149606).abs() < 1e-5);
    }
}
