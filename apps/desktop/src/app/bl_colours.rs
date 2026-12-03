//! Which colours BrickLink sells a part in, asked of a BrickLink proxy.
//!
//! The colour picker offers a part only the colours it comes in. The LDraw
//! library does not say which those are, and Rebrickable's dump (`elements.csv`)
//! is a download of its own; BrickLink's catalogue says, per part, and a
//! small proxy in front of it answers `GET /items/PART/{number}/colors` with
//! `{ "meta": { "code": 200 }, "data": [ { "color_id": 5, "quantity": 6948 } ] }`
//! — colour numbers in BrickLink's own numbering ([`litor_parts::bricklink_colours`]
//! turns them into LDraw's), most-stocked first.
//!
//! What this is careful about, because the other end is a shop's website:
//!
//! * **One part at a time, only when the picker is open on it.** Never the
//!   whole library, never ahead of a click.
//! * **Asked once.** An answer is kept for a week in the support folder
//!   (`bricklink-colours.json`), and an old one is still used while a new one
//!   is fetched. A part BrickLink does not list is remembered for the session.
//! * **A quiet end is left alone.** If the proxy is not there, is locked out
//!   (429) or answers badly, nothing more is asked for five minutes, and the
//!   picker offers every colour as it did before.
//! * **Only part numbers leave the machine.** No model, no file name.
//!
//! The address is Preferences › Parts & Colors › BrickLink colours, or
//! `LITOR_BRICKLINK_URL` (`off` to turn it off); empty means off.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use litor_model::PartId;
use litor_parts::availability::Source;
use serde::{Deserialize, Serialize};

use super::LitorApp;

/// How long an answer is good for.
const FRESH_FOR: Duration = Duration::from_secs(7 * 24 * 3600);
/// How long to leave an unreachable proxy alone.
const QUIET_FOR: Duration = Duration::from_secs(5 * 60);
/// A scraping proxy takes a few seconds a part; this is its ceiling.
const PATIENCE: Duration = Duration::from_secs(30);

/// One answer: BrickLink colour numbers with how many lots are for sale.
pub type Colours = Vec<(u32, u32)>;

/// What a worker found out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Colours(Colours),
    /// BrickLink has no such part (a 404).
    NotListed,
    /// Nobody there, a lockout, or something unreadable.
    Unreachable,
}

