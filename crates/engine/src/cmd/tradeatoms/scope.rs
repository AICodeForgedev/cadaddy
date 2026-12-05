//! A scoped trade layout (Q6820): `bim.atoms.build {elements?, rooms?, levels?, surface?}` lays
//! the trades out as a whole build does, then replaces only the pieces in the scope: the ones on
//! the elements named (by handle), in the rooms named (by number, name or handle), on the levels
//! named, of the surface kind named (wall faces, ceilings, floors, roofs, openings). Every other
//! piece, and every edit made to it, stays as it is; the pieces it connected to that were
//! replaced are swapped for their replacements.
//!
//! The scope's parts narrow each other (a room's ceiling: `rooms` and `surface`); a part that
//! names nothing in the model matches nothing, never everything.

use super::*;
use cadaddy_mepfix::key;

/// Most handles, rooms or levels one scope names.
const MAX_NAMES: usize = 10_000;

/// A kind of surface the pieces cover.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Surface {
    Walls,
    Ceilings,
    Floors,
    Roofs,
    Openings,
}

impl Surface {
    fn parse(text: &str) -> Option<Surface> {
        let t = text.trim().to_ascii_lowercase().replace(['_', '-'], " ");
        Some(match t.as_str() {
            "walls" | "wall" | "wall faces" | "wall face" | "faces" => Surface::Walls,
            "ceilings" | "ceiling" => Surface::Ceilings,
            "floors" | "floor" | "slabs" | "slab" => Surface::Floors,
            "roofs" | "roof" => Surface::Roofs,
            "openings" | "opening" | "doors" | "windows" => Surface::Openings,
            _ => return None,
        })
    }
    fn name(self) -> &'static str {
        match self {
            Surface::Walls => "walls",
            Surface::Ceilings => "ceilings",
            Surface::Floors => "floors",
            Surface::Roofs => "roofs",
            Surface::Openings => "openings",
        }
    }
    /// The surface a piece covers: its face first (a board layer on a wall's side, a ceiling's
    /// layer hung from a floor), else what its host was built as; a room's own pieces by kind
    /// (its flooring the floor, its base the walls). None: no surface (an accessory, a pour
    /// with no floor element).
    fn of(face: &str, host_made: Option<&str>, kind: &str) -> Option<Surface> {
        let f = face.trim().to_ascii_lowercase();
        if f.starts_with("ceiling") {
            return Some(Surface::Ceilings);
        }
        if f.starts_with("side") {
            return Some(Surface::Walls);
        }
        match host_made? {
            "wall" => Some(Surface::Walls),
            "ceiling" => Some(Surface::Ceilings),
            "floor" | "slab" => Some(Surface::Floors),
            "roof" => Some(Surface::Roofs),
            "door" | "window" => Some(Surface::Openings),
            "room" => match kind {
                "flooring" => Some(Surface::Floors),
                "base" => Some(Surface::Walls),
                _ => None,
            },
            _ => None,
        }
    }
}

/// A scope as asked for.
#[derive(Clone, Debug, Default)]
pub(crate) struct Scope {
    elements: Option<Vec<Handle>>,
    rooms: Option<Vec<String>>,
    levels: Option<Vec<String>>,
    surface: Option<Surface>,
}

/// A list parameter: a list of strings, or one string of comma-separated names.
fn names(cmd: &str, p: &Value, key: &str) -> Result<Option<Vec<String>>> {
    let Some(v) = p.get(key).filter(|v| !v.is_null()) else { return Ok(None) };
    let list: Vec<String> = match v {
        Value::String(s) => s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).take(MAX_NAMES).collect(),
        Value::Array(a) => {
            let mut out = Vec::new();
            for x in a.iter().take(MAX_NAMES) {
                match x {
                    Value::String(s) if !s.trim().is_empty() => out.push(s.trim().chars().take(200).collect()),
                    Value::Number(n) => out.push(n.to_string()),
                    _ => return Err(bad(cmd, format!("`{key}` must be a list of names (text): {x} is not one"))),
                }
            }
            out
        }
        _ => return Err(bad(cmd, format!("`{key}` must be a list of names"))),
    };
    if list.is_empty() {
        return Err(bad(cmd, format!("`{key}` names nothing: leave it out to lay out the whole model")));
    }
    Ok(Some(list))
}

