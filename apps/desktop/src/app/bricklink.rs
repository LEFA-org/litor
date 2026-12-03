//! BrickLink, asked of a proxy: which colours a part is sold in, and what it
//! costs.
//!
//! The colour picker offers a part only the colours it comes in, and the
//! parts list prices its lines. The LDraw library says neither; BrickLink's
//! catalogue does, and a small proxy in front of it answers
//!
//! * `GET /items/PART/{number}/colors` with
//!   `{ "meta": { "code": 200 }, "data": [ { "color_id": 5, "quantity": 6948 } ] }`
//!   — colour numbers in BrickLink's own numbering
//!   ([`litor_parts::bricklink_colours`] turns them into LDraw's), and
//! * `GET /items/PART/{number}/price?color_id=5&guide_type=stock&new_or_used=N&currency_code=KRW`
//!   with `{ "meta": { "code": 200 }, "data": { "avg_price": "205.2700", … } }`
//!   — the stock average of a new part, in the currency asked for.
//!
//! What this is careful about, because the other end is a shop's website:
//!
//! * **One queue.** Colours and prices go through one worker thread, one
//!   request at a time, in the order asked, and share one quiet period.
//! * **Only when asked.** A colour list is asked for when the picker is open
//!   on the part. A price is asked for only when somebody presses *Get
//!   prices*, for the lines they chose; never the whole library, never ahead
//!   of a click, never on its own when a price is old.
//! * **Asked once.** An answer is kept in the support folder
//!   (`bricklink-colours.json`, `bricklink-prices.json`) and an old one is
//!   still shown while a new one is fetched. Colours are good for a week; a
//!   price is shown with its date, and called old after a week, but fetched
//!   again only on request. A part BrickLink does not sell in a colour is
//!   remembered too.
//! * **A quiet end is left alone.** If the proxy is not there, is locked out
//!   (429, 503) or answers badly, nothing more is asked for five minutes and
//!   what was waiting is dropped.
//! * **Only part numbers and colour numbers leave the machine.** No model,
//!   no name, no file path.
//!
//! The address is Preferences › Parts & Colors › BrickLink server, or
//! `LITOR_BRICKLINK_URL` (`off` to turn it off); empty means off.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use litor_build::cost::{self, Entry, Price, PriceTable};
use litor_model::PartId;
use litor_parts::availability::Source;
use serde::{Deserialize, Serialize};

use super::LitorApp;

/// How long a colour list is good for.
const FRESH_FOR: Duration = Duration::from_secs(7 * 24 * 3600);
/// How long to leave an unreachable proxy alone.
const QUIET_FOR: Duration = Duration::from_secs(5 * 60);
/// A scraping proxy takes a few seconds a part; this is its ceiling.
const PATIENCE: Duration = Duration::from_secs(30);

/// One answer: BrickLink colour numbers with how many lots are for sale.
pub type Colours = Vec<(u32, u32)>;

/// What a worker found out about a part's colours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Colours(Colours),
    /// BrickLink has no such part (a 404).
    NotListed,
    /// Nobody there, a lockout, or something unreadable.
    Unreachable,
}

/// What a worker found out about a price.
#[derive(Debug, Clone, PartialEq)]
pub enum PriceAnswer {
    Priced(Price),
    /// A 404: no such part, or not sold in that colour.
    NotSold,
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

/// What the parts list knows of one price in the cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    /// Fetched within the week.
    Fresh,
    /// Fetched, and more than a week ago.
    Stale,
    /// Never fetched.
    Missing,
}

/// Why a batch of prices stopped before it was done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopped {
    /// The proxy did not answer, or is locked out: left alone for a while.
    Unreachable,
    Cancelled,
}

/// A batch of prices being fetched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Progress {
    pub total: usize,
    pub done: usize,
    pub stopped: Option<Stopped>,
}

impl Progress {
    /// Still going.
    pub fn running(&self) -> bool {
        self.total > 0 && self.done < self.total && self.stopped.is_none()
    }
}

/// Why a batch of prices could not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// There is no address: asking is off.
    Off,
    /// The proxy was unreachable a moment ago; it is being left alone.
    Quiet(Duration),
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

