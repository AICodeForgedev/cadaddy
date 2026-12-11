//! A wall's trade pieces follow the wall (Q6839).
//!
//! The build lays each wall's trades out from its type: its studs, plates and tracks in the stud
//! zone measured from its faces, its board, sheathing and insulation on each face, cut at its
//! ends and openings, and the floor's blocking, ledgers and their connectors bearing on it. A
//! wall edited after the build (moved, re-faced to its drawn faces, its end pulled to meet a
//! crossing wall) used to take only its devices along (Q6794): every trade piece stayed at the old
//! face or past the old end. After every command that changes a wall's body, and after a rebuild
//! puts back the moves a person made, the edit is a scoped re-layout of the walls it changed:
//!
//! - **Their pieces are laid again**, by the same layout a build uses, for those walls only: the
//!   pieces hosted on them and the ones on another host that bear on them (the floor's blocking
//!   and its ties, a ledger's hangers: their `wall`). Every other piece stays as it is.
//! - **A piece edited by hand moves with its wall** and keeps its edit: the same move when the
//!   wall moved whole; when it was reshaped, across the wall as far as its face moved there (a
//!   piece across the wall's core as far as the centreline). It then stands in for the like piece
//!   of the new layout ([`super::standin`]).
//! - Finishes and firestops follow by their own passes (Q6816, Q6781), not here.
//!
//! A command that placed the wall's pieces itself (a build, a scoped `bim.atoms.build`, a move of
//! the wall and its pieces together) is left as it left them. Nothing here panics; every scan is
//! capped.

use cadaddy_mepfix::key;
use std::collections::HashSet;
use std::sync::Arc;

use super::*;

/// Most changed elements looked at in one command; more is a build or a load, not an edit.
const MAX_CHANGED: usize = 100_000;
/// Most walls followed in one pass.
const MAX_WALLS: usize = 20_000;
/// The trades that follow their walls by their own passes: finishes (Q6816), firestops (Q6781).
const OWN_PASS: [&str; 2] = ["finishes", "firestopping"];
/// The rule every change here cites.
pub(crate) const RULE: &str = "a wall edit is a scoped re-layout of that wall: its framing, board, insulation and sheathing laid again from its type at its faces and ends now, the blocking, ledgers and connectors bearing on it with them; a piece edited by hand moves with its face and keeps its edit (Q6839)";
const CARRIED: &str = "moved with its wall's face (the wall was moved or reshaped), keeping the edit a person made";

/// How near (inches) a member must stand to a slot of the same role to fill it (Q6978).
const SLOT_IN: f64 = 1.0;
/// How far round a changed wall (inches) the members standing in its plane are looked for.
const NEAR_IN: f64 = 24.0;
/// Most standing members looked at in one pass.
const MAX_STAYS: usize = 50_000;
/// The rule a re-lay after a body edit keeps the members already standing by.
pub(crate) const SLOT_RULE: &str = "a re-lay after a wall body edit changes only the members it made itself for that wall: a framing member already standing in a slot (same kind and role within 1 in, on any host: a neighbour piece in line, a hand-placed member) is kept and none is laid beside it; a member the re-lay did not make is never erased or moved; a stud never runs through a plate or into a member over it (Q6978)";

/// A framing member a re-lay leaves standing (Q6978): what it is and its box.
#[derive(Clone, Debug)]
struct Stay {
    kind: String,
    role: String,
    lo: [f64; 3],
    hi: [f64; 3],
}

/// The kinds of member a stud stops under.
fn caps_studs(kind: &str) -> bool {
    matches!(kind, "plate" | "track" | "beam" | "header" | "joist" | "rim" | "truss" | "ledger")
}

/// What a re-lay after a wall's body edit keeps (Q6978): the framing members standing near the
/// walls it lays again that it does not take out (on another host, or made or edited by hand),
/// and the structure's beams there.
/// A new member whose slot one of them fills is left out; a new stud stops under one over it.
#[derive(Clone, Debug, Default)]
pub(super) struct Relay {
    stays: Vec<Stay>,
}

