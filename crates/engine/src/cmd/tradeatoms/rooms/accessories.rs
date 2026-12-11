//! Where a toilet accessory goes (Q6795): on a wall face of its room, beside the fixture its
//! kind is set by, at its mounting height; never in the middle of the room.
//!
//! An accessory's kind (`grab bar`, `tissue holder`, `shower rod`…) comes from its submittal page
//! (the facts' scope) or its own words, matched to the rules' kinds (`specialties.
//! accessory_kinds`). Each kind lists the places it goes, tried in order: the fixture it is set
//! by (a water closet, a tub, a lavatory) and which wall of it: `side` (the wall square to the
//! fixture's back, beside it, at a distance out from the back wall), `back` (the wall behind it,
//! over or beside it), `opposite` (the wall it faces) or `front` (across its open side: a shower
//! rod from end wall to end wall). The fixtures are the model's plumbing fixtures (placed from
//! the plans); the walls are the built walls, each piece laid on the face toward its fixture,
//! its body out from it by its depth.
//!
//! Its height is the sheets' mounting-height note naming its kind (the mounting list's
//! `TOILET PAPER DISPENSERS … = 24"`; an accessible room takes the note's accessible height),
//! else the kind's rule (ADA 603 to 609, trade practice), measured to its datum (top, centre or
//! bottom). A room with none of the fixtures its kind is set by takes it on the room's longest
//! wall. Every piece says where it went and why (the place, the rule, the height's source).

use super::*;
use cadaddy_mepfix::key;

pub(super) mod unitfinish;

/// Most fixtures and walls looked at; most places one kind lists.
const MAX_FIXTURES: usize = 100_000;
const MAX_WALLS: usize = 200_000;
const MAX_PLACES: usize = 8;

/// A plumbing fixture of the model as an accessory is set by it.
#[derive(Clone, Debug)]
pub(super) struct Fixture {
    pub level: String,
    /// Its kind by the rules (`water closet`, `tub`), and its own words.
    pub kind: String,
    pub text: String,
    /// All its words (type, schedule row, description, remarks) and its tag (`P-3`).
    pub words: String,
    pub mark: String,
    pub handle: Handle,
    /// Its body's bottom and top.
    pub z0: f64,
    pub z1: f64,
    /// The walls its unit comes with (Q6850): how many, how tall (inches), and why that height.
    pub surround: Option<(u32, f64, String)>,
    /// The room it says it stands in (its `room` property: the room's number), if one.
    pub room: String,
    pub lo: Vec2,
    pub hi: Vec2,
    pub accessible: bool,
}

impl Fixture {
    fn centre(&self) -> Vec2 {
        (self.lo + self.hi) * 0.5
    }
}

/// A fixture kind of the rules: its words, how its back wall is found and its usual size.
#[derive(Clone, Debug)]
struct FixtureKind {
    kind: String,
    words: Vec<String>,
    long_back: bool,
    size_in: (f64, f64),
}

/// Where a kind goes (one of its `places`).
#[derive(Clone, Debug, Default)]
struct Place {
    at: String,
    wall: String,
    from_back_in: Option<f64>,
    front_in: Option<f64>,
    along_in: f64,
    max_in: Option<f64>,
}

/// An accessory kind of the rules.
#[derive(Clone, Debug, Default)]
pub(super) struct Kind {
    pub kind: String,
    words: Vec<String>,
    min_len_in: Option<f64>,
    max_len_in: Option<f64>,
    places: Vec<Place>,
    height_in: f64,
    ada_height_in: Option<f64>,
    datum: String,
    note_words: Vec<String>,
    /// Length along the wall, depth out from it, height (inches).
    size_in: (f64, f64, f64),
    accessible_first: bool,
    /// One a room, not one a fixture (a towel dispenser, a hand dryer): a print schedule's row
    /// takes one per room of it (Q6798).
    per_room: bool,
    why: String,
}

impl Kind {
    /// The fixture kinds it is set by, in its places' order (each once).
    pub(super) fn set_by(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for p in &self.places {
            if !out.contains(&p.at.as_str()) {
                out.push(p.at.as_str());
            }
        }
        out
    }
    pub(super) fn per_room(&self) -> bool {
        self.per_room
    }
    pub(super) fn accessible_first(&self) -> bool {
        self.accessible_first
    }
    pub(super) fn why(&self) -> &str {
        &self.why
    }
}

fn upper_words(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_ascii_uppercase).take(32).collect()
}

fn num(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(Value::as_f64).filter(|x| x.is_finite())
}