/// A handle as text (`2A`, `0x2A`, `#2A`).
fn handle_of(text: &str) -> Option<Handle> {
    let t = text.trim();
    let t = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).or_else(|| t.strip_prefix('#')).unwrap_or(t);
    if t.is_empty() || t.len() > 16 {
        return None;
    }
    u64::from_str_radix(t, 16).ok().filter(|h| *h != 0).map(Handle)
}

impl Scope {
    /// The scope the parameters give; None: none (the whole model).
    pub(crate) fn param(cmd: &str, p: &Value) -> Result<Option<Scope>> {
        let elements = match names(cmd, p, "elements")? {
            Some(list) => {
                let mut hs = Vec::new();
                for t in list {
                    match handle_of(&t) {
                        Some(h) => hs.push(h),
                        None => return Err(bad(cmd, format!("`elements`: `{t}` is not a handle"))),
                    }
                }
                Some(hs)
            }
            None => None,
        };
        let rooms = names(cmd, p, "rooms")?;
        let levels = names(cmd, p, "levels")?;
        let surface = match p.get("surface").filter(|v| !v.is_null()) {
            None => None,
            Some(Value::String(s)) => match Surface::parse(s) {
                Some(x) => Some(x),
                None => return Err(bad(cmd, format!("`surface`: `{s}` is not one of walls (wall faces), ceilings, floors, roofs, openings"))),
            },
            Some(_) => return Err(bad(cmd, "`surface` must be one of walls (wall faces), ceilings, floors, roofs, openings")),
        };
        let sc = Scope { elements, rooms, levels, surface };
        Ok((sc.elements.is_some() || sc.rooms.is_some() || sc.levels.is_some() || sc.surface.is_some()).then_some(sc))
    }

    fn echo(&self) -> Value {
        json!({
            "elements": self.elements.as_ref().map(|v| v.iter().map(|h| h.hex()).collect::<Vec<_>>()),
            "rooms": self.rooms,
            "levels": self.levels,
            "surface": self.surface.map(Surface::name),
        })
    }
}

/// A room the scope names, as found in the model.
struct RoomHit {
    handle: Handle,
    level: String,
    name: String,
    number: String,
}

/// The scope against the model: the elements and rooms it names that are there.
struct Resolved {
    only: Option<BTreeSet<String>>,
    elements: Option<BTreeSet<Handle>>,
    rooms: Option<Vec<RoomHit>>,
    room_handles: BTreeSet<Handle>,
    levels: Option<Vec<String>>,
    surface: Option<Surface>,
}

impl Resolved {
    fn of(d: &Drawing, sc: &Scope, only: Option<&BTreeSet<String>>, notes: &mut Vec<String>) -> Resolved {
        let elements = sc.elements.as_ref().map(|hs| {
            let mut found = BTreeSet::new();
            for h in hs {
                if d.model.get(*h).is_some() {
                    found.insert(*h);
                } else {
                    notes.push(format!("no element {} in the model", h.hex()));
                }
            }
            found
        });
        let rooms = sc.rooms.as_ref().map(|wanted| {
            let all = super::super::bspec::room_elements(d);
            let mut hits: Vec<RoomHit> = Vec::new();
            for w in wanted {
                let wl = w.to_ascii_lowercase();
                let by_handle = handle_of(w);
                let num = |r: &super::super::bspec::RoomElement| r.number.clone().unwrap_or_default();
                // A handle, else a number, else a name, else the name and number as one label.
                let found: Vec<&super::super::bspec::RoomElement> = {
                    let h: Vec<_> = all.iter().filter(|r| by_handle == Some(r.handle)).collect();
                    let n: Vec<_> = all.iter().filter(|r| num(r).trim().eq_ignore_ascii_case(w)).collect();
                    let m: Vec<_> = all.iter().filter(|r| r.name.trim().eq_ignore_ascii_case(w)).collect();
                    let f: Vec<_> =
                        all.iter().filter(|r| super::super::bspec::room_full_label(&r.name, &num(r)).to_ascii_lowercase() == wl).collect();
                    [h, n, m, f].into_iter().find(|v| !v.is_empty()).unwrap_or_default()
                };
                if found.is_empty() {
                    notes.push(format!("no room {w} in the model"));
                }
                for r in found {
                    if !hits.iter().any(|x| x.handle == r.handle) {
                        hits.push(RoomHit { handle: r.handle, level: r.level.clone(), name: r.name.clone(), number: num(r) });
                    }
                }
            }
            hits
        });
        if let Some(lv) = &sc.levels {
            let known: BTreeSet<String> = d
                .model
                .iter()
                .filter(|e| super::super::wallgen::made_as(e).is_some_and(|m| m != "atom"))
                .filter_map(|e| super::super::bspec::made_level(e).map(|l| l.trim().to_ascii_lowercase()))
                .take(MAX_ELEMENTS)
                .collect();
            for l in lv.iter().filter(|l| !known.contains(&l.trim().to_ascii_lowercase())) {
                notes.push(format!("no level {l} in the built model"));
            }
        }
        let room_handles = rooms.as_ref().map(|v| v.iter().map(|r| r.handle).collect()).unwrap_or_default();
        Resolved { only: only.cloned(), elements, rooms, room_handles, levels: sc.levels.clone(), surface: sc.surface }
    }

