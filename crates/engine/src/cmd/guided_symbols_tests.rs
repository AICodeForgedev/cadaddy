//! Q6484: the set's symbol table on every plan — synthetic sets in paper inches (one drawing unit
//! is a paper inch), sheets 36" × 24" side by side.

use serde_json::json;

use super::super::readers::ReadDevice;
use super::super::symtable::{self, Stroke};
use super::*;

/// A set being drawn: the session and its job, and the next sheet's place.
struct Set {
    s: crate::Session,
    job: GuidedJob,
    next_x: f64,
}

const SHEET_W: f64 = 36.0;
const SHEET_H: f64 = 24.0;
const TEXT_H: f64 = 0.094;

impl Set {
    fn new() -> Set {
        Set { s: crate::Session::new(), job: GuidedJob::new("/nonexistent/prints", JobGoal::Takeoff), next_x: 0.0 }
    }

    fn line(&mut self, a: [f64; 2], b: [f64; 2]) {
        self.s.execute("line", &json!({"points": [a, b]})).unwrap();
    }

    fn text(&mut self, at: [f64; 2], v: &str) {
        self.s.execute("text", &json!({"at": at, "text": v, "height": TEXT_H})).unwrap();
    }

    /// A drawing's strokes (about its middle) turned `k` quarters, its middle at `o`.
    fn draw(&mut self, strokes: &[Stroke], o: [f64; 2], k: u8) {
        for st in strokes {
            match st.turned(k) {
                Stroke::Seg([a, b, c, d]) => self.line([o[0] + a, o[1] + b], [o[0] + c, o[1] + d]),
                Stroke::Round([x, y, r]) => {
                    self.s.execute("circle", &json!({"center": [o[0] + x, o[1] + y], "radius": r})).unwrap();
                }
            }
        }
    }

    /// One sheet: drawn by `f` at its offset (x0), its region, span and classification; with a
    /// paper scale (one unit an inch) when `scaled`.
    fn sheet(&mut self, number: &str, kind: &str, scaled: bool, f: impl FnOnce(&mut Set, f64)) {
        let x0 = self.next_x;
        self.next_x += SHEET_W + 4.0;
        let lo = self.s.doc().unwrap().handseed;
        f(self, x0);
        let hi = self.s.doc().unwrap().handseed;
        self.job.sheet_regions.push(SheetRegion {
            number: number.into(),
            level: "1".into(),
            discipline: "E".into(),
            kind: kind.into(),
            rect: [x0, 0.0, x0 + SHEET_W, SHEET_H],
            area: None,
            title_block: None,
            not_built: String::new(),
            levels: Vec::new(),
            view: None,
        });
        self.job.sheet_spans.push(SheetSpan { sheet: number.into(), lo, hi });
        let mut list = self.job.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array).cloned().unwrap_or_default();
        list.push(json!({"number": number, "type": kind, "discipline": "E"}));
        self.job.sheets = Some(json!({"sheets": list}));
        if scaled {
            self.job.sheet_scales.push(SheetScale {
                sheet: number.into(),
                kind: kind.into(),
                scale: 1.0,
                source: "option".into(),
                plan_scale: None,
                paper: Some([SHEET_W, SHEET_H]),
            });
        }
    }

    /// The last sheet made is of `discipline`, and printed as views `views` (a region each).
    fn retag(&mut self, discipline: &str, views: &[[f64; 4]]) {
        let Some(last) = self.job.sheet_regions.pop() else { return };
        let number = last.number.clone();
        if let Some(list) = self.job.sheets.as_mut().and_then(|v| v.get_mut("sheets")).and_then(Value::as_array_mut)
            && let Some(e) = list.iter_mut().find(|e| e["number"] == number.as_str())
        {
            e["discipline"] = json!(discipline);
        }
        if views.is_empty() {
            self.job.sheet_regions.push(SheetRegion { discipline: discipline.into(), ..last });
            return;
        }
        for v in views {
            self.job.sheet_regions.push(SheetRegion {
                discipline: discipline.into(),
                view: Some(SheetView { title: "PLAN".into(), rect: *v }),
                ..last.clone()
            });
        }
    }

    /// A SYMBOL | DESCRIPTION legend at `x0`: each row's words and drawing.
    fn legend(&mut self, x0: f64, rows: &[(&str, Vec<Stroke>)]) {
        self.text([x0 + 1.0, 20.0], "SYMBOL");
        self.text([x0 + 1.6, 20.0], "DESCRIPTION");
        for (i, (words, strokes)) in rows.iter().enumerate() {
            let y = 19.7 - 0.3 * i as f64;
            self.text([x0 + 1.6, y], words);
            self.draw(strokes, [x0 + 1.2, y + 0.04], 0);
        }
    }

    /// A room's walls (both faces, 0.06 apart) from `a` to `b`: the inner face's corners.
    fn room(&mut self, a: [f64; 2], b: [f64; 2]) -> ([f64; 2], [f64; 2]) {
        for off in [0.0, 0.06] {
            let (p, q) = ([a[0] + off, a[1] + off], [b[0] - off, b[1] - off]);
            self.line(p, [q[0], p[1]]);
            self.line([q[0], p[1]], q);
            self.line(q, [p[0], q[1]]);
            self.line([p[0], q[1]], p);
        }
        ([a[0] + 0.06, a[1] + 0.06], [b[0] - 0.06, b[1] - 0.06])
    }

    /// The plan search as the build runs it, with `lib` the shared library.
    fn search(&mut self, lib: &[(symtable::LibSymbol, bool)], promote_to: Option<&std::path::Path>) -> PlanSymbols {
        let pages = legend_pages(self.s.doc().unwrap(), &self.job);
        plan_symbols(&mut self.s, &mut self.job, &pages, &TypicalMarks::default(), lib, promote_to).unwrap()
    }
}

fn shipped() -> Vec<(symtable::LibSymbol, bool)> {
    symtable::library(Some(std::path::Path::new("/nonexistent/symbols")))
}

fn lib_strokes(name: &str) -> Vec<Stroke> {
    shipped().into_iter().find(|(s, _)| s.name == name).map(|(s, _)| s.strokes).unwrap_or_default()
}

fn seg(a: f64, b: f64, c: f64, d: f64) -> Stroke {
    Stroke::Seg([a, b, c, d])
}

/// A special purpose receptacle: a circle with a cross in it.
fn special() -> Vec<Stroke> {
    vec![Stroke::Round([0.0, 0.0, 0.06]), seg(-0.042, -0.042, 0.042, 0.042), seg(-0.042, 0.042, 0.042, -0.042)]
}

/// A data outlet: a plain triangle (point up).
fn triangle() -> Vec<Stroke> {
    vec![seg(-0.06, -0.052, 0.06, -0.052), seg(0.06, -0.052, 0.0, 0.052), seg(0.0, 0.052, -0.06, -0.052)]
}

/// A junction box drawn as a hexagon.
fn hexagon() -> Vec<Stroke> {
    let r = 0.07;
    let p = |i: usize| {
        let a = std::f64::consts::FRAC_PI_3 * i as f64;
        (r * a.cos(), r * a.sin())
    };
    (0..6)
        .map(|i| {
            let (a, b) = (p(i), p(i + 1));
            seg(a.0, a.1, b.0, b.1)
        })
        .collect()
}

/// A TV outlet: a square with its diagonal.
fn tv() -> Vec<Stroke> {
    let h = 0.06;
    vec![seg(-h, -h, h, -h), seg(h, -h, h, h), seg(h, h, -h, h), seg(-h, h, -h, -h), seg(-h, -h, h, h)]
}

/// A card reader: a square with a circle in it.
fn card_reader() -> Vec<Stroke> {
    let h = 0.07;
    vec![seg(-h, -h, h, -h), seg(h, -h, h, h), seg(h, h, -h, h), seg(-h, h, -h, -h), Stroke::Round([0.0, 0.0, 0.035])]
}

/// Lettering drawn as strokes (a `1` and an `E` beside a symbol), as an outline-font PDF does.
fn stroked_letters(set: &mut Set, at: [f64; 2]) {
    let [x, y] = at;
    set.line([x, y], [x, y + 0.09]);
    set.line([x + 0.04, y], [x + 0.04, y + 0.09]);
    set.line([x + 0.04, y + 0.09], [x + 0.1, y + 0.09]);
    set.line([x + 0.04, y + 0.045], [x + 0.09, y + 0.045]);
    set.line([x + 0.04, y], [x + 0.1, y]);
}

/// Test A: a legend of four loose-linework symbols; a floor plan (no typical room's view) with 3,
/// 2, 1 and 0 of them, turned and touching its walls, its lettering strokes, and linework that
/// looks like symbols (door swings, column bubbles, a north arrow, section marks). Exactly six
/// devices of their rows' kinds, each with its kind's form; the row no plan draws is reported;
/// the look-alikes give none.
#[test]
fn a_legends_loose_symbols_are_found_on_an_ordinary_floor_plan() {
    let mut set = Set::new();
    set.sheet("E-001", "legend", false, |set, x0| {
        set.legend(
            x0,
            &[("SPECIAL PURPOSE RECEPTACLE", special()), ("DATA OUTLET", triangle()), ("JUNCTION BOX", hexagon()), ("TELEVISION OUTLET", tv())],
        );
    });
    set.sheet("E-101", "plan", false, |set, x0| {
        let (lo, hi) = set.room([x0 + 2.0, 2.0], [x0 + 30.0, 20.0]);
        // Three special purpose receptacles on the left, top and right walls (turned).
        set.draw(&special(), [lo[0] + 0.06, 6.0], 0);
        set.draw(&special(), [x0 + 10.0, hi[1] - 0.06], 1);
        set.draw(&special(), [hi[0] - 0.06, 12.0], 2);
        // Two data outlets on the bottom and left walls.
        set.draw(&triangle(), [x0 + 14.0, lo[1] + 0.052], 0);
        set.draw(&triangle(), [lo[0] + 0.052, 15.0], 3);
        // A junction box in the room.
        set.draw(&hexagon(), [x0 + 16.0, 11.0], 1);
        // Lettering as strokes by each.
        for at in [[lo[0] + 0.2, 6.1], [x0 + 10.2, hi[1] - 0.25], [hi[0] - 0.4, 12.1], [x0 + 14.2, lo[1] + 0.1], [x0 + 16.2, 11.1]] {
            stroked_letters(set, at);
        }
        // Look-alikes: a door swing and its leaf, column grid bubbles on their lines, a north
        // arrow (a data outlet's triangle in a circle), section marks (a cut line, a bubble and
        // a data outlet's triangle as its pointer).
        set.s.execute("arc", &json!({"center": [x0 + 20.0, lo[1]], "radius": 0.375, "start": 0.0, "end": 90.0})).unwrap();
        set.line([x0 + 20.0, lo[1]], [x0 + 20.0, lo[1] + 0.375]);
        for gx in [x0 + 5.0, x0 + 25.0] {
            set.line([gx, 21.0], [gx, 1.0]);
            set.s.execute("circle", &json!({"center": [gx, 21.2], "radius": 0.07})).unwrap();
            set.s.execute("circle", &json!({"center": [gx, 21.2], "radius": 0.06})).unwrap();
        }
        set.s.execute("circle", &json!({"center": [x0 + 33.0, 3.0], "radius": 0.08})).unwrap();
        set.draw(&triangle(), [x0 + 33.0, 3.0], 0);
        for (cx, cy) in [(x0 + 8.0, 9.0), (x0 + 24.0, 9.0)] {
            set.line([cx - 1.0, cy], [cx + 1.0, cy]);
            set.s.execute("circle", &json!({"center": [cx - 1.08, cy], "radius": 0.08})).unwrap();
            set.draw(&triangle(), [cx - 1.08, cy + 0.13], 0);
        }
    });
    // Before (Q6484): the legend's drawings were looked for in typical rooms' views only, so an
    // ordinary floor plan gave none of them.
    let pages = legend_pages(set.s.doc().unwrap(), &set.job);
    assert!(typical_view_marks(set.s.doc().unwrap(), &set.job, &pages).added.is_empty());
    let found = set.search(&shipped(), None);
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for dv in &found.added {
        *kinds.entry(dv.kind.to_string()).or_default() += 1;
    }
    assert_eq!(
        kinds,
        BTreeMap::from([("receptacle".to_string(), 3), ("data_outlet".to_string(), 2), ("junction_box".to_string(), 1)]),
        "{:#?}",
        found.added
    );
    assert!(
        found.added.iter().all(|dv| dv.sheet == "E-101" && dv.level == "1" && dv.kind_source.starts_with("E-001 legend: ")),
        "{:#?}",
        found.added
    );
    assert!(found.added.iter().all(|dv| dv.symbol.as_ref().is_some_and(|y| y.status == "documented" && !y.as_drawn.is_empty())));
    // The look-alikes: triangles with no second cue were left out.
    assert!(found.uncued >= 3, "{}", found.uncued);
    // The row no plan draws.
    assert_eq!(found.zero_rows, ["E-001 legend: TELEVISION OUTLET"]);
    assert_eq!(found.report.by_row.get("legend:e-001:special-purpose-receptacle").and_then(|m| m.get("E-101")), Some(&3));
    // Each device's kind has its form (the fields it must carry).
    let ts = super::super::forms::templates();
    for k in kinds.keys() {
        assert!(super::super::forms::template_for(&ts, k).is_some(), "no form for {k}");
    }
    // The objects drawing them are objects of their kinds in the print inventory.
    assert!(found.added.iter().all(|dv| job_fate_is_object(&set.job, &dv.handle, dv.kind.as_str())), "{:?}", set.job.mark_fates);
    // Searched again with what it found: no more.
    set.job.devices.extend(found.added.iter().cloned());
    let again = set.search(&shipped(), None);
    assert!(again.added.is_empty(), "{:#?}", again.added);
    assert_eq!(again.read_already, 6);
}