impl Relay {
    /// Whether a member of `p`'s kind and role stands in `p`'s slot already: on every axis their
    /// boxes overlap and one of their sides lines up within [`SLOT_IN`].
    pub(super) fn filled(&self, p: &Piece, inch: f64) -> bool {
        if !trade_eq("framing", p.trade) {
            return false;
        }
        let Some((lo, hi)) = super::standin::piece_box(p) else { return false };
        let role = p.extra.iter().find(|(k, ..)| *k == "role").map(|(_, v, _)| v.trim().to_ascii_lowercase()).unwrap_or_default();
        let tol = SLOT_IN * inch;
        self.stays.iter().any(|s| {
            s.kind.eq_ignore_ascii_case(p.kind)
                && (s.role.is_empty() || role.is_empty() || s.role == role)
                && (0..3).all(|k| {
                    let (a0, a1, b0, b1) = (lo[k], hi[k], s.lo[k], s.hi[k]);
                    a0 < b1 && b0 < a1 && ((a0 - b0).abs() <= tol || (a1 - b1).abs() <= tol)
                })
        })
    }

    /// `p` (a new stud) stopped under the lowest plate or member standing over it in its body:
    /// whether it was.
    pub(super) fn stop_under(&self, p: &mut Piece, inch: f64) -> bool {
        if !(trade_eq("framing", p.trade) && p.kind == "stud") {
            return false;
        }
        let Some((lo, hi)) = super::standin::piece_box(p) else { return false };
        let eps = inch / 16.0;
        let cut = self
            .stays
            .iter()
            .filter(|s| caps_studs(&s.kind))
            .filter(|s| (0..2).all(|k| lo[k] < s.hi[k] - eps && s.lo[k] < hi[k] - eps))
            .filter(|s| s.lo[2] > lo[2] + inch && s.lo[2] < hi[2] - eps)
            .map(|s| s.lo[2])
            .fold(f64::INFINITY, f64::min);
        let was = hi[2] - lo[2];
        // (`cut` stands over its foot by an inch at least, so every block keeps a body.)
        if !cut.is_finite() || p.blocks.is_empty() || was.is_nan() || was <= 0.0 || p.blocks.iter().any(|b| b.z0 >= cut) {
            return false;
        }
        for b in &mut p.blocks {
            b.z1 = b.z1.min(cut);
        }
        p.length_ft *= ((cut - lo[2]) / was).clamp(0.0, 1.0);
        p.extra.push(("stopped_under", "a plate or member over it".to_string(), Source::from_doc(SourceKind::Rule, SLOT_RULE)));
        true
    }

    /// The framing members standing near the walls of `ch` in `d` that the re-lay leaves: on
    /// another host than those walls, or made or edited by hand (`by_hex`: those walls).
    fn of(d: &Drawing, ch: &Changed, by_hex: &HashMap<String, Handle>, upf: f64) -> Relay {
        let pad = NEAR_IN * upf / 12.0;
        let boxes: Vec<([f64; 3], [f64; 3])> = ch.values().filter_map(|(_, now)| mesh_of(now).and_then(box_of)).collect();
        let near = |lo: &[f64; 3], hi: &[f64; 3]| boxes.iter().any(|(a, b)| (0..3).all(|k| lo[k] < b[k] + pad && a[k] - pad < hi[k]));
        let mut stays = Vec::new();
        for e in d.model.iter().take(MAX_ELEMENTS) {
            if stays.len() >= MAX_STAYS {
                break;
            }
            // The framing pieces, and the structure's beams (a flush beam over a wall).
            let beam = super::super::wallgen::made_as(e).as_deref() == Some("beam");
            if !(beam || (is_trade_piece(e) && trade_of(e).is_some_and(|t| trade_eq("framing", &t)))) {
                continue;
            }
            let ps = props::read(&e.common.xdata);
            if !beam && owner_of(&ps, by_hex).is_some() && !super::super::overrides::hand_edited(e) {
                continue;
            }
            let Some((lo, hi)) = mesh_of(e).and_then(box_of) else { continue };
            if !near(&lo, &hi) {
                continue;
            }
            let kind = if beam { "beam".to_string() } else { key_of_element(e, &ps).1 };
            let kind = if kind.is_empty() {
                super::super::bimlook::made_tag(e, "part").map(|p| p.trim().trim_start_matches("atom:").to_string()).unwrap_or_default()
            } else {
                kind
            };
            let role = ps.get("role").map(|p| p.text().trim().to_ascii_lowercase()).unwrap_or_default();
            stays.push(Stay { kind: kind.trim().to_ascii_lowercase(), role, lo, hi });
        }
        Relay { stays }
    }
}