    /// Whether the scope can match anything at all.
    fn empty(&self) -> bool {
        self.elements.as_ref().is_some_and(BTreeSet::is_empty) || self.rooms.as_ref().is_some_and(Vec::is_empty)
    }

    /// Whether a piece (of `trade`, `kind`, on `level`, in `room`, on `face`, part of `host`
    /// built as `host_made`) is in the scope.
    #[allow(clippy::too_many_arguments)]
    fn holds(&self, trade: &str, kind: &str, level: &str, room: &str, face: &str, host: Option<Handle>, host_made: Option<&str>) -> bool {
        if self.only.as_ref().is_some_and(|o| !o.contains(trade)) {
            return false;
        }
        if let Some(hs) = &self.elements
            && !host.is_some_and(|h| hs.contains(&h))
        {
            return false;
        }
        if let Some(rooms) = &self.rooms {
            let own = host.is_some_and(|h| self.room_handles.contains(&h));
            if !own && !rooms.iter().any(|r| in_room(r, level, room)) {
                return false;
            }
        }
        if let Some(lv) = &self.levels
            && !lv.iter().any(|l| l.trim().eq_ignore_ascii_case(level.trim()))
        {
            return false;
        }
        if let Some(s) = self.surface
            && Surface::of(face, host_made, kind) != Some(s)
        {
            return false;
        }
        true
    }
}

/// Whether a piece's room label (`OFFICE 101`, `OFFICE or 101`) is room `r`'s: on its level, its
/// number one of the label's words (else its name the whole label).
fn in_room(r: &RoomHit, level: &str, label: &str) -> bool {
    let label = label.trim();
    if label.is_empty() || (!r.level.is_empty() && !level.trim().is_empty() && !r.level.trim().eq_ignore_ascii_case(level.trim())) {
        return false;
    }
    let number = r.number.trim();
    if !number.is_empty() {
        return label.split(|c: char| c.is_whitespace() || c == ',' || c == '/').any(|w| w.eq_ignore_ascii_case(number));
    }
    !r.name.trim().is_empty() && label.eq_ignore_ascii_case(r.name.trim())
}

/// An element's piece facts: trade, kind, level, room, face, host.
fn facts(e: &cadaddy_doc::Entity) -> (String, String, String, String, String, Option<Handle>) {
    let ps = props::read(&e.common.xdata);
    let text = |k: &str| ps.get(k).map(|p| p.text().trim().to_string()).unwrap_or_default();
    let trade = trade_of(e).unwrap_or_else(|| text("trade"));
    let kind = super::super::bimlook::made_tag(e, "part")
        .and_then(|p| p.strip_prefix("atom:"))
        .map(str::to_string)
        .unwrap_or_else(|| text(super::super::mepatoms::ATOM_KEY));
    let level = super::super::bspec::made_level(e).unwrap_or_default();
    let host = handle_of(&text(key::HOST));
    (trade, kind, level, text(key::ROOM), text("face"), host)
}