/// Its words padded with spaces, punctuation as spaces: whole words and phrases are found
/// with `contains(" WORD ")`.
pub(super) fn padded(t: &str) -> String {
    format!(" {} ", t.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "))
}

fn names(p: &str, words: &[String]) -> bool {
    words.iter().any(|w| {
        let w = padded(w);
        !w.trim().is_empty() && p.contains(&w)
    })
}

fn fixture_kinds(r: &Rules) -> Vec<FixtureKind> {
    r.list("specialties.fixture_kinds")
        .iter()
        .take(32)
        .filter_map(|v| {
            let s = v.get("size_in").and_then(Value::as_array);
            let n = |i: usize| s.and_then(|a| a.get(i)).and_then(Value::as_f64).filter(|x| x.is_finite() && *x > 0.0);
            Some(FixtureKind {
                kind: v.get(key::KIND)?.as_str()?.to_string(),
                words: upper_words(v.get("words")),
                long_back: v.get("back").and_then(Value::as_str) == Some("long"),
                size_in: (n(0).unwrap_or(20.0), n(1).unwrap_or(20.0)),
            })
        })
        .collect()
}

pub(super) fn kinds(r: &Rules) -> Vec<Kind> {
    r.list("specialties.accessory_kinds")
        .iter()
        .take(64)
        .filter_map(|v| {
            let s = v.get("size_in").and_then(Value::as_array);
            let n = |i: usize, d: f64| s.and_then(|a| a.get(i)).and_then(Value::as_f64).filter(|x| x.is_finite() && *x > 0.0).unwrap_or(d);
            let places = v
                .get("places")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .take(MAX_PLACES)
                .filter_map(|p| {
                    Some(Place {
                        at: p.get("at")?.as_str()?.to_string(),
                        wall: p.get("wall")?.as_str()?.to_string(),
                        from_back_in: num(p, "from_back_in"),
                        front_in: num(p, "front_in"),
                        along_in: num(p, "along_in").unwrap_or(0.0),
                        max_in: num(p, "max_in"),
                    })
                })
                .collect();
            Some(Kind {
                kind: v.get(key::KIND)?.as_str()?.to_string(),
                words: upper_words(v.get("words")),
                min_len_in: num(v, "min_len_in"),
                max_len_in: num(v, "max_len_in"),
                places,
                height_in: num(v, "height_in").unwrap_or(48.0),
                ada_height_in: num(v, "ada_height_in"),
                datum: v.get("datum").and_then(Value::as_str).unwrap_or("centre").to_string(),
                note_words: upper_words(v.get("note_words")),
                size_in: (n(0, 6.0), n(1, 4.0), n(2, 6.0)),
                accessible_first: v.get("accessible_first").and_then(Value::as_bool).unwrap_or(false),
                per_room: v.get("per").and_then(Value::as_str) == Some("room"),
                why: v.get("why").and_then(Value::as_str).unwrap_or_default().to_string(),
            })
        })
        .collect()
}

/// Every accessory kind's words (each once), for sorting a schedule's rows by trade (Q6798).
pub(super) fn all_words(r: &Rules) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in kinds(r).into_iter().flat_map(|k| k.words) {
        if !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

/// The kind of a name whose length range takes `len_in` (a grab bar's 42 in side wall bar).
pub(super) fn kind_sized<'a>(ks: &'a [Kind], name: &str, len_in: f64) -> Option<&'a Kind> {
    ks.iter().find(|k| k.kind == name && k.min_len_in.is_none_or(|m| len_in >= m) && k.max_len_in.is_none_or(|m| len_in < m))
}

/// A length in inches its item names (`GB 36`, `PFGB18BS4`): the first run of digits from 12 to
/// 60 in it, for a kind sized by length (a grab bar's).
fn length_in(item: &str) -> Option<f64> {
    let mut run = String::new();
    for c in item.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_digit() {
            run.push(c);
            continue;
        }
        if let Ok(n) = run.parse::<f64>()
            && run.len() <= 2
            && (12.0..=60.0).contains(&n)
        {
            return Some(n);
        }
        run.clear();
    }
    None
}

/// The rules' kind an accessory is: the one its scope names (its submittal page's), else the
/// first whose words its item names; of a kind with several sizes, the one its length fits. The
/// kind with no words is the catch-all.
pub(super) fn kind_of<'a>(ks: &'a [Kind], scope: &str, item: &str) -> Option<&'a Kind> {
    let named = scope.rsplit_once('(').and_then(|(_, k)| k.strip_suffix(')')).map(str::trim).filter(|k| !k.is_empty()).map(str::to_string);
    let p = padded(&format!("{item} {scope}"));
    // (a plural names its kind too: `HAND DRYERS`, Q6798)
    let p = format!("{p}{}", super::super::super::accsched::singular(&p));
    let name = named.or_else(|| ks.iter().find(|k| names(&p, &k.words)).map(|k| k.kind.clone()));
    let len = length_in(item);
    let fits = |k: &Kind| match len {
        Some(l) => k.min_len_in.is_none_or(|m| l >= m) && k.max_len_in.is_none_or(|m| l < m),
        None => k.min_len_in.is_none() && k.max_len_in.is_none(),
    };
    match name {
        Some(n) => {
            let same: Vec<&Kind> = ks.iter().filter(|k| k.kind == n).collect();
            same.iter().find(|k| fits(k)).or_else(|| same.last()).copied()
        }
        None => ks.iter().find(|k| k.words.is_empty()),
    }
}