fn job_fate_is_object(job: &GuidedJob, handle: &str, kind: &str) -> bool {
    job.mark_fates.get(&handle.to_ascii_uppercase()).is_some_and(|f| f.object && f.kind == kind)
}

/// The shared library on a set with no legend: its receptacles by their drawing and its switches
/// by their `S` on a wall, each derived (no document of the set lists them); an `S` on no wall is
/// no switch.
fn library_plan(set: &mut Set) {
    let duplex = lib_strokes("duplex receptacle");
    set.sheet("E-101", "plan", true, |set, x0| {
        let (lo, hi) = set.room([x0 + 2.0, 2.0], [x0 + 30.0, 20.0]);
        set.draw(&duplex, [lo[0] + 0.09, 6.0], 1);
        set.draw(&duplex, [x0 + 10.0, hi[1] - 0.09], 0);
        set.draw(&duplex, [hi[0] - 0.09, 12.0], 3);
        set.text([lo[0] + 0.03, 9.0], "S");
        set.text([x0 + 12.0, hi[1] - 0.15], "S3");
        set.text([x0 + 15.0, 11.0], "S");
    });
}

#[test]
fn a_set_with_no_legend_gets_its_receptacles_and_switches_from_the_shared_library() {
    let mut set = Set::new();
    library_plan(&mut set);
    let found = set.search(&shipped(), None);
    let mut got: Vec<String> = found.added.iter().map(|dv| format!("{} {}", dv.kind, dv.kind_source)).collect();
    got.sort();
    assert_eq!(
        got,
        [
            "3way_switch symbol library: three way switch",
            "receptacle symbol library: duplex receptacle",
            "receptacle symbol library: duplex receptacle",
            "receptacle symbol library: duplex receptacle",
            "switch symbol library: single pole switch",
        ],
        "{:#?}",
        found.added
    );
    assert!(found.added.iter().all(|dv| dv.derived.starts_with("derived: ") && dv.symbol.as_ref().is_some_and(|y| y.status == "derived")));
    assert_eq!(found.uncued, 1);
    // The table is in the drawing: the library's entries, derived.
    let t = symtable::stored(set.s.doc().unwrap());
    assert!(t.get("library:duplex-receptacle").is_some_and(|e| e.status() == "derived" && !e.off));
}

/// Q6684: a device found by its drawing alone carries its kind's name as its `tag`
/// (`RECEPTACLE`), printed nowhere: Validate expects no tag of it, never its kind's name. A mark
/// the plan prints by a symbol stays the tag it expects.
#[test]
fn a_device_found_by_its_drawing_alone_has_no_expected_tag() {
    let mut set = Set::new();
    library_plan(&mut set);
    let found = set.search(&shipped(), None);
    let receptacles: Vec<&ReadDevice> = found.added.iter().filter(|dv| dv.kind == "receptacle".into()).collect();
    assert_eq!(receptacles.len(), 3, "{:#?}", found.added);
    assert!(receptacles.iter().all(|dv| dv.tag.eq_ignore_ascii_case("receptacle") && dv.printed_mark().is_none()), "{receptacles:#?}");
    set.job.devices = found.added.clone();
    let printed = ReadDevice { tag: "J".into(), at: [10.0, 10.0], sheet: "E-101".into(), level: "1".into(), ..ReadDevice::default() };
    assert_eq!(printed.printed_mark(), Some("J"));
    set.job.devices.push(printed);
    save_job(&mut set.s, &set.job).unwrap();
    let sp = cadaddy_walk3d::BuildingSpec::default();
    let (_, frame) = super::super::validate::model_of(set.s.doc().unwrap(), &sp);
    for prints in [super::super::validate::placed_prints_from_job(&set.s, &frame), super::super::validate::prints_from_job(&set.s, &frame)] {
        let prints = prints.unwrap();
        let kind_names: Vec<_> = prints
            .symbols
            .iter()
            .filter(|y| y.tag.as_deref().is_some_and(|t| ["RECEPTACLE", "SWITCH", "3WAY_SWITCH"].iter().any(|k| t.eq_ignore_ascii_case(k))))
            .collect();
        assert!(kind_names.is_empty(), "a kind's name is no tag: {kind_names:#?}");
        assert!(prints.symbols.iter().any(|y| y.tag.as_deref() == Some("J")), "{:#?}", prints.symbols);
    }
}

/// A switch the devices stage read by its `S` sits at its symbol, a tag's reach off the lettering
/// the library finds: that copy is the switch read already, not a new one. Each read switch
/// answers one copy (the second `S` of a two-gang beside it is a switch of its own).
#[test]
fn a_library_copy_by_a_switch_read_by_its_mark_is_read_already() {
    let mut set = Set::new();
    let duplex = lib_strokes("duplex receptacle");
    set.sheet("E-101", "plan", true, |set, x0| {
        let (lo, hi) = set.room([x0 + 2.0, 2.0], [x0 + 30.0, 20.0]);
        set.draw(&duplex, [lo[0] + 0.09, 6.0], 1);
        set.draw(&duplex, [x0 + 10.0, hi[1] - 0.09], 0);
        set.draw(&duplex, [hi[0] - 0.09, 12.0], 3);
        set.text([lo[0] + 0.03, 9.0], "S");
        set.text([lo[0] + 0.03, 9.7], "S");
        set.text([x0 + 12.0, hi[1] - 0.15], "S3");
    });
    let (x0, y) = (2.06 + 0.03, 9.0);
    let read = |tag: &str, at: [f64; 2]| super::super::readers::ReadDevice {
        tag: tag.into(),
        at,
        sheet: "E-101".into(),
        level: "1".into(),
        ..super::super::readers::ReadDevice::default()
    };
    // The switch read by its mark, between the two `S`; the three-way switch by its `S3`.
    set.job.devices = vec![read("S", [x0, y + 0.35]), read("S3", [12.0, SHEET_H - 4.0 - 0.06 - 0.15 - 0.3])];
    let found = set.search(&shipped(), None);
    let mut got: Vec<String> = found.added.iter().map(|dv| dv.kind.to_string()).collect();
    got.sort();
    assert_eq!(got, ["receptacle", "receptacle", "receptacle", "switch"], "{:#?}", found.added);
    assert_eq!(found.read_already, 2);
    // The new switch is the second `S`, not the one read.
    let sw = found.added.iter().find(|dv| dv.kind == "switch".into()).map(|dv| dv.at).unwrap_or_default();
    assert!(sw[1] > y + 0.5, "{sw:?}");
}

/// Turning a symbol off for one set removes its devices there (logged, revertible) and leaves
/// another set as it was.
#[test]
fn turning_a_symbol_off_on_one_set_leaves_another_set_unchanged() {
    let mut one = Set::new();
    library_plan(&mut one);
    assert_eq!(one.search(&shipped(), None).added.iter().filter(|dv| dv.kind == "receptacle".into()).count(), 3);
    let r = one
        .s
        .execute("bim.symbol.set", &json!({"action": "off", "id": "library:duplex-receptacle", "reason": "the bars are a wall's hatch here"}))
        .unwrap();
    let change = r["change"].as_u64().unwrap();
    let off = one.search(&shipped(), None);
    assert_eq!(off.added.iter().filter(|dv| dv.kind == "receptacle".into()).count(), 0, "{:#?}", off.added);
    assert_eq!(off.added.iter().filter(|dv| dv.kind.as_str().contains("switch")).count(), 2);
    let log = one.s.execute("bim.symbol.log", &json!({"id": "library:duplex-receptacle"})).unwrap();
    assert!(log["changes"].as_array().is_some_and(|c| c.iter().any(|x| x["action"] == "off" && x["who"] == "user")), "{log}");
    let mut two = Set::new();
    library_plan(&mut two);
    assert_eq!(two.search(&shipped(), None).added.iter().filter(|dv| dv.kind == "receptacle".into()).count(), 3);
    // Reverted: back.
    one.s.execute("bim.symbol.revert", &json!({"change": change})).unwrap();
    assert_eq!(one.search(&shipped(), None).added.iter().filter(|dv| dv.kind == "receptacle".into()).count(), 3);
}