/// A mesh's box: least and most x, y, z.
fn box_of(m: &Mesh) -> Option<([f64; 3], [f64; 3])> {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for v in m.vertices.iter().take(1 << 16) {
        for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
            if let (Some(l), Some(h)) = (lo.get_mut(i), hi.get_mut(i)) {
                *l = l.min(c);
                *h = h.max(c);
            }
        }
    }
    lo.iter().chain(&hi).all(|c| c.is_finite()).then_some((lo, hi))
}

/// Walls a command changed: each as it was and is.
type Changed = BTreeMap<Handle, (Arc<cadaddy_doc::Entity>, Arc<cadaddy_doc::Entity>)>;

fn mesh_of(e: &cadaddy_doc::Entity) -> Option<&Mesh> {
    match &e.kind {
        EntityKind::Mesh(m) => Some(m),
        _ => None,
    }
}

fn own_pass(trade: &str) -> bool {
    OWN_PASS.iter().any(|t| trade_eq(t, trade))
}

/// The wall of `walls` a model piece is laid for: its host, else the wall it bears on (`wall`).
fn owner_of(ps: &Props, walls: &HashMap<String, Handle>) -> Option<Handle> {
    let named = |k: &str| ps.get(k).and_then(|p| walls.get(p.text().trim()).copied());
    named(key::HOST).or_else(|| named("wall"))
}

/// The wall of `walls` a layout's piece is laid for: its host, else the wall it bears on.
fn owner_of_piece(p: &Piece, walls: &HashSet<Handle>, by_hex: &HashMap<String, Handle>) -> Option<Handle> {
    p.host.filter(|h| walls.contains(h)).or_else(|| p.extra.iter().find(|(k, ..)| *k == "wall").and_then(|(_, v, _)| by_hex.get(v.trim()).copied()))
}

/// The walls whose body changed from `before` to `now` that the follow lays out again: none whose
/// pieces the command placed itself.
fn changed(before: &Drawing, now: &Drawing) -> Changed {
    let mut out = Changed::new();
    let (added, modified, erased) = before.model.changes(&now.model);
    if added.len().saturating_add(modified.len()).saturating_add(erased.len()) > MAX_CHANGED {
        return out;
    }
    for h in &modified {
        let (Some(a), Some(b)) = (before.model.get(*h), now.model.get(*h)) else { continue };
        if super::super::wallgen::made_as(b).as_deref() != Some("wall") || super::super::wallgen::made_as(a).as_deref() != Some("wall") {
            continue;
        }
        if mesh_of(a).map(|m| &m.vertices) == mesh_of(b).map(|m| &m.vertices) {
            continue;
        }
        // Cut only for a thing set through it (Q6989): its pieces are laid round the thing already.
        if super::walls::recut::same_to_layout(a, b) {
            continue;
        }
        if out.len() >= MAX_WALLS {
            break;
        }
        // The walls as their layouts read them: a cut for a thing set through one moves none of
        // its faces or ends (Q6989).
        out.insert(*h, (super::walls::recut::layout_view(a), super::walls::recut::layout_view(b)));
    }
    if out.is_empty() {
        return out;
    }
    // A wall whose pieces the command added, moved or erased itself: it placed them.
    let by_hex: HashMap<String, Handle> = out.keys().map(|h| (h.hex(), *h)).collect();
    let mut placed: HashSet<Handle> = HashSet::new();
    let touched = added
        .iter()
        .filter_map(|h| now.model.get(*h))
        .chain(modified.iter().filter_map(|h| now.model.get(*h)))
        .chain(erased.iter().filter_map(|h| before.model.get(*h)));
    for e in touched.filter(|e| is_trade_piece(e)) {
        if let Some(w) = owner_of(&props::read(&e.common.xdata), &by_hex) {
            placed.insert(w);
        }
    }
    out.retain(|h, _| !placed.contains(h));
    out
}

