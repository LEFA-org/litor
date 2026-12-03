//! Cost optimisation on real parts, with prices handed in: the engine is a
//! function of the model and a price table and asks nothing of any shop.
//! Skips itself without an LDraw library.

use litor_build::Workspace;
use litor_build::assistant::plan::Scope;
use litor_build::assistant::proposal::{Look, Topic};
use litor_build::assistant::savings::{self, Options};
use litor_build::cost::{Entry, Key, Price, PriceTable, key_for};
use litor_model::{Orientation, PartInstanceId, Pos};
use litor_parts::Catalog;

fn library() -> Option<&'static Catalog> {
    let catalog = Catalog::shared();
    if !catalog.has_ldraw() {
        eprintln!("(no LDraw library: the procedural parts)");
    }
    if catalog.find("3001").is_none() {
        litor_parts::skip::no_library();
        return None;
    }
    Some(catalog)
}

fn put(ws: &mut Workspace, catalog: &Catalog, d: &str, colour: u16, pos: Pos) -> PartInstanceId {
    let part = catalog.find_redirecting(d).unwrap_or_else(|| panic!("{d} in the library"));
    let step = ws.model().first_step();
    ws.add_part(catalog, part, colour, pos, Orientation::IDENTITY, step).unwrap_or_else(|e| panic!("{d} at {pos:?}: {e}"))
}

/// Three red bricks and a plate of another kind, spread out so nothing touches.
fn model(catalog: &Catalog) -> Workspace {
    let mut ws = Workspace::new();
    for i in 0..3 {
        put(&mut ws, catalog, "3001", 4, Pos::new(i * 200, 0, 0));
    }
    put(&mut ws, catalog, "3020", 4, Pos::new(0, 0, 400));
    ws
}

fn red_brick_key(catalog: &Catalog) -> Key {
    key_for(catalog, catalog.find("3001").unwrap(), 4).expect("3001 in red has BrickLink numbers")
}

fn priced(avg: f64, at: u64) -> Entry {
    Entry::Priced { price: Price { avg, qty_avg: avg, min: avg, max: avg, lots: 1, qty: 1 }, at }
}

#[test]
fn it_asks_for_the_prices_it_needs_and_proposes_nothing_it_cannot_price() {
    let Some(catalog) = library() else { return };
    let ws = model(catalog);
    let mut table = PriceTable::new("KRW");
    table.set(&red_brick_key(catalog).0, red_brick_key(catalog).1, priced(200.0, 1_000));

    let found = savings::find(&ws, catalog, &Scope::Whole, &table, &Options::default(), None);
    assert_eq!(found.priced_lines, 1, "one line has a price: the red bricks");
    assert_eq!(found.lines, 2);
    assert!(found.proposals.is_empty(), "no stand-in has a price, so none is proposed: {:?}", found.proposals.iter().map(|p| &p.title).collect::<Vec<_>>());
    assert!(!found.wanted.is_empty(), "the stand-ins it would like priced are listed");
    assert!(found.wanted.len() <= 3, "at most three stand-ins a line: {:?}", found.wanted);
    for (part, colour) in &found.wanted {
        assert_eq!(*colour, red_brick_key(catalog).1, "priced in the colour of the line, {part}");
    }
    eprintln!("wanted: {:?}", found.wanted);
}