/// The price cache on disk: `part|colour|currency` to what was found.
#[derive(Debug, Default, Serialize, Deserialize)]
struct PriceFile {
    entries: HashMap<String, Entry>,
}

/// A price to fetch.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PriceJob {
    part: String,
    colour: u32,
    currency: String,
}

impl PriceJob {
    fn key(&self) -> String {
        price_key(&self.part, self.colour, &self.currency)
    }
}

fn price_key(part: &str, colour: u32, currency: &str) -> String {
    format!("{part}|{colour}|{currency}")
}

enum Request {
    Colours { base: String, number: String },
    Price { base: String, job: PriceJob },
}

enum Reply {
    Colours(String, Answer),
    Price(String, PriceAnswer),
}

pub struct BrickLink {
    /// The proxy's `…/api/store/v1`, no trailing slash; empty is off.
    base: String,
    pinned: bool,
    /// Where the cache files are kept.
    dir: Option<PathBuf>,
    loaded: bool,
    colours: File,
    /// Parts asked about and not yet answered.
    asked: HashSet<String>,
    /// Answers that came back this session and are not for keeping.
    session: HashMap<String, Answer>,
    prices: PriceFile,
    /// Prices waiting their turn, and the one the worker has.
    queue: VecDeque<PriceJob>,
    in_flight: Option<String>,
    batch: Progress,
    /// Bumped whenever a price is stored: a view of them looks again.
    price_revision: u64,
    quiet_until: Option<Instant>,
    requests: Option<Sender<Request>>,
    answers: Option<Receiver<Reply>>,
}

impl Default for BrickLink {
    fn default() -> Self {
        Self::new("", crate::storage::support_dir())
    }
}

impl BrickLink {
    /// `dir` is where the two cache files live.
    pub fn new(base: &str, dir: Option<PathBuf>) -> Self {
        Self {
            base: base.trim().trim_end_matches('/').to_owned(),
            pinned: false,
            dir,
            loaded: false,
            colours: File::default(),
            asked: HashSet::new(),
            session: HashMap::new(),
            prices: PriceFile::default(),
            queue: VecDeque::new(),
            in_flight: None,
            batch: Progress::default(),
            price_revision: 0,
            quiet_until: None,
            requests: None,
            answers: None,
        }
    }

    /// As [`BrickLink::new`], and the address stays as given whatever the
    /// preference or the environment say: for a test's own proxy.
    pub fn pinned(base: &str, dir: Option<PathBuf>) -> Self {
        Self { pinned: true, ..Self::new(base, dir) }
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
        let read = |name: &str| self.dir.as_ref().and_then(|d| std::fs::read_to_string(d.join(name)).ok());
        let colours = read("bricklink-colours.json").and_then(|t| serde_json::from_str::<File>(&t).ok());
        let prices = read("bricklink-prices.json").and_then(|t| serde_json::from_str::<PriceFile>(&t).ok());
        if let Some(file) = colours {
            self.colours = file;
        }
        if let Some(file) = prices {
            self.prices = file;
        }
    }

    fn write(&self, name: &str, text: Result<String, serde_json::Error>) {
        let Some(dir) = &self.dir else { return };
        let _ = std::fs::create_dir_all(dir);
        if let Ok(text) = text {
            let _ = std::fs::write(dir.join(name), text);
        }
    }

    fn save_colours(&self) {
        self.write("bricklink-colours.json", serde_json::to_string(&self.colours));
    }

    fn save_prices(&self) {
        self.write("bricklink-prices.json", serde_json::to_string(&self.prices));
    }