/// What a pass did.
#[derive(Clone, Debug, Default)]
pub(crate) struct Followed {
    pub walls: usize,
    pub carried: usize,
    pub removed: usize,
    pub laid: usize,
    pub kept_hand_edited: usize,
    /// New members left out where one stood in their slot already, and new studs stopped under a
    /// plate or member over them (Q6978).
    pub kept_filled: usize,
    pub stopped: usize,
}

/// `d`'s pieces on the walls `ch` changed from `before`, laid again (module doc).
fn follow_changes(d: &mut Drawing, sp: &BuildingSpec, ch: &Changed, reindex: bool) -> Followed {
    let mut out = Followed::default();
    let by_hex: HashMap<String, Handle> = ch.keys().map(|h| (h.hex(), *h)).collect();
    let walls: HashSet<Handle> = ch.keys().copied().collect();
    // The pieces on those walls: their trades, and the hand-edited ones to carry.
    let mut trades: BTreeSet<String> = BTreeSet::new();
    let mut hand: Vec<(Handle, Handle)> = Vec::new();
    // Whether the floors' layout laid any of them (blocking, ledgers, their connectors).
    let mut from_floors = false;
    for e in d.model.iter().filter(|e| is_trade_piece(e)).take(MAX_ELEMENTS) {
        let Some(trade) = trade_of(e) else { continue };
        if own_pass(&trade) {
            continue;
        }
        let ps = props::read(&e.common.xdata);
        let Some(w) = owner_of(&ps, &by_hex) else { continue };
        let hosted = ps.get(key::HOST).is_some_and(|p| by_hex.get(p.text().trim()) == Some(&w));
        let kind = super::super::bimlook::made_tag(e, "part").unwrap_or_default();
        if !hosted || kind.trim().eq_ignore_ascii_case("atom:ledger") {
            from_floors = true;
        }
        trades.insert(trade);
        if super::super::overrides::hand_edited(e) {
            hand.push((e.handle, w));
        }
    }
    if trades.is_empty() {
        return out;
    }
    let upf = upf_of(sp);
    // A piece edited by hand moves with its wall's face first, so it stands in for its like piece
    // where the wall is now.
    for (h, w) in &hand {
        let Some((was, is)) = ch.get(w) else { continue };
        let Some(m) = d.model.get(*h).and_then(|e| mesh_of(e)).and_then(|m| super::super::hostfollow::carried(was, is, m, upf)) else { continue };
        let ok = d.modify_entity(*h, |e| {
            e.kind = EntityKind::Mesh(m);
            let mut ps = props::read(&e.common.xdata);
            ps.set("placement", Prop::new(CARRIED, Source::from_doc(SourceKind::Rule, RULE)));
            e.common.xdata = props::write(&e.common.xdata, &ps).into();
        });
        if ok.is_ok() {
            out.carried += 1;
        }
    }
    // Those walls' layout, their trades only.
    let rules = Rules::of(d, sp);
    let focus = Focus { walls: walls.clone(), skip_floors: !from_floors, ..Focus::default() };
    let (batch, _) = lay_focused(d, sp, &rules, Some(&trades), Some(focus));
    let of_piece = |_: usize, p: &Piece| if own_pass(p.trade) { None } else { owner_of_piece(p, &walls, &by_hex) };
    let of_element = |e: &cadaddy_doc::Entity, ps: &Props| {
        if trade_of(e).is_none_or(|t| own_pass(&t)) {
            return None;
        }
        owner_of(ps, &by_hex)
    };
    // The members standing that it does not lay again: none laid beside one in its slot, no
    // stud through one (Q6978).
    let relay = Relay::of(d, ch, &by_hex, upf);
    let r = replace_owned(d, &batch, &of_piece, &of_element, reindex, upf / 12.0, Some(&relay));
    out.walls = walls.len();
    out.removed = r.gone;
    out.kept_filled = r.filled;
    out.stopped = r.stopped;
    out.laid = r.emitted.by_trade.values().flat_map(|m| m.values()).sum();
    out.kept_hand_edited = r.kept.len();
    out
}