fn host_made(d: &Drawing, host: Option<Handle>) -> Option<String> {
    host.and_then(|h| d.model.get(h)).and_then(|e| super::super::wallgen::made_as(e))
}

fn piece_face(p: &Piece) -> &str {
    p.extra.iter().find(|(k, ..)| *k == "face").map_or("", |(_, v, _)| v.as_str())
}

/// Tally `n` under `key` of a count map.
fn add(m: &mut BTreeMap<String, BTreeMap<&'static str, usize>>, key: &str, what: &'static str) {
    *m.entry(key.to_string()).or_default().entry(what).or_default() += 1;
}

/// Lay the trades out and replace the pieces in the scope only (see the module doc); the
/// command's answer.
pub(crate) fn build(d: &mut Drawing, sp: &BuildingSpec, only: Option<&BTreeSet<String>>, sc: &Scope) -> Value {
    let started = web_time::Instant::now();
    let mut notes: Vec<String> = Vec::new();
    let res = Resolved::of(d, sc, only, &mut notes);
    let mut by_surface: BTreeMap<String, BTreeMap<&'static str, usize>> = BTreeMap::new();
    let mut by_level: BTreeMap<String, BTreeMap<&'static str, usize>> = BTreeMap::new();
    let surface_key = |face: &str, made: Option<&str>, kind: &str| Surface::of(face, made, kind).map_or("other", Surface::name);

    // The pieces there now: the scope's go (a piece placed or copied by hand stays, as on a whole
    // build); the rest are kept.
    let mut gone: Vec<Handle> = Vec::new();
    let mut removed_by_trade: BTreeMap<String, usize> = BTreeMap::new();
    let (mut kept, mut kept_hand) = (0usize, 0usize);
    for e in d.model.iter().filter(|e| is_trade_piece(e)).take(MAX_ELEMENTS) {
        let (trade, kind, level, room, face, host) = facts(e);
        if res.only.as_ref().is_some_and(|o| !o.contains(&trade)) {
            continue;
        }
        let made = host_made(d, host);
        if res.empty() || !res.holds(&trade, &kind, &level, &room, &face, host, made.as_deref()) {
            kept += 1;
            continue;
        }
        if super::super::overrides::hand_made(e) {
            kept_hand += 1;
            continue;
        }
        gone.push(e.handle);
        *removed_by_trade.entry(trade).or_default() += 1;
        add(&mut by_surface, surface_key(&face, made.as_deref(), &kind), "removed");
        add(&mut by_level, &level, "removed");
    }

    // The scope's pieces of a whole layout.
    let mut sub = Batch::default();
    let mut reconnected = 0usize;
    let mut back: HashMap<Handle, Vec<usize>> = HashMap::new();
    let mut missing = BTreeMap::new();
    let mut checks = BTreeMap::new();
    if !res.empty() {
        let rules = Rules::of(d, sp);
        let (batch, _) = lay(d, sp, &rules, only);
        missing = batch.missing.clone();
        checks = batch.checks.clone();
        notes.extend(batch.notes.iter().take(30).cloned());
        let mut made_of: HashMap<Handle, Option<String>> = HashMap::new();
        let mut take: Vec<usize> = Vec::new();
        for (i, p) in batch.pieces.iter().enumerate() {
            let made = made_of.entry(p.host.unwrap_or(Handle(0))).or_insert_with(|| host_made(d, p.host)).clone();
            if res.holds(p.trade, p.kind, &p.level, &p.room, piece_face(p), p.host, made.as_deref()) {
                take.push(i);
                add(&mut by_surface, surface_key(piece_face(p), made.as_deref(), p.kind), "laid");
                add(&mut by_level, &p.level, "laid");
            }
        }
        let at: HashMap<usize, usize> = take.iter().enumerate().map(|(n, i)| (*i, n)).collect();
        // A taken piece's links to pieces outside the scope: those pieces are the ones kept in
        // the model (the same host, trade, kind, item and face; the nearest).
        let outside: BTreeSet<usize> =
            take.iter().filter_map(|i| batch.pieces.get(*i)).flat_map(|p| p.links.iter().copied()).filter(|j| !at.contains_key(j)).collect();
        let found = match_kept(d, &batch, &outside, &gone);
        for i in &take {
            let Some(p) = batch.pieces.get(*i) else { continue };
            let mut p = p.clone();
            let mut touches = p.touches.clone();
            for j in &p.links {
                if let Some(h) = found.get(j) {
                    touches.push(*h);
                    back.entry(*h).or_default().push(sub.pieces.len());
                    reconnected += 1;
                }
            }
            p.links = p.links.iter().filter_map(|j| at.get(j).copied()).collect();
            p.touches = touches;
            sub.pieces.push(p);
        }
    }
    for h in &gone {
        d.model.remove(*h);
    }
    let emitted = emit(d, &sub);
    // The kept pieces connected to replaced ones: to their replacements now.
    let added: HashMap<Handle, Vec<Handle>> =
        back.into_iter().map(|(h, ix)| (h, ix.into_iter().filter_map(|i| emitted.each.get(i).copied().flatten()).collect())).collect();
    relink(d, &gone, &added);
    // The wall devices' plates on the finish laid again, their boxes on the board (Q6962).
    let wall_finish = super::super::wallfinish::settle(d, sp);
    let rows = super::super::mepatoms::reindex(d);
    let laid: usize = emitted.by_trade.values().flat_map(|m| m.values()).sum();
    let mut out = json!({
        "scope": sc.echo(),
        "pieces": laid,
        "laid": laid,
        "removed": gone.len(),
        "kept": kept,
        "keptHandMade": kept_hand,
        "byTrade": emitted.by_trade,
        "removedByTrade": removed_by_trade,
        "bySurface": by_surface,
        "byLevel": by_level,
        "reconnected": reconnected,
        "ms": (started.elapsed().as_secs_f64() * 1000.0).round(),
        "notes": notes.iter().take(40).collect::<Vec<_>>(),
        "missing": missing,
        "checks": checks,
        "indexRows": rows,
        "wall_device_finish": wall_finish.json(),
    });
    fit(&mut out, "notes");
    out
}

