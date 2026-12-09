//! Finish pieces in their finish's colour (Q6980). A finish piece (paint, flooring, base, tile,
//! grid) is drawn in the colour of its finish wherever it is made: the layout of a build, the
//! follow of an edit (which lays the same layout, [`super::lay_focused`]) or a scoped build. The
//! colour comes, first found:
//!
//! - from the finish schedule's row of its room for its surface (`PT-1 EGGSHELL WHITE` on the
//!   walls, `LVT-1 BROWN` on the floor), or the piece's own words (its item, type, paint system
//!   or product): a colour named there (`finishes.colour_words`);
//! - else the usual colour of the material it names (carpet, vinyl, concrete, rubber base,
//!   `finishes.colour_materials`);
//! - else its kind's usual colour (paint is white, `finishes.colour_kinds`).
//!
//! The rules live in `tradeatoms.json`; the colour is kept on the piece as `render_colour` with
//! where it came from. A re-lay that replaces a piece someone coloured keeps that colour
//! ([`super::replace_owned`]).

use super::*;

/// The property a finish piece keeps its colour in (`#rrggbb`), with its source.
pub(crate) const PROP: &str = "render_colour";
/// The longest text looked through for a colour.
const MAX_TEXT: usize = 400;

/// `text` as its words in upper case between spaces (` LVT 1 BROWN `), so a phrase is found
/// whole.
fn words_of(text: &str) -> String {
    let t: String = text.chars().take(MAX_TEXT).map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { ' ' }).collect();
    format!(" {} ", t.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// An `[r, g, b]` list.
fn rgb_of(v: &Value) -> Option<[u8; 3]> {
    let a = v.as_array()?;
    let c = |i: usize| a.get(i).and_then(Value::as_u64).and_then(|n| u8::try_from(n).ok());
    Some([c(0)?, c(1)?, c(2)?])
}

/// The first row of the table at `path` (`[{words, rgb, kinds?}]`, `kinds`: the pieces it is
/// for) one of whose words `text` holds, and the word.
fn find(r: &Rules, path: &str, kind: &str, text: &str) -> Option<([u8; 3], String)> {
    let w = words_of(text);
    if w.trim().is_empty() {
        return None;
    }
    for row in r.list(path).iter().take(200) {
        let Some(rgb) = row.get("rgb").and_then(rgb_of) else { continue };
        // A row kept to some kinds of piece (a material's colour is a floor's, not a paint's).
        if let Some(kinds) = row.get("kinds").and_then(Value::as_array)
            && !kinds.iter().filter_map(Value::as_str).any(|k| k.trim().eq_ignore_ascii_case(kind))
        {
            continue;
        }
        let words = row.get("words").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).take(40);
        for word in words {
            let p = words_of(word);
            if !p.trim().is_empty() && w.contains(&p) {
                return Some((rgb, word.trim().to_string()));
            }
        }
    }
    None
}

/// The surface of a room a finish piece covers, for its schedule row: `wall`, `floor`, `ceiling`
/// or `base`.
fn surface(p: &Piece) -> Option<&'static str> {
    let face = p.extra.iter().find(|(k, ..)| *k == "face").map(|(_, v, _)| v.as_str()).unwrap_or_default();
    match p.kind {
        "paint" if face.eq_ignore_ascii_case("ceiling") => Some("ceiling"),
        "paint" => Some("wall"),
        "flooring" => Some("floor"),
        "base" => Some("base"),
        "tile" | "grid_main" | "grid_tee" | "wall_angle" => Some("ceiling"),
        _ => None,
    }
}

/// The schedule's finish of a room's surface, and where it was read.
fn scheduled<'a>(room: &'a cadaddy_walk3d::SpecRoom, surface: &str) -> Option<(&'a str, String)> {
    let text = match surface {
        "wall" => room.materials.wall.as_deref(),
        "floor" => room.materials.floor.as_deref(),
        "ceiling" => room.materials.ceiling.as_deref(),
        "base" => room.base.as_deref(),
        _ => None,
    }?;
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let doc = room.finishes_source.clone().unwrap_or_else(|| "the room finish schedule".to_string());
    Some((text, doc))
}

/// The colour of a finish piece and its source (module doc).
fn colour_of(r: &Rules, rooms: &HashMap<(String, String), &cadaddy_walk3d::SpecRoom>, p: &Piece) -> Option<([u8; 3], Source)> {
    let room = rooms
        .get(&(p.level.trim().to_ascii_uppercase(), p.room.trim().to_ascii_uppercase()))
        .or_else(|| rooms.get(&(String::new(), p.room.trim().to_ascii_uppercase())));
    let sched = room.zip(surface(p)).and_then(|(rm, s)| scheduled(rm, s).map(|(t, doc)| (t, doc, s)));
    // The piece's own words: its item, type and the paint system or product it was laid as.
    let mut own = format!("{} {}", p.item, p.ty);
    for (k, v, _) in p.extra.iter().take(64) {
        if matches!(*k, "paint_system" | "product" | "finish" | "colour" | "color") {
            own.push(' ');
            own.push_str(v);
        }
    }
    let named = |path: &str| -> Option<([u8; 3], Source)> {
        if let Some((t, doc, s)) = &sched
            && let Some((rgb, word)) = find(r, path, p.kind, t)
        {
            return Some((rgb, Source::from_doc(SourceKind::Schedule, &format!("{doc}: the room's {s} finish `{t}` ({word})"))));
        }
        find(r, path, p.kind, &own).map(|(rgb, word)| (rgb, Source::from_doc(p.source.kind, &format!("its finish `{}` ({word})", own.trim()))))
    };
    if let Some(c) = named("finishes.colour_words") {
        return Some(c);
    }
    if let Some((rgb, src)) = named("finishes.colour_materials") {
        let rule = r.source_text("finishes.colour_materials");
        return Some((rgb, Source::from_doc(SourceKind::Rule, &format!("{} by {rule}", src.doc.as_deref().unwrap_or_default()))));
    }
    let kinds = r.get("finishes.colour_kinds");
    let rgb = kinds.and_then(|k| k.get(p.kind)).and_then(rgb_of).or_else(|| r.get("finishes.colour_default").and_then(rgb_of))?;
    Some((rgb, r.source("finishes.colour_kinds")))
}