/// The building spec of a drawing, if it has one.
fn spec_of(d: &Drawing) -> Option<BuildingSpec> {
    BuildingSpec::from_json(d.building_spec.as_deref()?).ok()
}

/// After a command: the trade pieces of the walls it changed are laid again for those walls
/// (module doc).
pub(crate) fn after_command(s: &mut Session, before: Option<&Arc<Drawing>>, uid: Option<u64>) {
    if !s.journal.at_top() {
        return;
    }
    let Some(before) = before else { return };
    let Ok(st) = s.state() else { return };
    if uid.is_some_and(|u| u != st.uid) || Arc::ptr_eq(before, &st.doc) || st.doc.model.unchanged_from(&before.model) {
        return;
    }
    // A build this command made lays its pieces itself.
    let built = st.model_records.for_command(before, &st.doc).and_then(|r| r.built.as_ref());
    if built.is_some_and(|b| Arc::ptr_eq(&b.0, &st.doc)) {
        return;
    }
    let ch = changed(before, &st.doc);
    if ch.is_empty() {
        return;
    }
    let Some(sp) = spec_of(&st.doc) else { return };
    let Ok(d) = s.doc_mut() else { return };
    let started = web_time::Instant::now();
    // The count index follows the pieces in the command's own pass after this one.
    let f = follow_changes(d, &sp, &ch, false);
    if f.laid > 0 || f.removed > 0 || f.carried > 0 || f.kept_filled > 0 {
        s.echo(format!(
            "{} wall(s) edited: their trade pieces laid again ({} removed, {} laid), {} hand-edited piece(s) moved with the wall, {} member(s) already standing kept in their slot, {} stud(s) stopped under a member over them ({} ms).",
            f.walls,
            f.removed,
            f.laid,
            f.carried,
            f.kept_filled,
            f.stopped,
            (started.elapsed().as_secs_f64() * 1000.0).round()
        ));
    }
}

/// `d` changed from `before` outside a command (a rebuild putting back the moves a person made):
/// its walls' pieces follow the same way.
pub(crate) fn follow(before: &Drawing, d: &mut Drawing) -> Option<Followed> {
    let ch = changed(before, d);
    if ch.is_empty() {
        return None;
    }
    let sp = spec_of(d)?;
    Some(follow_changes(d, &sp, &ch, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_belongs_to_its_host_wall_or_the_wall_it_bears_on() {
        let w = Handle(0x2A);
        let walls: HashSet<Handle> = [w].into_iter().collect();
        let by_hex: HashMap<String, Handle> = [(w.hex(), w)].into_iter().collect();
        // A stud hosted on the wall; the floor's blocking hosted on the floor, bearing on the wall;
        // a joist of the floor bearing on none.
        let mut stud = Piece::new("framing", "stud", "2x6 stud", "2", Source::computed());
        stud.host = Some(w);
        let mut blocking = Piece::new("framing", "blocking", "2x10 blocking", "2", Source::computed()).computed("wall", w.hex());
        blocking.host = Some(Handle(0x99));
        let mut joist = Piece::new("framing", "joist", "2x10 joist", "2", Source::computed());
        joist.host = Some(Handle(0x99));
        assert_eq!(owner_of_piece(&stud, &walls, &by_hex), Some(w));
        assert_eq!(owner_of_piece(&blocking, &walls, &by_hex), Some(w));
        assert_eq!(owner_of_piece(&joist, &walls, &by_hex), None);
        // The same for the model's pieces, by their properties.
        let mut ps = Props::default();
        ps.set("host", Prop::new("99", Source::computed()));
        assert_eq!(owner_of(&ps, &by_hex), None);
        ps.set("wall", Prop::new(w.hex(), Source::computed()));
        assert_eq!(owner_of(&ps, &by_hex), Some(w));
        // Finishes and firestops follow by their own passes.
        assert!(own_pass("finishes") && own_pass("firestopping") && !own_pass("framing") && !own_pass("drywall"));
    }
}