/// The model's plumbing fixtures, by the rules' fixture kinds (others left out).
pub(super) fn fixtures(d: &Drawing, r: &Rules) -> Vec<Fixture> {
    let fk = fixture_kinds(r);
    let acc = r.words("specialties.accessible_words");
    let mut out = Vec::new();
    for e in d.model.iter().filter(|e| super::super::super::wallgen::made_as(e).as_deref() == Some("device")).take(MAX_ELEMENTS) {
        let ps = props::read(&e.common.xdata);
        let kind = ps.get(key::KIND).map(Prop::text).unwrap_or_default();
        if !kind.eq_ignore_ascii_case("plumbing_fixture") && !kind.eq_ignore_ascii_case("plumbing fixture") {
            continue;
        }
        // What it is: its type as read (`water closet P-1`), else its schedule's words for it.
        let text = ["type", "fixture", "name", "description"].iter().filter_map(|k| ps.get(k).map(Prop::text)).collect::<Vec<_>>().join(" ");
        let p = padded(&text);
        let Some(k) = fk.iter().find(|k| names(&p, &k.words)) else { continue };
        let Some((lo, hi)) = super::super::super::fieldview::mesh_box(e) else { continue };
        let level = super::super::super::bspec::made_level(e).unwrap_or_default();
        let words = ["type", "fixture", "description", "remarks", "parts", "accessories"]
            .iter()
            .filter_map(|k| ps.get(k).map(Prop::text))
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(1_000)
            .collect();
        let number = |k: &str| ps.get(k).and_then(|p| p.text().trim().parse::<f64>().ok()).filter(|v| v.is_finite() && *v > 0.0);
        let surround = match (number("surround_walls"), number("surround_height_in")) {
            (Some(n), Some(h)) => {
                Some((n.round().clamp(1.0, 4.0) as u32, h, ps.get("surround_height_in").and_then(|p| p.note.clone()).unwrap_or_default()))
            }
            _ => None,
        };
        out.push(Fixture {
            level,
            kind: k.kind.clone(),
            accessible: names(&p, &acc),
            words,
            mark: ps.get(key::TYPE_MARK).map(Prop::text).unwrap_or_default().trim().to_string(),
            handle: e.handle,
            z0: lo[2],
            z1: hi[2],
            surround,
            text: text.chars().take(80).collect(),
            room: ps.get(key::ROOM).map(Prop::text).unwrap_or_default().trim().to_string(),
            lo: Vec2::new(lo[0], lo[1]),
            hi: Vec2::new(hi[0], hi[1]),
        });
        if out.len() >= MAX_FIXTURES {
            break;
        }
    }
    out
}

/// A flat vertical face of a built wall in plan: from `a` along `u` for `len`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Wall {
    a: Vec2,
    u: Vec2,
    len: f64,
    handle: Handle,
    /// Its bottom and top.
    z0: f64,
    z1: f64,
}

impl Wall {
    /// Its plan line (from `a` along `u` for its length), its wall, and its bottom and top.
    pub(super) fn line(&self) -> (Vec2, Vec2, f64, Handle, f64, f64) {
        (self.a, self.u, self.len, self.handle, self.z0, self.z1)
    }
}

/// Most faces of one wall looked at.
const MAX_WALL_FACES: usize = 4_096;

/// The built walls' vertical faces, by level (each face of each wall's mesh that stands up: a
/// wall built of boxes, round a corner or round a whole room, all its faces).
pub(super) fn walls(d: &Drawing) -> BTreeMap<String, Vec<Wall>> {
    let mut out: BTreeMap<String, Vec<Wall>> = BTreeMap::new();
    let mut n = 0usize;
    for e in d.model.iter().filter(|e| super::super::super::wallgen::made_as(e).as_deref() == Some("wall")).take(MAX_WALLS) {
        let EntityKind::Mesh(own) = &e.kind else { continue };
        // Its body without the cuts of things set through it (Q6989): they are laid round.
        let filled = super::super::walls::recut::layout_mesh(e);
        let m = filled.as_ref().unwrap_or(own);
        let level = super::super::super::bspec::made_level(e).unwrap_or_default().to_ascii_lowercase();
        for f in m.faces.iter().take(MAX_WALL_FACES) {
            let pts: Vec<Vec3> = f.v.iter().take(64).filter_map(|i| m.vertices.get(*i as usize).copied()).filter(|p| p.is_finite()).collect();
            if pts.len() < 3 {
                continue;
            }
            let (zlo, zhi) = pts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |a, p| (a.0.min(p.z), a.1.max(p.z)));
            if zhi - zlo < 1e-6 {
                continue;
            }
            // Its plan points on one line: the two farthest apart, the rest on the line between.
            let plan: Vec<Vec2> = pts.iter().map(|p| Vec2::new(p.x, p.y)).collect();
            let Some((a, b)) = plan.iter().flat_map(|p| plan.iter().map(move |q| (*p, *q))).max_by(|x, y| x.0.dist(x.1).total_cmp(&y.0.dist(y.1)))
            else {
                continue;
            };
            let len = a.dist(b);
            if !(len > 1e-6 && len.is_finite()) {
                continue;
            }
            let u = (b - a) * (1.0 / len);
            if plan.iter().any(|p| (*p - a).dot(u.perp()).abs() > 1e-3 * len.max(1.0)) {
                continue;
            }
            out.entry(level.clone()).or_default().push(Wall { a, u, len, handle: e.handle, z0: zlo, z1: zhi });
            n += 1;
        }
        if n >= MAX_WALLS * 8 {
            break;
        }
    }
    out
}

/// A wall face as a piece is laid on it: a point of it, its direction, its normal into the
/// room, and its length range along the direction from the point.
#[derive(Clone, Copy, Debug)]
struct Face {
    o: Vec2,
    u: Vec2,
    n: Vec2,
    s0: f64,
    s1: f64,
    wall: Option<Handle>,
}

