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
    why: String,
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
                kind: v.get("kind")?.as_str()?.to_string(),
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
                kind: v.get("kind")?.as_str()?.to_string(),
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
                why: v.get("why").and_then(Value::as_str).unwrap_or_default().to_string(),
            })
        })
        .collect()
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
        let kind = ps.get("kind").map(Prop::text).unwrap_or_default();
        if !kind.eq_ignore_ascii_case("plumbing_fixture") && !kind.eq_ignore_ascii_case("plumbing fixture") {
            continue;
        }
        // What it is: its type as read (`water closet P-1`), else its schedule's words for it.
        let text = ["type", "fixture", "name", "description"].iter().filter_map(|k| ps.get(k).map(Prop::text)).collect::<Vec<_>>().join(" ");
        let p = padded(&text);
        let Some(k) = fk.iter().find(|k| names(&p, &k.words)) else { continue };
        let Some((lo, hi)) = super::super::super::fieldview::mesh_box(e) else { continue };
        let level = super::super::super::bspec::made_level(e).unwrap_or_default();
        out.push(Fixture {
            level,
            kind: k.kind.clone(),
            accessible: names(&p, &acc),
            text: text.chars().take(80).collect(),
            room: ps.get("room").map(Prop::text).unwrap_or_default().trim().to_string(),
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
}

/// Most faces of one wall looked at.
const MAX_WALL_FACES: usize = 4_096;

/// The built walls' vertical faces, by level (each face of each wall's mesh that stands up: a
/// wall built of boxes, round a corner or round a whole room, all its faces).
pub(super) fn walls(d: &Drawing) -> BTreeMap<String, Vec<Wall>> {
    let mut out: BTreeMap<String, Vec<Wall>> = BTreeMap::new();
    let mut n = 0usize;
    for e in d.model.iter().filter(|e| super::super::super::wallgen::made_as(e).as_deref() == Some("wall")).take(MAX_WALLS) {
        let EntityKind::Mesh(m) = &e.kind else { continue };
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
            out.entry(level.clone()).or_default().push(Wall { a, u, len, handle: e.handle });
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
fn height(kind: &Kind, notes: &[cadaddy_walk3d::MountNote], accessible: bool) -> (f64, String, String) {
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

    /// Place one accessory of `kind` in a room; `nth` spreads a room's pieces with no fixture
    /// along its longest wall.
    pub(super) fn place(&self, kind: &Kind, rm: &RoomEl, accessible: bool, nth: usize, k: f64) -> Placed {
        // The wall faces by the room (its box and 2 ft round it).
        let (lo, hi) = rm.outline.iter().fold((Vec2::new(f64::INFINITY, f64::INFINITY), Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY)), |a, p| {
            (Vec2::new(a.0.x.min(p.x), a.0.y.min(p.y)), Vec2::new(a.1.x.max(p.x), a.1.y.max(p.y)))
        });
        let m = 24.0 * k;
        let walls: Vec<Wall> = self
            .walls
            .get(&rm.level.to_ascii_lowercase())
            .into_iter()
            .flatten()
            .filter(|w| {
                let b = w.a + w.u * w.len;
                w.a.x.min(b.x) <= hi.x + m && w.a.x.max(b.x) >= lo.x - m && w.a.y.min(b.y) <= hi.y + m && w.a.y.max(b.y) >= lo.y - m
            })
            .copied()
            .collect();
        let walls = walls.as_slice();
        let here = self.in_room(rm);
        let (h_in, datum, h_src) = height(kind, self.notes, accessible);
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
            for f in of_kind.into_iter().take(16) {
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
                    g.u.dot(w.u).abs() > 0.99
                        && ahead > 0.1 * k
                        && ahead < 12.0 * k
                        && ((gm - w.a).dot(w.u) - w.len / 2.0).abs() < (w.len + g.len) / 2.0
                });
                if covered {
                    return None;
                }
                Some((w.len, Face { o: w.a, u: w.u, n: f, s0: 0.0, s1: w.len, wall: Some(w.handle) }))
            })
            .max_by(|x, y| x.0.total_cmp(&y.0))
            .map(|x| x.1);
        let face = face.unwrap_or_else(|| {
            let n = rm.outline.len();
            let longest = (0..n)
                .filter_map(|i| Some((*rm.outline.get(i)?, *rm.outline.get((i + 1) % n)?)))
                .max_by(|a, b| a.0.dist(a.1).total_cmp(&b.0.dist(b.1)));
            let (a, b) = longest.unwrap_or((Vec2::ZERO, Vec2::new(1.0, 0.0)));
            let l = a.dist(b).max(1e-9);
            let u = (b - a) * (1.0 / l);
            let nrm = if inside((a + b) * 0.5 + u.perp() * k) { u.perp() } else { u.perp() * -1.0 };
            Face { o: a, u, n: nrm, s0: 0.0, s1: l, wall: None }
        });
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
}
