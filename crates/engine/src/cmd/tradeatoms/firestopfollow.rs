//! Firestops follow their crossings (Q6781).
//!
//! The firestopping layout puts one system where a penetrant (a pipe, duct, conduit or cable
//! piece) crosses a rated wall, and where a riser passes a floor. A run moved, cut back or laid
//! again, or a rated wall moved or retyped afterwards, used to leave those systems where they were
//! made: on a whole hotel the job's own routing pass after the build left 1,864 firestops on runs
//! that were no longer there and 2,136 crossings with none. Now, after every command, every job
//! step after the build and every routing pass that cuts the runs again:
//!
//! - **The crossings of what changed are found again**: each changed penetrant against every
//!   rated wall of its level (and the floors it passes), each changed wall against every
//!   penetrant of its level, by the same rule the layout uses.
//! - **A firestop stays where its crossing still is**, the same system (its element kept); a
//!   crossing that moved, or is new, gets its firestop (sized to the penetrant, rated as the wall,
//!   marked `followed` with the rule); a firestop whose penetrant or wall no longer crosses, or is
//!   gone, is removed.
//! - A model laid out before this (firestops on elements no longer in it) has every crossing found
//!   again the first time.
//! - A firestop a person placed, moved or changed is never touched.
//!
//! The model's firestops and walls are kept as last looked at, with the drawing they were looked
//! at in: an edit after that takes only what it changed (a look at every element of a whole
//! building per edit cost more than the edit).

use std::collections::{BTreeSet, HashSet};
use std::sync::{Arc, Weak};

use super::openings::{Behind, Envelope, Pen, Rated, Rooms, floor_firestops, is_penetrant, pen_of, rated_wall, wall_firestops};
use super::*;

/// Most changed elements followed in one command, firestops looked at.
const MAX_CHANGED: usize = 400_000;
const MAX_FIRESTOPS: usize = 400_000;
/// The rule every change here cites.
pub(crate) const RULE: &str = "a firestop exists exactly where a penetrant crosses a rated wall or floor and follows that crossing (Q6781)";

thread_local! {
    /// The firestops and walls as last looked at.
    static SEEN: std::cell::RefCell<Seen> = std::cell::RefCell::new(Seen::default());
    /// The model as a job's last build step left it (its drawing's id) and the look at it: the
    /// next step's changes are taken against it.
    static STEP: std::cell::RefCell<Option<(u64, cadaddy_doc::EntityStore, Option<u64>)>> = const { std::cell::RefCell::new(None) };
    /// The model as a command's follow left it, until the command's passes are done.
    static PENDING: std::cell::RefCell<Option<cadaddy_doc::EntityStore>> = const { std::cell::RefCell::new(None) };
}

/// The model's firestops (not placed by hand, as read) and built walls, and what they were read
/// from: the drawing (held weakly: a drawing changed or gone is never taken for it) or a job
/// step's look (its number).
#[derive(Default)]
struct Seen {
    drawing: Option<Weak<Drawing>>,
    look: u64,
    firestops: HashMap<Handle, Have>,
    walls: HashSet<Handle>,
}

/// What the look at the model starts from.
pub(crate) enum Look<'a> {
    /// Every element.
    Whole,
    /// The look kept, brought up to date by these changes: (added or changed, erased).
    Changed(&'a [Handle], &'a [Handle]),
}

impl Seen {
    fn forget(&mut self, h: Handle) {
        self.firestops.remove(&h);
        self.walls.remove(&h);
    }
    fn file(&mut self, e: &cadaddy_doc::Entity, layer: &str) {
        self.forget(e.handle);
        if e.common.layer.eq_ignore_ascii_case(layer) {
            if is_firestop(e)
                && let Some(h) = have_of(e)
            {
                self.firestops.insert(e.handle, h);
            }
        } else if matches!(e.kind, EntityKind::Mesh(_))
            && !e.common.layer.starts_with(LAYER_PREFIX)
            && super::super::wallgen::made_as(e).as_deref() == Some("wall")
        {
            self.walls.insert(e.handle);
        }
    }
    /// The look at `d`, from `from`.
    fn look(&mut self, d: &Drawing, from: Look) {
        let layer = layer_of("firestopping");
        match from {
            Look::Changed(changed, erased) => {
                for h in erased {
                    self.forget(*h);
                }
                for h in changed {
                    match d.model.get(*h) {
                        Some(e) => self.file(e, &layer),
                        None => self.forget(*h),
                    }
                }
            }
            Look::Whole => {
                self.firestops.clear();
                self.walls.clear();
                for e in d.model.iter() {
                    self.file(e, &layer);
                }
            }
        }
        // A new look: neither the drawing nor a job step's look it was.
        self.drawing = None;
        self.look = self.look.wrapping_add(1);
    }
}

/// The parts of a building spec the firestops are found by.
#[derive(serde::Deserialize)]
struct Lite {
    #[serde(default)]
    version: Value,
    #[serde(default)]
    units_per_foot: Value,
    #[serde(default)]
    levels: Value,
    #[serde(default)]
    wall_types: Value,
    #[serde(default)]
    trades: Value,
}

/// `d`'s building spec as the firestops need it: its units, levels, wall types and trade rules,
/// the rest left unread (a whole hotel's spec, its runs and devices, is tens of megabytes, and an
/// edit stores it again).
fn spec_of(d: &Drawing) -> Option<BuildingSpec> {
    let text = d.building_spec.as_deref()?;
    let lite: Lite = serde_json::from_str(text).ok()?;
    let mut o = serde_json::Map::new();
    for (k, v) in [
        ("version", lite.version),
        ("units_per_foot", lite.units_per_foot),
        ("levels", lite.levels),
        ("wall_types", lite.wall_types),
        ("trades", lite.trades),
    ] {
        if !v.is_null() {
            o.insert(k.into(), v);
        }
    }
    BuildingSpec::from_json(&Value::Object(o).to_string()).ok().or_else(|| BuildingSpec::from_json(text).ok())
}

/// What one follow did.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Followed {
    pub added: usize,
    pub removed: usize,
    pub kept: usize,
    /// Of those laid, how many the check finds off their penetrant or assembly.
    pub off: usize,
}

/// Whether an element is a firestop piece.
fn is_firestop(e: &cadaddy_doc::Entity) -> bool {
    is_trade_piece(e) && super::super::bimlook::made_tag(e, "part") == Some("atom:firestop")
}

/// A firestop in the model: its element, its level, what it is, what it connects to, its body's
/// middle and extents, and whether a person placed, moved or changed it.
#[derive(Clone)]
struct Have {
    handle: Handle,
    hand: bool,
    level: String,
    item: String,
    touches: Vec<Handle>,
    at: Vec3,
    /// Its body's points in plan (its mesh's, capped) and its bottom and top.
    plan: Vec<Vec2>,
    z: (f64, f64),
}