    pub fn now() -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
    }

    /// Whether the proxy is being left alone, and for how long yet.
    pub fn quiet_left(&self) -> Option<Duration> {
        self.quiet_until.and_then(|t| t.checked_duration_since(Instant::now()))
    }

    // -- colours ------------------------------------------------------------

    /// What is known of `number` (a BrickLink part number), asking if it is not.
    pub fn want_colours(&mut self, number: &str) -> Known<'_> {
        if !self.is_on() {
            return Known::Off;
        }
        self.load();
        let fresh = self.colours.parts.get(number).is_some_and(|s| Self::now().saturating_sub(s.at) < FRESH_FOR.as_secs());
        if !fresh && !self.asked.contains(number) && !self.session.contains_key(number) {
            if self.quiet_left().is_some() {
                if !self.colours.parts.contains_key(number) {
                    return Known::Unreachable;
                }
            } else {
                self.ask_colours(number);
            }
        }
        match self.session.get(number) {
            Some(Answer::NotListed) => return Known::NotListed,
            Some(Answer::Unreachable) if !self.colours.parts.contains_key(number) => return Known::Unreachable,
            _ => {}
        }
        match self.colours.parts.get(number) {
            Some(saved) => Known::Colours(&saved.colours),
            None => Known::Loading,
        }
    }

    fn worker(&mut self) -> bool {
        if self.requests.is_some() {
            return true;
        }
        let (req_tx, req_rx) = mpsc::channel::<Request>();
        let (ans_tx, ans_rx) = mpsc::channel();
        let spawned = std::thread::Builder::new().name("bricklink".into()).spawn(move || {
            let agent = ureq::Agent::new_with_config(
                ureq::Agent::config_builder()
                    .http_status_as_error(false)
                    .max_redirects(0)
                    .timeout_connect(Some(Duration::from_secs(3)))
                    .timeout_global(Some(PATIENCE))
                    .user_agent(format!("Litor/{}", env!("CARGO_PKG_VERSION")))
                    .build(),
            );
            // One at a time, in the order asked: colours and prices alike.
            for request in req_rx {
                let reply = match request {
                    Request::Colours { base, number } => {
                        let answer = fetch_colours(&agent, &base, &number);
                        Reply::Colours(number, answer)
                    }
                    Request::Price { base, job } => {
                        let answer = fetch_price(&agent, &base, &job);
                        Reply::Price(job.key(), answer)
                    }
                };
                if ans_tx.send(reply).is_err() {
                    break;
                }
            }
        });
        if spawned.is_err() {
            return false;
        }
        self.requests = Some(req_tx);
        self.answers = Some(ans_rx);
        true
    }

    fn ask_colours(&mut self, number: &str) {
        if !self.worker() {
            return;
        }
        if let Some(requests) = &self.requests
            && requests.send(Request::Colours { base: self.base.clone(), number: number.to_owned() }).is_ok()
        {
            self.asked.insert(number.to_owned());
        }
    }

    // -- prices -------------------------------------------------------------

    /// The price cache for one currency, as a table: what the lists and the
    /// optimiser are handed. Reads the file the first time.
    pub fn price_table(&mut self, currency: &str) -> PriceTable {
        self.load();
        let mut table = PriceTable::new(currency);
        let suffix = format!("|{currency}");
        for (key, entry) in &self.prices.entries {
            let Some(rest) = key.strip_suffix(&suffix) else { continue };
            let Some((part, colour)) = rest.rsplit_once('|') else { continue };
            if let Ok(colour) = colour.parse::<u32>() {
                table.set(part, colour, *entry);
            }
        }
        table
    }

    /// For the tests: a price as if it had been fetched.
    pub fn store_for_test(&mut self, part: &str, colour: u32, currency: &str, entry: Entry) {
        self.load();
        self.store(&price_key(part, colour, currency), entry);
    }

    /// Bumped whenever a price is stored.
    pub fn price_revision(&self) -> u64 {
        self.price_revision
    }

    /// Ask for these prices, one after another, behind whatever is already
    /// waiting. Each is asked once; one already waiting or being fetched is
    /// not asked again. **This is the only way a price is ever fetched**, and
    /// the caller is a button press. Returns how many went into the queue.
    pub fn fetch_prices(&mut self, keys: &[cost::Key], currency: &str) -> Result<usize, Refused> {
        if !self.is_on() {
            return Err(Refused::Off);
        }
        if let Some(left) = self.quiet_left() {
            return Err(Refused::Quiet(left));
        }
        self.load();
        if !self.batch.running() {
            self.batch = Progress::default();
        }
        let mut added = 0;
        for (part, colour) in keys {
            let job = PriceJob { part: part.clone(), colour: *colour, currency: currency.to_owned() };
            let key = job.key();
            if self.in_flight.as_ref() == Some(&key) || self.queue.iter().any(|q| q.key() == key) {
                continue;
            }
            self.queue.push_back(job);
            added += 1;
        }
        self.batch.total += added;
        self.pump();
        Ok(added)
    }

    /// Stop asking: what has not gone out is dropped. The one the proxy has
    /// is let finish.
    pub fn cancel_prices(&mut self) {
        if self.batch.running() {
            self.batch.total = self.batch.done + usize::from(self.in_flight.is_some());
            self.batch.stopped = Some(Stopped::Cancelled);
        }
        self.queue.clear();
    }

    /// How the batch is getting on.
    pub fn progress(&self) -> Progress {
        self.batch
    }

    /// Send the next price when the worker has none.
    fn pump(&mut self) {
        if self.in_flight.is_some() || self.quiet_left().is_some() {
            return;
        }
        let Some(job) = self.queue.pop_front() else { return };
        if !self.worker() {
            self.queue.clear();
            self.batch.stopped = Some(Stopped::Unreachable);
            return;
        }
        let key = job.key();
        let sent = self.requests.as_ref().is_some_and(|r| r.send(Request::Price { base: self.base.clone(), job }).is_ok());
        if sent {
            self.in_flight = Some(key);
        } else {
            self.queue.clear();
            self.batch.stopped = Some(Stopped::Unreachable);
        }
    }

    // -- the answers ----------------------------------------------------------

    /// Take what has come back. Returns whether anything did.
    pub fn poll(&mut self) -> bool {
        let Some(answers) = &self.answers else { return false };
        let arrived: Vec<_> = answers.try_iter().collect();
        let any = !arrived.is_empty();
        for reply in arrived {
            match reply {
                Reply::Colours(number, answer) => {
                    self.asked.remove(&number);
                    match &answer {
                        Answer::Colours(colours) => {
                            self.colours.parts.insert(number.clone(), Saved { at: Self::now(), colours: colours.clone() });
                            self.quiet_until = None;
                            self.save_colours();
                        }
                        Answer::Unreachable => self.go_quiet(),
                        Answer::NotListed => {}
                    }
                    self.session.insert(number, answer);
                }
                Reply::Price(key, answer) => {
                    self.in_flight = None;
                    self.batch.done += 1;
                    match answer {
                        PriceAnswer::Priced(price) => self.store(&key, Entry::Priced { price, at: Self::now() }),
                        PriceAnswer::NotSold => self.store(&key, Entry::NotSold { at: Self::now() }),
                        PriceAnswer::Unreachable => self.go_quiet(),
                    }
                }
            }
        }
        self.pump();
        any
    }

    fn store(&mut self, key: &str, entry: Entry) {
        self.prices.entries.insert(key.to_owned(), entry);
        self.quiet_until = None;
        self.price_revision += 1;
        self.save_prices();
    }

    /// The proxy did not answer: leave it alone, and drop what was waiting.
    fn go_quiet(&mut self) {
        self.quiet_until = Some(Instant::now() + QUIET_FOR);
        if !self.queue.is_empty() || self.batch.running() {
            self.batch.stopped = Some(Stopped::Unreachable);
        }
        self.queue.clear();
    }

    /// Whether anything is out waiting for an answer: the picker keeps
    /// looking while this is so.
    pub fn is_waiting(&self) -> bool {
        !self.asked.is_empty() || self.in_flight.is_some() || !self.queue.is_empty()
    }
}