/// The kept model piece each of `wanted` (a layout's pieces) is: the same host, trade, kind,
/// item and face, the nearest; never one of `gone`.
fn match_kept(d: &Drawing, batch: &Batch, wanted: &BTreeSet<usize>, gone: &[Handle]) -> HashMap<usize, Handle> {
    let mut out = HashMap::new();
    if wanted.is_empty() {
        return out;
    }
    let gone: BTreeSet<Handle> = gone.iter().copied().collect();
    let hosts: BTreeSet<String> = wanted.iter().filter_map(|j| batch.pieces.get(*j)).filter_map(|p| p.host).map(|h| h.hex()).collect();
    // The model's pieces on those hosts, by host and what they are.
    let mut have: HashMap<(String, PieceKey), Vec<(Handle, Option<Vec3>)>> = HashMap::new();
    for e in d.model.iter().filter(|e| is_trade_piece(e) && !gone.contains(&e.handle)).take(MAX_ELEMENTS) {
        let ps = props::read(&e.common.xdata);
        let Some(host) = ps.get(key::HOST).map(|p| p.text().trim().to_string()).filter(|h| hosts.contains(h)) else { continue };
        let at = match &e.kind {
            EntityKind::Mesh(m) => mesh_centre(m),
            _ => None,
        };
        have.entry((host, key_of_element(e, &ps))).or_default().push((e.handle, at));
    }
    for j in wanted {
        let Some(p) = batch.pieces.get(*j) else { continue };
        let Some(host) = p.host else { continue };
        let Some(list) = have.get(&(host.hex(), key_of_piece(p))) else { continue };
        let c = piece_centre(p);
        let best = list.iter().min_by(|a, b| {
            let da = a.1.zip(c).map_or(f64::INFINITY, |(x, y)| (x - y).len());
            let db = b.1.zip(c).map_or(f64::INFINITY, |(x, y)| (x - y).len());
            da.total_cmp(&db)
        });
        if let Some((h, _)) = best {
            out.insert(*j, *h);
        }
    }
    out
}