impl Face {
    /// A wall face, its normal toward a point.
    fn of(w: &Wall, toward: Vec2) -> Face {
        let n = w.u.perp();
        let n = if (toward - w.a).dot(n) >= 0.0 { n } else { n * -1.0 };
        Face { o: w.a, u: w.u, n, s0: 0.0, s1: w.len, wall: Some(w.handle) }
    }
    fn s(&self, p: Vec2) -> f64 {
        (p - self.o).dot(self.u)
    }
    /// How far a point stands out from it (into the room: positive).
    fn out(&self, p: Vec2) -> f64 {
        (p - self.o).dot(self.n)
    }
    /// The point of it nearest `p`.
    fn foot(&self, p: Vec2) -> Vec2 {
        p - self.n * self.out(p)
    }
    fn covers(&self, s: f64, slack: f64) -> bool {
        s >= self.s0 - slack && s <= self.s1 + slack
    }
}

/// A fixture as its accessories are set by it: its back face, its width along it and its centre
/// there, how far its front stands out, and the faces square to its back beside it (nearest
/// first).
struct Frame {
    back: Face,
    width: f64,
    centre_s: f64,
    front: f64,
    sides: Vec<Face>,
}

/// The fixture's frame among its level's walls.
fn frame(f: &Fixture, fk: &[FixtureKind], walls: &[Wall], k: f64, reach_in: f64) -> Option<Frame> {
    let c = f.centre();
    let (lx, ly) = (f.hi.x - f.lo.x, f.hi.y - f.lo.y);
    let fkind = fk.iter().find(|x| x.kind == f.kind);
    let long = if lx >= ly { Vec2::new(1.0, 0.0) } else { Vec2::new(0.0, 1.0) };
    let extent = |n: Vec2| n.x.abs() * lx + n.y.abs() * ly;
    let pick = |want_long: bool| {
        walls
            .iter()
            .filter(|w| !want_long || w.u.dot(long).abs() > 0.9)
            .filter_map(|w| {
                let face = Face::of(w, c);
                let half = extent(face.n) / 2.0;
                let gap = face.out(c) - half;
                (face.covers(face.s(c), 2.0 * k) && gap > -4.0 * k && gap < 18.0 * k).then_some((gap, face))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|x| x.1)
    };
    let back = if fkind.is_some_and(|x| x.long_back) { pick(true).or_else(|| pick(false)) } else { pick(false) }?;
    // Its size from its body, else the usual one where the body is under half of it.
    let (usual_w, usual_d) = fkind.map_or((20.0, 20.0), |x| x.size_in);
    let body_w = extent(back.u);
    let body_d = extent(back.n);
    let width = if body_w >= 0.5 * usual_w * k { body_w } else { usual_w * k };
    let depth = if body_d >= 0.5 * usual_d * k { body_d } else { usual_d * k };
    let near = back.out(c) - body_d / 2.0;
    let front = near.max(0.0) + depth;
    let centre_s = back.s(c);
    let reach = reach_in * k;
    let mut sides: Vec<(f64, Face)> = walls
        .iter()
        .filter(|w| w.u.dot(back.u).abs() < 0.2)
        .filter_map(|w| {
            let face = Face::of(w, c);
            let gap = face.out(c) - width / 2.0;
            // Beside it: the face runs out from its back past the fixture's middle.
            let s_mid = face.s(back.foot(c) + back.n * (front / 2.0));
            (gap > -2.0 * k && gap < reach && face.covers(s_mid, 2.0 * k)).then_some((gap, face))
        })
        .collect();
    sides.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some(Frame { back, width, centre_s, front, sides: sides.into_iter().map(|x| x.1).take(4).collect() })
}

/// Where one piece goes: the face it is on, its middle on the face, and whether it spans the
/// face between two points (a rod: its ends).
struct Spot {
    face: Face,
    at: Vec2,
    span: Option<(Vec2, Vec2)>,
    how: String,
}

/// The spot for one of a kind's places by a fixture's frame.
fn spot(pl: &Place, fr: &Frame, walls: &[Wall], k: f64) -> Option<Spot> {
    let base = fr.back.o + fr.back.u * fr.centre_s;
    let out_from_back = || match (pl.from_back_in, pl.front_in) {
        (Some(x), _) => x * k,
        (None, Some(f)) => fr.front + f * k,
        (None, None) => fr.front / 2.0,
    };
    match pl.wall.as_str() {
        "side" => {
            let x = out_from_back();
            let q = base + fr.back.n * x;
            let face = fr.sides.iter().find(|f| f.covers(f.s(q), 0.0))?;
            Some(Spot {
                face: *face,
                at: face.foot(q),
                span: None,
                how: format!("on the wall beside the {}, {} in out from the wall behind it", pl.at, num_text((x / k).round())),
            })
        }
        "back" => {
            // Off its middle away from the nearest side wall (a rear grab bar's long end to the
            // open side).
            let away = fr.sides.first().map_or(1.0, |f| if f.n.dot(fr.back.u) >= 0.0 { 1.0 } else { -1.0 });
            // Off the end of its wall's face that way (a wall run on in another element), the
            // other way; else as far as the face goes.
            let off = pl.along_in * k;
            let (b0, b1) = (fr.back.s0.min(fr.back.s1), fr.back.s0.max(fr.back.s1));
            let s = [fr.centre_s + away * off, fr.centre_s - away * off]
                .into_iter()
                .find(|s| fr.back.covers(*s, 0.0))
                .or_else(|| fr.back.covers(fr.centre_s, 0.0).then(|| (fr.centre_s + away * off).clamp(b0, b1)))?;
            let at = fr.back.o + fr.back.u * s;
            Some(Spot { face: fr.back, at, span: None, how: format!("on the wall behind the {}", pl.at) })
        }
        "opposite" => {
            let c = base + fr.back.n * (fr.front / 2.0);
            let max = pl.max_in.unwrap_or(120.0) * k;
            let face = walls
                .iter()
                .filter(|w| w.u.dot(fr.back.u).abs() > 0.95)
                .map(|w| Face::of(w, c))
                .filter(|f| f.n.dot(fr.back.n) < -0.9 && f.covers(f.s(c), 0.0))
                .map(|f| (f.out(c) + fr.front / 2.0, f))
                .filter(|(d, _)| *d > fr.front && *d <= max)
                .min_by(|a, b| a.0.total_cmp(&b.0))?
                .1;
            Some(Spot { face, at: face.foot(c), span: None, how: format!("on the wall facing the {}", pl.at) })
        }
        "front" => {
            let x = out_from_back();
            let mid = base + fr.back.n * x;
            let half = fr.width / 2.0;
            // From end wall to end wall where they close its ends (within 12 in), else its width.
            let end = |dir: f64| {
                let p = mid + fr.back.u * (dir * half);
                fr.sides
                    .iter()
                    .filter(|f| f.n.dot(fr.back.u) * dir < 0.0)
                    .map(|f| (f.out(p), f))
                    .filter(|(d, _)| d.abs() <= 12.0 * k)
                    .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
                    .map_or(p, |(_, f)| f.foot(p))
            };
            let (a, b) = (end(-1.0), end(1.0));
            Some(Spot {
                face: fr.back,
                at: (a + b) * 0.5,
                span: Some((a, b)),
                how: format!("across the {}'s open side, end wall to end wall", pl.at),
            })
        }
        _ => None,
    }
}

/// The mounting height of a kind (inches above the floor, to its datum), and its source: the
/// sheets' note naming it (the accessible height in an accessible room), else the rule.
fn height_of(kind: &Kind, notes: &[cadaddy_walk3d::MountNote], accessible: bool) -> (f64, String, String) {
    let note = notes.iter().take(2_000).find(|n| names(&padded(&n.subject), &kind.note_words));
    if let Some(n) = note {
        let h = if accessible { n.ada_inches.or(n.inches) } else { n.inches.or(n.ada_inches) };
        if let Some(h) = h.filter(|h| h.is_finite() && *h > 0.0) {
            let datum = if n.datum.trim().is_empty() { kind.datum.clone() } else { n.datum.clone() };
            return (h, datum, format!("sheet {}: {}", n.sheet, n.text.chars().take(120).collect::<String>()));
        }
    }
    let h = if accessible { kind.ada_height_in.unwrap_or(kind.height_in) } else { kind.height_in };
    (h, kind.datum.clone(), format!("rule: {}", kind.why))
}

/// Most fixtures looked at for one room's stall layout.
const MAX_STALLS: usize = 64;

/// Toilet partitions' sizes and heights, inches (rules `specialties.partition_*`).
pub(super) struct PartitionRule {
    depth_in: f64,
    bottom_in: f64,
    height_in: f64,
    thick_in: f64,
    end_half_in: f64,
    wall_reach_in: f64,
    screen_depth_in: f64,
    screen_bottom_in: f64,
    screen_height_in: f64,
    pub why: String,
    pub screen_why: String,
}

impl PartitionRule {
    pub(super) fn of(r: &Rules) -> PartitionRule {
        let n = |k: &str, d: f64| {
            let v = r.num(&format!("specialties.partition_{k}"), d);
            if v.is_finite() && v > 0.0 { v } else { d }
        };
        let w = |k: &str| r.text(&format!("specialties.partition_{k}"));
        PartitionRule {
            depth_in: n("depth_in", 60.0),
            bottom_in: n("bottom_in", 12.0),
            height_in: n("height_in", 58.0),
            thick_in: n("thick_in", 1.0),
            end_half_in: n("end_half_in", 18.0),
            wall_reach_in: n("wall_reach_in", 48.0),
            screen_depth_in: n("screen_depth_in", 18.0),
            screen_bottom_in: n("screen_bottom_in", 12.0),
            screen_height_in: n("screen_height_in", 48.0),
            why: w("why"),
            screen_why: w("screen_why"),
        }
    }
}

/// One toilet compartment or urinal screen laid out: its panels, what it is and where.
pub(super) struct Stall {
    pub blocks: Vec<Block>,
    pub screen: bool,
    pub position: String,
    pub wall: Option<Handle>,
}

/// One accessory placed in a room: the piece's body and what it says about where it went.
pub(super) struct Placed {
    pub block: Block,
    pub position: String,
    pub height: String,
    pub wall: Option<Handle>,
    pub by_fixture: bool,
}

/// Everything the accessories of a build are placed among.
pub(super) struct Among<'a> {
    pub fixtures: &'a [Fixture],
    pub walls: &'a BTreeMap<String, Vec<Wall>>,
    pub notes: &'a [cadaddy_walk3d::MountNote],
    fk: Vec<FixtureKind>,
    reach_in: f64,
}