fn fetch_colours(agent: &ureq::Agent, base: &str, number: &str) -> Answer {
    let url = format!("{base}/items/PART/{}/colors", url_part(number));
    let Ok(mut response) = agent.get(&url).call() else { return Answer::Unreachable };
    let status = response.status().as_u16();
    let Ok(text) = response.body_mut().with_config().limit(1024 * 1024).read_to_string() else {
        return Answer::Unreachable;
    };
    parse(status, &text)
}

fn fetch_price(agent: &ureq::Agent, base: &str, job: &PriceJob) -> PriceAnswer {
    let url = format!(
        "{base}/items/PART/{}/price?color_id={}&guide_type=stock&new_or_used=N&currency_code={}",
        url_part(&job.part),
        job.colour,
        cost::clean_currency(&job.currency)
    );
    let Ok(mut response) = agent.get(&url).call() else { return PriceAnswer::Unreachable };
    let status = response.status().as_u16();
    let Ok(text) = response.body_mut().with_config().limit(1024 * 1024).read_to_string() else {
        return PriceAnswer::Unreachable;
    };
    parse_price(status, &text)
}

/// A part number is letters and digits; anything else is not worth asking.
fn url_part(number: &str) -> String {
    number.chars().filter(|c| c.is_ascii_alphanumeric()).collect()
}