/// A set's legend that draws a receptacle its own odd way, gives the library's duplex drawing
/// another meaning, and lists a kind the library doesn't draw: each found by the set's drawing;
/// the receptacles shown with the library's duplex (the print's drawing kept beside it), the
/// card reader with its own.
#[test]
fn a_sets_own_drawings_win_and_universal_kinds_are_shown_with_the_librarys_symbol() {
    let duplex = lib_strokes("duplex receptacle");
    let odd: Vec<Stroke> =
        vec![Stroke::Round([0.0, 0.0, 0.06]), seg(-0.09, 0.03, 0.09, 0.03), seg(-0.09, 0.0, 0.09, 0.0), seg(-0.09, -0.03, 0.09, -0.03)];
    let mut set = Set::new();
    set.sheet("E-001", "legend", true, |set, x0| {
        set.legend(x0, &[("DUPLEX RECEPTACLE", odd.clone()), ("TELEVISION OUTLET", duplex.clone()), ("CARD READER", card_reader())]);
    });
    set.sheet("E-101", "plan", true, |set, x0| {
        let (lo, hi) = set.room([x0 + 2.0, 2.0], [x0 + 30.0, 20.0]);
        set.draw(&odd, [lo[0] + 0.09, 6.0], 1);
        set.draw(&odd, [hi[0] - 0.09, 8.0], 1);
        set.draw(&duplex, [x0 + 10.0, hi[1] - 0.09], 0);
        set.draw(&card_reader(), [x0 + 14.0, 10.0], 0);
    });
    let found = set.search(&shipped(), None);
    let mut got: Vec<String> = found
        .added
        .iter()
        .map(|dv| {
            let y = dv.symbol.clone().unwrap_or_default();
            format!("{} | {} | {}", dv.kind, y.drawn_as, y.shown_as)
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        [
            "low_voltage_device | CARD READER | ",
            "receptacle | DUPLEX RECEPTACLE | duplex receptacle",
            "receptacle | DUPLEX RECEPTACLE | duplex receptacle",
            "tv_outlet | TELEVISION OUTLET | ",
        ],
        "{:#?}",
        found.added
    );
    let odd_sig = symtable::signature(&odd);
    assert!(found.added.iter().filter(|dv| dv.kind == "receptacle".into()).all(|dv| dv.symbol.as_ref().is_some_and(|y| y.as_drawn == odd_sig)));
    let t = symtable::stored(set.s.doc().unwrap());
    assert!(
        t.get("library:duplex-receptacle").is_some_and(|e| e.off && e.off_reason.contains("another meaning")),
        "{:?}",
        t.get("library:duplex-receptacle")
    );
    // Built into the model, each receptacle says both.
    let mut s2 = crate::Session::new();
    let sp = cadaddy_walk3d::BuildingSpec { units_per_foot: 12.0, ..Default::default() };
    s2.doc_mut().unwrap().building_spec = Some(sp.to_json()).into();
    let recs: Vec<super::super::readers::ReadDevice> = found.added.iter().filter(|dv| dv.kind == "receptacle".into()).cloned().collect();
    super::super::readers::place_devices(&mut s2, &recs, "test").unwrap();
    let sp = cadaddy_walk3d::BuildingSpec::from_json(s2.doc().unwrap().building_spec.as_deref().unwrap()).unwrap();
    let tags: Vec<&cadaddy_walk3d::tags::ElementTag> = sp.tags.iter().filter(|t| t.id.starts_with("device:")).collect();
    assert_eq!(tags.len(), 2);
    for t in tags {
        assert_eq!(t.fields.get("symbol_shown_as").map(|f| f.value.as_str()), Some("duplex receptacle"));
        assert_eq!(t.fields.get("symbol_as_drawn").map(|f| f.value.as_str()), Some(odd_sig.as_str()));
        assert!(
            t.fields.get("symbol_note").is_some_and(|f| f.value == "drawn on the print as DUPLEX RECEPTACLE, shown as duplex receptacle"),
            "{:?}",
            t.fields
        );
    }
}

/// Test B: a symbol no legend row or library symbol is, drawn four times: one question; its
/// answer classifies all four, and its drawing goes into the shared library; a second set with
/// no legend row for it gets it from there as a derived proposal.
#[test]
fn an_unexplained_repeating_symbol_is_asked_once_and_its_answer_carries_to_the_next_set() {
    let dir = std::env::temp_dir().join(format!("cadaddy-q6484-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut set = Set::new();
    set.sheet("E-101", "plan", true, |set, x0| {
        set.room([x0 + 2.0, 2.0], [x0 + 30.0, 20.0]);
        for (i, k) in [0u8, 1, 2, 3].iter().enumerate() {
            set.draw(&card_reader(), [x0 + 6.0 + 4.0 * i as f64, 10.0], *k);
        }
    });
    let found = set.search(&shipped(), Some(&dir));
    assert!(found.added.is_empty(), "{:#?}", found.added);
    assert_eq!(found.asked, 1);
    let q = set.job.stages.iter().flat_map(|st| &st.questions).find(|q| q.question.starts_with(SYMBOL_QUESTION)).cloned();
    let Some(mut q) = q else { panic!("no symbol question: {:?}", set.job.stages) };
    assert!(q.question.contains("4 times") && q.question.contains("4 on E-101"), "{}", q.question);
    assert!(q.choices.iter().any(|c| c == NOT_A_DEVICE));
    // Asked once: the next build doesn't ask again.
    assert_eq!(set.search(&shipped(), Some(&dir)).asked, 0);
    // Answered: all four are card readers on this set, and the drawing is in the library.
    q.answer = Some(json!({"kind": "card_reader", "name": "card reader"}));
    q.answered_by = Some("agent".into());
    learn_from_answer(&mut set.job, &q);
    assert_eq!(answer_effect(&mut set.job, &q).unwrap().0, Some(StageName::BimBuild));
    let after = set.search(&shipped(), Some(&dir));
    assert_eq!(after.added.iter().filter(|dv| dv.kind == "card_reader".into()).count(), 4, "{:#?}", after.added);
    assert!(after.added.iter().all(|dv| dv.kind_source == format!("answer {}", q.id) && dv.derived.is_empty()));
    let lib = symtable::library(Some(&dir));
    assert!(lib.iter().any(|(s, learned)| *learned && s.kind == "card_reader" && s.sets == 1), "{lib:?}");
    // The next set, no legend row for it: a derived proposal from the library.
    let mut next = Set::new();
    next.sheet("E-201", "plan", true, |set, x0| {
        let (lo, _) = set.room([x0 + 2.0, 2.0], [x0 + 30.0, 20.0]);
        for (i, k) in [0u8, 3, 1].iter().enumerate() {
            set.draw(&card_reader(), [x0 + 6.0 + 4.0 * i as f64, lo[1] + 0.07], *k);
        }
    });
    let carried = next.search(&lib, None);
    assert_eq!(carried.added.iter().filter(|dv| dv.kind == "card_reader".into()).count(), 3, "{:#?}", carried.added);
    assert!(
        carried.added.iter().all(|dv| dv.kind_source == "symbol library: card reader" && dv.symbol.as_ref().is_some_and(|y| y.status == "derived"))
    );
    assert_eq!(carried.asked, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Test C (the part a unit test reaches): the typical rooms' views are their own reading's, so a
/// symbol drawn in a typical view is never found again by the plan search; the same symbol on the
/// floor plan beside the view is.
#[test]
fn a_typical_views_symbols_are_left_to_the_typical_reading() {
    let mut set = Set::new();
    set.sheet("E-001", "legend", true, |set, x0| set.legend(x0, &[("SPECIAL PURPOSE RECEPTACLE", special())]));
    let mut view = [0.0; 4];
    set.sheet("E-101", "plan", true, |set, x0| {
        let (lo, _) = set.room([x0 + 2.0, 2.0], [x0 + 30.0, 20.0]);
        set.draw(&special(), [lo[0] + 0.06, 6.0], 0);
        set.draw(&special(), [lo[0] + 0.06, 16.0], 0);
        view = [x0 + 1.0, 14.0, x0 + 8.0, 19.0];
    });
    let pages = legend_pages(set.s.doc().unwrap(), &set.job);
    let mut typical = TypicalMarks::default();
    typical.views.insert(sheet_key("E-101"), vec![view]);
    let found = plan_symbols(&mut set.s, &mut set.job, &pages, &typical, &shipped(), None).unwrap();
    assert_eq!(found.added.len(), 1, "{:#?}", found.added);
    assert!(found.added.iter().all(|dv| dv.at[1] < 10.0));
}

/// Hostile sizes: a plan of a great many tiny pieces, a template drawn at no size, a sheet of
/// no width: bounded, no panic.
#[test]
fn hostile_plans_and_tables_do_not_panic() {
    let mut set = Set::new();
    set.sheet("E-101", "plan", true, |set, x0| {
        for i in 0..3_000 {
            let x = x0 + 1.0 + (i % 60) as f64 * 0.3;
            let y = 1.0 + (i / 60) as f64 * 0.3;
            set.line([x, y], [x + 1e-6, y]);
            set.line([x, y], [x + 0.01, y + 0.01]);
        }
    });
    let mut t = symtable::stored(set.s.doc().unwrap());
    t.entries.push(symtable::Entry {
        id: "user:zero".into(),
        kind: "receptacle".into(),
        strokes: vec![Stroke::Round([0.0, 0.0, 0.0]), Stroke::Seg([f64::NAN, 0.0, 1.0, 1.0]), Stroke::Seg([0.0, 0.0, 1e300, 1e300])],
        text_h: f64::INFINITY,
        sheet_w: Some(0.0),
        origin: "user".into(),
        ..symtable::Entry::default()
    });
    symtable::keep(set.s.doc_mut().unwrap(), &t).unwrap();
    let found = set.search(&shipped(), None);
    assert!(found.added.len() <= 3_000);
    // A table entry that names no entry: refused, not a panic.
    assert!(set.s.execute("bim.symbol.set", &json!({"action": "off", "id": "nothing"})).is_err());
    assert!(set.s.execute("bim.symbol.set", &json!({"action": "fly"})).is_err());
    assert!(set.s.execute("bim.symbol.revert", &json!({"change": 999_999})).is_err());
}

/// The hotel's first run (Q6484): an electrical legend speaks for the electrical plans, not a
/// mechanical plan's look-alikes; a sheet printed as several views is searched whole; the
/// second line of a wrapped note (`FIXTURE TO SWITCH LEG "A")`) is no legend row of its own.
#[test]
fn only_the_legends_own_trade_plans_are_searched_whole_and_wrapped_notes_are_no_rows() {
    let mut set = Set::new();
    set.sheet("E-001", "legend", true, |set, x0| {
        set.legend(x0, &[("SPECIAL PURPOSE RECEPTACLE", special()), ("LOWER CASE LETTERING INDICATES SWITCHING (I.E. CONNECT LIGHT", Vec::new())]);
        // The note's second line, with a letter drawn as strokes in its symbol cell.
        let y = 19.7 - 0.3 - 1.4 * TEXT_H;
        set.text([x0 + 1.6, y], "FIXTURE TO SWITCH LEG \"A\")");
        set.draw(&hexagon(), [x0 + 1.2, y + 0.04], 0);
    });
    set.sheet("M-101", "plan", true, |set, x0| {
        let (lo, _) = set.room([x0 + 2.0, 2.0], [x0 + 30.0, 20.0]);
        set.draw(&special(), [lo[0] + 0.06, 6.0], 0);
        set.draw(&hexagon(), [x0 + 10.0, 10.0], 0);
    });
    set.retag("M", &[]);
    set.sheet("E-102", "plan", true, |set, x0| {
        let (lo, hi) = set.room([x0 + 2.0, 2.0], [x0 + 26.0, 20.0]);
        set.draw(&special(), [lo[0] + 0.06, 6.0], 0);
        set.draw(&special(), [hi[0] - 0.06, 6.0], 2);
        set.draw(&hexagon(), [x0 + 10.0, 10.0], 0);
        // A mounting detail beside the plan: its box, a wall and a receptacle in it, its title.
        let (dlo, _) = set.room([x0 + 28.0, 14.0], [x0 + 34.0, 20.0]);
        set.draw(&special(), [dlo[0] + 0.06, 17.0], 0);
        set.s.execute("text", &json!({"at": [x0 + 28.5, 13.4], "text": "RECEPTACLE MOUNTING DETAIL", "height": 0.18})).unwrap();
        set.s.execute("text", &json!({"at": [x0 + 28.5, 13.1], "text": "SCALE: NTS", "height": 0.1})).unwrap();
    });
    let x0 = set.next_x - SHEET_W - 4.0;
    set.retag("E", &[[x0, 0.0, x0 + 18.0, SHEET_H], [x0 + 18.0, 0.0, x0 + SHEET_W, SHEET_H]]);
    let found = set.search(&shipped(), None);
    let got: Vec<String> = found.added.iter().map(|dv| format!("{} {}", dv.sheet, dv.kind)).collect();
    assert_eq!(got, ["E-102 receptacle", "E-102 receptacle"], "{:#?}", found.added);
    // Each records where its print draws it.
    assert!(found.added.iter().all(|dv| dv.symbol.as_ref().is_some_and(|y| y.drawn_at == dv.at)));
    let t = symtable::stored(set.s.doc().unwrap());
    assert!(t.entries.iter().all(|e| !e.name.contains("SWITCH LEG")), "{:?}", t.entries.iter().map(|e| &e.name).collect::<Vec<_>>());
}

/// A small set's electrical legend on a combined MEP sheet speaks for its combined MEP plans.
#[test]
fn a_combined_mep_sheets_legend_and_plans_are_read() {
    let mut set = Set::new();
    set.sheet("MEP0.01", "legend", true, |set, x0| set.legend(x0, &[("SPECIAL PURPOSE RECEPTACLE", special())]));
    set.retag("MEP", &[]);
    set.sheet("MEP1.01", "plan", true, |set, x0| {
        let (lo, hi) = set.room([x0 + 2.0, 2.0], [x0 + 30.0, 20.0]);
        set.draw(&special(), [lo[0] + 0.06, 6.0], 0);
        set.draw(&special(), [hi[0] - 0.06, 9.0], 2);
    });
    set.retag("MEP", &[]);
    let found = set.search(&shipped(), None);
    let got: Vec<String> = found.added.iter().map(|dv| format!("{} {} {}", dv.sheet, dv.kind, dv.kind_source)).collect();
    assert_eq!(
        got,
        ["MEP1.01 receptacle MEP0.01 legend: SPECIAL PURPOSE RECEPTACLE", "MEP1.01 receptacle MEP0.01 legend: SPECIAL PURPOSE RECEPTACLE"],
        "{:#?}",
        found.added
    );
}

/// A wireless access point: a circle with a short stroke out of its top (made up for the test).
fn access_point() -> Vec<Stroke> {
    vec![Stroke::Round([0.0, 0.0, 0.05]), seg(0.0, 0.05, 0.0, 0.11), seg(-0.03, 0.11, 0.03, 0.11)]
}

/// fix-lv-plan-devices-not-read: a low-voltage set numbered in the landscape series (`QL-1 LOW
/// VOLTAGE LEGEND AND NOTES` with its legend, `QL-2 LOW VOLTAGE PLAN - LEVELS 1 & 2` printed as
/// two floor views). Filed as the low-voltage trade's by their titles (the classifier's rule), the
/// legend's drawings with no mark (a wireless access point, a card reader, a data outlet) are
/// found on each floor's view, two of each, each on its view's floor with its row the source. The
/// same when the legend sheet's title block was misread (a riser diagram's `1ST FLOOR` taken for
/// its title, so it stays a landscape sheet): its legend's own header names the low-voltage
/// devices. A power or fire alarm drawing on the plan (the electrical legend's receptacle, the
/// pull station its own table lists) is its background, no device of it. Before: a low-voltage legend taught the symbol table nothing (only electrical and MEP
/// sheets did), and numbered as landscape sheets neither sheet was read.
#[test]
fn a_low_voltage_sets_own_legend_finds_its_unmarked_symbols_on_each_floor_view() {
    let run = |classified: bool, notes: &str| {
        let discipline = |title: &str| if classified { cadaddy_mepfix::printset::title_trade_discipline("L", title) } else { "L".to_string() };
        let mut set = Set::new();
        // The set's electrical legend: its power drawing is on the low-voltage plan as background.
        set.sheet("QE-001", "legend", true, |set, x0| set.legend(x0, &[("SPECIAL PURPOSE RECEPTACLE", special())]));
        set.sheet("QL-1", "legend", true, |set, x0| {
            set.text([x0 + 1.0, 20.0], "SYMBOL");
            set.text([x0 + 1.6, 20.0], "DESCRIPTION - LOW VOLTAGE DEVICES");
            for (i, (words, strokes)) in [
                ("WIRELESS ACCESS POINT", access_point()),
                ("CARD READER", card_reader()),
                ("DATA OUTLET", triangle()),
                ("FIRE ALARM PULL STATION", hexagon()),
            ]
            .iter()
            .enumerate()
            {
                let y = 19.7 - 0.3 * i as f64;
                set.text([x0 + 1.6, y], words);
                set.draw(strokes, [x0 + 1.2, y + 0.04], 0);
            }
        });
        set.retag(&discipline(notes), &[]);
        set.sheet("QL-2", "plan", true, |set, x0| {
            for (left, right) in [(x0 + 1.0, x0 + 17.0), (x0 + 19.0, x0 + 35.0)] {
                let (lo, hi) = set.room([left, 2.0], [right, 20.0]);
                set.draw(&access_point(), [left + 4.0, 10.0], 0);
                set.draw(&access_point(), [left + 10.0, 14.0], 0);
                set.draw(&card_reader(), [lo[0] + 0.07, 6.0], 1);
                set.draw(&card_reader(), [hi[0] - 0.07, 6.0], 3);
                set.draw(&triangle(), [left + 6.0, lo[1] + 0.052], 0);
                set.draw(&triangle(), [left + 9.0, hi[1] - 0.052], 2);
                set.draw(&special(), [left + 12.0, lo[1] + 0.06], 0);
                set.draw(&hexagon(), [left + 8.0, 11.0], 0);
            }
        });
        // Two floor views, each its level's.
        let x0 = set.next_x - SHEET_W - 4.0;
        let last = set.job.sheet_regions.pop().unwrap();
        let d = discipline("LOW VOLTAGE PLAN - LEVELS 1 & 2");
        if let Some(e) = set.job.sheets.as_mut().and_then(|v| v.get_mut("sheets")).and_then(Value::as_array_mut).and_then(|l| l.last_mut()) {
            e["discipline"] = json!(d);
        }
        for (rect, level, title) in
            [([x0, 0.0, x0 + 18.0, SHEET_H], "1", "LEVEL 1 - LOW VOLTAGE"), ([x0 + 18.0, 0.0, x0 + SHEET_W, SHEET_H], "2", "LEVEL 2 - LOW VOLTAGE")]
        {
            let view = Some(SheetView { title: title.into(), rect });
            set.job.sheet_regions.push(SheetRegion { discipline: d.clone(), level: level.into(), view, ..last.clone() });
        }
        set.search(&shipped(), None)
    };
    let want: BTreeMap<(String, String), usize> = ["1", "2"]
        .iter()
        .flat_map(|l| ["wireless_access_point", "low_voltage_device", "data_outlet"].map(|k| ((l.to_string(), k.to_string()), 2)))
        .collect();
    for notes in ["LOW VOLTAGE LEGEND AND NOTES", "1ST FLOOR"] {
        let found = run(true, notes);
        let mut got: BTreeMap<(String, String), usize> = BTreeMap::new();
        for dv in &found.added {
            *got.entry((dv.level.clone(), dv.kind.to_string())).or_default() += 1;
        }
        assert_eq!(got, want, "{notes}: {:#?}", found.added);
        assert!(found.added.iter().all(|dv| dv.sheet == "QL-2" && dv.kind_source.starts_with("QL-1 legend: ")), "{:#?}", found.added);
        // The electrical legend's receptacle and the fire alarm pull station its own table lists,
        // drawn on it: background (their plans count them), no device of the plan.
        assert_eq!(found.other_trade, 4, "{notes}");
    }
    // Numbered as landscape sheets: no plan is searched.
    assert!(run(false, "LOW VOLTAGE LEGEND AND NOTES").added.is_empty());
}

// ─── Q6707: receptacles by their form, whatever their bars' length ───────────

impl Set {
    /// A ring of `n` short sides (a print's circle), closed or open with its end on its start.
    fn ring_outline(&mut self, c: [f64; 2], r: f64, n: usize, closed: bool) {
        let pts: Vec<[f64; 2]> = (0..=n)
            .map(|i| {
                let a = std::f64::consts::TAU * i as f64 / n as f64;
                [c[0] + r * a.cos(), c[1] + r * a.sin()]
            })
            .take(if closed { n } else { n + 1 })
            .collect();
        self.s.execute("pline", &json!({"vertices": pts, "closed": closed})).unwrap();
    }

    fn circle(&mut self, c: [f64; 2], r: f64) {
        self.s.execute("circle", &json!({"center": c, "radius": r})).unwrap();
    }

    /// Bars `gap` apart along x (up the sheet when `up`), each from `from` to `to` off the middle.
    fn bars(&mut self, c: [f64; 2], gap: f64, from: f64, to: f64, up: bool) {
        for off in [-gap / 2.0, gap / 2.0] {
            if up {
                self.line([c[0] + off, c[1] + from], [c[0] + off, c[1] + to]);
            } else {
                self.line([c[0] + from, c[1] + off], [c[0] + to, c[1] + off]);
            }
        }
    }
}

/// The receptacles of four sets as they draw them (Q6707): a circle with its bars from the wall
/// through it to its far round; a round outline of short sides with its bars through it and out
/// both sides; an open round outline (its end on its start) with its bars from outside to its far
/// round; a quad's two pairs. None of them is the library's drawing bar for bar, so the drawing
/// alone found none; the library's form finds each, and a set's look-alikes give nothing.
fn form_plan(set: &mut Set) -> ([f64; 2], [f64; 2]) {
    let mut room = ([0.0, 0.0], [0.0, 0.0]);
    set.sheet("E-101", "plan", true, |set, x0| {
        let (lo, hi) = set.room([x0 + 2.0, 2.0], [x0 + 30.0, 20.0]);
        room = (lo, hi);
        let r = 0.055;
        // On the top wall: its bars from the wall face down through the ring to its far round.
        let a = [x0 + 6.0, hi[1] - 0.12];
        set.circle(a, r);
        set.bars(a, 0.035, 0.12, -0.052, true);
        // Its circuit printed stacked under it: the panel's letter over the circuit's number.
        set.text([a[0] - 0.03, a[1] - 0.25], "N");
        set.text([a[0] - 0.06, a[1] - 0.39], "41");
        // On the left wall: a 24-sided ring, its bars through it and out both sides.
        let b = [lo[0] + 0.1, 8.0];
        set.ring_outline(b, r, 24, true);
        set.bars(b, 0.035, -0.1, 0.1, false);
        set.text([b[0] + 0.15, b[1] + 0.05], "P1-12");
        // On the bottom wall: an open 32-point ring whose end meets its start, its bars from the
        // wall up to its far round.
        let c = [x0 + 12.0, lo[1] + 0.13];
        set.ring_outline(c, 0.05, 32, false);
        set.bars(c, 0.032, -0.13, 0.048, true);
        // On the right wall: a quad (two pairs from the wall through the ring to its far round).
        let q = [hi[0] - 0.1, 14.0];
        set.circle(q, 0.06);
        set.bars(q, 0.035, -0.058, 0.1, false);
        set.bars(q, 0.08, -0.044, 0.1, false);
        // Look-alikes: a keynote bubble with `11` lettered as strokes in it (bars that reach no
        // round), a can light (a circle and one stroke through its middle), a ring with both bars
        // to one side of its middle, a column bubble with two grid lines through it (much too big).
        set.circle([x0 + 16.0, 10.0], 0.06);
        set.bars([x0 + 16.0, 10.0], 0.03, -0.025, 0.025, true);
        set.circle([x0 + 18.0, 10.0], 0.055);
        set.line([x0 + 17.94, 10.0], [x0 + 18.06, 10.0]);
        set.circle([x0 + 20.0, 10.0], 0.055);
        set.line([x0 + 19.9, 10.02], [x0 + 20.1, 10.02]);
        set.line([x0 + 19.9, 10.04], [x0 + 20.1, 10.04]);
        set.circle([x0 + 24.0, 21.0], 0.3);
        set.bars([x0 + 24.0, 21.0], 0.2, -1.0, 1.0, true);
    });
    room
}

#[test]
fn receptacles_drawn_with_bars_of_any_length_are_found_by_the_librarys_form() {
    let mut set = Set::new();
    form_plan(&mut set);
    let found = set.search(&shipped(), None);
    let mut got: Vec<String> = found.added.iter().map(|dv| format!("{} {}", dv.kind, dv.kind_source)).collect();
    got.sort();
    assert_eq!(
        got,
        [
            "quad_receptacle symbol library: quadruplex receptacle",
            "receptacle symbol library: duplex receptacle",
            "receptacle symbol library: duplex receptacle",
            "receptacle symbol library: duplex receptacle",
        ],
        "{:#?}",
        found.added
    );
    // Derived from the shared library (no document of the set lists them), found by the form,
    // at each ring's middle.
    for dv in &found.added {
        let y = dv.symbol.clone().unwrap_or_default();
        assert!(dv.derived.starts_with("derived: ") && y.status == "derived" && y.cue.contains("form"), "{dv:#?}");
    }
    // Each at its ring's middle (the room's inner faces are at 2.06 and 29.94, 2.06 and 19.94).
    for want in [[6.0, 19.82], [2.16, 8.0], [12.0, 2.19], [29.84, 14.0]] {
        assert!(found.added.iter().any(|dv| (dv.at[0] - want[0]).hypot(dv.at[1] - want[1]) <= 0.005), "{want:?}: {:#?}", found.added);
    }
    // Their circuits: one printed stacked (`N` over `41`), one as a panel's name and number.
    let circuit = |x: f64| found.added.iter().find(|dv| (dv.at[0] - x).abs() < 0.01).map(|dv| dv.circuit.clone()).unwrap_or_default();
    assert_eq!((circuit(6.0).as_str(), circuit(2.16).as_str(), circuit(12.0).as_str()), ("N-41", "P1-12", ""), "{:#?}", found.added);
    // Searched again with what it found: no more.
    set.job.devices.extend(found.added.iter().cloned());
    let again = set.search(&shipped(), None);
    assert!(again.added.is_empty(), "{:#?}", again.added);
    // Turned off by a person, the duplex's form finds nothing either.
    set.job.devices.clear();
    set.s.execute("bim.symbol.set", &json!({"action": "off", "id": "library:duplex-receptacle", "reason": "not receptacles here"})).unwrap();
    let off = set.search(&shipped(), None);
    assert_eq!(off.added.iter().filter(|dv| dv.kind == "receptacle".into()).count(), 0, "{:#?}", off.added);
    assert_eq!(off.added.iter().filter(|dv| dv.kind == "quad_receptacle".into()).count(), 1);
}

/// Inside a registered enlarged plan's boundary on its overall plan the enlarged plan is the
/// authority (Q6767): the devices stage moved its devices there, so the form search takes a copy
/// it finds there of a device of the same kind the view shows at that spot for one read already,
/// not a new device (Q6873: only then). A boundary where the view shows nothing, a view that shows
/// only another kind there (a power plan registered onto a data plan), one whose device of the
/// kind is far off, one on another overall plan and one registered nowhere leave the copies under
/// them alone.
#[test]
fn a_copy_inside_an_enlarged_plans_boundary_on_its_overall_plan_is_read_already() {
    let mut set = Set::new();
    form_plan(&mut set);
    let view = |on: &str, overall: &str, registered: bool, devices: usize, boundary: [f64; 4]| {
        json!({"on_sheet": on, "target_sheet": overall, "detail": "1", "title": "ENLARGED POWER PLAN", "level": "1",
               "registered": registered, "devices": devices, "boundary": boundary})
    };
    set.job.links = Some(json!({"enlarged": [
        // Round the ring on the left wall (2.16, 8.0): the enlarged plan shows a receptacle there.
        view("E-501", "E-101", true, 2, [1.0, 6.0, 4.0, 10.0]),
        // Round the ring on the top wall (6.0, 19.82): an enlarged plan that shows no devices.
        view("E-502", "E-101", true, 0, [5.0, 18.0, 7.0, 21.0]),
        // Round the ring on the bottom wall (12.0, 2.19): a plan that shows a data outlet there.
        view("E-503", "E-101", true, 2, [11.0, 1.0, 13.0, 4.0]),
        // ... and registered onto another overall plan.
        view("E-501", "E-102", true, 2, [11.0, 1.0, 13.0, 4.0]),
        // Round the quad on the right wall (29.84, 14.0): registered nowhere.
        view("E-504", "E-101", false, 2, [28.0, 12.0, 31.0, 16.0]),
    ]}));
    // The devices the devices stage moved off the enlarged plans onto E-101.
    let moved = |sheet: &str, kind: &str, at: [f64; 2], h: &str| crate::cmd::readers::ReadDevice {
        tag: kind.to_ascii_uppercase(),
        kind: kind.into(),
        at,
        sheet: sheet.into(),
        handle: h.into(),
        level: "1".into(),
        ..Default::default()
    };
    set.job.devices = vec![moved("E-501", "receptacle", [2.3, 8.1], "AA1"), moved("E-503", "data_outlet", [12.0, 2.3], "AA2")];
    let found = set.search(&shipped(), None);
    assert_eq!(found.enlarged_authority, 1, "{:#?}", found.added);
    assert_eq!(found.enlarged_by.get("receptacle on E-101"), Some(&1), "{:?}", found.enlarged_by);
    assert!(!found.added.iter().any(|dv| (dv.at[0] - 2.16).abs() < 0.01), "{:#?}", found.added);
    let mut at: Vec<[i64; 2]> = found.added.iter().map(|dv| [(dv.at[0] * 100.0).round() as i64, (dv.at[1] * 100.0).round() as i64]).collect();
    at.sort_unstable();
    assert_eq!(at, [[600, 1982], [1200, 219], [2984, 1400]], "{:#?}", found.added);
    // With the enlarged plan's receptacle gone, the copy stays.
    set.job.devices = vec![moved("E-503", "data_outlet", [12.0, 2.3], "AA2")];
    let none = set.search(&shipped(), None);
    assert_eq!((none.added.len(), none.enlarged_authority), (4, 0), "{:#?}", none.added);
    // With no sheet map, all four as before.
    set.job.links = None;
    let all = set.search(&shipped(), None);
    assert_eq!((all.added.len(), all.enlarged_authority), (4, 0), "{:#?}", all.added);
}

/// Q6920: one decision per overall plan's device inside a registered enlarged view's boundary.
/// The devices stage read the receptacle on the left wall and left it out as a copy of the
/// enlarged plan's (which lands farther off than a copy found by its drawing alone may be): its
/// symbol is that device, read already, never put back into the model by the symbol search.
#[test]
fn an_overall_plans_copy_the_devices_stage_left_out_stays_out() {
    let mut set = Set::new();
    form_plan(&mut set);
    set.job.links = Some(json!({"enlarged": [
        {"on_sheet": "E-501", "target_sheet": "E-101", "detail": "1", "title": "ENLARGED POWER PLAN", "level": "1",
         "registered": true, "devices": 1, "boundary": [1.0, 6.0, 4.0, 10.0]}
    ]}));
    let read = |sheet: &str, at: [f64; 2], h: &str| crate::cmd::readers::ReadDevice {
        tag: "A".into(),
        kind: "receptacle".into(),
        at,
        sheet: sheet.into(),
        handle: h.into(),
        level: "1".into(),
        ..Default::default()
    };
    // Nothing decided by the devices stage: the copy is found, as before.
    let before = set.search(&shipped(), None);
    assert_eq!(before.added.len(), 4, "{:#?}", before.added);
    assert!(before.added.iter().any(|dv| (dv.at[0] - 2.16).abs() < 0.01), "{:#?}", before.added);
    // The stage left the overall plan's receptacle there out (read by its mark, beside the ring).
    set.job.enlarged_left_out = vec![read("E-101", [2.18, 8.02], "BB1")];
    let found = set.search(&shipped(), None);
    assert!(!found.added.iter().any(|dv| (dv.at[0] - 2.16).abs() < 0.01), "{:#?}", found.added);
    assert_eq!(found.added.len(), 3, "{:#?}", found.added);
    assert_eq!(found.enlarged_authority, 0, "{:#?}", found.added);
    // A copy the stage left out on another sheet decides nothing here.
    set.job.enlarged_left_out = vec![read("E-102", [2.18, 8.02], "BB1")];
    assert_eq!(set.search(&shipped(), None).added.len(), 4);
}

/// Q6873: a detail of a part of the floor at a larger scale beside the overall plan on its own
/// sheet, which the overall plan calls out (the sheet map registered it into the callout's
/// boundary), is searched for devices though the sheet is read in its overall plan's view only,
/// and the overall plan's copy at the spot the detail's device lands on is left out. With no
/// sheet map, only the overall plan's device is found.
#[test]
fn a_called_out_detail_on_the_overall_plans_sheet_is_searched_and_its_copies_left_out() {
    let mut set = Set::new();
    set.sheet("E-101", "plan", true, |set, x0| {
        let r = 0.055;
        // The overall plan (x 2..18) and the detail (x 22..34), a room each, a
        // receptacle on each room's left wall.
        for (lo, hi) in [([x0 + 2.0, 2.0], [x0 + 18.0, 20.0]), ([x0 + 22.0, 4.0], [x0 + 34.0, 20.0])] {
            let (lo, _) = set.room(lo, hi);
            let b = [lo[0] + 0.1, 8.0];
            set.ring_outline(b, r, 24, true);
            set.bars(b, 0.035, -0.1, 0.1, false);
        }
    });
    if let Some(r) = set.job.sheet_regions.last_mut() {
        r.area = Some([0.0, 0.0, 20.0, 24.0]);
    }
    let alone = set.search(&shipped(), None);
    assert_eq!(alone.added.len(), 1, "{:#?}", alone.added);
    // The detail (x 21..35) laid onto the overall plan's left wall: one to one, 20 to the left.
    set.job.links = Some(json!({"enlarged": [
        {"on_sheet": "E-101", "target_sheet": "E-101", "detail": "2", "title": "POWER PLAN - SERVICE COUNTER DETAIL", "level": "1",
         "registered": true, "devices": 0, "boundary": [1.0, 1.0, 15.0, 21.0], "reach": [21.0, 2.5, 35.0, 21.0], "fit": [1.0, 0.0, -20.0, 0.0]}
    ]}));
    let found = set.search(&shipped(), None);
    assert_eq!((found.added.len(), found.enlarged_authority), (1, 1), "{:#?}", found.added);
    let dv = found.added.first().map(|d| d.at).unwrap_or_default();
    assert!((dv[0] - 22.16).abs() < 0.05 && (dv[1] - 8.0).abs() < 0.05, "the detail's device, at its sheet point: {dv:?}");
}

/// A switch is a lighting or power plan's (Q6707): an `S` on a mechanical or plumbing plan (a
/// supply's, a sensor's or a note's mark there) is no switch; the electrical plan's stay, and so
/// do the other trades' devices that are no switches and a device on a sheet of no known trade.
#[test]
fn switch_marks_on_other_trades_plans_are_no_switches() {
    let mut set = Set::new();
    set.sheet("E-101", "plan", true, |_, _| {});
    set.sheet("M-101", "plan", true, |_, _| {});
    set.retag("M", &[]);
    set.sheet("P-101", "plan", true, |_, _| {});
    set.retag("P", &[]);
    let dv =
        |tag: &str, sheet: &str| super::super::readers::ReadDevice { tag: tag.into(), sheet: sheet.into(), level: "1".into(), ..Default::default() };
    let mut devices = vec![dv("S", "E-101"), dv("S3", "E-101"), dv("S", "M-101"), dv("S", "P-101"), dv("J", "M-101"), dv("S", "X-9")];
    assert_eq!(drop_other_trade_switches(&set.job, &mut devices), 2);
    let kept: Vec<String> = devices.iter().map(|d| format!("{} {}", d.tag, d.sheet)).collect();
    assert_eq!(kept, ["S E-101", "S3 E-101", "J M-101", "S X-9"]);
}

/// A receptacle the devices stage read from its circuit label (put by the label, half an inch off
/// the symbol) is the copy the form finds there, not a second receptacle (Q6707); a device read
/// with another circuit is not.
#[test]
fn a_receptacle_read_from_its_circuit_label_is_the_copy_found_by_its_form() {
    let read = |circuit: &str, at: [f64; 2]| super::super::readers::ReadDevice {
        tag: "REC".into(),
        at,
        sheet: "E-101".into(),
        level: "1".into(),
        kind: "receptacle".into(),
        circuit: circuit.into(),
        ..super::super::readers::ReadDevice::default()
    };
    let mut set = Set::new();
    form_plan(&mut set);
    // By the `P1-12` label of the ring on the left wall (2.16, 8.0); one of another circuit as far
    // from the ring on the top wall (6.0, 19.82), whose own label (`N` over `41`) says otherwise;
    // and one read from a label printed farther off by the ring on the bottom wall (12.0, 2.19),
    // which has no label within its own reach.
    set.job.devices = vec![read("P1-12", [2.62, 8.1]), read("P1-9", [6.45, 19.6]), read("P1-30", [12.0, 2.74])];
    let found = set.search(&shipped(), None);
    assert_eq!(found.read_already, 2, "{:#?}", found.added);
    assert!(!found.added.iter().any(|dv| (dv.at[0] - 2.16).abs() < 0.01 || (dv.at[0] - 12.0).abs() < 0.01), "{:#?}", found.added);
    assert!(found.added.iter().any(|dv| (dv.at[0] - 6.0).abs() < 0.01), "{:#?}", found.added);
    assert_eq!(found.added.len(), 2, "{:#?}", found.added);
}

/// The import groups a symbol with the linework round it into one block: a receptacle drawn as
/// that block's 101st part is found by its form like a loose one (Q6707).
#[test]
fn a_receptacle_deep_in_a_symbol_block_is_found() {
    use cadaddy_doc::{Block, Common, EntityKind, Space};
    use cadaddy_geom::Vec3;
    let mut set = Set::new();
    set.sheet("E-101", "plan", true, |set, x0| {
        set.room([x0 + 2.0, 2.0], [x0 + 30.0, 20.0]);
        let Ok(d) = set.s.doc_mut() else { panic!("no drawing") };
        let mut b = Block::new("PDF-SYM-7");
        let mut add = |kind: EntityKind| {
            let handle = d.new_handle();
            b.entities.push(cadaddy_doc::Entity { handle, common: Common::default(), kind });
        };
        let line = |a: [f64; 2], c: [f64; 2]| EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(c[0], c[1], 0.0) });
        // A hundred short dashes of a wall's hatch beside it, then the receptacle.
        for i in 0..100 {
            let x = -1.0 + 0.004 * f64::from(i);
            add(line([x, 0.5], [x + 0.002, 0.52]));
        }
        add(EntityKind::Circle(cadaddy_doc::Circle { center: Vec3::ZERO, radius: 0.055 }));
        add(line([-0.12, -0.0175], [0.052, -0.0175]));
        add(line([-0.12, 0.0175], [0.052, 0.0175]));
        d.blocks.insert("PDF-SYM-7".into(), std::sync::Arc::new(b));
        let ins = cadaddy_doc::Insert {
            block: "PDF-SYM-7".into(),
            insert: Vec3::new(x0 + 2.18, 9.0, 0.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            rotation: 0.0,
            attribs: Vec::new(),
            cols: 1,
            rows: 1,
            col_spacing: 0.0,
            row_spacing: 0.0,
            clip: None,
        };
        d.add(&Space::Model, Common::default(), EntityKind::Insert(ins)).ok();
    });
    let found = set.search(&shipped(), None);
    let recs: Vec<[f64; 2]> = found.added.iter().filter(|dv| dv.kind == "receptacle".into()).map(|dv| dv.at).collect();
    assert_eq!(recs.len(), 1, "{:#?}", found.added);
    assert!(recs.iter().all(|a| (a[0] - 2.18).abs() < 0.005 && (a[1] - 9.0).abs() < 0.005), "{recs:?}");
}

/// A page holding a LIGHT FIXTURE SCHEDULE drawn with its grid (MARK | DESCRIPTION | QUANTITY).
fn fixture_schedule_page(rows: &[(&str, &str, &str)]) -> cadaddy_doc::Drawing {
    let marks: Vec<&str> = rows.iter().map(|r| r.0).collect();
    let words: Vec<&str> = rows.iter().map(|r| r.1).collect();
    let counts: Vec<&str> = rows.iter().map(|r| r.2).collect();
    let cols: [(&str, &str, &[&str]); 3] = [("", "MARK", &marks), ("", "DESCRIPTION", &words), ("", "QUANTITY", &counts)];
    let (mut texts, segs) = super::super::lightsched::drawn_schedule(0.2, &cols);
    if let Some(t) = texts.first_mut() {
        t.value = "LIGHT FIXTURE SCHEDULE".into();
    }
    let mut s = crate::Session::new();
    for t in &texts {
        s.execute("text", &json!({"at": [t.at.x, t.at.y], "text": t.value, "height": t.height})).unwrap();
    }
    for (a, b) in &segs {
        s.execute("line", &json!({"points": [[a.x, a.y], [b.x, b.y]]})).unwrap();
    }
    s.doc().unwrap().clone()
}

/// Q6701: a lighting plan's track heads drawn like the shared library's data outlet, each with
/// its luminaire schedule mark printed by it, are luminaires of that type (documented by the
/// schedule row, shown with their own drawing), never data outlets; the library's drawing with
/// no scheduled mark by it stays the library's derived device. Before the fix every head was a
/// data outlet.
#[test]
fn a_library_drawing_with_a_scheduled_luminaire_mark_by_it_is_that_luminaire() {
    let mut set = Set::new();
    let outlet = lib_strokes("data outlet");
    assert!(!outlet.is_empty());
    let heads = [6.0, 8.0, 10.0, 12.0];
    set.sheet("E-101", "plan", true, |set, x0| {
        let (lo, hi) = set.room([x0 + 2.0, 2.0], [x0 + 30.0, 20.0]);
        for y in heads {
            set.draw(&outlet, [lo[0] + 0.09, y], 1);
            set.text([lo[0] + 0.2, y - 0.05], "K1B");
        }
        // The library's drawing with no mark by it, and one with a mark no schedule lists.
        set.draw(&outlet, [hi[0] - 0.09, 9.0], 3);
        set.draw(&outlet, [hi[0] - 0.09, 14.0], 3);
        set.text([hi[0] - 0.5, 13.95], "ZQ9");
        // Two heads close together on another wall, each with its own mark: the lower head's
        // `K1B` is also the upper head's nearest mark, its own `K2` a little further: one mark
        // to one head.
        set.draw(&outlet, [lo[0] + 0.09, 4.0], 1);
        set.text([lo[0] + 0.1 + 0.09, 3.98], "K1B");
        set.draw(&outlet, [lo[0] + 0.09, 4.3], 1);
        set.text([lo[0] + 0.1 + 0.09, 4.55], "K2");
        // A switch known by its lettering, a scheduled mark printed beside it: still a switch.
        set.text([lo[0] + 0.03, 16.0], "S");
        set.text([lo[0] + 0.2, 16.0], "A1");
    });
    // A low-voltage plan's data outlet with a scheduled mark printed by it: its outlet's letter.
    set.sheet("T-101", "plan", true, |set, x0| {
        let (lo, _) = set.room([x0 + 2.0, 2.0], [x0 + 30.0, 20.0]);
        set.draw(&outlet, [lo[0] + 0.09, 7.0], 1);
        set.text([lo[0] + 0.2, 6.95], "A1");
    });
    set.retag("T", &[]);
    let mut pages = legend_pages(set.s.doc().unwrap(), &set.job);
    pages.push(("E-601".into(), fixture_schedule_page(&[("K1B", "TRACK HEAD", "4"), ("K2", "TRACK HEAD, WIDE", "1"), ("A1", "2X4 TROFFER", "6")])));
    let found = plan_symbols(&mut set.s, &mut set.job, &pages, &TypicalMarks::default(), &shipped(), None).unwrap();
    let lum: Vec<&super::super::readers::ReadDevice> = found.added.iter().filter(|dv| dv.kind == "luminaire".into()).collect();
    assert_eq!(lum.len(), heads.len() + 2, "{:#?}", found.added);
    let at = |y: f64| lum.iter().find(|dv| (dv.at[1] - y).abs() < 0.05).map(|dv| dv.tag.as_str());
    assert_eq!((at(4.0), at(4.3)), (Some("K1B"), Some("K2")), "{lum:#?}");
    for dv in &lum {
        assert_eq!(dv.ifc_class, "IfcLightFixture", "{dv:#?}");
        assert!(dv.kind_source.contains("LIGHT FIXTURE SCHEDULE") && dv.kind_source.contains(&format!("{} TRACK HEAD", dv.tag)), "{dv:#?}");
        assert!(dv.derived.is_empty(), "{dv:#?}");
        let y = dv.symbol.as_ref().unwrap_or_else(|| panic!("{dv:#?}"));
        assert_eq!((y.status.as_str(), y.shown_as.as_str()), ("documented", ""), "{dv:#?}");
        assert!(job_fate_is_object(&set.job, &dv.handle, "luminaire"), "{:?}", set.job.mark_fates);
    }
    assert_eq!(lum.iter().filter(|dv| dv.tag == "K1B").count(), heads.len() + 1);
    assert_eq!(found.by_schedule_mark, heads.len() + 2);
    let mut others: Vec<&str> = found.added.iter().filter(|dv| dv.kind != "luminaire".into()).map(|dv| dv.kind.as_str()).collect();
    others.sort_unstable();
    assert_eq!(others, ["data_outlet", "data_outlet", "data_outlet", "switch"], "{:#?}", found.added);
    assert!(found.added.iter().any(|dv| dv.sheet == "T-101" && dv.kind == "data_outlet".into()), "{:#?}", found.added);
    assert!(found.added.iter().filter(|dv| dv.kind == "data_outlet".into()).all(|dv| dv.derived.starts_with("derived: ")));
}

/// Q6887: a track head drawn like the shared library's data outlet beside a tagged symbol block
/// (the import's `TAG` the head's mark), which the devices stage read as that luminaire already,
/// is that luminaire, not a second one; a head whose mark is plain lettering is still its own
/// luminaire. Before the fix the copy typed by the block's tag was built again beside it (a
/// mezzanine's track heads came out 22 for 14 tags).
#[test]
fn a_library_copy_typed_by_a_read_symbols_tag_is_that_device() {
    use cadaddy_doc::{Attrib, AttribModes, AttribProps, Block, Common, EntityKind, HAlign, Insert, Space, Text, VAlign};
    use cadaddy_geom::Vec3;
    let mut set = Set::new();
    let outlet = lib_strokes("data outlet");
    assert!(!outlet.is_empty());
    let mut tagged = String::new();
    let mut tag_at = [0.0, 0.0];
    let mut device_at = [0.0, 0.0];
    set.sheet("E-101", "plan", true, |set, x0| {
        let (lo, _) = set.room([x0 + 2.0, 2.0], [x0 + 30.0, 20.0]);
        // The head beside a symbol block tagged `T7` (the block draws a small mark of its own),
        // its tag a fifth of an inch off the head and its insertion point (where the devices
        // stage put its device) further on, beyond the head's own size.
        set.draw(&outlet, [lo[0] + 0.09, 6.0], 1);
        tag_at = [lo[0] + 0.3, 5.95];
        let insert_at = [lo[0] + 0.38, 6.0];
        device_at = insert_at;
        let Ok(d) = set.s.doc_mut() else { panic!("no drawing") };
        let mut b = Block::new("PDF-SYM-41");
        b.entities.push(cadaddy_doc::Entity {
            handle: d.new_handle(),
            common: Common::default(),
            kind: EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(0.3, 0.0, 0.0), b: Vec3::new(0.32, 0.0, 0.0) }),
        });
        d.blocks.insert("PDF-SYM-41".into(), std::sync::Arc::new(b));
        let attrib = Attrib {
            tag: "TAG".into(),
            text: Text {
                insert: Vec3::new(tag_at[0], tag_at[1], 0.0),
                align_pt: None,
                height: TEXT_H,
                value: "T7".into(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: "Standard".into(),
                halign: HAlign::default(),
                valign: VAlign::default(),
            },
            invisible: false,
            constant: false,
            prompt: String::new(),
            props: AttribProps::default(),
            multiline: None,
            modes: AttribModes::default(),
        };
        let ins = Insert {
            block: "PDF-SYM-41".into(),
            insert: Vec3::new(insert_at[0], insert_at[1], 0.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            rotation: 0.0,
            attribs: vec![attrib],
            cols: 1,
            rows: 1,
            col_spacing: 0.0,
            row_spacing: 0.0,
            clip: None,
        };
        tagged = d.add(&Space::Model, Common::default(), EntityKind::Insert(ins)).map(|h| h.hex()).unwrap_or_default();
        // A head whose mark is plain lettering.
        set.draw(&outlet, [lo[0] + 0.09, 10.0], 1);
        set.text([lo[0] + 0.2, 9.95], "T7");
    });
    assert!(!tagged.is_empty());
    // The devices stage read the tagged symbol as a T7 luminaire.
    set.job.devices = vec![ReadDevice {
        tag: "T7".into(),
        at: device_at,
        sheet: "E-101".into(),
        level: "1".into(),
        kind: "luminaire".into(),
        handle: tagged.clone(),
        ..ReadDevice::default()
    }];
    let mut pages = legend_pages(set.s.doc().unwrap(), &set.job);
    pages.push(("E-601".into(), fixture_schedule_page(&[("T7", "TRACK HEAD", "2")])));
    let found = plan_symbols(&mut set.s, &mut set.job, &pages, &TypicalMarks::default(), &shipped(), None).unwrap();
    let lum: Vec<&ReadDevice> = found.added.iter().filter(|dv| dv.kind == "luminaire".into()).collect();
    assert_eq!(lum.len(), 1, "{:#?}", found.added);
    assert!(lum.iter().all(|dv| dv.tag == "T7" && (dv.at[1] - 10.0).abs() < 0.05), "{lum:#?}");
    assert!(found.read_already >= 1, "{}", found.read_already);
    assert!(!found.added.iter().any(|dv| (dv.at[1] - 6.0).abs() < 0.05), "{:#?}", found.added);
}

// ─── fix-lv-keyed-marks-beside-drawing: keyed lines, a key printed beside a drawing ──────────

/// A camera as a low-voltage legend draws it (made up for the test): a body (a narrow box) under
/// a lens (a triangle pointing into it), drawn taller than its row's lettering.
fn camera() -> Vec<Stroke> {
    vec![
        seg(-0.045, -0.15, 0.045, -0.15),
        seg(0.045, -0.15, 0.045, 0.04),
        seg(0.045, 0.04, -0.045, 0.04),
        seg(-0.045, 0.04, -0.045, -0.15),
        seg(-0.04, 0.15, 0.04, 0.15),
        seg(0.04, 0.15, 0.0, 0.04),
        seg(0.0, 0.04, -0.04, 0.15),
    ]
}

impl Set {
    /// A drawing's strokes (about its middle) turned `deg` degrees counter-clockwise, its middle
    /// at `o` (a camera drawn the way it aims).
    fn draw_turned(&mut self, strokes: &[Stroke], o: [f64; 2], deg: f64) {
        let (s, c) = deg.to_radians().sin_cos();
        let t = |x: f64, y: f64| [o[0] + x * c - y * s, o[1] + x * s + y * c];
        for st in strokes {
            if let Stroke::Seg([a, b, x, y]) = *st {
                self.line(t(a, b), t(x, y));
            }
        }
    }

    /// A low-voltage legend sheet whose CAMERA row keys its marks: `C =` ceiling dome, `W =` wall
    /// dome 8' to 10' AFF, `W/B=` exterior bullet 12' to 18' above grade (its words running on to
    /// a second line, beside which an abbreviations list's words are printed), then CARD READER.
    fn keyed_camera_legend(&mut self, x0: f64) {
        self.text([x0 + 1.0, 20.0], "SYMBOL");
        self.text([x0 + 1.6, 20.0], "DESCRIPTION - LOW VOLTAGE DEVICES");
        let y = 19.7;
        self.text([x0 + 1.6, y], "CAMERA");
        // The body under the row's lettering and the lens over it: taller than the row.
        self.draw(&camera(), [x0 + 1.2, y + 0.03], 0);
        self.text([x0 + 1.32, y + 0.03], "C");
        for (i, (key, words)) in [
            ("C =", "CEILING MOUNTED DOME. ONE DROP RUN TO THE HEAD END."),
            ("W =", "DOME CAMERA WALL MOUNTED 8' TO 10' AFF."),
            ("W/B=", "EXTERIOR BULLET CAMERA MOUNTED AT 12' TO 18'"),
            ("", "ABOVE GRADE."),
        ]
        .iter()
        .enumerate()
        {
            let ly = y - 0.15 * (i + 1) as f64;
            if !key.is_empty() {
                self.text([x0 + 1.8, ly], key);
            }
            self.text([x0 + 2.2, ly], words);
        }
        // An abbreviations list beside the legend, on the run-on line.
        self.text([x0 + 9.0, y - 0.6], "AFF ABOVE FINISHED FLOOR");
        self.text([x0 + 1.6, y - 0.9], "CARD READER");
        self.draw(&card_reader(), [x0 + 1.2, y - 0.86], 0);
    }
}

/// fix-lv-keyed-marks-beside-drawing: a low-voltage set's legend draws its CAMERA taller than the
/// row (its body under the row's words, its lens over them) and keys its marks under the row
/// (`C =`, `W =`, `W/B=`). Its plan draws each camera turned the way it aims (30°, 135°, 300°) with
/// its key printed beside it, a camera's length off. Each is a camera of its keyed line: its key
/// its mark, the line its source, the ceiling dome at the ceiling and the wall dome and the bullet
/// at the middle of their ranges. A camera's drawing with no key by it turned off the sheet's
/// axes, and a key with no drawing by it, are none; on an electrical plan the low-voltage
/// legend's keys speak for nothing. Before: the legend's cell held neither the body nor the lens
/// whole (no drawing to look for), the search turned a drawing by quarters only, and the key
/// beside it was no cue.
#[test]
fn a_low_voltage_legends_keyed_lines_find_its_cameras_drawn_the_way_they_aim() {
    let mut set = Set::new();
    set.sheet("QL-1", "legend", true, |set, x0| set.keyed_camera_legend(x0));
    let notes = cadaddy_mepfix::printset::title_trade_discipline("L", "LOW VOLTAGE LEGEND AND NOTES");
    set.retag(&notes, &[]);
    set.sheet("QL-2", "plan", true, |set, x0| {
        set.room([x0 + 1.0, 2.0], [x0 + 30.0, 20.0]);
        for (at, deg, key) in [([x0 + 5.0, 10.0], 30.0, "C"), ([x0 + 10.0, 12.0], 135.0, "W"), ([x0 + 15.0, 8.0], 300.0, "W/B")] {
            set.draw_turned(&camera(), at, deg);
            set.text([at[0] + 0.3, at[1] + 0.05], key);
        }
        // No key by it; a key by no drawing.
        set.draw_turned(&camera(), [x0 + 20.0, 10.0], 30.0);
        set.text([x0 + 25.0, 10.0], "C");
    });
    let lv = cadaddy_mepfix::printset::title_trade_discipline("L", "LOW VOLTAGE PLAN - LEVEL 1");
    set.retag(&lv, &[]);
    // An electrical plan: a camera's drawing with a `C` by it (a luminaire's mark there).
    set.sheet("QE-101", "plan", true, |set, x0| {
        set.room([x0 + 1.0, 2.0], [x0 + 30.0, 20.0]);
        set.draw_turned(&camera(), [x0 + 5.0, 10.0], 30.0);
        set.text([x0 + 5.3, 10.05], "C");
    });
    let found = set.search(&shipped(), None);
    let mut got: Vec<(String, String, String)> = found.added.iter().map(|dv| (dv.sheet.clone(), dv.tag.clone(), dv.kind.to_string())).collect();
    got.sort();
    let want: Vec<(String, String, String)> =
        [("QL-2", "C"), ("QL-2", "W"), ("QL-2", "W/B")].iter().map(|(s, t)| (s.to_string(), t.to_string(), "camera".to_string())).collect();
    assert_eq!(got, want, "{:#?}", found.added);
    let of = |tag: &str| found.added.iter().find(|dv| dv.tag == tag).cloned().unwrap_or_default();
    assert!(of("C").notes.contains(&("mounting".into(), "ceiling".into())) && of("C").aff_in.is_none(), "{:?}", of("C"));
    assert!(of("W").aff_in == Some(108.0) && of("W").aff_note.contains("8' to 10'"), "{:?}", of("W"));
    assert!(of("W/B").aff_in == Some(180.0) && of("W/B").aff_note.contains("12' to 18'"), "{:?}", of("W/B"));
    let w_b = of("W/B").kind_source;
    assert!(w_b.starts_with("QL-1 DESCRIPTION - LOW VOLTAGE DEVICES: W/B CAMERA: EXTERIOR BULLET") && w_b.ends_with("ABOVE GRADE."), "{w_b}");
    assert!(found.added.iter().all(|dv| dv.symbol.as_ref().is_some_and(|s| s.cue == "its key printed by it")), "{:#?}", found.added);
    assert_eq!(found.keyed, 3);
}

/// fix-lv-keyed-marks-beside-drawing: the electrical legend draws the camera the same as the
/// low-voltage legend, which keys it; the electrical legend's row keys nothing itself. A camera
/// drawn square to the sheet (found by its drawing alone, as either row's) takes the key printed
/// by it all the same: its keyed line is its type.
#[test]
fn a_camera_found_by_its_drawing_takes_the_key_printed_by_it_from_its_kinds_keyed_row() {
    let mut set = Set::new();
    set.sheet("QE-001", "legend", true, |set, x0| set.legend(x0, &[("CAMERA", camera())]));
    set.sheet("QL-1", "legend", true, |set, x0| set.keyed_camera_legend(x0));
    let notes = cadaddy_mepfix::printset::title_trade_discipline("L", "LOW VOLTAGE LEGEND AND NOTES");
    set.retag(&notes, &[]);
    set.sheet("QL-2", "plan", true, |set, x0| {
        set.room([x0 + 1.0, 2.0], [x0 + 30.0, 20.0]);
        set.draw(&camera(), [x0 + 5.0, 10.0], 1);
        set.text([x0 + 5.3, 10.05], "W");
    });
    let lv = cadaddy_mepfix::printset::title_trade_discipline("L", "LOW VOLTAGE PLAN - LEVEL 1");
    set.retag(&lv, &[]);
    let found = set.search(&shipped(), None);
    let got: Vec<(String, String, Option<f64>)> = found.added.iter().map(|dv| (dv.tag.clone(), dv.kind.to_string(), dv.aff_in)).collect();
    assert_eq!(got, [("W".to_string(), "camera".to_string(), Some(108.0))], "{:#?}", found.added);
}

/// A box on a stem (made up for the test): the drawing a legend uses for several devices, told
/// apart by the letters in its box. Its middle is the drawing's; the box's middle is 0.025 up.
fn box_on_stem() -> Vec<Stroke> {
    vec![
        seg(-0.045, -0.02, 0.045, -0.02),
        seg(0.045, -0.02, 0.045, 0.07),
        seg(0.045, 0.07, -0.045, 0.07),
        seg(-0.045, 0.07, -0.045, -0.02),
        seg(0.0, -0.02, 0.0, -0.07),
    ]
}

impl Set {
    /// A drawing as a PDF import's symbol block at `o` (its strokes the block's lines), the letters
    /// in its box at `letters_at` (off `o`) kept as the block's attribute, as an import keeps them.
    fn symbol_block(&mut self, name: &str, strokes: &[Stroke], o: [f64; 2], letters: &str, letters_at: [f64; 2]) {
        use cadaddy_doc::{Attrib, AttribModes, AttribProps, Block, Common, Entity, EntityKind, HAlign, Insert, Line, Space, Text, VAlign};
        use cadaddy_geom::Vec3;
        let d = self.s.doc_mut().unwrap();
        let mut b = Block::new(name);
        for st in strokes {
            if let Stroke::Seg([x0, y0, x1, y1]) = *st {
                let kind = EntityKind::Line(Line { a: Vec3::new(x0, y0, 0.0), b: Vec3::new(x1, y1, 0.0) });
                b.entities.push(Entity { handle: d.new_handle(), common: Common::default(), kind });
            }
        }
        d.blocks.insert(name.into(), std::sync::Arc::new(b));
        let n = letters.len() as f64;
        let text = Text {
            insert: Vec3::new(o[0] + letters_at[0] - 0.3 * TEXT_H * n, o[1] + letters_at[1] - 0.5 * TEXT_H, 0.0),
            align_pt: None,
            height: TEXT_H,
            value: letters.into(),
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: HAlign::default(),
            valign: VAlign::default(),
        };
        let attrib = Attrib {
            tag: "TAG".into(),
            text,
            invisible: false,
            constant: false,
            prompt: String::new(),
            props: AttribProps::default(),
            multiline: None,
            modes: AttribModes::default(),
        };
        let ins = Insert {
            block: name.into(),
            insert: Vec3::new(o[0], o[1], 0.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            rotation: 0.0,
            attribs: vec![attrib],
            cols: 1,
            rows: 1,
            col_spacing: 0.0,
            row_spacing: 0.0,
            clip: None,
        };
        d.add(&Space::Model, Common::default(), EntityKind::Insert(ins)).unwrap();
    }
}

/// fix-lv-keyed-marks-beside-drawing: a legend draws a card reader and a pull station the same (a
/// box on a stem) and prints `CR` in one's box and `P` in the other's. On the plan each copy is
/// the row whose letters are in its box, never the other's; the letters may be the symbol block's
/// attribute, as a PDF import keeps them. Before: the letters were no part of the row's drawing,
/// and every copy went to one row.
#[test]
fn legend_rows_drawn_alike_are_told_apart_by_the_letters_in_their_drawing() {
    let mut set = Set::new();
    set.sheet("QE-001", "legend", true, |set, x0| {
        set.text([x0 + 1.0, 20.0], "SYMBOL");
        set.text([x0 + 1.6, 20.0], "DESCRIPTION");
        for (i, (words, letters)) in [("CARD READER", "CR"), ("FIRE ALARM PULL STATION", "P")].iter().enumerate() {
            let y = 19.7 - 0.3 * i as f64;
            set.text([x0 + 1.6, y], words);
            set.draw(&box_on_stem(), [x0 + 1.2, y + 0.04], 0);
            // The letters in the box (their middle at the box's).
            let n = letters.len() as f64;
            set.text([x0 + 1.2 - 0.3 * TEXT_H * n, y + 0.065 - 0.5 * TEXT_H], letters);
        }
    });
    set.sheet("QE-101", "plan", true, |set, x0| {
        let (lo, _) = set.room([x0 + 1.0, 2.0], [x0 + 30.0, 20.0]);
        for (i, letters) in ["CR", "P", "CR", "P"].iter().enumerate() {
            let o = [x0 + 5.0 + 4.0 * i as f64, lo[1] + 0.07];
            set.draw(&box_on_stem(), o, 0);
            let n = letters.len() as f64;
            set.text([o[0] - 0.3 * TEXT_H * n, o[1] + 0.025 - 0.5 * TEXT_H], letters);
        }
        // A symbol block with its letters as its attribute.
        set.symbol_block("PDF-SYM-9", &box_on_stem(), [x0 + 21.0, lo[1] + 0.07], "P", [0.0, 0.025]);
    });
    let found = set.search(&shipped(), None);
    let mut got: Vec<(i64, String)> = found.added.iter().map(|dv| ((dv.at[0] * 10.0).round() as i64, dv.kind.to_string())).collect();
    got.sort();
    let x0 = SHEET_W + 4.0;
    let want: Vec<(i64, String)> =
        [("low_voltage_device", 0), ("pull_station", 1), ("low_voltage_device", 2), ("pull_station", 3), ("pull_station", 4)]
            .iter()
            .map(|(k, i)| (((x0 + 5.0 + 4.0 * f64::from(*i)) * 10.0).round() as i64, k.to_string()))
            .collect();
    assert_eq!(got, want, "{:#?}", found.added);
}

/// fix-lv-keyed-marks-beside-drawing: a legend's access point (a ring with four stubs round a
/// triangle) carries a speck its fill left at one corner of the triangle; the plan's copies have
/// theirs at another corner, or none. Each copy is found all the same. Before: the speck was a
/// piece of the drawing, and the copies without it in that place were none.
#[test]
fn a_fill_speck_in_a_legend_drawing_is_no_part_of_it() {
    let ap = |speck: Option<[f64; 4]>| -> Vec<Stroke> {
        let mut v = vec![
            Stroke::Round([0.0, 0.0, 0.07]),
            seg(0.0, 0.07, 0.0, 0.127),
            seg(0.0, -0.07, 0.0, -0.127),
            seg(0.07, 0.0, 0.127, 0.0),
            seg(-0.07, 0.0, -0.127, 0.0),
            seg(-0.047, 0.027, 0.047, 0.027),
            seg(0.047, 0.027, 0.0, -0.054),
            seg(0.0, -0.054, -0.047, 0.027),
        ];
        v.extend(speck.map(Stroke::Seg));
        v
    };
    let mut set = Set::new();
    set.sheet("QE-001", "legend", true, |set, x0| set.legend(x0, &[("WIRELESS ACCESS POINT", ap(Some([-0.042, 0.017, -0.032, 0.027])))]));
    set.sheet("QE-101", "plan", true, |set, x0| {
        set.room([x0 + 1.0, 2.0], [x0 + 30.0, 20.0]);
        set.draw(&ap(Some([0.032, 0.027, 0.042, 0.017])), [x0 + 6.0, 10.0], 0);
        set.draw(&ap(None), [x0 + 12.0, 10.0], 0);
    });
    let found = set.search(&shipped(), None);
    let got: Vec<&str> = found.added.iter().map(|dv| dv.kind.as_str()).collect();
    assert_eq!(got, ["wireless_access_point", "wireless_access_point"], "{:#?}", found.added);
}

/// fix-lv-keyed-marks-beside-drawing: a set of seven electrical plans whose low-voltage legend is
/// on a sheet of the landscape series (its own header names the low-voltage devices). The plans
/// the job holds never use up the legend pages read for a legend: its access points are found on
/// the low-voltage plan. Before: the first six plans filled the count and the legend sheet was
/// never read.
#[test]
fn many_plan_sheets_never_crowd_out_a_low_voltage_legend_page() {
    let mut set = Set::new();
    for i in 1..=7 {
        set.sheet(&format!("QE-10{i}"), "plan", true, |set, x0| {
            set.room([x0 + 1.0, 2.0], [x0 + 30.0, 20.0]);
        });
    }
    set.sheet("QL-1", "legend", true, |set, x0| {
        set.text([x0 + 1.0, 20.0], "SYMBOL");
        set.text([x0 + 1.6, 20.0], "DESCRIPTION - LOW VOLTAGE DEVICES");
        set.text([x0 + 1.6, 19.7], "WIRELESS ACCESS POINT");
        set.draw(&access_point(), [x0 + 1.2, 19.74], 0);
    });
    set.retag(&cadaddy_mepfix::printset::title_trade_discipline("L", "1ST FLOOR"), &[]);
    set.sheet("QL-2", "plan", true, |set, x0| {
        set.room([x0 + 1.0, 2.0], [x0 + 30.0, 20.0]);
        set.draw(&access_point(), [x0 + 6.0, 10.0], 0);
        set.draw(&access_point(), [x0 + 12.0, 14.0], 0);
    });
    set.retag(&cadaddy_mepfix::printset::title_trade_discipline("L", "LOW VOLTAGE PLAN - LEVEL 1"), &[]);
    let found = set.search(&shipped(), None);
    let got: Vec<(&str, &str)> = found.added.iter().map(|dv| (dv.sheet.as_str(), dv.kind.as_str())).collect();
    assert_eq!(got, [("QL-2", "wireless_access_point"), ("QL-2", "wireless_access_point")], "{:#?}", found.added);
    assert!(found.added.iter().all(|dv| dv.kind_source.starts_with("QL-1 legend: ")), "{:#?}", found.added);
}

// ─── Q6884: circuit labels set off their devices on leaders ─────────────────

/// Four receptacles along a wall 6 ft apart, each one's circuit printed as the panel's name over
/// the number on a leader drawn to it (Q6884): three labels printed under the next receptacle
/// along, so the nearest receptacle to each label is its neighbour; the fourth set far below, its
/// leader a plumb line ending in an arrowhead; a fifth's label 5 ft off to its side, its leader a
/// plain level line ending on the ring (no arrowhead: a leader because it ends on the symbol).
/// Each receptacle takes the label its leader ends on.
#[test]
fn a_circuit_label_on_a_leader_names_the_device_it_ends_on_not_the_nearest() {
    let mut set = Set::new();
    let mut spots: Vec<[f64; 2]> = Vec::new();
    set.sheet("E-101", "plan", true, |set, x0| {
        let (_, hi) = set.room([x0 + 2.0, 2.0], [x0 + 30.0, 20.0]);
        let y = hi[1] - 0.12;
        let xs: Vec<f64> = (0..4).map(|k| x0 + 6.0 + 0.75 * f64::from(k)).collect();
        for &x in &xs {
            set.circle([x, y], 0.055);
            set.bars([x, y], 0.035, 0.12, -0.052, true);
            spots.push([x, y]);
        }
        let stacked = |set: &mut Set, at: [f64; 2], number: &str| {
            set.text(at, "Q");
            set.text([at[0], at[1] - 0.14], number);
        };
        for (k, number) in ["1", "3", "5"].iter().enumerate() {
            let (here, next) = (xs[k], xs[k + 1]);
            stacked(set, [next - 0.03, y - 0.35], number);
            set.line([next - 0.06, y - 0.29], [here + 0.06, y - 0.07]);
        }
        // The fourth: 0.8" (6 ft) below, a plumb leader up to it, an arrowhead at its tip.
        let x = xs[3];
        stacked(set, [x - 0.03, y - 0.9], "7");
        set.line([x, y - 0.76], [x, y - 0.09]);
        set.s.execute("pline", &json!({"vertices": [[x - 0.02, y - 0.11], [x + 0.02, y - 0.11], [x, y - 0.07]], "closed": true})).unwrap();
        // The fifth, its label 0.6" to the right, a plain level line from it to the ring.
        let x = xs[3] + 1.5;
        set.circle([x, y], 0.055);
        set.bars([x, y], 0.035, 0.12, -0.052, true);
        spots.push([x, y]);
        stacked(set, [x + 0.6, y - 0.03], "9");
        set.line([x + 0.56, y - 0.02], [x + 0.07, y - 0.02]);
    });
    let found = set.search(&shipped(), None);
    let circuit = |p: [f64; 2]| {
        found.added.iter().find(|dv| (dv.at[0] - p[0]).hypot(dv.at[1] - p[1]) <= 0.01).map(|dv| dv.circuit.clone()).unwrap_or_else(|| "none".into())
    };
    let got: Vec<String> = spots.iter().map(|p| circuit(*p)).collect();
    assert_eq!(got, ["Q-1", "Q-3", "Q-5", "Q-7", "Q-9"], "{:#?}", found.added);
    assert_eq!((found.circuits_by_leader, found.circuits_by_distance, found.circuit_labels_unread), (5, 0, 0));
}

/// Without a leader a circuit label is the nearest device's within its reach on paper (Q6884:
/// printed a foot or three off it, past three of the symbol's sizes), one label to one device: two
/// receptacles 6 ft apart, each label 5 ft under its own; a third label 2" (16 ft) off any names
/// none.
#[test]
fn a_circuit_label_without_a_leader_names_the_nearest_device_within_its_reach() {
    let mut set = Set::new();
    let mut spots: Vec<[f64; 2]> = Vec::new();
    set.sheet("E-101", "plan", true, |set, x0| {
        let (_, hi) = set.room([x0 + 2.0, 2.0], [x0 + 30.0, 20.0]);
        let y = hi[1] - 0.12;
        for (k, number) in ["11", "13"].iter().enumerate() {
            let x = x0 + 6.0 + 0.75 * k as f64;
            set.circle([x, y], 0.055);
            set.bars([x, y], 0.035, 0.12, -0.052, true);
            spots.push([x, y]);
            set.text([x - 0.03, y - 0.6], "Q");
            set.text([x - 0.06, y - 0.74], number);
        }
        set.text([x0 + 6.4, y - 2.6], "Q");
        set.text([x0 + 6.37, y - 2.74], "15");
    });
    let found = set.search(&shipped(), None);
    let circuit = |p: [f64; 2]| {
        found.added.iter().find(|dv| (dv.at[0] - p[0]).hypot(dv.at[1] - p[1]) <= 0.01).map(|dv| dv.circuit.clone()).unwrap_or_else(|| "none".into())
    };
    let got: Vec<String> = spots.iter().map(|p| circuit(*p)).collect();
    assert_eq!(got, ["Q-11", "Q-13"], "{:#?}", found.added);
    assert_eq!((found.circuits_by_leader, found.circuits_by_distance, found.circuit_labels_unread), (0, 2, 1));
}