/// Each kept piece's connections: the `gone` ones dropped, the `added` ones (its replacements)
/// in. Only the pieces that change are written.
fn relink(d: &mut Drawing, gone: &[Handle], added: &HashMap<Handle, Vec<Handle>>) {
    if gone.is_empty() && added.is_empty() {
        return;
    }
    let gone_hex: BTreeSet<String> = gone.iter().map(|h| h.hex()).collect();
    let mut edits: Vec<(Handle, String)> = Vec::new();
    for e in d.model.iter().filter(|e| is_trade_piece(e)).take(MAX_ELEMENTS) {
        let more = added.get(&e.handle);
        let ps = props::read(&e.common.xdata);
        let now = ps.get(key::CONNECTS).map(|p| p.text().trim().to_string()).unwrap_or_default();
        if now.is_empty() && more.is_none() {
            continue;
        }
        let mut list: Vec<String> = now.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty() && !gone_hex.contains(x)).collect();
        for h in more.into_iter().flatten() {
            let x = h.hex();
            if !list.contains(&x) {
                list.push(x);
            }
        }
        list.truncate(64);
        let text = list.join(",");
        if text != now {
            edits.push((e.handle, text));
        }
    }
    for (h, text) in edits {
        let _ = d.modify_entity(h, |e| {
            let mut ps = props::read(&e.common.xdata);
            if text.is_empty() {
                ps.remove(key::CONNECTS);
            } else {
                ps.set(key::CONNECTS, Prop::new(text.clone(), Source::computed()));
            }
            e.common.xdata = props::write(&e.common.xdata, &ps).into();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surfaces_by_face_then_host() {
        assert_eq!(Surface::of("ceiling cavity", Some("floor"), "batt"), Some(Surface::Ceilings));
        assert_eq!(Surface::of("side 2", Some("wall"), "sheet"), Some(Surface::Walls));
        assert_eq!(Surface::of("", Some("wall"), "stud"), Some(Surface::Walls));
        assert_eq!(Surface::of("", Some("room"), "flooring"), Some(Surface::Floors));
        assert_eq!(Surface::of("", Some("room"), "base"), Some(Surface::Walls));
        assert_eq!(Surface::of("", Some("room"), "accessory"), None);
        assert_eq!(Surface::of("", None, "pour"), None);
        assert_eq!(Surface::parse("Wall_Faces"), Some(Surface::Walls));
        assert_eq!(Surface::parse("roofline"), None);
    }

    #[test]
    fn a_room_label_is_its_number_as_a_word_on_its_level() {
        let r = RoomHit { handle: Handle(5), level: "1".into(), name: "OFFICE".into(), number: "101".into() };
        assert!(in_room(&r, "1", "OFFICE 101"));
        assert!(in_room(&r, "1", "OFFICE or 101"));
        assert!(!in_room(&r, "1", "OFFICE 1010"));
        assert!(!in_room(&r, "2", "OFFICE 101"));
        assert!(!in_room(&r, "1", ""));
        let n = RoomHit { handle: Handle(6), level: String::new(), name: "LOBBY".into(), number: String::new() };
        assert!(in_room(&n, "1", "lobby"));
        assert!(!in_room(&n, "1", "LOBBY EAST"));
    }

    #[test]
    fn handles_and_bad_scopes() {
        assert_eq!(handle_of("0x2A"), Some(Handle(0x2A)));
        assert_eq!(handle_of("#2a"), Some(Handle(0x2A)));
        assert_eq!(handle_of("zz"), None);
        assert_eq!(handle_of("0"), None);
        assert_eq!(handle_of("11111111111111111"), None);
        assert!(Scope::param("x", &json!({})).unwrap().is_none());
        assert!(Scope::param("x", &json!({"rooms": []})).is_err());
        assert!(Scope::param("x", &json!({"levels": 3})).is_err());
        let s = Scope::param("x", &json!({"rooms": "101, 102", "surface": "ceilings"})).unwrap().unwrap();
        assert_eq!(s.echo()["rooms"], json!(["101", "102"]));
        assert_eq!(s.echo()["surface"], json!("ceilings"));
    }
}