/// Read the proxy's answer. Split from [`fetch_colours`] so a test can hand it text.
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

/// A number the proxy wrote either as a four-decimal string or as a number.
fn figure(v: &serde_json::Value) -> Option<f64> {
    let n = match v {
        serde_json::Value::String(s) => s.trim().parse::<f64>().ok()?,
        other => other.as_f64()?,
    };
    (n.is_finite() && n >= 0.0).then_some(n)
}

/// Read the proxy's price answer: 200 with `data.avg_price`, 404 for not
/// sold in that colour or no such part, anything else (429, 503, a page that
/// is not JSON, a price that is not a number) as nobody there to ask.
pub(super) fn parse_price(status: u16, text: &str) -> PriceAnswer {
    let Ok(doc) = serde_json::from_str::<serde_json::Value>(text) else { return PriceAnswer::Unreachable };
    let code = doc["meta"]["code"].as_u64().map_or(u64::from(status), |c| c);
    match code {
        200 => {
            let data = &doc["data"];
            let Some(avg) = figure(&data["avg_price"]).filter(|a| *a > 0.0) else { return PriceAnswer::Unreachable };
            PriceAnswer::Priced(Price {
                avg,
                qty_avg: figure(&data["qty_avg_price"]).unwrap_or(avg),
                min: figure(&data["min_price"]).unwrap_or(avg),
                max: figure(&data["max_price"]).unwrap_or(avg),
                lots: data["unit_quantity"].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0),
                qty: data["total_quantity"].as_u64().unwrap_or(0),
            })
        }
        404 => PriceAnswer::NotSold,
        _ => PriceAnswer::Unreachable,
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
    fn the_proxys_price_is_read_as_a_price_not_sold_or_nothing_usable() {
        let body = r#"{"meta":{"code":200,"message":"OK"},"data":{"avg_price":"205.2700","qty_avg_price":"248.5300","min_price":"17.8300","max_price":"9955.8800","unit_quantity":3255,"total_quantity":283140}}"#;
        let PriceAnswer::Priced(price) = parse_price(200, body) else { panic!("a price") };
        assert_eq!((price.avg, price.qty_avg, price.min, price.max), (205.27, 248.53, 17.83, 9955.88));
        assert_eq!((price.lots, price.qty), (3255, 283_140));
        // What the proxy really answered for part 3023 in light bluish grey (BrickLink 86).
        let real = r#"{"meta":{"code":200,"message":"Request processed successfully","description":""},"data":{"avg_price":"97.1000","qty_avg_price":"114.0000","min_price":"8.7900","max_price":"1727.5400","unit_quantity":4882,"total_quantity":1122962}}"#;
        assert!(matches!(parse_price(200, real), PriceAnswer::Priced(p) if p.avg == 97.1 && p.lots == 4882 && p.qty == 1_122_962));
        assert_eq!(parse_price(404, r#"{"meta":{"code":404,"message":"Not Found","description":"Item not found"}}"#), PriceAnswer::NotSold);
        assert_eq!(parse_price(404, r#"{"meta":{"code":404,"message":"Not Found"}}"#), PriceAnswer::NotSold);
        // A lockout, a page, a price that is nothing or not a number: nobody to ask.
        assert_eq!(parse_price(429, r#"{"meta":{"code":429}}"#), PriceAnswer::Unreachable);
        assert_eq!(parse_price(503, r#"{"meta":{"code":503,"message":"BrickLink quota lockout (429)"}}"#), PriceAnswer::Unreachable);
        assert_eq!(parse_price(200, "<html>"), PriceAnswer::Unreachable);
        assert_eq!(parse_price(200, r#"{"meta":{"code":200},"data":{"avg_price":"0.0000"}}"#), PriceAnswer::Unreachable);
        assert_eq!(parse_price(200, r#"{"meta":{"code":200},"data":{"avg_price":"abc"}}"#), PriceAnswer::Unreachable);
        assert_eq!(parse_price(200, r#"{"meta":{"code":200},"data":{}}"#), PriceAnswer::Unreachable);
        // Plain numbers read too.
        assert!(matches!(parse_price(200, r#"{"meta":{"code":200},"data":{"avg_price":12.5}}"#), PriceAnswer::Priced(p) if p.avg == 12.5));
    }

    #[test]
    fn a_part_number_is_cut_down_to_what_a_part_number_is() {
        assert_eq!(url_part("3001"), "3001");
        assert_eq!(url_part("3068b"), "3068b");
        assert_eq!(url_part("../x?y=1"), "xy1");
    }

    /// A proxy that answers each of `replies` in turn (status line, body),
    /// noting the request line it was asked.
    fn proxy(replies: Vec<(&'static str, String)>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/api/store/v1", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let mut paths = Vec::new();
            for (status, reply) in replies {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap();
                let request = String::from_utf8_lossy(&buf[..n]).to_string();
                paths.push(request.lines().next().unwrap_or("").to_owned());
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                    reply.len()
                );
            }
            paths
        });
        (base, handle)
    }

    fn ok(body: &str) -> (&'static str, String) {
        ("200 OK", body.to_owned())
    }

    fn settle(link: &mut BrickLink) {
        for _ in 0..300 {
            std::thread::sleep(Duration::from_millis(10));
            if link.poll() && !link.is_waiting() {
                return;
            }
        }
        panic!("no answer");
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("litor-bl-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_part_is_asked_once_kept_on_disk_and_not_asked_again() {
        let (base, server) = proxy(vec![ok(r#"{"meta":{"code":200},"data":[{"color_id":5,"quantity":9}]}"#)]);
        let dir = scratch("colours");

        let mut link = BrickLink::new(&base, Some(dir.clone()));
        assert_eq!(link.want_colours("3001"), Known::Loading);
        assert_eq!(link.want_colours("3001"), Known::Loading, "asking again does not ask again");
        settle(&mut link);
        assert_eq!(link.want_colours("3001"), Known::Colours(&[(5, 9)]));
        assert_eq!(server.join().unwrap(), ["GET /api/store/v1/items/PART/3001/colors HTTP/1.1"]);

        // A new session reads it from the file, and the server is gone.
        let mut again = BrickLink::new(&base, Some(dir.clone()));
        assert_eq!(again.want_colours("3001"), Known::Colours(&[(5, 9)]));
        assert!(!again.is_waiting());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nobody_there_is_left_alone_and_off_asks_nothing() {
        // A port nothing listens on.
        let free = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/api/store/v1", free.local_addr().unwrap());
        drop(free);
        let mut link = BrickLink::new(&base, None);
        assert_eq!(link.want_colours("3001"), Known::Loading);
        settle(&mut link);
        assert_eq!(link.want_colours("3001"), Known::Unreachable);
        assert_eq!(link.want_colours("3023"), Known::Unreachable, "a quiet end is not asked about another part either");
        assert!(!link.is_waiting());

        let mut off = BrickLink::new("", None);
        assert_eq!(off.want_colours("3001"), Known::Off);
        assert!(!off.is_waiting());
        assert_eq!(off.fetch_prices(&[("3001".into(), 5)], "KRW"), Err(Refused::Off));
    }

    const PRICE: &str = r#"{"meta":{"code":200},"data":{"avg_price":"205.2700","qty_avg_price":"248.5300","min_price":"17.8300","max_price":"9955.8800","unit_quantity":3255,"total_quantity":283140}}"#;

    #[test]
    fn a_price_is_asked_for_by_part_colour_and_currency_kept_with_its_date_and_not_asked_again() {
        let (base, server) = proxy(vec![ok(PRICE), ("404 Not Found", r#"{"meta":{"code":404,"message":"Not Found"}}"#.to_owned())]);
        let dir = scratch("prices");
        let mut link = BrickLink::pinned(&base, Some(dir.clone()));
        assert!(link.price_table("KRW").get(&("3001".into(), 5)).is_none());
        assert_eq!(link.price_table("KRW").len(), 0, "nothing is asked for by looking");
        let added = link.fetch_prices(&[("3001".into(), 5), ("3001".into(), 5), ("3002".into(), 99)], "KRW").unwrap();
        assert_eq!(added, 2, "the same one twice is one request");
        assert!(link.is_waiting());
        assert_eq!(link.progress().total, 2);
        for _ in 0..300 {
            std::thread::sleep(Duration::from_millis(10));
            link.poll();
            if !link.is_waiting() {
                break;
            }
        }
        assert_eq!(link.progress(), Progress { total: 2, done: 2, stopped: None });
        assert!(!link.progress().running());
        assert_eq!(
            server.join().unwrap(),
            [
                "GET /api/store/v1/items/PART/3001/price?color_id=5&guide_type=stock&new_or_used=N&currency_code=KRW HTTP/1.1",
                "GET /api/store/v1/items/PART/3002/price?color_id=99&guide_type=stock&new_or_used=N&currency_code=KRW HTTP/1.1",
            ]
        );
        let now = BrickLink::now();
        assert!(link.price_table("USD").is_empty(), "a price is for its currency");
        let table = link.price_table("KRW");
        assert!(matches!(table.get(&("3001".into(), 5)), Some(Entry::Priced { price, at }) if price.avg == 205.27 && now.abs_diff(*at) < 5));
        assert!(matches!(table.get(&("3002".into(), 99)), Some(Entry::NotSold { .. })), "a 404 is remembered");
        assert!(link.price_revision() >= 2);

        // A week and a day on, it is old; it is still there to be shown.
        let at = table.get(&("3001".into(), 5)).map(Entry::at).unwrap();
        assert!(!cost::is_stale(at, now) && cost::is_stale(at, now + 8 * 24 * 3600));
        // A new session reads both from the file.
        let mut again = BrickLink::new(&base, Some(dir.clone()));
        assert_eq!(again.price_table("KRW").len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_lockout_stops_the_batch_leaves_the_proxy_alone_and_drops_what_was_waiting() {
        let (base, server) = proxy(vec![("503 Service Unavailable", r#"{"meta":{"code":503,"message":"BrickLink quota lockout (429)"}}"#.to_owned())]);
        let mut link = BrickLink::pinned(&base, None);
        let keys: Vec<cost::Key> = (1..=5).map(|c| ("3001".to_owned(), c)).collect();
        assert_eq!(link.fetch_prices(&keys, "KRW"), Ok(5));
        for _ in 0..300 {
            std::thread::sleep(Duration::from_millis(10));
            link.poll();
            if !link.is_waiting() {
                break;
            }
        }
        assert_eq!(server.join().unwrap().len(), 1, "one request, then no more");
        let progress = link.progress();
        assert_eq!(progress.stopped, Some(Stopped::Unreachable));
        assert!(!progress.running());
        assert!(link.quiet_left().is_some());
        assert!(matches!(link.fetch_prices(&keys, "KRW"), Err(Refused::Quiet(_))), "not asked again for a while");
        assert_eq!(link.price_table("KRW").len(), 0, "a lockout is not a price");
        // The quiet period is shared: the colour picker is told the same.
        assert_eq!(link.want_colours("3001"), Known::Unreachable);
    }

    #[test]
    fn cancelling_drops_what_has_not_gone_out() {
        let (base, server) = proxy(vec![ok(PRICE)]);
        let mut link = BrickLink::pinned(&base, None);
        let keys: Vec<cost::Key> = (1..=4).map(|c| ("3001".to_owned(), c)).collect();
        assert_eq!(link.fetch_prices(&keys, "KRW"), Ok(4));
        link.cancel_prices();
        assert_eq!(link.progress().stopped, Some(Stopped::Cancelled));
        for _ in 0..300 {
            std::thread::sleep(Duration::from_millis(10));
            link.poll();
            if !link.is_waiting() {
                break;
            }
        }
        assert_eq!(server.join().unwrap().len(), 1, "only the one the proxy already had");
        assert_eq!(link.price_table("KRW").len(), 1);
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
    /// Keep the BrickLink answers coming in, colours and prices; ask the
    /// windows to look again while one is out.
    pub(super) fn poll_bricklink(&mut self, ctx: &egui::Context) {
        self.bricklink.set_base(&self.settings.parts.bricklink_server);
        let arrived = self.bricklink.poll();
        if arrived || self.bricklink.is_waiting() {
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
            match self.bricklink.want_colours(&number) {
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