#[test]
fn cheaper_stand_ins_become_proposals_with_the_saving_and_the_rest_are_left_alone() {
    let Some(catalog) = library() else { return };
    let ws = model(catalog);
    let mut table = PriceTable::new("KRW");
    let (part, colour) = red_brick_key(catalog);
    table.set(&part, colour, priced(200.0, 1_000));
    let first = savings::find(&ws, catalog, &Scope::Whole, &table, &Options::default(), None);
    assert!(!first.wanted.is_empty(), "{:?}", first.wanted);

    // The first stand-in is half the price, the second dearer, the rest not sold.
    let cheap = first.wanted[0].clone();
    table.set(&cheap.0, cheap.1, priced(100.0, 2_000));
    if let Some(dear) = first.wanted.get(1) {
        table.set(&dear.0, dear.1, priced(500.0, 2_000));
    }
    for gone in first.wanted.iter().skip(2) {
        table.set(&gone.0, gone.1, Entry::NotSold { at: 2_000 });
    }
    let found = savings::find(&ws, catalog, &Scope::Whole, &table, &Options::default(), None);
    assert_eq!(found.proposals.len(), 1, "{:?}", found.proposals.iter().map(|p| &p.title).collect::<Vec<_>>());
    let p = &found.proposals[0];
    let Some(Topic::Cheaper(saving)) = &p.topic else { panic!("a cheaper topic: {:?}", p.topic) };
    assert_eq!((saving.before, saving.after), (200.0, 100.0));
    assert_eq!(saving.parts, 3);
    assert_eq!(saving.currency, "KRW");
    assert_eq!(saving.kept, saving.of, "every connector is kept");
    assert!((saving.percent() - 50.0).abs() < 1e-9);
    assert_eq!(saving.total(3), 300.0);
    assert_eq!(p.changes.len(), 3, "one swap per brick of the line");
    assert_eq!(found.saving, 300.0, "what applying it saves, of those that can be applied");
    assert!(!matches!(saving.look, Look::Colour));
    assert_eq!(saving.priced_at, 2_000, "the later of the two dates");
    eprintln!("{} — {}", p.title, p.reason);

    // It is an ordinary proposal: verified, applied as one edit, undone as one.
    let mut ws = ws;
    let v = p.validate(&ws, catalog);
    assert_eq!(v.applicable(), 3);
    let snapshot = |ws: &Workspace| {
        let mut all: Vec<_> = ws.model().iter().map(|i| (i.id, i.part)).collect();
        all.sort();
        all
    };
    let before = snapshot(&ws);
    p.apply(&mut ws, catalog, &[true, true, true]).expect("applies");
    let after = snapshot(&ws);
    assert_ne!(before, after);
    assert!(ws.undo(catalog), "one undo");
    let back = snapshot(&ws);
    assert_eq!(back, before);
}

#[test]
fn a_dearer_stand_in_is_never_proposed_and_a_scope_is_respected() {
    let Some(catalog) = library() else { return };
    let ws = model(catalog);
    let mut table = PriceTable::new("USD");
    let (part, colour) = red_brick_key(catalog);
    table.set(&part, colour, priced(0.2, 1_000));
    let first = savings::find(&ws, catalog, &Scope::Whole, &table, &Options::default(), None);
    for w in &first.wanted {
        table.set(&w.0, w.1, priced(0.9, 2_000));
    }
    let found = savings::find(&ws, catalog, &Scope::Whole, &table, &Options::default(), None);
    assert!(found.proposals.is_empty(), "everything costs more");
    assert_eq!(found.saving, 0.0);

    // Nothing selected in the brick line: nothing priced in scope.
    let plate = ws.model().iter().find(|i| i.part == catalog.find("3020").unwrap()).unwrap().id;
    let only_plate = savings::find(&ws, catalog, &Scope::Selection(vec![plate]), &table, &Options::default(), None);
    assert_eq!(only_plate.priced_lines, 0);
    assert!(only_plate.wanted.is_empty());
}

#[test]
fn a_commoner_colour_is_its_own_proposal_that_changes_the_look_and_is_only_looked_at_when_asked() {
    let Some(catalog) = library() else { return };
    let ws = model(catalog);
    let mut table = PriceTable::new("KRW");
    let (part, red) = red_brick_key(catalog);
    table.set(&part, red, priced(200.0, 1_000));
    let off = savings::find(&ws, catalog, &Scope::Whole, &table, &Options::default(), None);
    assert!(off.wanted.iter().all(|k| k.1 == red), "colours are not asked about unless asked: {:?}", off.wanted);

    let opts = Options { colours: true, ..Options::default() };
    let asked = savings::find(&ws, catalog, &Scope::Whole, &table, &opts, None);
    let others: Vec<&Key> = asked.wanted.iter().filter(|k| k.1 != red).collect();
    assert!(!others.is_empty() && others.len() <= 2, "at most two colours a line: {others:?}");
    // The first colour asked about is cheaper.
    table.set(&others[0].0, others[0].1, priced(120.0, 3_000));
    let found = savings::find(&ws, catalog, &Scope::Whole, &table, &opts, None);
    let colour = found.proposals.iter().find(|p| matches!(&p.topic, Some(Topic::Cheaper(s)) if s.look == Look::Colour)).expect("a colour proposal");
    let Some(Topic::Cheaper(s)) = &colour.topic else { unreachable!() };
    assert_eq!((s.colour_from, s.before, s.after), (4, 200.0, 120.0));
    assert!(s.changes_look());
    assert_eq!(found.saving, 0.0, "a colour swap is not counted in what the part swaps save");
}