fn have_of(e: &cadaddy_doc::Entity) -> Option<Have> {
    let (lo, hi) = super::super::fieldview::mesh_box(e)?;
    let mut touches = super::super::mepatoms::connects_of(e);
    touches.sort_unstable();
    Some(Have {
        handle: e.handle,
        hand: super::super::overrides::hand_edited(e),
        level: super::super::bspec::made_level(e).unwrap_or_default(),
        item: super::super::bimlook::made_tag(e, "type").unwrap_or_default().to_string(),
        touches,
        at: Vec3::new((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0),
        plan: match &e.kind {
            EntityKind::Mesh(m) => m.vertices.iter().take(64).map(|v| Vec2::new(v.x, v.y)).collect(),
            _ => vec![Vec2::new(lo[0], lo[1]), Vec2::new(hi[0], lo[1]), Vec2::new(hi[0], hi[1]), Vec2::new(lo[0], hi[1])],
        },
        z: (lo[2], hi[2]),
    })
}

/// A piece's body middle (its first block's).
fn middle(p: &Piece) -> Option<Vec3> {
    let b = p.blocks.first()?;
    let c = (b.a + b.b) * 0.5;
    Some(Vec3::new(c.x, c.y, (b.z0 + b.z1) / 2.0))
}

/// What bringing the firestops to their crossings changes: the firestops that go, the ones that
/// come, how many stay.
pub(crate) struct Plan {
    remove: Vec<Handle>,
    add: Batch,
    kept: usize,
    sp: BuildingSpec,
}

impl Plan {
    fn is_empty(&self) -> bool {
        self.remove.is_empty() && self.add.pieces.is_empty()
    }
}

/// The plan's changes made in `d`.
fn apply(d: &mut Drawing, plan: Plan) -> Followed {
    for h in &plan.remove {
        d.model.remove(*h);
    }
    let made = emit(d, &plan.add).made;
    // The look takes what this changed.
    SEEN.with(|c| c.borrow_mut().look(d, Look::Changed(&made, &plan.remove)));
    // What it laid checked against its penetrants and assemblies (Q6815).
    let laid: Vec<Have> = made.iter().filter_map(|h| d.model.get(*h)).filter(|e| is_firestop(e)).filter_map(|e| have_of(e)).collect();
    let walls: Vec<Handle> = SEEN.with(|c| c.borrow().walls.iter().copied().collect());
    let off = check_of(d, &plan.sp, &laid, &walls).stray.len();
    Followed { added: made.len(), removed: plan.remove.len(), kept: plan.kept, off }
}

/// The firestops of `d` to bring to the crossings of what changed from `before`; `look`: whether
/// the kept look at the model is the one of `before`. A command that laid firestops itself (a
/// build) has its own checked the same way: a step that removes walls with their firestops and
/// lays new runs, a build that moves runs after its trades' layout. `None`: nothing that a
/// firestop follows changed.
fn follow(before: &cadaddy_doc::EntityStore, d: &Drawing, look_is_before: bool) -> Option<Plan> {
    let (added, modified, erased) = before.changes(&d.model);
    let changed: Vec<Handle> = added.iter().chain(&modified).copied().collect();
    let look = if look_is_before { Look::Changed(&changed, &erased) } else { Look::Whole };
    // What was erased counts when it was a penetrant or a wall.
    let gone: Vec<Handle> = erased
        .iter()
        .copied()
        .filter(|h| before.get(*h).is_some_and(|e| is_penetrant(e) || super::super::wallgen::made_as(e).as_deref() == Some("wall")))
        .collect();
    plan_changed(d, &gone, &changed, look)
}

/// The firestops of `d` brought to the crossings of the elements `changed` (added or changed:
/// the penetrants and walls among them) with `gone` erased: the routing that cuts the runs into
/// pieces again calls it, a person's edit through [`after_command`], a job's step through
/// [`after_step`]. `look`: where the look at the model's firestops and walls starts. A model
/// whose firestops stand on elements no longer in it (laid out before the runs were made again)
/// has every crossing found again. `None`: no penetrant or wall among them, or no trade pieces
/// laid out.
pub(crate) fn follow_changed(d: &mut Drawing, gone: &[Handle], changed: &[Handle], look: Look) -> Option<Followed> {
    let plan = plan_changed(d, gone, changed, look)?;
    Some(apply(d, plan))
}

/// [`follow_changed`]'s changes, `d` left as it is.
fn plan_changed(d: &Drawing, gone: &[Handle], changed: &[Handle], look: Look) -> Option<Plan> {
    let mut pens_changed: HashSet<Handle> = HashSet::new();
    let mut walls_changed: HashSet<Handle> = HashSet::new();
    for h in changed.iter().take(MAX_CHANGED) {
        let Some(e) = d.model.get(*h) else { continue };
        if is_penetrant(e) {
            pens_changed.insert(*h);
        } else if super::super::wallgen::made_as(e).as_deref() == Some("wall") {
            walls_changed.insert(*h);
        }
    }
    // The look kept up to date first, whatever follows. Its firestops and walls in handle order:
    // what is kept, capped and laid never hangs on a hash set's order (Q6824).
    let (firestops, built_walls) = SEEN.with(|c| {
        let mut c = c.borrow_mut();
        c.look(d, look);
        let mut firestops: Vec<&Have> = c.firestops.values().collect();
        firestops.sort_unstable_by_key(|h| h.handle);
        let mut walls: Vec<Handle> = c.walls.iter().copied().collect();
        walls.sort_unstable();
        (firestops.into_iter().take(MAX_FIRESTOPS).cloned().collect::<Vec<_>>(), walls)
    });
    if pens_changed.is_empty() && walls_changed.is_empty() && gone.is_empty() {
        return None;
    }
    // No trade layer at all: the model's trades were never laid out.
    if !d.layers.iter().any(|l| l.name.starts_with(LAYER_PREFIX)) {
        return None;
    }
    let sp = spec_of(d)?;
    let r = Rules::of(d, &sp);
    let upf = upf_of(&sp);
    let k = upf / 12.0;
    let touched: HashSet<Handle> = pens_changed.iter().chain(&walls_changed).chain(gone.iter().take(MAX_CHANGED)).copied().collect();
    let level_of = |h: &Handle| d.model.get(*h).and_then(|e| super::super::bspec::made_level(e)).map(|l| l.to_ascii_uppercase());
    let levels: BTreeSet<String> = pens_changed.iter().chain(&walls_changed).filter_map(level_of).collect();
    let wall_levels: BTreeSet<String> = walls_changed.iter().filter_map(level_of).collect();
    let rated_types: BTreeSet<String> = sp
        .wall_types
        .iter()
        .filter(|t| t.assembly.as_ref().and_then(|a| a.fire_rating.as_deref()).is_some_and(|r| !r.trim().is_empty()))
        .map(|t| t.name.to_ascii_uppercase())
        .collect();
    let on = |e: &cadaddy_doc::Entity, among: &BTreeSet<String>| {
        super::super::bspec::made_level(e).is_some_and(|l| among.contains(&l.to_ascii_uppercase()))
    };
    // A firestop on an element no longer in the model: the model's firestops were laid out before
    // its runs were made again, and every crossing is found again.
    let stale = firestops.iter().any(|h| !h.hand && h.touches.iter().any(|t| !touched.contains(t) && d.model.get(*t).is_none()));
    let have: Vec<Have> = if stale { firestops } else { firestops.into_iter().filter(|h| h.touches.iter().any(|t| touched.contains(t))).collect() };
    // The rated walls of the levels of what changed (only the rated types' walls read back); the
    // penetrants that changed, and those of a changed wall's level; on a stale model all.
    let rated: Vec<Rated> = built_walls
        .iter()
        .filter_map(|h| d.model.get(*h))
        .filter(|e| super::super::bimlook::made_tag(e, "type").is_some_and(|t| rated_types.contains(&t.to_ascii_uppercase())))
        .filter(|e| stale || on(e, &levels))
        .filter_map(|e| rated_wall(e, &sp))
        .take(200_000)
        .collect();
    let pens: Vec<Pen> = if stale || !wall_levels.is_empty() {
        d.model
            .iter()
            .filter(|e| is_penetrant(e))
            .filter(|e| stale || pens_changed.contains(&e.handle) || on(e, &wall_levels))
            .filter_map(|e| pen_of(e))
            .take(super::openings::MAX_PENETRANTS)
            .collect()
    } else {
        let mut changed: Vec<Handle> = pens_changed.iter().copied().collect();
        changed.sort_unstable();
        changed.iter().filter_map(|h| d.model.get(*h)).filter_map(|e| pen_of(e)).collect()
    };
    let pair = |p: Handle, w: Handle| stale || pens_changed.contains(&p) || walls_changed.contains(&w);
    // The exterior walls' outside faces, as the layout finds them (Q6973): read only when a
    // crossing is there to lay.
    let mut env = Envelope::default();
    if !rated.is_empty() || !pens.is_empty() {
        let rooms = Rooms::of(d);
        env = Envelope::of(d, &sp, &r, upf, &|l, p| rooms.at(l, p));
    }
    let mut want = wall_firestops(&rated, &pens, &r, upf, k, &pair, &env);
    let risers: Vec<Pen> = pens.iter().filter(|p| stale || pens_changed.contains(&p.0)).cloned().collect();
    want.extend(floor_firestops(d, &sp, &risers, &r, k));
    want.retain_mut(|p| env.keep_behind(p, &r) != Behind::Gone);
    // Laid in one order, so the same commands give the same handles (Q6824).
    in_fixed_order(&mut want);
    // Keep each firestop whose crossing is still there; the rest go, the new ones come.
    let mut by_touches: HashMap<&[Handle], Vec<usize>> = HashMap::new();
    for (i, h) in have.iter().enumerate() {
        by_touches.entry(h.touches.as_slice()).or_default().push(i);
    }
    let mut kept: HashSet<usize> = HashSet::new();
    let mut batch = Batch::default();
    for mut p in want {
        let mut touches = p.touches.clone();
        touches.sort_unstable();
        let item: String = p.item.chars().take(250 - "type:".len()).collect();
        // The same system where it stands, else one a person placed or moved for this penetrant
        // and wall (theirs stays as they left it).
        let same = middle(&p).and_then(|at| {
            let mine = by_touches.get(touches.as_slice())?;
            mine.iter()
                .copied()
                .find(|i| {
                    have.get(*i).is_some_and(|h| {
                        !h.hand
                            && !kept.contains(i)
                            && h.level.eq_ignore_ascii_case(&p.level)
                            && h.item == item
                            && (h.at - at).len() <= k
                            // One that runs into an exterior finish is laid again (Q6973).
                            && !env.reaches(&h.plan, h.z)
                    })
                })
                .or_else(|| mine.iter().copied().find(|i| have.get(*i).is_some_and(|h| h.hand && !kept.contains(i))))
        });
        if let Some(i) = same {
            kept.insert(i);
            continue;
        }
        p = p.computed("followed", RULE);
        batch.push(p);
    }
    let remove: Vec<Handle> = have.iter().enumerate().filter(|(i, h)| !h.hand && !kept.contains(i)).map(|(_, h)| h.handle).collect();
    Some(Plan { remove, add: batch, kept: kept.len(), sp })
}

/// After a command: the firestops follow the penetrants and rated walls it changed.
pub(crate) fn after_command(s: &mut Session, before: Option<&Arc<Drawing>>, uid: Option<u64>) {
    if !s.journal.at_top() {
        return;
    }
    #[cfg(test)]
    if tests::OFF.with(std::cell::Cell::get) {
        return;
    }
    let Some(before) = before else { return };
    let Ok(st) = s.state() else { return };
    if uid.is_some_and(|u| u != st.uid) || Arc::ptr_eq(before, &st.doc) || st.doc.model.unchanged_from(&before.model) {
        return;
    }
    // A drawing whose trades were never laid out has no firestops to follow.
    if !st.doc.layers.iter().any(|l| l.name.starts_with(LAYER_PREFIX)) {
        return;
    }
    // The kept look is the one of the drawing as the command found it.
    let look_is_before = SEEN.with(|c| c.borrow().drawing.as_ref().is_some_and(|w| std::ptr::eq(w.as_ptr(), Arc::as_ptr(before))));
    // The drawing is taken to change only when a firestop does (a state is known by its identity:
    // the model's being behind its plan, undo).
    let plan = follow(&before.model, &st.doc, look_is_before);
    let done = match plan {
        Some(p) if !p.is_empty() => s.doc_mut().ok().map(|d| apply(d, p)),
        _ => None,
    };
    // The look is the model's as it is now: the drawing is marked with it once the command's last
    // pass is done ([`seen_after_command`]).
    if let Ok(st) = s.state() {
        let held = st.doc.model.clone();
        PENDING.with(|c| *c.borrow_mut() = Some(held));
    }
    let Some(done) = done else { return };
    if done.added > 0 || done.removed > 0 {
        s.echo(format!(
            "{} firestop(s) laid at the crossings that moved or are new, {} removed where nothing crosses any more",
            done.added, done.removed
        ));
    }
    if done.off > 0 {
        s.echo(format!("{} of them stand off their penetrant or the assembly they seal ({CHECK_RULE})", done.off));
    }
}

/// At the very end of a command's passes: the kept look is marked as the drawing's when the
/// model is still the one it was taken of (the next command starts from it).
pub(crate) fn seen_after_command(s: &Session) {
    let Some(held) = PENDING.with(|c| c.borrow_mut().take()) else { return };
    let Ok(st) = s.state() else { return };
    if st.doc.model.unchanged_from(&held) {
        let now = Arc::downgrade(&st.doc);
        SEEN.with(|c| c.borrow_mut().drawing = Some(now));
    }
}

/// A job's build stage starts or ends: no step to compare with.
pub(crate) fn steps_reset() {
    STEP.with(|c| *c.borrow_mut() = None);
}

/// After a job's build step or stage: the firestops follow what it changed since the one before.
pub(crate) fn after_step(s: &mut Session) {
    let Ok(st) = s.state() else { return };
    let uid = st.uid;
    let traded = st.doc.layers.iter().any(|l| l.name.starts_with(LAYER_PREFIX));
    let prev = STEP.with(|c| c.borrow_mut().take()).filter(|(u, _, _)| *u == uid);
    let seen = SEEN.with(|c| c.borrow().look);
    // The look this step leaves: the last step's when nothing changed, a new one when it followed.
    let mut look = None;
    if let Some((_, prev, prev_look)) = prev {
        if st.doc.model.unchanged_from(&prev) {
            look = prev_look.filter(|n| *n == seen);
        } else if traded {
            let plan = follow(&prev, &st.doc, prev_look == Some(seen));
            let done = match plan {
                Some(p) if !p.is_empty() => s.doc_mut().ok().map(|d| apply(d, p)),
                _ => None,
            };
            if let Some(done) = done
                && (done.added > 0 || done.removed > 0)
            {
                s.echo(format!(
                    "{} firestop(s) laid at the crossings the step made or moved, {} removed where nothing crosses any more",
                    done.added, done.removed
                ));
            }
            // Every firestop checked against its penetrant and assembly, the failing ones laid
            // again (Q6815).
            let mut checked = s.state().ok().and_then(|st| check_seen(&st.doc));
            // The drawing is taken to change only when one is laid again.
            if let Some(c) = checked.as_mut()
                && !c.stray.is_empty()
                && let Ok(d) = s.doc_mut()
            {
                relay(d, c, Look::Changed(&[], &[]));
            }
            if let Some(c) = checked
                && (c.off > 0 || c.off_assembly > 0 || c.outside > 0 || c.through_finish > 0)
            {
                s.echo(format!(
                    "firestop check: {} of {} off their penetrant (worst {:.0} in), {} off their wall or floor, {} outside the building, {} into an exterior finish; {} laid again",
                    c.off, c.checked, c.worst_in, c.off_assembly, c.outside, c.through_finish, c.relaid
                ));
            }
            look = Some(SEEN.with(|c| c.borrow().look));
        }
    }
    let Ok(st) = s.state() else { return };
    STEP.with(|c| *c.borrow_mut() = Some((st.uid, st.doc.model.clone(), look)));
}

// ─── The check after every firestop pass (Q6815) ──────────────────────────────

/// What the check of the firestops against their penetrants and assemblies found: each must lie
/// within its penetrant's size and 2 in of the penetrant, inside (or on) the rated wall or floor
/// it seals, and behind every exterior wall's finish (Q6973); a firestop outside the building is
/// listed apart. Those that fail are laid
/// again by the rule (a person's are only counted).
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Check {
    /// Firestops looked at (their penetrant in the model).
    pub checked: usize,
    /// Farther from their penetrant than its size and 2 in.
    pub off: usize,
    /// Not inside or on the rated wall or floor they seal.
    pub off_assembly: usize,
    /// Outside the building (past every level's built walls).
    pub outside: usize,
    /// Running into an exterior wall's finish (Q6973): past the outer face of the layers a
    /// firestop seals.
    pub through_finish: usize,
    /// How far the farthest stood from its penetrant, inches.
    pub worst_in: f64,
    /// Of the failing ones, those a person placed, moved or changed (left as they are).
    pub by_hand: usize,
    /// Laid again where their penetrant crosses.
    pub relaid: usize,
    /// The firestops that failed (not a person's) and their penetrants.
    stray: Vec<(Handle, Handle)>,
}

/// The rule the check cites.
pub(crate) const CHECK_RULE: &str = "a penetration firestop stands where the penetrant's centreline meets the rated wall or floor, in the penetrant's own frame: within the penetrant's size + 2 in of it and inside or on the assembly it seals (Q6815), behind every exterior wall's finish (Q6973)";

impl Check {
    pub(crate) fn json(&self) -> Value {
        serde_json::json!({
            "checked": self.checked, "offPenetrant": self.off, "offAssembly": self.off_assembly,
            "outsideBuilding": self.outside, "throughFinish": self.through_finish, "worstIn": (self.worst_in * 10.0).round() / 10.0,
            "byHand": self.by_hand, "relaid": self.relaid, "rule": CHECK_RULE,
        })
    }
}

/// The distance from `p` to the box `lo`..`hi`.
fn to_box(p: Vec3, lo: [f64; 3], hi: [f64; 3]) -> f64 {
    let d = |v: f64, a: f64, b: f64| {
        if v < a {
            a - v
        } else if v > b {
            v - b
        } else {
            0.0
        }
    };
    let (dx, dy, dz) = (d(p.x, lo[0], hi[0]), d(p.y, lo[1], hi[1]), d(p.z, lo[2], hi[2]));
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// The check of `firestops` (with the built walls `walls`, every level's) in `d`.
fn check_of(d: &Drawing, sp: &BuildingSpec, firestops: &[Have], walls: &[Handle]) -> Check {
    let mut c = Check::default();
    if firestops.is_empty() {
        return c;
    }
    let upf = upf_of(sp);
    let k = upf / 12.0;
    let tol = 2.0 * k;
    let frames = super::openings::Frames::of(d, sp);
    let rooms = Rooms::of(d);
    let env = Envelope::of(d, sp, &Rules::of(d, sp), upf, &|l, p| rooms.at(l, p));
    let level_z: HashMap<String, f64> = sp.levels.iter().map(|l| (l.name.to_ascii_uppercase(), l.elevation_ft * upf)).collect();
    // Each level's built walls' extent (its own frame), and the building's (one frame).
    let mut by_level: HashMap<String, ([f64; 3], [f64; 3])> = HashMap::new();
    let mut building: Option<([f64; 3], [f64; 3])> = None;
    let grow = |b: &mut Option<([f64; 3], [f64; 3])>, lo: [f64; 3], hi: [f64; 3]| {
        let (l, h) = b.get_or_insert((lo, hi));
        for (v, w) in l.iter_mut().zip(lo) {
            *v = v.min(w);
        }
        for (v, w) in h.iter_mut().zip(hi) {
            *v = v.max(w);
        }
    };
    for e in walls.iter().filter_map(|h| d.model.get(*h)) {
        let (Some((lo, hi)), Some(level)) = (super::super::fieldview::mesh_box(e), super::super::bspec::made_level(e)) else { continue };
        if !(lo.iter().chain(hi.iter()).all(|v| v.is_finite())) {
            continue;
        }
        let mut b = by_level.remove(&level.to_ascii_uppercase());
        grow(&mut b, lo, hi);
        if let Some(b) = b {
            by_level.insert(level.to_ascii_uppercase(), b);
        }
        let (wl, wh) = (frames.world(&level, Vec3::new(lo[0], lo[1], lo[2])), frames.world(&level, Vec3::new(hi[0], hi[1], hi[2])));
        grow(&mut building, [wl.x, wl.y, wl.z], [wh.x, wh.y, wh.z]);
    }
    for f in firestops {
        let Some(pen) = f.touches.iter().filter_map(|h| d.model.get(*h)).find(|e| is_penetrant(e)) else { continue };
        let Some((lo, hi)) = super::super::fieldview::mesh_box(pen) else { continue };
        c.checked += 1;
        let pen_level = super::super::bspec::made_level(pen).unwrap_or_default();
        // Both in one frame: the building's.
        let at = frames.world(&f.level, f.at);
        let (pl, ph) = (frames.world(&pen_level, Vec3::new(lo[0], lo[1], lo[2])), frames.world(&pen_level, Vec3::new(hi[0], hi[1], hi[2])));
        let far = to_box(at, [pl.x, pl.y, pl.z], [ph.x, ph.y, ph.z]);
        let off = !far.is_finite() || far > tol;
        if off {
            c.off += 1;
            c.worst_in = c.worst_in.max(if far.is_finite() { far / k } else { f64::MAX });
        }
        // In or on its assembly: a wall's body, else the floor's height inside its walls.
        let wall = f.touches.iter().filter_map(|h| d.model.get(*h)).find(|e| super::super::wallgen::made_as(e).as_deref() == Some("wall"));
        let in_assembly = match wall {
            Some(w) => super::super::fieldview::mesh_box(w).is_some_and(|(lo, hi)| to_box(f.at, lo, hi) <= tol),
            None => {
                let z_ok = level_z.get(&f.level.to_ascii_uppercase()).is_none_or(|z| (f.at.z - z).abs() <= tol);
                let plan_ok = by_level
                    .get(&f.level.to_ascii_uppercase())
                    .is_none_or(|(lo, hi)| to_box(Vec3::new(f.at.x, f.at.y, 0.0), [lo[0], lo[1], 0.0], [hi[0], hi[1], 0.0]) <= tol);
                z_ok && plan_ok
            }
        };
        if !in_assembly {
            c.off_assembly += 1;
        }
        if building.is_some_and(|(lo, hi)| to_box(Vec3::new(at.x, at.y, 0.0), [lo[0], lo[1], 0.0], [hi[0], hi[1], 0.0]) > tol) {
            c.outside += 1;
        }
        let through = env.reaches(&f.plan, f.z);
        if through {
            c.through_finish += 1;
        }
        if off || !in_assembly || through {
            if f.hand {
                c.by_hand += 1;
            } else {
                c.stray.push((f.handle, pen.handle));
            }
        }
    }
    c
}

/// The check of every firestop in `d` (a look at the whole model), the failing ones laid again.
pub(crate) fn check_and_relay(d: &mut Drawing, sp: &BuildingSpec) -> Check {
    let layer = layer_of("firestopping");
    let mut firestops = Vec::new();
    let mut walls = Vec::new();
    for e in d.model.iter() {
        if e.common.layer.eq_ignore_ascii_case(&layer) {
            if is_firestop(e)
                && let Some(h) = have_of(e)
            {
                firestops.push(h);
            }
        } else if matches!(e.kind, EntityKind::Mesh(_))
            && !e.common.layer.starts_with(LAYER_PREFIX)
            && super::super::wallgen::made_as(e).as_deref() == Some("wall")
        {
            walls.push(e.handle);
        }
        if firestops.len() >= MAX_FIRESTOPS {
            break;
        }
    }
    let mut c = check_of(d, sp, &firestops, &walls);
    relay(d, &mut c, Look::Whole);
    c
}

/// The check over the kept look (every firestop and wall as last looked at).
fn check_seen(d: &Drawing) -> Option<Check> {
    let sp = spec_of(d)?;
    let (firestops, walls) = SEEN.with(|c| {
        let c = c.borrow();
        let mut firestops: Vec<&Have> = c.firestops.values().collect();
        firestops.sort_unstable_by_key(|h| h.handle);
        (firestops.into_iter().take(MAX_FIRESTOPS).cloned().collect::<Vec<_>>(), c.walls.iter().copied().collect::<Vec<_>>())
    });
    if firestops.is_empty() {
        return None;
    }
    Some(check_of(d, &sp, &firestops, &walls))
}

/// The check's failing firestops laid again: their penetrants' crossings found again by the rule
/// (a firestop not where the rule lays it goes, the rule's comes). `look`: where the look at the
/// model starts (the kept one only when it is `d`'s).
fn relay(d: &mut Drawing, c: &mut Check, look: Look) {
    if c.stray.is_empty() {
        return;
    }
    let pens: Vec<Handle> = c.stray.iter().map(|s| s.1).collect::<BTreeSet<_>>().into_iter().collect();
    c.relaid = follow_changed(d, &[], &pens, look).map_or(0, |f| f.added);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    thread_local! {
        /// Following switched off (the probe's "before").
        pub(crate) static OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// One storey 40' x 24': exterior walls and a rated partition at x = 240 (type P1, 1 HR), built
    /// with its trades; a conduit piece across the partition at each `ys`.
    fn built(ys: &[f64]) -> (Session, Vec<Handle>) {
        use serde_json::json;
        let mut s = Session::new();
        s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap_or_default();
        let rect = |s: &mut Session, a: [f64; 2], b: [f64; 2]| {
            s.execute("pline", &json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true})).unwrap_or_default();
        };
        rect(&mut s, [0.0, 0.0], [480.0, 288.0]);
        rect(&mut s, [7.25, 7.25], [472.75, 280.75]);
        for x in [237.5625, 242.4375] {
            s.execute("line", &json!({"points": [[x, 7.25], [x, 280.75]]})).unwrap_or_default();
        }
        let spec = json!({
            "version": 1, "units_per_foot": 12,
            "levels": [{"name": "1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": [-100, -100, 1000, 1000]}],
            "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "X1"}],
            "wall_types": [
                {"name": "X1", "thickness_in": 7.25, "from": "pairs"},
                {"name": "P1", "thickness_in": 4.875, "from": "pairs", "assembly": {"tag": "P1", "fire_rating": "1 HR", "layers": [
                    {"material": "5/8\" Type X gypsum board", "thickness_in": 0.625, "category": "board", "side": "side1"},
                    {"material": "3 5/8\" 20 ga metal studs", "thickness_in": 3.625, "category": "framing", "side": "core"},
                    {"material": "5/8\" Type X gypsum board", "thickness_in": 0.625, "category": "board", "side": "side2"}]}}
            ],
            "walls": [{"level": "1", "a": [240.0, 7.25], "b": [240.0, 280.75], "wall_type": "P1"}]
        });
        s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap_or_default();
        s.execute("model.build", &json!({})).unwrap_or_default();
        let runs = ys.iter().filter_map(|y| s.doc_mut().ok().and_then(|d| add_run(d, 100.0, 400.0, *y))).collect();
        s.execute("bim.atoms.build", &json!({"trades": ["firestopping"]})).unwrap_or_default();
        (s, runs)
    }

    /// A conduit piece as a box body from `x0` to `x1` at `y`, 8'6" up, on level 1.
    fn add_run(d: &mut Drawing, x0: f64, x1: f64, y: f64) -> Option<Handle> {
        add_box(d, [x0, y - 1.0, 101.0], [x1, y + 1.0, 103.0], "1")
    }

    /// A 1" conduit piece as the box `lo`..`hi` on `level`.
    fn add_box(d: &mut Drawing, lo: [f64; 3], hi: [f64; 3], level: &str) -> Option<Handle> {
        let mut m = Mesh { vertices: Vec::new(), faces: Vec::new(), kind: cadaddy_doc::MeshKind::Polyface };
        for z in [lo[2], hi[2]] {
            for (x, y) in [(lo[0], lo[1]), (hi[0], lo[1]), (hi[0], hi[1]), (lo[0], hi[1])] {
                m.vertices.push(Vec3::new(x, y, z));
            }
        }
        for f in [[3u32, 2, 1, 0], [4, 5, 6, 7], [0, 1, 5, 4], [1, 2, 6, 5], [2, 3, 7, 6], [3, 0, 4, 7]] {
            m.faces.push(cadaddy_doc::MeshFace { v: f.to_vec(), hidden: 0 });
        }
        let t = |v: &str| RawTag { code: 1000, value: v.into() };
        let xdata = vec![
            RawTag { code: 1001, value: super::super::super::wallgen::APP.into() },
            t("mep"),
            t(level),
            t("0"),
            t("kind:conduit"),
            t("part:segment"),
            t("size:1\""),
        ];
        d.add(&Space::Model, Common { layer: "E-CONDUIT".into(), xdata: xdata.into(), ..Common::default() }, EntityKind::Mesh(m)).ok()
    }

    /// The firestops' plan spots, by y.
    fn spots(d: &Drawing) -> Vec<[f64; 2]> {
        let mut v: Vec<[f64; 2]> = d
            .model
            .iter()
            .filter(|e| is_firestop(e))
            .filter_map(|e| super::super::super::fieldview::mesh_box(e))
            .map(|(lo, hi)| [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0])
            .collect();
        v.sort_by(|a, b| a[1].total_cmp(&b[1]));
        v
    }

    /// A job's step after the build that makes a run again (a new element, no command): the next
    /// step boundary puts its firestop at its crossing and takes the old one away; a step that
    /// changes nothing leaves them.
    #[test]
    fn a_job_step_that_makes_runs_again_takes_their_firestops_along() {
        let (mut s, runs) = built(&[60.0, 200.0]);
        assert_eq!(spots(s.doc().unwrap_or(&Drawing::default())).len(), 2);
        steps_reset();
        after_step(&mut s);
        // The step: the run at y = 60 cut again 2 ft over, as a routing pass makes its pieces anew.
        if let Ok(d) = s.doc_mut() {
            d.model.remove(runs[0]);
            add_run(d, 100.0, 400.0, 84.0);
        }
        after_step(&mut s);
        let got = spots(s.doc().unwrap_or(&Drawing::default()));
        assert_eq!(got.len(), 2, "{got:?}");
        assert!((got[0][0] - 240.0).abs() < 1.0 && (got[0][1] - 84.0).abs() < 1.0, "{got:?}");
        assert!((got[1][1] - 200.0).abs() < 1.0, "{got:?}");
        // Nothing changed: nothing moves.
        let ids: Vec<Handle> = s.doc().map(|d| d.model.iter().filter(|e| is_firestop(e)).map(|e| e.handle).collect()).unwrap_or_default();
        after_step(&mut s);
        let again: Vec<Handle> = s.doc().map(|d| d.model.iter().filter(|e| is_firestop(e)).map(|e| e.handle).collect()).unwrap_or_default();
        assert_eq!(ids, again);
        steps_reset();
    }

    /// The routing's cut calls it with what it removed and made: the removed pieces' firestops go,
    /// the new pieces get theirs; a model whose firestops stand on runs no longer in it has every
    /// crossing found again.
    #[test]
    fn the_cut_again_and_a_stale_model_are_brought_to_their_crossings() {
        let (mut s, runs) = built(&[60.0, 200.0, 250.0]);
        let Ok(d) = s.doc_mut() else { return };
        d.model.remove(runs[0]);
        let made: Vec<Handle> = add_run(d, 100.0, 400.0, 30.0).into_iter().collect();
        let done = follow_changed(d, &runs[..1], &made, Look::Whole);
        assert_eq!(done, Some(Followed { added: 1, removed: 1, kept: 0, off: 0 }));
        let got = spots(d);
        assert_eq!(got.len(), 3, "{got:?}");
        assert!((got[0][1] - 30.0).abs() < 1.0, "{got:?}");
        // Runs made again with nothing said (a model laid out before this): the next edit finds
        // every crossing again.
        d.model.remove(runs[1]);
        d.model.remove(runs[2]);
        let other = add_run(d, 100.0, 400.0, 150.0);
        let edited = add_run(d, 100.0, 300.0, 270.0);
        let done = follow_changed(d, &[], &edited.into_iter().collect::<Vec<_>>(), Look::Whole);
        assert_eq!(done.map(|f| (f.added, f.removed)), Some((2, 2)));
        let got = spots(d);
        let ys: Vec<i64> = got.iter().map(|p| p[1].round() as i64).collect();
        assert_eq!(ys, vec![30, 150, 270], "{got:?}");
        assert!(other.is_some());
    }

    /// Two storeys 40' x 24' with a 1-hour floor between them, the second's plan drawn 60,000 in
    /// east of the first (its base point there), built stacked into one building; a 4" riser at
    /// (100, 100) on the first floor's plan from 1 ft up through the second floor.
    fn two_storeys() -> Session {
        use serde_json::json;
        let mut s = Session::new();
        s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap_or_default();
        for x0 in [0.0, 60_000.0] {
            for (a, b) in [([x0, 0.0], [x0 + 480.0, 288.0]), ([x0 + 7.25, 7.25], [x0 + 472.75, 280.75])] {
                s.execute("pline", &json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true})).unwrap_or_default();
            }
        }
        let spec = json!({
            "version": 1, "units_per_foot": 12, "stack": true,
            "levels": [
                {"name": "Level 1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": [-100, -100, 1000, 1000], "base": [0, 0]},
                {"name": "Level 2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 9, "region": [59_900, -100, 61_000, 1000], "base": [60_000, 0]}
            ],
            "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "X1"}],
            "wall_types": [{"name": "X1", "thickness_in": 7.25, "from": "pairs"}],
            "mep": {
                "systems": [{"name": "P-SAN", "layer": "P-SAN", "kind": "pipe", "size_in": [4, 4], "bottom_ft": 1}],
                "runs": [{"system": "P-SAN", "level": "Level 1", "points": [[100, 100]], "size_in": [4, 4], "bottoms_ft": [1], "top_ft": 18}]
            }
        });
        s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap_or_default();
        s.execute("model.build", &json!({})).unwrap_or_default();
        s
    }

    /// The floor firestops' spots and the stacking move each records, with their level.
    fn floor_spots(d: &Drawing) -> Vec<(String, [f64; 3], Vec2)> {
        d.model
            .iter()
            .filter(|e| is_firestop(e) && super::super::super::bimlook::made_tag(e, "type").is_some_and(|t| t.contains("floor")))
            .filter_map(|e| {
                let (lo, hi) = super::super::super::fieldview::mesh_box(e)?;
                let at = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];
                Some((super::super::super::bspec::made_level(e).unwrap_or_default(), at, super::super::super::bspec::stacked_by(e)))
            })
            .collect()
    }

    /// Q6815: a riser's floor firestop stands where the riser meets the floor in the riser's own
    /// frame, whichever pass lays it: the build (before its levels are stacked), a layout of the
    /// trades on the stacked model, the follow after the riser moves; never at the upper plan's
    /// spot on the sheet (60,000 in off the building). It records the floor's stacking move like
    /// the floor's own objects, and the check finds none off its riser.
    #[test]
    fn a_risers_floor_firestop_stands_on_the_riser_whichever_pass_lays_it() {
        use serde_json::json;
        let mut s = two_storeys();
        let riser = |s: &Session| -> Option<(Handle, Vec3, Vec3)> {
            let d = s.doc().ok()?;
            d.model.iter().filter(|e| is_penetrant(e)).filter_map(|e| pen_of(e)).find(|p| p.4.contains('4')).map(|p| (p.0, p.2, p.3))
        };
        let Some((h, a, b)) = riser(&s) else { panic!("no riser built") };
        assert!((a.x - 100.0).abs() < 1.0 && (a.y - 100.0).abs() < 1.0 && (b.x - a.x).abs() < 1e-6, "{a:?} {b:?}");
        let check = |s: &Session, x: f64, why: &str| {
            let d = s.doc().cloned().unwrap_or_default();
            let got = floor_spots(&d);
            assert_eq!(got.len(), 1, "{why}: {got:?}");
            let (level, at, _) = &got[0];
            assert_eq!(level, "Level 2", "{why}");
            assert!((at[0] - x).abs() < 1.0 && (at[1] - 100.0).abs() < 1.0 && (at[2] - 120.0).abs() < 4.0, "{why}: {got:?}");
        };
        // The build: laid before the stack, taken back with the floor's objects.
        check(&s, 100.0, "as built");
        let floor_move = floor_spots(s.doc().unwrap_or(&Drawing::default()))[0].2;
        assert!((floor_move.x + 60_000.0).abs() < 1.0, "the floor's move recorded: {floor_move:?}");
        // The trades laid again on the stacked model.
        s.execute("bim.atoms.build", &json!({"trades": ["firestopping"]})).unwrap_or_default();
        check(&s, 100.0, "laid again on the stacked model");
        assert!(floor_spots(s.doc().unwrap_or(&Drawing::default()))[0].2.dist(floor_move) < 1e-6, "its move recorded again");
        // The riser (its pieces cut at the floor) moved 2 ft east: the follow lays its firestop
        // with it.
        let pieces: Vec<String> = s
            .doc()
            .map(|d| d.model.iter().filter(|e| is_penetrant(e)).filter_map(|e| pen_of(e)).filter(|p| p.4.contains('4')).map(|p| p.0.hex()).collect())
            .unwrap_or_default();
        assert!(pieces.contains(&h.hex()), "{pieces:?}");
        s.execute("move", &json!({"handles": pieces, "delta": [24.0, 0.0]})).unwrap_or_default();
        check(&s, 124.0, "after the riser moved");
        // The check finds it on its riser; one laid off the building (as the earlier rule laid
        // them: the upper plan's spot on the sheet) is found and laid again on the riser.
        let mut d = s.doc().cloned().unwrap_or_default();
        let Some(sp) = spec_of(&d) else { panic!("no spec") };
        let c = check_and_relay(&mut d, &sp);
        assert_eq!((c.checked, c.off, c.off_assembly, c.outside, c.relaid), (1, 0, 0, 0, 0), "{c:?}");
        let fs: Vec<Handle> = d.model.iter().filter(|e| is_firestop(e)).map(|e| e.handle).collect();
        for h in &fs {
            let _ = d.modify_entity(*h, |e| e.kind.transform(&cadaddy_geom::Mat3::translate(Vec2::new(64_210.0, 38.0))));
        }
        let c = check_and_relay(&mut d, &sp);
        assert_eq!((c.checked, c.off, c.off_assembly, c.outside, c.relaid), (1, 1, 1, 1, 1), "{c:?}");
        assert!(c.worst_in > 64_000.0, "{c:?}");
        let got = floor_spots(&d);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!((got[0].1[0] - 124.0).abs() < 1.0 && (got[0].1[1] - 100.0).abs() < 1.0, "{got:?}");
        let c = check_and_relay(&mut d, &sp);
        assert_eq!((c.off, c.relaid), (0, 0), "{c:?}");
        // A riser piece laid on the stacked model through the floor, not cut at it (a riser
        // cable's or conduit's run, the first floor's): its floor firestop is on it too.
        let Some(up) = add_box(&mut d, [299.0, 199.0, 12.0], [301.0, 201.0, 200.0], "Level 1") else { panic!("no piece") };
        let done = follow_changed(&mut d, &[], &[up], Look::Whole);
        assert_eq!(done.map(|f| (f.added, f.off)), Some((1, 0)));
        let got: Vec<[f64; 3]> = floor_spots(&d).into_iter().map(|g| g.1).filter(|at| at[1] > 150.0).collect();
        assert_eq!(got.len(), 1, "{got:?}");
        assert!((got[0][0] - 300.0).abs() < 1.0 && (got[0][1] - 200.0).abs() < 1.0 && (got[0][2] - 120.0).abs() < 4.0, "{got:?}");
    }

    /// The same commands replayed on the same model give the firestops the follow lays the same
    /// handles (Q6824): twenty runs across a rated wall moved 2 in one by one, then together, in
    /// fresh sessions; after every command each firestop's handle stands at the same crossing in
    /// every session (the crossings used to be found in the order of a hash set, a different one
    /// in each).
    #[test]
    fn the_same_commands_replayed_lay_their_firestops_under_the_same_handles() {
        use serde_json::json;
        let ys: Vec<f64> = (0..20).map(|i| 20.0 + 12.0 * f64::from(i)).collect();
        // Each firestop's handle and plan spot (in 1/16 in).
        let state = |s: &Session| -> Vec<(Handle, [i64; 2])> {
            let d = s.doc().cloned().unwrap_or_default();
            let mut v: Vec<(Handle, [i64; 2])> = d
                .model
                .iter()
                .filter(|e| is_firestop(e))
                .filter_map(|e| super::super::super::fieldview::mesh_box(e).map(|(lo, hi)| (e.handle, lo, hi)))
                .map(|(h, lo, hi)| (h, [((lo[0] + hi[0]) * 8.0).round() as i64, ((lo[1] + hi[1]) * 8.0).round() as i64]))
                .collect();
            v.sort_unstable();
            v
        };
        let replay = || -> Vec<Vec<(Handle, [i64; 2])>> {
            let (mut s, runs) = built(&ys);
            let mut after = vec![state(&s)];
            let all: Vec<String> = runs.iter().map(|h| h.hex()).collect();
            for h in &runs {
                s.execute("move", &json!({"handles": [h.hex()], "delta": [0.0, 2.0]})).unwrap_or_default();
                after.push(state(&s));
            }
            for _ in 0..2 {
                s.execute("move", &json!({"handles": all, "delta": [0.0, 2.0]})).unwrap_or_default();
                after.push(state(&s));
            }
            after
        };
        let first = replay();
        let last = first.last().cloned().unwrap_or_default();
        assert_eq!(last.len(), 20, "a firestop at each crossing: {last:?}");
        // Each at its run's crossing, 6 in over from where it was built.
        let mut at: Vec<i64> = last.iter().map(|f| f.1[1]).collect();
        at.sort_unstable();
        assert_eq!(at, ys.iter().map(|y| ((y + 6.0) * 16.0).round() as i64).collect::<Vec<_>>());
        for n in 1..6 {
            let again = replay();
            assert_eq!(again.len(), first.len());
            for (i, (a, b)) in again.iter().zip(&first).enumerate() {
                assert_eq!(a, b, "replay {n}, after command {i}: a firestop under another's handle");
            }
        }
    }

    /// A follow-up's pieces come out in one order whatever order they were found in (by host,
    /// touches, level, body); pieces linked by index keep theirs.
    #[test]
    fn a_follow_ups_pieces_are_laid_in_one_order_whatever_order_they_were_found_in() {
        let piece = |host: u64, pen: u64, y: f64| {
            let mut p = Piece::new("firestopping", "firestop", "firestop", "1", Source::computed());
            p.host = Some(Handle(host));
            p.touches = vec![Handle(host), Handle(pen)];
            p.blocks.push(Block::new(Vec2::new(0.0, y), Vec2::new(4.0, y), 6.0, 99.0, 105.0));
            p
        };
        let key = |v: &[Piece]| v.iter().map(|p| (p.host, p.touches.clone(), p.blocks[0].a.y)).collect::<Vec<_>>();
        let found = vec![piece(9, 3, 10.0), piece(7, 5, 30.0), piece(7, 4, 20.0), piece(9, 3, 5.0), piece(7, 4, 2.0)];
        let mut sorted = found.clone();
        in_fixed_order(&mut sorted);
        let want = [(7, 4, 2.0), (7, 4, 20.0), (7, 5, 30.0), (9, 3, 5.0), (9, 3, 10.0)];
        assert_eq!(key(&sorted), want.iter().map(|(h, p, y)| (Some(Handle(*h)), vec![Handle(*h), Handle(*p)], *y)).collect::<Vec<_>>());
        for turn in 1..found.len() {
            let mut again = found.clone();
            again.rotate_left(turn);
            again.reverse();
            in_fixed_order(&mut again);
            assert_eq!(key(&again), key(&sorted), "found in another order ({turn})");
        }
        let mut linked = found.clone();
        if let Some(p) = linked.first_mut() {
            p.links = vec![1];
        }
        in_fixed_order(&mut linked);
        assert_eq!(key(&linked), key(&found), "linked pieces keep their order");
    }

    /// A run's body moved by an edit that left its stored ends behind (Q6815): the firestop is
    /// laid where the body crosses the wall, not at the ends it left.
    #[test]
    fn a_runs_body_moved_without_its_stored_ends_is_where_its_firestop_goes() {
        let (mut s, runs) = built(&[60.0]);
        let Ok(d) = s.doc_mut() else { return };
        let Some(h) = runs.first().copied() else { return };
        let _ = d.modify_entity(h, |e| {
            let mut ps = props::read(&e.common.xdata);
            ps.set("start", Prop::new("100,74,102", Source::computed()));
            ps.set("end", Prop::new("400,74,102", Source::computed()));
            e.common.xdata = props::write(&e.common.xdata, &ps).into();
        });
        let pen = d.model.get(h).and_then(|e| pen_of(e));
        assert!(pen.as_ref().is_some_and(|p| (p.2.y - 60.0).abs() < 1e-6), "the body's axis: {:?}", pen.map(|p| (p.2, p.3)));
        // Ends inside the body are its centreline.
        let _ = d.modify_entity(h, |e| {
            let mut ps = props::read(&e.common.xdata);
            ps.set("start", Prop::new("100,60.5,102", Source::computed()));
            ps.set("end", Prop::new("400,60.5,102", Source::computed()));
            e.common.xdata = props::write(&e.common.xdata, &ps).into();
        });
        let pen = d.model.get(h).and_then(|e| pen_of(e));
        assert!(pen.as_ref().is_some_and(|p| (p.2.y - 60.5).abs() < 1e-6), "{:?}", pen.map(|p| (p.2, p.3)));
    }

    /// The rule's check over a whole model: every crossing of a rated wall or floor with one
    /// firestop within 1 in, no firestop without a crossing within 1 in.
    fn census(d: &Drawing) -> Value {
        let Some(sp) = d.building_spec.as_deref().and_then(|j| cadaddy_walk3d::BuildingSpec::from_json(j).ok()) else { return Value::Null };
        let r = Rules::of(d, &sp);
        let upf = upf_of(&sp);
        let k = upf / 12.0;
        let rated: Vec<Rated> = d.model.iter().filter_map(|e| rated_wall(e, &sp)).collect();
        let pens: Vec<Pen> = d.model.iter().filter(|e| is_penetrant(e)).filter_map(|e| pen_of(e)).collect();
        let rooms = Rooms::of(d);
        let env = Envelope::of(d, &sp, &r, upf, &|l, p| rooms.at(l, p));
        let wp = wall_firestops(&rated, &pens, &r, upf, k, &|_, _| true, &env);
        let fp = floor_firestops(d, &sp, &pens, &r, k);
        let mut want: Vec<(Vec3, bool)> = wp.iter().filter_map(middle).map(|m| (m, true)).collect();
        want.extend(fp.iter().filter_map(middle).map(|m| (m, false)));
        let have: Vec<Have> = d.model.iter().filter(|e| is_firestop(e)).filter_map(|e| have_of(e)).filter(|h| !h.hand).collect();
        let cell = 2.0 * k;
        let key = |p: Vec3| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64, (p.z / cell).floor() as i64);
        let near = |pts: &[Vec3]| {
            let mut g: HashMap<(i64, i64, i64), Vec<Vec3>> = HashMap::new();
            for p in pts {
                g.entry(key(*p)).or_default().push(*p);
            }
            g
        };
        let any_within = |g: &HashMap<(i64, i64, i64), Vec<Vec3>>, p: Vec3| {
            let (x, y, z) = key(p);
            (-1..=1).any(|i| (-1..=1).any(|j| (-1..=1).any(|l| g.get(&(x + i, y + j, z + l)).is_some_and(|v| v.iter().any(|q| (*q - p).len() <= k)))))
        };
        let hg = near(&have.iter().map(|h| h.at).collect::<Vec<_>>());
        let wg = near(&want.iter().map(|w| w.0).collect::<Vec<_>>());
        let without_wall = want.iter().filter(|w| w.1 && !any_within(&hg, w.0)).count();
        // The crossings without one, by what the penetrant is and whether a firestop names it.
        let mut missing: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        for p in wp.iter().chain(&fp).filter(|p| middle(p).is_some_and(|m| !any_within(&hg, m))) {
            let pen = p.touches.first().and_then(|h| d.model.get(*h));
            let named = have.iter().any(|h| p.touches.first().is_some_and(|t| h.touches.contains(t)));
            let part = pen.and_then(|e| super::super::super::bimlook::made_tag(e, "part")).unwrap_or("-").to_string();
            let sys = pen.and_then(|e| super::super::super::bimlook::made_tag(e, "system")).unwrap_or("-").to_string();
            let c = format!(
                "{} {} {} {}",
                if p.host.is_some() { "wall" } else { "floor" },
                part,
                sys,
                if named { "named elsewhere" } else { "never named" }
            );
            *missing.entry(c).or_default() += 1;
        }
        let without_floor = want.iter().filter(|w| !w.1 && !any_within(&hg, w.0)).count();
        let orphans: Vec<&Have> = have.iter().filter(|h| !any_within(&wg, h.at)).collect();
        // Why: what it touches gone, or still there and crossing elsewhere (how far), or no
        // crossing of the two any more.
        let mut why: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        let wantp = wall_firestops(&rated, &pens, &r, upf, k, &|_, _| true, &env);
        for h in &orphans {
            let gone = h.touches.iter().filter(|t| d.model.get(**t).is_none()).count();
            let c = if gone > 0 {
                format!("touches gone: {gone} of {}", h.touches.len())
            } else if let Some(w) = wantp.iter().find(|w| {
                let mut t = w.touches.clone();
                t.sort_unstable();
                t == h.touches
            }) {
                let dd = middle(w).map(|m| (m - h.at).len() / k).unwrap_or(-1.0);
                format!(
                    "same pair crossing {} in away",
                    if dd < 12.0 {
                        format!("{:.0}", dd)
                    } else if dd < 120.0 {
                        "1-10 ft".into()
                    } else {
                        ">10 ft".into()
                    }
                )
            } else if h.touches.len() == 1 {
                "floor: riser no longer passes".into()
            } else {
                "pair no longer crosses".into()
            };
            *why.entry(c).or_default() += 1;
        }
        let orphans = orphans.len();
        serde_json::json!({
            "rated_walls": rated.len(), "penetrants": pens.len(), "crossings_wall": want.iter().filter(|w| w.1).count(),
            "crossings_floor": want.iter().filter(|w| !w.1).count(), "firestops": have.len(),
            "crossings_without_firestop": {"wall": without_wall, "floor": without_floor}, "firestops_without_crossing": orphans, "why": why, "missing": missing,
        })
    }

    /// The far-off probe (Q6815): `Q6815_CDY=<built .cdy>`: the firestops checked as the model
    /// holds them, after the check lays the failing ones again, and after the firestopping is
    /// laid out anew on the model.
    #[test]
    #[ignore]
    fn probe_far_off() {
        let Ok(path) = std::env::var("Q6815_CDY") else { return };
        crate::cmd::file::set_io(crate::cmd::file::IoHooks {
            read: |b, n| cadaddy_io::read(b, n).map_err(|e| e.to_string()),
            write: |d, n| cadaddy_io::write(d, n).map_err(|e| e.to_string()),
            plot: None,
            read_pdf: None,
            read_dwf: None,
            write_dwfx: None,
        });
        let mut s = Session::new();
        let o = s.execute("open", &serde_json::json!({"path": path}));
        eprintln!("open: {}", o.map(|v| v.to_string().chars().take(200).collect::<String>()).unwrap_or_else(|e| e.to_string()));
        let mut d = s.doc().cloned().unwrap_or_default();
        let Some(sp) = spec_of(&d) else { return };
        let firestops = |d: &Drawing| d.model.iter().filter(|e| is_firestop(e)).count();
        let floor = |d: &Drawing| floor_spots(d).len();
        let f = super::super::openings::Frames::of(&d, &sp);
        eprintln!("stacked {} moves {:?}", f.stacked, f.moves);
        // As held: the check only.
        let held: Vec<Have> = d.model.iter().filter(|e| is_firestop(e)).filter_map(|e| have_of(e)).collect();
        let walls: Vec<Handle> = d
            .model
            .iter()
            .filter(|e| !e.common.layer.starts_with(LAYER_PREFIX) && super::super::super::wallgen::made_as(e).as_deref() == Some("wall"))
            .map(|e| e.handle)
            .collect();
        let t = web_time::Instant::now();
        let c = check_of(&d, &sp, &held, &walls);
        eprintln!("as held: {} firestops ({} floor): {} ({:.2} s)", firestops(&d), floor(&d), c.json(), t.elapsed().as_secs_f64());
        // By level and what the penetrant is, the off ones.
        let mut by: std::collections::BTreeMap<String, (usize, f64, f64)> = std::collections::BTreeMap::new();
        for (fs, pen) in &c.stray {
            let (Some(fe), Some(pe)) = (d.model.get(*fs), d.model.get(*pen)) else { continue };
            let (Some((fl, fh)), Some((pl, ph))) = (super::super::super::fieldview::mesh_box(fe), super::super::super::fieldview::mesh_box(pe))
            else {
                continue;
            };
            let dx = (fl[0] + fh[0]) / 2.0 - (pl[0] + ph[0]) / 2.0;
            let dy = (fl[1] + fh[1]) / 2.0 - (pl[1] + ph[1]) / 2.0;
            let key = format!(
                "{} riser {} {}",
                super::super::super::bspec::made_level(fe).unwrap_or_default(),
                super::super::super::bspec::made_level(pe).unwrap_or_default(),
                super::super::super::bimlook::made_tag(pe, "part").unwrap_or("-")
            );
            let e = by.entry(key).or_insert((0, dx, dy));
            e.0 += 1;
        }
        for (k, v) in &by {
            eprintln!("  {k}: {} (e.g. dx {:.0} dy {:.0})", v.0, v.1, v.2);
        }
        let t = web_time::Instant::now();
        let c = check_and_relay(&mut d, &sp);
        eprintln!("check + relay: {} ({:.2} s)", c.json(), t.elapsed().as_secs_f64());
        let c = check_and_relay(&mut d, &sp);
        eprintln!("after relay: {} firestops ({} floor): {}", firestops(&d), floor(&d), c.json());
        // The firestopping laid out anew on the stacked model.
        let t = web_time::Instant::now();
        let r = s.execute("bim.atoms.build", &serde_json::json!({"trades": ["firestopping"]}));
        eprintln!(
            "bim.atoms.build firestopping ({:.1} s): {}",
            t.elapsed().as_secs_f64(),
            r.map(|v| format!("pieces {} checks.firestops {}", v["pieces"], v["checks"]["firestops"])).unwrap_or_else(|e| e.to_string())
        );
        let mut d = s.doc().cloned().unwrap_or_default();
        let held: Vec<Have> = d.model.iter().filter(|e| is_firestop(e)).filter_map(|e| have_of(e)).collect();
        let c = check_of(&d, &sp, &held, &walls);
        for (fs, pen) in c.stray.iter().take(12) {
            let (Some(fe), Some(pe)) = (d.model.get(*fs), d.model.get(*pen)) else { continue };
            eprintln!(
                "  off: {} {:?} pen {} {} {} {:?}",
                super::super::super::bimlook::made_tag(fe, "type").unwrap_or("-"),
                super::super::super::fieldview::mesh_box(fe),
                super::super::super::bspec::made_level(pe).unwrap_or_default(),
                super::super::super::bimlook::made_tag(pe, "part").unwrap_or("-"),
                super::super::super::bimlook::made_tag(pe, "size").unwrap_or("-"),
                super::super::super::fieldview::mesh_box(pe)
            );
        }
        let c = check_and_relay(&mut d, &sp);
        eprintln!("laid anew: {} firestops ({} floor): {}", firestops(&d), floor(&d), c.json());
    }

    /// The hotel probe: `Q6781_CDY=<built .cdy>` (and `Q6781_OFF=1` for the model as it was before
    /// the follow): the check as built, after every run is routed again, after some runs moved.
    #[test]
    #[ignore]
    fn probe_built_model() {
        let Ok(path) = std::env::var("Q6781_CDY") else { return };
        OFF.with(|c| c.set(std::env::var("Q6781_OFF").is_ok()));
        crate::cmd::file::set_io(crate::cmd::file::IoHooks {
            read: |b, n| cadaddy_io::read(b, n).map_err(|e| e.to_string()),
            write: |d, n| cadaddy_io::write(d, n).map_err(|e| e.to_string()),
            plot: None,
            read_pdf: None,
            read_dwf: None,
            write_dwfx: None,
        });
        let mut s = Session::new();
        let o = s.execute("open", &serde_json::json!({"path": path}));
        eprintln!("open: {}", o.map(|v| v.to_string().chars().take(200).collect::<String>()).unwrap_or_else(|e| e.to_string()));
        let t = web_time::Instant::now();
        eprintln!("as built: {}", census(s.doc().unwrap_or(&Drawing::default())));
        eprintln!("census {:.1} s", t.elapsed().as_secs_f64());
        if std::env::var("Q6781_NOREROUTE").is_err() {
            let t = web_time::Instant::now();
            let r = s.execute("conduit.reroute", &serde_json::json!({}));
            eprintln!(
                "reroute {:.1} s: {}",
                t.elapsed().as_secs_f64(),
                r.map(|v| v.to_string().chars().take(300).collect::<String>()).unwrap_or_else(|e| e.to_string())
            );
            eprintln!("after reroute: {}", census(s.doc().unwrap_or(&Drawing::default())));
        }
        // Every 40th conduit piece that crosses a rated wall moved 3 ft along its wall, one command each.
        let d = s.doc().cloned().unwrap_or_default();
        let Some(sp) = d.building_spec.as_deref().and_then(|j| cadaddy_walk3d::BuildingSpec::from_json(j).ok()) else { return };
        let r = Rules::of(&d, &sp);
        let upf = upf_of(&sp);
        let rated: Vec<Rated> = d.model.iter().filter_map(|e| rated_wall(e, &sp)).collect();
        let pens: Vec<Pen> = d.model.iter().filter(|e| is_penetrant(e)).filter_map(|e| pen_of(e)).collect();
        let crossing = wall_firestops(&rated, &pens, &r, upf, upf / 12.0, &|_, _| true, &Envelope::default());
        let mut moved = 0;
        let mut ms = Vec::new();
        for p in crossing.iter().step_by(40).take(25) {
            let (Some(pen), Some(w)) = (p.touches.first(), p.host.and_then(|h| rated.iter().find(|w| w.0.handle == h))) else { continue };
            let dv = w.0.u * (3.0 * upf);
            let t = web_time::Instant::now();
            if s.execute("move", &serde_json::json!({"handles": [pen.hex()], "delta": [dv.x, dv.y]})).is_ok() {
                moved += 1;
                ms.push(t.elapsed().as_secs_f64() * 1000.0);
            }
        }
        ms.sort_by(f64::total_cmp);
        eprintln!("moved {moved} runs, ms per move median {:?} max {:?}", ms.get(ms.len() / 2), ms.last());
        eprintln!("after moves: {}", census(s.doc().unwrap_or(&Drawing::default())));
    }

    // ── Firestops stop behind the exterior finish (Q6973) ──

    /// One storey 40' x 24' of 8 3/8" exterior walls drawn as pairs (outer faces on x = 0, x =
    /// 480, y = 0, y = 288): 2x6 studs with 1/2" sheathing, 1" continuous insulation and 3/4"
    /// stucco outside and 5/8" board inside, rated `rating` (none: not rated); a rated partition P1
    /// at x = 240 from the south wall's outer face to the north one's; a room each side of it; and
    /// a 1" pipe (box `lo`..`hi`) on level 1, the firestopping laid out.
    fn envelope(rating: Option<&str>, lo: [f64; 3], hi: [f64; 3]) -> (Session, Handle) {
        envelope_from(rating, 8.375, lo, hi)
    }

    /// [`envelope`] with the partition's south end at `part_from` (below 0: run on outside).
    fn envelope_from(rating: Option<&str>, part_from: f64, lo: [f64; 3], hi: [f64; 3]) -> (Session, Handle) {
        use serde_json::json;
        let mut s = Session::new();
        s.execute("layer.new", &json!({"name": "A-WALL", "current": true})).unwrap_or_default();
        let rect = |s: &mut Session, a: [f64; 2], b: [f64; 2]| {
            s.execute("pline", &json!({"vertices": [a, [b[0], a[1]], b, [a[0], b[1]]], "closed": true})).unwrap_or_default();
        };
        rect(&mut s, [0.0, 0.0], [480.0, 288.0]);
        rect(&mut s, [8.375, 8.375], [471.625, 279.625]);
        for x in [237.5625, 242.4375] {
            s.execute("line", &json!({"points": [[x, part_from], [x, 279.625]]})).unwrap_or_default();
        }
        s.execute("layer.new", &json!({"name": "A-ANNO", "current": true})).unwrap_or_default();
        for (x, name) in [(120.0, "OFFICE"), (360.0, "LOBBY")] {
            s.execute("text", &json!({"at": [x, 144.0], "height": 6, "text": name})).unwrap_or_default();
        }
        let mut asm = json!({"tag": "EXT1", "external": true, "layers": [
            {"material": "3/4\" stucco", "thickness_in": 0.75, "category": "finish", "side": "side1"},
            {"material": "1\" rigid insulation", "thickness_in": 1.0, "category": "insulation", "side": "side1"},
            {"material": "1/2\" wood structural panel sheathing", "thickness_in": 0.5, "category": "sheathing", "side": "side1"},
            {"material": "2x6 wood studs @ 16\" o.c.", "thickness_in": 5.5, "category": "framing", "side": "core"},
            {"material": "5/8\" Type X gypsum board", "thickness_in": 0.625, "category": "board", "side": "side2"}]});
        if let Some(r) = rating {
            asm["fire_rating"] = json!(r);
        }
        let spec = json!({
            "version": 1, "units_per_foot": 12,
            "levels": [{"name": "1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9, "region": [-100, -100, 1000, 1000]}],
            "layers": [{"layer": "A-WALL", "role": "wall", "wall_type": "EXT1"}],
            "wall_types": [
                {"name": "EXT1", "thickness_in": 8.375, "from": "pairs", "assembly": asm},
                {"name": "P1", "thickness_in": 4.875, "from": "pairs", "assembly": {"tag": "P1", "fire_rating": "1 HR", "layers": [
                    {"material": "5/8\" Type X gypsum board", "thickness_in": 0.625, "category": "board", "side": "side1"},
                    {"material": "3 5/8\" 20 ga metal studs", "thickness_in": 3.625, "category": "framing", "side": "core"},
                    {"material": "5/8\" Type X gypsum board", "thickness_in": 0.625, "category": "board", "side": "side2"}]}}
            ],
            "walls": [{"level": "1", "a": [240.0, part_from], "b": [240.0, 279.625], "wall_type": "P1"}],
            "rooms": [{"name": "OFFICE", "level": "1"}, {"name": "LOBBY", "level": "1"}]
        });
        s.execute("bspec.set", &json!({"replace": true, "spec": spec})).unwrap_or_default();
        s.execute("model.build", &json!({})).unwrap_or_default();
        let pipe = s.doc_mut().ok().and_then(|d| add_box(d, lo, hi, "1")).unwrap_or_default();
        s.execute("bim.atoms.build", &json!({"trades": ["firestopping"]})).unwrap_or_default();
        (s, pipe)
    }

    /// The firestops' bodies (their extents).
    fn firestop_boxes(d: &Drawing) -> Vec<([f64; 3], [f64; 3])> {
        d.model.iter().filter(|e| is_firestop(e)).filter_map(|e| super::super::super::fieldview::mesh_box(e)).collect()
    }

    /// The finding: a pipe through a rated 2x6 exterior wall (sheathing, 1" insulation, 3/4"
    /// stucco) got a firestop as deep as the whole wall, its outer face on the stucco's. It fills
    /// the board, studs and sheathing only: its outer face 1 3/4" (insulation and stucco) behind
    /// the wall's outer face, its inner face on the board's.
    #[test]
    fn a_firestop_through_an_exterior_wall_stops_behind_its_finish() {
        // The west wall: its outer face x = 0 (the stucco's), its board's face x = 8 3/8".
        let (s, _) = envelope(Some("1 HR"), [-24.0, 143.0, 101.0], [60.0, 145.0, 103.0]);
        let d = s.doc().cloned().unwrap_or_default();
        let west: Vec<([f64; 3], [f64; 3])> = firestop_boxes(&d).into_iter().filter(|(_, hi)| hi[0] < 20.0).collect();
        assert_eq!(west.len(), 1, "{:?}", firestop_boxes(&d));
        let (lo, hi) = west[0];
        assert!(lo[0] >= 1.75 - 1e-6, "outer face {} in: into the finish (its back at 1.75)", lo[0]);
        assert!((lo[0] - 1.75).abs() < 1e-6, "it fills the sheathing: {}", lo[0]);
        assert!((hi[0] - 8.375).abs() < 1e-6, "it fills the board: {}", hi[0]);
        // It says what it seals and by what rule.
        let e =
            d.model.iter().find(|e| is_firestop(e) && super::super::super::fieldview::mesh_box(e).is_some_and(|(l, _)| (l[0] - lo[0]).abs() < 1e-9));
        let seals = e.map(|e| props::read(&e.common.xdata)).and_then(|p| p.get("seals").map(Prop::text)).unwrap_or_default();
        assert!(seals.contains("sheathing") && seals.contains("framing") && seals.contains("board") && !seals.contains("finish"), "{seals}");
    }

    /// A rated partition run into an exterior wall that is not rated, a pipe in the exterior
    /// wall's stud cavity crossing it: the firestop, 6" along the partition, used to run out
    /// through the exterior wall's insulation and stucco. It stops behind them; the check finds
    /// none into the finish.
    #[test]
    fn a_firestop_at_a_partition_meeting_an_exterior_wall_stops_behind_its_finish() {
        // The south wall: its outer face y = 0, the back of its finish y = 1 3/4"; the pipe in
        // its stud cavity, 3 1/2" in.
        let (mut s, _) = envelope(None, [200.0, 3.0, 101.0], [280.0, 4.0, 103.0]);
        let d = s.doc().cloned().unwrap_or_default();
        let at: Vec<([f64; 3], [f64; 3])> = firestop_boxes(&d).into_iter().filter(|(lo, hi)| lo[0] < 240.0 && hi[0] > 240.0).collect();
        assert_eq!(at.len(), 1, "{:?}", firestop_boxes(&d));
        assert!(at[0].0[1] >= 1.75 - 1e-6, "into the finish: {:?}", at[0]);
        assert!(at[0].0[1] < 3.0 && at[0].1[1] > 4.0, "it still seals round the pipe: {:?}", at[0]);
        let Some(sp) = spec_of(&d) else { panic!("no spec") };
        let c = s.doc_mut().map(|d| check_and_relay(d, &sp)).unwrap_or_default();
        assert_eq!((c.through_finish, c.relaid), (0, 0), "{c:?}");
    }

    /// A rated wall run on past the facade (a wing's, a screen wall's), a pipe crossing it just
    /// outside the exterior wall: its firestop, 6" along the wall, used to reach back into the
    /// stucco. It stops at the finish's face, on its own side.
    #[test]
    fn a_firestop_just_outside_an_exterior_wall_stops_at_its_finish_face() {
        // The partition from 2' outside the south wall's face (y = 0); the pipe 2" out.
        let (s, _) = envelope_from(None, -24.0, [200.0, -2.5, 101.0], [280.0, -1.5, 103.0]);
        let d = s.doc().cloned().unwrap_or_default();
        let at: Vec<([f64; 3], [f64; 3])> = firestop_boxes(&d).into_iter().filter(|(lo, hi)| lo[0] < 240.0 && hi[0] > 240.0 && lo[1] < 0.0).collect();
        assert_eq!(at.len(), 1, "{:?}", firestop_boxes(&d));
        assert!(at[0].1[1] <= 1e-6, "into the finish: {:?}", at[0]);
        assert!(at[0].0[1] < -2.5, "it still seals round the pipe: {:?}", at[0]);
    }

    /// A model laid out before the rule (a firestop through the finish): the check finds it and
    /// lays it again behind the finish; the next check finds none.
    #[test]
    fn a_firestop_through_the_finish_already_in_a_model_is_laid_again() {
        let (mut s, _) = envelope(Some("1 HR"), [-24.0, 143.0, 101.0], [60.0, 145.0, 103.0]);
        let Some(h) = s.doc().ok().and_then(|d| d.model.iter().find(|e| is_firestop(e)).map(|e| e.handle)) else { panic!("no firestop") };
        // As the old rule laid it: the wall's whole depth.
        if let Ok(d) = s.doc_mut() {
            d.model.modify(h, |e| {
                if let EntityKind::Mesh(m) = &mut e.kind {
                    for v in m.vertices.iter_mut() {
                        v.x = if v.x < 4.0 { 0.0 } else { 8.375 };
                    }
                }
            });
        }
        let Some(sp) = s.doc().ok().and_then(spec_of) else { panic!("no spec") };
        let c = s.doc_mut().map(|d| check_and_relay(d, &sp)).unwrap_or_default();
        assert_eq!((c.through_finish, c.relaid), (1, 1), "{c:?}");
        let d = s.doc().cloned().unwrap_or_default();
        assert!(d.model.get(h).is_none(), "the old one goes");
        let west: Vec<([f64; 3], [f64; 3])> = firestop_boxes(&d).into_iter().filter(|(_, hi)| hi[0] < 20.0).collect();
        assert!(west.len() == 1 && west[0].0[0] >= 1.75 - 1e-6, "{west:?}");
        let again = s.doc_mut().map(|d| check_and_relay(d, &sp)).unwrap_or_default();
        assert_eq!(again.through_finish, 0, "{again:?}");
    }

    /// The sealed layers across a wall: the core and the rules' face categories, never the
    /// exterior insulation or finish; none when the assembly lists none.
    #[test]
    fn a_firestop_seals_the_core_board_and_sheathing_only() {
        use cadaddy_walk3d::{Assembly, AssemblyLayer, LayerSide};
        let layer = |th: f64, side: LayerSide, cat: &str| AssemblyLayer {
            material: cat.into(),
            thickness_in: th,
            side,
            category: cat.into(),
            in_cavity: false,
            spacing_in: None,
        };
        let seals: Vec<String> = ["FRAMING", "MASONRY", "BOARD", "SHEATHING"].map(String::from).to_vec();
        let asm = Assembly {
            external: true,
            layers: vec![
                layer(0.75, LayerSide::Side1, "finish"),
                layer(1.0, LayerSide::Side1, "insulation"),
                layer(0.5, LayerSide::Side1, "sheathing"),
                layer(5.5, LayerSide::Core, "framing"),
                layer(0.625, LayerSide::Side2, "board"),
            ],
            ..Assembly::default()
        };
        let (lo, hi, what) = super::super::openings::sealed_span(&asm, &seals, 1.0).unwrap_or_default();
        assert!((lo + 4.1875).abs() < 1e-9 && (hi - 2.4375).abs() < 1e-9, "{lo} {hi}");
        assert_eq!(what, "sheathing, framing, board");
        // Furring between the board and the studs is filled through (the span is one piece).
        let asm2 = Assembly {
            layers: vec![
                layer(0.625, LayerSide::Side1, "board"),
                layer(3.5, LayerSide::Core, "framing"),
                layer(0.5, LayerSide::Side2, "furring"),
                layer(0.625, LayerSide::Side2, "board"),
            ],
            ..Assembly::default()
        };
        let (lo, hi, _) = super::super::openings::sealed_span(&asm2, &seals, 1.0).unwrap_or_default();
        assert!((hi - lo - 5.25).abs() < 1e-9, "{lo} {hi}");
        assert!(super::super::openings::sealed_span(&Assembly::default(), &seals, 1.0).is_none());
    }
}