/// Each finish piece of `batch` with no colour of its own given its finish's (module doc).
pub(super) fn apply(sp: &BuildingSpec, r: &Rules, batch: &mut Batch) {
    if !batch.pieces.iter().any(|p| p.trade == "finishes") {
        return;
    }
    let mut rooms: HashMap<(String, String), &cadaddy_walk3d::SpecRoom> = HashMap::new();
    for rm in sp.rooms.iter().chain(sp.room_finishes.iter()).take(MAX_ELEMENTS) {
        let label = super::super::bspec::room_full_label(&rm.name, rm.number.as_deref().unwrap_or_default()).trim().to_ascii_uppercase();
        if label.is_empty() {
            continue;
        }
        let level = rm.level.as_deref().unwrap_or_default().trim().to_ascii_uppercase();
        rooms.entry((level, label)).or_insert(rm);
    }
    for p in batch.pieces.iter_mut().filter(|p| p.trade == "finishes" && p.colour.is_none()) {
        p.colour = colour_of(r, &rooms, p);
    }
}

/// `#rrggbb`.
pub(crate) fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(kind: &'static str, item: &str, room: &str) -> Piece {
        let mut p = Piece::new("finishes", kind, item, "2", Source::computed());
        p.room = room.into();
        p
    }

    fn spec(rooms: Value) -> BuildingSpec {
        BuildingSpec::from_json(&json!({"version": 1, "units_per_foot": 12, "rooms": rooms}).to_string()).unwrap()
    }

    #[test]
    fn a_colour_named_in_the_schedule_then_the_material_then_the_kind() {
        let sp = spec(json!([
            {"name": "LOBBY", "number": "100", "level": "2", "materials": {"floor": "CPT-2 CHARCOAL", "wall": "PT-3 SATIN BLUE"}, "base": "RB-1 RUBBER BASE",
             "finishes_source": "X9 room finish schedule"},
            {"name": "STORAGE", "number": "101", "level": "2", "materials": {"floor": "SC-1 SEALED CONCRETE"}}
        ]));
        let r = Rules::default();
        let mut batch = Batch::default();
        for (kind, item, room) in [
            ("flooring", "flooring CPT-2", "LOBBY 100"),
            ("paint", "interior paint", "LOBBY 100"),
            ("base", "wall base", "LOBBY 100"),
            ("flooring", "flooring SC-1", "STORAGE 101"),
            ("paint", "interior paint", "STORAGE 101"),
            ("flooring", "flooring (no finish given)", "HALL 9"),
        ] {
            batch.pieces.push(piece(kind, item, room));
        }
        // A framing piece is no finish: it keeps its layer's colour.
        batch.pieces.push(Piece::new("framing", "stud", "2x4", "2", Source::computed()));
        apply(&sp, &r, &mut batch);
        let c = |i: usize| batch.pieces[i].colour.clone().unwrap_or_else(|| panic!("piece {i} coloured"));
        // The schedule's colours, cited to it.
        assert_eq!(c(0).0, [70, 72, 76], "charcoal carpet");
        assert!(c(0).1.doc.as_deref().unwrap().contains("X9") && c(0).1.kind == SourceKind::Schedule, "{:?}", c(0).1);
        assert_eq!(c(1).0, [76, 110, 160], "the scheduled blue paint");
        // No colour named: the material's (rubber base, sealed concrete), as a rule.
        assert_eq!(c(2).0, [58, 58, 60]);
        assert_eq!(c(3).0, [168, 166, 160]);
        assert_eq!(c(3).1.kind, SourceKind::Rule);
        // Nothing named: the kind's.
        assert_eq!(c(4).0, [242, 240, 234], "white paint by default");
        assert_eq!(c(5).0, [176, 170, 160]);
        assert!(batch.pieces[6].colour.is_none());
        // A colour already given stays.
        batch.pieces[4].colour = Some(([1, 2, 3], Source::user()));
        apply(&sp, &r, &mut batch);
        assert_eq!(batch.pieces[4].colour.as_ref().unwrap().0, [1, 2, 3]);
    }

    #[test]
    fn words_match_whole_and_materials_keep_to_their_kinds() {
        let r = Rules::default();
        // `SANDED` is no `SAND`; `TAN` not in `STANDARD`.
        assert!(find(&r, "finishes.colour_words", "paint", "standard sanded finish").is_none());
        assert_eq!(find(&r, "finishes.colour_words", "paint", "Eggshell, off-white").map(|x| x.0), Some([244, 242, 236]));
        // A wood substrate's paint is no wood-look floor.
        assert!(find(&r, "finishes.colour_materials", "paint", "paint system for wood").is_none());
        assert!(find(&r, "finishes.colour_materials", "flooring", "engineered wood").is_some());
        assert!(find(&r, "finishes.colour_words", "paint", &"x".repeat(100_000)).is_none());
        assert_eq!(hex([255, 0, 16]), "#ff0010");
    }
}