impl<'a> Among<'a> {
    pub(super) fn new(
        r: &Rules,
        fixtures: &'a [Fixture],
        walls: &'a BTreeMap<String, Vec<Wall>>,
        notes: &'a [cadaddy_walk3d::MountNote],
    ) -> Among<'a> {
        Among { fixtures, walls, notes, fk: fixture_kinds(r), reach_in: r.num("specialties.fixture_reach_in", 30.0) }
    }

    /// The fixtures of a room: on its level, inside its outline or saying they are in it (its
    /// number: a unit's bath outside the outline the room was traced as).
    pub(super) fn in_room(&self, rm: &RoomEl) -> Vec<&'a Fixture> {
        let number = rm.number.trim();
        self.fixtures
            .iter()
            .filter(|f| {
                f.level.eq_ignore_ascii_case(&rm.level)
                    && ((!number.is_empty() && f.room.eq_ignore_ascii_case(number)) || cadaddy_geom::point_in_polygon(&rm.outline, f.centre()))
            })
            .collect()
    }

    /// The wall faces by a room (its box and 2 ft round it).
    pub(super) fn room_walls(&self, rm: &RoomEl, k: f64) -> Vec<Wall> {
        let (lo, hi) = rm.outline.iter().fold((Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY)), |a, p| {
            (Vec2::new(a.0.x.min(p.x), a.0.y.min(p.y)), Vec2::new(a.1.x.max(p.x), a.1.y.max(p.y)))
        });
        let m = 24.0 * k;
        self.walls
            .get(&rm.level.to_ascii_lowercase())
            .into_iter()
            .flatten()
            .filter(|w| {
                let b = w.a + w.u * w.len;
                w.a.x.min(b.x) <= hi.x + m && w.a.x.max(b.x) >= lo.x - m && w.a.y.min(b.y) <= hi.y + m && w.a.y.max(b.y) >= lo.y - m
            })
            .copied()
            .collect()
    }

    /// The toilet compartments and urinal screens of a room by its stall layout (Q6798): a room
    /// with two water closets or more, or one beside a urinal (a single-user room's walls are its
    /// compartment: none). The fixtures standing on one wall line, in order along it, are split
    /// half way between neighbours; each water closet's compartment runs from its back wall out
    /// its depth, a side panel at each split it owns (the one to its right; the one to its left
    /// beside a urinal) and at an open end (no wall within reach there: half a compartment's
    /// width out), its front (pilasters, panels and door) across its whole width. Two urinals side
    /// by side get a screen between them; a urinal by a compartment has its panel. Sizes and
    /// heights are the rules' (`specialties.partition_*`: IPC 405.3.4 and 405.3.5, ADA 604.8).
    pub(super) fn stalls(&self, rm: &RoomEl, pr: &PartitionRule, k: f64) -> Vec<Stall> {
        let here = self.in_room(rm);
        let wcs = here.iter().filter(|f| f.kind == "water closet").count();
        let urinals = here.iter().filter(|f| f.kind == "urinal").count();
        if wcs == 0 || wcs + urinals < 2 {
            return Vec::new();
        }
        let walls = self.room_walls(rm, k);
        let framed: Vec<(&Fixture, Frame)> = here
            .iter()
            .copied()
            .filter(|f| f.kind == "water closet" || f.kind == "urinal")
            .take(MAX_STALLS)
            .filter_map(|f| frame(f, &self.fk, &walls, k, self.reach_in).map(|fr| (f, fr)))
            .collect();
        // The fixtures on one wall line: their back faces face the same way, on one line.
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for (i, (_, fr)) in framed.iter().enumerate() {
            let line = groups.iter_mut().find(|g| {
                g.first().and_then(|j| framed.get(*j)).is_some_and(|(_, o)| o.back.n.dot(fr.back.n) > 0.99 && o.back.out(fr.back.o).abs() < 6.0 * k)
            });
            match line {
                Some(g) => g.push(i),
                None => groups.push(vec![i]),
            }
        }
        let (z0, z1) = (rm.z + pr.bottom_in * k, rm.z + (pr.bottom_in + pr.height_in) * k);
        let (sz0, sz1) = (rm.z + pr.screen_bottom_in * k, rm.z + (pr.screen_bottom_in + pr.screen_height_in) * k);
        let t = pr.thick_in * k;
        let mut out = Vec::new();
        for g in groups {
            let Some(face) = g.first().and_then(|j| framed.get(*j)).map(|(_, fr)| fr.back) else { continue };
            let s_of = |fr: &Frame| face.s(fr.back.o + fr.back.u * fr.centre_s);
            let mut line: Vec<(&Fixture, &Frame, f64)> = g.iter().filter_map(|j| framed.get(*j)).map(|(f, fr)| (*f, fr, s_of(fr))).collect();
            line.sort_by(|a, b| a.2.total_cmp(&b.2));
            if !line.iter().any(|(f, _, _)| f.kind == "water closet") || line.len() < 2 {
                continue;
            }
            let at = |s: f64, out: f64| face.o + face.u * s + face.n * out;
            for (i, (f, fr, s)) in line.iter().enumerate() {
                let prev = if i > 0 { line.get(i - 1) } else { None };
                let next = line.get(i + 1);
                if f.kind == "urinal" {
                    if let Some((nf, _, ns)) = next
                        && nf.kind == "urinal"
                    {
                        let m = (s + ns) / 2.0;
                        out.push(Stall {
                            blocks: vec![Block::new(at(m, 0.0), at(m, pr.screen_depth_in * k), t, sz0, sz1)],
                            screen: true,
                            position: format!(
                                "between two urinals on one wall, {} in out from it (rule: {})",
                                num_text(pr.screen_depth_in),
                                pr.screen_why
                            ),
                            wall: face.wall,
                        });
                    }
                    continue;
                }
                // Its ends along the wall: half way to a neighbour, else a wall closing that end
                // within reach, else half a compartment out (with a panel).
                let end = |dir: f64, nb: Option<&(&Fixture, &Frame, f64)>| -> (f64, bool, bool) {
                    if let Some((_, _, ns)) = nb {
                        return ((s + ns) / 2.0, true, false);
                    }
                    let wall = fr
                        .sides
                        .iter()
                        .filter(|w| w.n.dot(face.u) * dir < 0.0)
                        .map(|w| face.s(w.o))
                        .filter(|ws| (ws - s) * dir > 0.0 && (ws - s).abs() <= pr.wall_reach_in * k)
                        .min_by(|a, b| (a - s).abs().total_cmp(&(b - s).abs()));
                    match wall {
                        Some(ws) => (ws, false, true),
                        None => (s + dir * pr.end_half_in * k, false, false),
                    }
                };
                let (l, l_nb, l_wall) = end(-1.0, prev);
                let (r, r_nb, r_wall) = end(1.0, next);
                let depth = pr.depth_in * k;
                let mut blocks = Vec::new();
                // The left split's panel is its own beside a urinal (no compartment there).
                if (l_nb && prev.is_some_and(|(pf, _, _)| pf.kind == "urinal")) || (!l_nb && !l_wall) {
                    blocks.push(Block::new(at(l, 0.0), at(l, depth), t, z0, z1));
                }
                if r_nb || !r_wall {
                    blocks.push(Block::new(at(r, 0.0), at(r, depth), t, z0, z1));
                }
                blocks.push(Block::new(at(l, depth), at(r, depth), t, z0, z1));
                out.push(Stall {
                    blocks,
                    screen: false,
                    position: format!(
                        "compartment {} in wide by {} in deep round the water closet ({}), {} fixtures on its wall (rule: {})",
                        num_text(((r - l) / k).round()),
                        num_text(pr.depth_in),
                        f.text.trim(),
                        line.len(),
                        pr.why
                    ),
                    wall: face.wall,
                });
            }
        }
        out
    }

    /// Place one accessory of `kind` in a room; `nth` spreads a room's pieces with no fixture
    /// along its longest wall.
    pub(super) fn place(&self, kind: &Kind, rm: &RoomEl, accessible: bool, nth: usize, k: f64) -> Placed {
        self.place_at(kind, rm, accessible, 0, nth, k, None)
    }

    /// [`Among::place`] by the fixture `skip` of those its kind is set by in the room (the second
    /// water closet's tissue holder: 1), at the height `height` gives (inches, the part it is
    /// measured to or empty for its kind's, its source: a schedule row's own words, Q6798) else
    /// its kind's.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn place_at(
        &self,
        kind: &Kind,
        rm: &RoomEl,
        accessible: bool,
        skip: usize,
        nth: usize,
        k: f64,
        height: Option<(f64, String, String)>,
    ) -> Placed {
        let walls = self.room_walls(rm, k);
        let walls = walls.as_slice();
        let here = self.in_room(rm);
        let (h_in, datum, h_src) = match height {
            Some((h, datum, src)) if h.is_finite() && h > 0.0 => (h, if datum.is_empty() { kind.datum.clone() } else { datum }, src),
            _ => height_of(kind, self.notes, accessible),
        };
        let (len, depth, tall) = kind.size_in;
        let (len, tall) = (len * k, tall * k);
        let depth = depth * k;
        let z = rm.z + h_in * k;
        let z0 = match datum.as_str() {
            "top" => z - tall,
            "bottom" => z,
            _ => z - tall / 2.0,
        };
        let height = format!("{} in to its {datum} ({h_src})", num_text(h_in));
        for pl in &kind.places {
            let mut of_kind: Vec<&Fixture> = here.iter().copied().filter(|f| f.kind == pl.at).collect();
            if kind.accessible_first {
                of_kind.sort_by_key(|f| !f.accessible);
            }
            for f in of_kind.into_iter().skip(skip).take(16) {
                let Some(fr) = frame(f, &self.fk, walls, k, self.reach_in) else { continue };
                let Some(sp) = spot(pl, &fr, walls, k) else { continue };
                let off = sp.face.n * (depth / 2.0);
                let block = match sp.span {
                    Some((a, b)) => Block::new(a + off, b + off, depth, z0, z0 + tall),
                    None => {
                        let half = sp.face.u * (len / 2.0);
                        Block::new(sp.at + off - half, sp.at + off + half, depth, z0, z0 + tall)
                    }
                };
                return Placed {
                    block,
                    position: format!("{} ({}; rule: {})", sp.how, f.text.trim(), kind.why),
                    height,
                    wall: sp.face.wall,
                    by_fixture: true,
                };
            }
        }
        // No fixture it is set by (or no wall by it): on the room's longest wall face (a built
        // wall's face whose room side is in the room), else its outline's longest side; the
        // room's pieces side by side.
        let face = longest_face(rm, walls, k);
        let l = face.s1 - face.s0;
        let mid = face.o + face.u * ((face.s0 + face.s1) / 2.0);
        let step = len.max(6.0 * k) + 6.0 * k;
        let room = ((l - len) / 2.0).max(0.0);
        let s = (nth as f64 * step - room).min(room);
        let at = mid + face.u * s;
        let off = face.n * (depth / 2.0);
        let half = face.u * (len / 2.0);
        let mut ats: Vec<&str> = kind.places.iter().map(|p| p.at.as_str()).collect();
        ats.dedup();
        let what = ats.join(" or ");
        let present = here.iter().any(|f| ats.contains(&f.kind.as_str()));
        Placed {
            block: Block::new(at + off - half, at + off + half, depth, z0, z0 + tall),
            position: if present {
                format!("on the room's longest wall: no wall beside or behind its {what} in the model that its rule can use ({})", kind.why)
            } else {
                format!("on the room's longest wall: the model has no {what} in the room ({})", kind.why)
            },
            height,
            wall: face.wall,
            by_fixture: false,
        }
    }

    /// A run of casework or a countertop `len` long and `depth` deep, from `z0` to `z1`, on a
    /// room's longest wall face (Q6798): the room's `nth` run along it, from the room's corner;
    /// the length of the face along the room too.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn run_on_wall(&self, rm: &RoomEl, len: f64, depth: f64, z0: f64, z1: f64, nth: usize, k: f64) -> (Block, Option<Handle>, f64) {
        let walls = self.room_walls(rm, k);
        let face = longest_face(rm, &walls, k);
        // The face where it runs along the room (its outline's span along the face): a wall face
        // runs on past the room into the walls at its ends.
        let (olo, ohi) = rm.outline.iter().map(|p| face.s(*p)).fold((f64::INFINITY, f64::NEG_INFINITY), |a, s| (a.0.min(s), a.1.max(s)));
        let (lo, hi) = if olo.is_finite() && ohi.is_finite() { (face.s0.max(olo), face.s1.min(ohi)) } else { (face.s0, face.s1) };
        let (lo, hi) = if hi > lo { (lo, hi) } else { (face.s0, face.s1) };
        let l = (hi - lo).max(0.0);
        let len = len.min(l).max(1e-6);
        // From the room's corner, the room's runs one after another.
        let step = len + 12.0 * k;
        let a = (lo + nth as f64 * step).min(hi - len).max(lo);
        let off = face.n * (depth / 2.0);
        let (p, q) = (face.o + face.u * a, face.o + face.u * (a + len));
        (Block::new(p + off, q + off, depth, z0, z1), face.wall, l)
    }
}