/// What the picker is told about a part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Known<'a> {
    /// Asking is off, or the part has no BrickLink number to ask for.
    Off,
    Colours(&'a [(u32, u32)]),
    /// Asked, no answer yet.
    Loading,
    NotListed,
    /// The proxy could not be reached; it is being left alone for a while.
    Unreachable,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Saved {
    at: u64,
    colours: Colours,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    parts: HashMap<String, Saved>,
}

pub struct BlColours {
    /// The proxy's `…/api/store/v1`, no trailing slash; empty is off.
    base: String,
    pinned: bool,
    file: File,
    path: Option<PathBuf>,
    loaded: bool,
    /// Parts asked about and not yet answered.
    asked: HashSet<String>,
    /// Answers that came back this session and are not for keeping.
    session: HashMap<String, Answer>,
    quiet_until: Option<Instant>,
    requests: Option<Sender<(String, String)>>,
    answers: Option<Receiver<(String, Answer)>>,
}

impl Default for BlColours {
    fn default() -> Self {
        Self::new("", crate::storage::support_dir().map(|d| d.join("bricklink-colours.json")))
    }
}

impl BlColours {
    pub fn new(base: &str, path: Option<PathBuf>) -> Self {
        Self {
            base: base.trim().trim_end_matches('/').to_owned(),
            pinned: false,
            file: File::default(),
            path,
            loaded: false,
            asked: HashSet::new(),
            session: HashMap::new(),
            quiet_until: None,
            requests: None,
            answers: None,
        }
    }

    /// As [`BlColours::new`], and the address stays as given whatever the
    /// preference or the environment say: for a test's own proxy.
    pub fn pinned(base: &str, path: Option<PathBuf>) -> Self {
        Self { pinned: true, ..Self::new(base, path) }
    }

    /// The address to ask: the preference, unless `LITOR_BRICKLINK_URL` says
    /// otherwise (`off`, or nothing, turns asking off).
    pub fn set_base(&mut self, preference: &str) {
        if self.pinned {
            return;
        }
        let base = match std::env::var("LITOR_BRICKLINK_URL") {
            Ok(v) if v.trim().eq_ignore_ascii_case("off") => String::new(),
            Ok(v) => v,
            Err(_) => preference.to_owned(),
        };
        let base = base.trim().trim_end_matches('/').to_owned();
        if base != self.base {
            self.base = base;
            self.quiet_until = None;
        }
    }

    pub fn is_on(&self) -> bool {
        !self.base.is_empty()
    }

    fn load(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        if let Some(text) = self.path.as_ref().and_then(|p| std::fs::read_to_string(p).ok())
            && let Ok(file) = serde_json::from_str::<File>(&text)
        {
            self.file = file;
        }
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string(&self.file) {
            let _ = std::fs::write(path, text);
        }
    }

    fn now() -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
    }

    /// What is known of `number` (a BrickLink part number), asking if it is not.
    pub fn want(&mut self, number: &str) -> Known<'_> {
        if !self.is_on() {
            return Known::Off;
        }
        self.load();
        let fresh = self.file.parts.get(number).is_some_and(|s| Self::now().saturating_sub(s.at) < FRESH_FOR.as_secs());
        if !fresh && !self.asked.contains(number) && !self.session.contains_key(number) {
            if self.quiet_until.is_some_and(|t| Instant::now() < t) {
                if !self.file.parts.contains_key(number) {
                    return Known::Unreachable;
                }
            } else {
                self.ask(number);
            }
        }
        match self.session.get(number) {
            Some(Answer::NotListed) => return Known::NotListed,
            Some(Answer::Unreachable) if !self.file.parts.contains_key(number) => return Known::Unreachable,
            _ => {}
        }
        match self.file.parts.get(number) {
            Some(saved) => Known::Colours(&saved.colours),
            None => Known::Loading,
        }
    }

    fn ask(&mut self, number: &str) {
        if self.requests.is_none() {
            let (req_tx, req_rx) = mpsc::channel::<(String, String)>();
            let (ans_tx, ans_rx) = mpsc::channel();
            let spawned = std::thread::Builder::new().name("bricklink-colours".into()).spawn(move || {
                let agent = ureq::Agent::new_with_config(
                    ureq::Agent::config_builder()
                        .http_status_as_error(false)
                        .max_redirects(0)
                        .timeout_connect(Some(Duration::from_secs(3)))
                        .timeout_global(Some(PATIENCE))
                        .user_agent(format!("Litor/{}", env!("CARGO_PKG_VERSION")))
                        .build(),
                );
                // One at a time, in the order asked.
                for (base, number) in req_rx {
                    let answer = fetch(&agent, &base, &number);
                    if ans_tx.send((number, answer)).is_err() {
                        break;
                    }
                }
            });
            if spawned.is_err() {
                return;
            }
            self.requests = Some(req_tx);
            self.answers = Some(ans_rx);
        }
        if let Some(requests) = &self.requests
            && requests.send((self.base.clone(), number.to_owned())).is_ok()
        {
            self.asked.insert(number.to_owned());
        }
    }

    /// Take what has come back. Returns whether anything did.
    pub fn poll(&mut self) -> bool {
        let Some(answers) = &self.answers else { return false };
        let arrived: Vec<_> = answers.try_iter().collect();
        let any = !arrived.is_empty();
        for (number, answer) in arrived {
            self.asked.remove(&number);
            match &answer {
                Answer::Colours(colours) => {
                    self.file.parts.insert(number.clone(), Saved { at: Self::now(), colours: colours.clone() });
                    self.quiet_until = None;
                    self.save();
                }
                Answer::Unreachable => self.quiet_until = Some(Instant::now() + QUIET_FOR),
                Answer::NotListed => {}
            }
            self.session.insert(number, answer);
        }
        any
    }

    /// Whether anything is out waiting for an answer: the picker keeps
    /// looking while this is so.
    pub fn is_waiting(&self) -> bool {
        !self.asked.is_empty()
    }
}

fn fetch(agent: &ureq::Agent, base: &str, number: &str) -> Answer {
    let url = format!("{base}/items/PART/{}/colors", url_part(number));
    let Ok(mut response) = agent.get(&url).call() else { return Answer::Unreachable };
    let status = response.status().as_u16();
    let Ok(text) = response.body_mut().with_config().limit(1024 * 1024).read_to_string() else {
        return Answer::Unreachable;
    };
    parse(status, &text)
}

/// A part number is letters and digits; anything else is not worth asking.
fn url_part(number: &str) -> String {
    number.chars().filter(|c| c.is_ascii_alphanumeric()).collect()
}