/// A room's longest wall face (a built wall's face whose room side is in the room, no face of the
/// same wall line just in front of it), else its outline's longest side.
fn longest_face(rm: &RoomEl, walls: &[Wall], k: f64) -> Face {
    let inside = |p: Vec2| cadaddy_geom::point_in_polygon(&rm.outline, p);
    let face = walls
        .iter()
        .filter_map(|w| {
            let mid = w.a + w.u * (w.len / 2.0);
            let f = [w.u.perp(), w.u.perp() * -1.0].into_iter().find(|n| inside(mid + *n * (6.0 * k)))?;
            // The room's face of its wall: no face of the same wall line just in front of it.
            let covered = walls.iter().any(|g| {
                let gm = g.a + g.u * (g.len / 2.0);
                let ahead = (gm - mid).dot(f);
                g.u.dot(w.u).abs() > 0.99 && ahead > 0.1 * k && ahead < 12.0 * k && ((gm - w.a).dot(w.u) - w.len / 2.0).abs() < (w.len + g.len) / 2.0
            });
            if covered {
                return None;
            }
            Some((w.len, Face { o: w.a, u: w.u, n: f, s0: 0.0, s1: w.len, wall: Some(w.handle) }))
        })
        .max_by(|x, y| x.0.total_cmp(&y.0))
        .map(|x| x.1);
    face.unwrap_or_else(|| {
        let n = rm.outline.len();
        let longest =
            (0..n).filter_map(|i| Some((*rm.outline.get(i)?, *rm.outline.get((i + 1) % n)?))).max_by(|a, b| a.0.dist(a.1).total_cmp(&b.0.dist(b.1)));
        let (a, b) = longest.unwrap_or((Vec2::ZERO, Vec2::new(1.0, 0.0)));
        let l = a.dist(b).max(1e-9);
        let u = (b - a) * (1.0 / l);
        let nrm = if inside((a + b) * 0.5 + u.perp() * k) { u.perp() } else { u.perp() * -1.0 };
        Face { o: a, u, n: nrm, s0: 0.0, s1: l, wall: None }
    })
}