/// Read the proxy's answer. Split from [`fetch`] so a test can hand it text.
pub(super) fn parse(status: u16, text: &str) -> Answer {
    let Ok(doc) = serde_json::from_str::<serde_json::Value>(text) else { return Answer::Unreachable };
    let code = doc["meta"]["code"].as_u64().map_or(u64::from(status), |c| c);
    match code {
        200 => {
            let Some(list) = doc["data"].as_array() else { return Answer::Unreachable };
            let colours: Colours = list
                .iter()
                .filter_map(|e| Some((u32::try_from(e["color_id"].as_u64()?).ok()?, u32::try_from(e["quantity"].as_u64()?).ok()?)))
                .collect();
            Answer::Colours(colours)
        }
        404 => Answer::NotListed,
        _ => Answer::Unreachable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn the_proxys_answers_are_read_as_colours_a_missing_part_or_nothing_usable() {
        let body = r#"{"meta":{"code":200,"message":"ok"},"data":[{"color_id":5,"quantity":6948},{"color_id":86,"quantity":6535}]}"#;
        assert_eq!(parse(200, body), Answer::Colours(vec![(5, 6948), (86, 6535)]));
        assert_eq!(parse(404, r#"{"meta":{"code":404,"message":"Not Found"}}"#), Answer::NotListed);
        assert_eq!(parse(503, r#"{"meta":{"code":503,"message":"BrickLink quota lockout (429)"}}"#), Answer::Unreachable);
        assert_eq!(parse(200, "<html>"), Answer::Unreachable);
        assert_eq!(parse(200, r#"{"meta":{"code":200},"data":"x"}"#), Answer::Unreachable);
    }

    #[test]
    fn a_part_number_is_cut_down_to_what_a_part_number_is() {
        assert_eq!(url_part("3001"), "3001");
        assert_eq!(url_part("3068b"), "3068b");
        assert_eq!(url_part("../x?y=1"), "xy1");
    }

    /// A proxy that answers `requests` times, noting the path it was asked for.
    fn proxy(replies: Vec<String>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/api/store/v1", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let mut paths = Vec::new();
            for reply in replies {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap();
                let request = String::from_utf8_lossy(&buf[..n]).to_string();
                paths.push(request.lines().next().unwrap_or("").to_owned());
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                    reply.len()
                );
            }
            paths
        });
        (base, handle)
    }

    fn settle(colours: &mut BlColours) {
        for _ in 0..200 {
            std::thread::sleep(Duration::from_millis(10));
            if colours.poll() && !colours.is_waiting() {
                return;
            }
        }
        panic!("no answer");
    }

    #[test]
    fn a_part_is_asked_once_kept_on_disk_and_not_asked_again() {
        let (base, server) = proxy(vec![r#"{"meta":{"code":200},"data":[{"color_id":5,"quantity":9}]}"#.to_owned()]);
        let dir = std::env::temp_dir().join(format!("litor-blc-{}", std::process::id()));
        let path = dir.join("bricklink-colours.json");
        let _ = std::fs::remove_dir_all(&dir);

        let mut colours = BlColours::new(&base, Some(path.clone()));
        assert_eq!(colours.want("3001"), Known::Loading);
        assert_eq!(colours.want("3001"), Known::Loading, "asking again does not ask again");
        settle(&mut colours);
        assert_eq!(colours.want("3001"), Known::Colours(&[(5, 9)]));
        assert_eq!(server.join().unwrap(), ["GET /api/store/v1/items/PART/3001/colors HTTP/1.1"]);

        // A new session reads it from the file, and the server is gone.
        let mut again = BlColours::new(&base, Some(path));
        assert_eq!(again.want("3001"), Known::Colours(&[(5, 9)]));
        assert!(!again.is_waiting());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nobody_there_is_left_alone_and_off_asks_nothing() {
        // A port nothing listens on.
        let free = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/api/store/v1", free.local_addr().unwrap());
        drop(free);
        let mut colours = BlColours::new(&base, None);
        assert_eq!(colours.want("3001"), Known::Loading);
        settle(&mut colours);
        assert_eq!(colours.want("3001"), Known::Unreachable);
        assert_eq!(colours.want("3023"), Known::Unreachable, "a quiet end is not asked about another part either");
        assert!(!colours.is_waiting());

        let mut off = BlColours::new("", None);
        assert_eq!(off.want("3001"), Known::Off);
        assert!(!off.is_waiting());
    }
}

// -- the app's side ----------------------------------------------------------

/// What the picker says about where its colours came from, beyond the colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Note {
    None,
    /// BrickLink is being asked.
    Asking,
    /// BrickLink could not be reached, so nothing is known from there.
    Unreachable,
}

impl LitorApp {
    /// Keep the BrickLink answers coming in; ask the picker to look again
    /// while one is out.
    pub(super) fn poll_bricklink_colours(&mut self, ctx: &egui::Context) {
        self.bl_colours.set_base(&self.settings.parts.bricklink_server);
        let arrived = self.bl_colours.poll();
        if arrived || self.bl_colours.is_waiting() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    /// The colours `part` was made in, as LDraw colour numbers: BrickLink's
    /// answer when there is one, Rebrickable's list when not, `None` when
    /// neither knows — which is not the same as no colours.
    pub(super) fn part_colours(&mut self, part: PartId) -> (Option<(Vec<u16>, Source)>, Note) {
        let number = {
            let to = self.catalog.bricklink_map().to_bricklink(&self.catalog, part);
            to.is_settled().then(|| to.number_or(self.catalog.designation(part)).to_owned())
        };
        let mut note = Note::None;
        if let Some(number) = number {
            match self.bl_colours.want(&number) {
                Known::Colours(list) => {
                    let mut codes: Vec<u16> =
                        list.iter().filter_map(|(bl, _)| litor_parts::bricklink_colours::ldraw_for(*bl)).collect();
                    codes.sort_unstable();
                    codes.dedup();
                    if !codes.is_empty() {
                        return (Some((codes, Source::BrickLink)), Note::None);
                    }
                }
                Known::Loading => note = Note::Asking,
                Known::Unreachable => note = Note::Unreachable,
                Known::NotListed | Known::Off => {}
            }
        }
        let rebrickable = self.catalog.colors_for(part).map(|(codes, source)| (codes.to_vec(), source));
        (rebrickable, note)
    }
}
