//! A piece re-typed is bought as its new type (Q6848).
//!
//! A piece of a run takes its item from its type's rule when it is laid (a PVC stick is a `PVC
//! conduit`, its joints `PVC coupling`s). A piece re-typed afterwards (`bim.atoms.edit`,
//! `bim.props.set`, an override put back after a rebuild) takes the item, the item's source and
//! a stick's stock length of its new type exactly as if it had been laid with it, so the takeoff,
//! the BOM and the price book's keys (all by item) buy what the field installs. A stick re-typed
//! by `bim.atoms.edit` takes its own fittings with it: its connectors, straps and field bends
//! become the new type's, a coupling to a piece still of the old type a combination coupling
//! (the rules' `joint_item`), as the run would have been laid. A type the rules do not know
//! leaves the item as it was.

use cadaddy_doc::props::{self, Prop, Props, Source};
use cadaddy_doc::{Drawing, Handle};
use cadaddy_mepfix::key;
use serde_json::{Value, json};

use super::super::propfill::WithNote;
use super::{ATOM_KEY, AtomRules, CableRule, Raceway, rule_source};

/// The rule a re-typed piece's item cites besides its type's.
pub(crate) const RULE: &str = "a piece re-typed takes the item of its new type, as if it had been laid with it (Q6848)";

/// The pieces of a raceway that follow its stick to a new type.
const STICK_FITTINGS: [&str; 5] = ["coupling", "connector", "strap", "bend", "offset"];
/// The pieces a coupling joins (the run's own pieces, not its supports or fittings).
const RUN_PIECES: [&str; 4] = ["conduit", "elbow", "offset", "bend"];
/// Most fittings one re-typed stick takes with it (hostile models).
const MAX_FOLLOW: usize = 256;

/// What a type names in the rules: a raceway or a cable type, by its key.
#[derive(Clone, Copy)]
pub(crate) enum TypeRule<'a> {
    Raceway(&'a str, &'a Raceway),
    Cable(&'a CableRule),
}

/// The rule type `ty` names: a raceway by its key (any case), a cable by its first word (`MC
/// 12/2 w/G`), else a raceway or a cable by its words.
pub(crate) fn rule_of<'a>(ty: &str, rl: &'a AtomRules) -> Option<TypeRule<'a>> {
    let t = ty.trim();
    if t.is_empty() {
        return None;
    }
    if let Some((k, r)) = rl.raceways.iter().find(|(k, _)| k.eq_ignore_ascii_case(t)) {
        return Some(TypeRule::Raceway(k, r));
    }
    let first = t.split_whitespace().next().unwrap_or(t);
    if let Some((_, r)) = rl.cables.iter().find(|(k, _)| k.eq_ignore_ascii_case(first)) {
        return Some(TypeRule::Cable(r));
    }
    if let Some((k, r)) = rl.raceway_named(t) {
        return Some(TypeRule::Raceway(k, r));
    }
    rl.cable_named(t).map(|(_, r)| TypeRule::Cable(r))
}

fn text(ps: &Props, k: &str) -> String {
    ps.get(k).map(Prop::text).unwrap_or_default()
}

/// The item a piece of kind `kind` is laid as in type rule `r`, and the rule it cites; `None` for
/// a piece whose item no type changes (a locknut, a bushing) or the type has none of.
/// `ps`: the piece's properties (an elbow's angle, a field bend's or offset's old item);
/// `old`: its old type's rule.
fn item_of(kind: &str, r: TypeRule<'_>, ps: &Props, old: Option<TypeRule<'_>>) -> Option<(String, String)> {
    let angle = || {
        let a = ps.get("angle_deg").map(Prop::text).and_then(|t| t.parse::<f64>().ok()).filter(|a| a.is_finite() && *a > 0.0).unwrap_or(90.0);
        super::angle_text(super::stock_angle(a))
    };
    let item = text(ps, "item");
    let field_offset = matches!(old, Some(TypeRule::Raceway(_, o)) if !o.field_offset.is_empty() && o.field_offset == item);
    let (it, src) = match r {
        TypeRule::Raceway(_, w) => match kind {
            "conduit" => (w.stick.clone(), &w.stock_source),
            "coupling" => (w.coupling.clone(), &w.stock_source),
            "connector" => (w.connector.clone(), &w.stock_source),
            "elbow" => (w.elbow.replace("{angle}", &angle()), &w.stock_source),
            "offset" if field_offset => (w.field_offset.clone(), &w.field_bend_source),
            "offset" => (w.offset.clone(), &w.stock_source),
            "bend" => (w.field_bend.replace("{angle}", &angle()), &w.field_bend_source),
            "strap" => (w.strap.clone(), &w.strap_source),
            _ => return None,
        },
        TypeRule::Cable(c) => match kind {
            "cable" => (c.item.clone(), &c.strap_source),
            "strap" => (c.strap.clone(), &c.strap_source),
            "connector" => (c.connector.clone(), &c.strap_source),
            _ => return None,
        },
    };
    (!it.trim().is_empty()).then(|| (it, src.clone()))
}

/// Piece `ps` (its type already set to the new one; `old_ty` the one it had): its item, item
/// source and (a stick) stock length as laid with its new type; a raceway type the rules know by
/// another spelling written as the rules' name. Returns the keys changed with what each held
/// before (`None`: it had none), empty when the rules give its new type nothing.
pub(crate) fn follow_type(ps: &mut Props, old_ty: &str, rl: &AtomRules) -> Vec<(&'static str, Option<Prop>)> {
    let mut was: Vec<(&'static str, Option<Prop>)> = Vec::new();
    let kind = text(ps, ATOM_KEY);
    let Some(tp) = ps.get("type").cloned() else { return was };
    let new_ty = tp.text();
    if kind.is_empty() || new_ty.trim().eq_ignore_ascii_case(old_ty.trim()) {
        return was;
    }
    let Some(r) = rule_of(&new_ty, rl) else { return was };
    if let TypeRule::Raceway(k, _) = r
        && k != new_ty
    {
        was.push(("type", Some(tp.clone())));
        ps.set("type", Prop { value: Value::String(k.to_string()), ..tp });
    }
    let Some((item, src)) = item_of(&kind, r, ps, rule_of(old_ty, rl)) else { return was };
    let old_item = ps.get("item").cloned();
    if old_item.as_ref().is_none_or(|p| p.text() != item) || old_item.as_ref().is_some_and(|p| p.source != rule_source(&src)) {
        let note = format!("re-typed from {} (was {}): {RULE}", old_ty.trim(), old_item.as_ref().map(Prop::text).unwrap_or_default());
        ps.set("item", Prop::new(item, rule_source(&src)).with_note(&note));
        was.push(("item", old_item));
    }
    if let (TypeRule::Raceway(_, w), "conduit") = (r, kind.as_str())
        && ps.get("stock_ft").is_some()
    {
        let stock = if w.stock_ft.is_finite() && w.stock_ft > 0.0 { w.stock_ft } else { 10.0 };
        was.push(("stock_ft", ps.get("stock_ft").cloned()));
        ps.set("stock_ft", Prop::new(stock, rule_source(&w.stock_source)).with_unit("ft"));
    }
    was
}

/// One piece changed by a re-type: its handle, kind and properties before and after.
pub(crate) struct Followed {
    pub handle: Handle,
    pub kind: String,
    pub before: Props,
    pub after: Props,
}

impl Followed {
    pub(crate) fn json(&self) -> Value {
        let v = |ps: &Props| json!({ "type": text(ps, "type"), "item": text(ps, "item") });
        json!({ "handle": self.handle.hex(), key::KIND: self.kind, "before": v(&self.before), "after": v(&self.after) })
    }
}

/// Stick `stick`, re-typed from `old_ty` to its type now: its own fittings of the old type take
/// the new one (module doc), each written to the drawing with its build tag's item; a coupling
/// to a piece of another type becomes the combination coupling. Returns what changed.
pub(crate) fn follow_fittings(d: &mut Drawing, stick: Handle, old_ty: &str, rl: &AtomRules) -> Vec<Followed> {
    let mut out = Vec::new();
    let Some(se) = d.model.get(stick).cloned() else { return out };
    let sps = props::read(&se.common.xdata);
    let new_ty = text(&sps, "type");
    let Some(TypeRule::Raceway(new_key, _)) = rule_of(&new_ty, rl) else { return out };
    if text(&sps, ATOM_KEY) != "conduit" || new_ty.eq_ignore_ascii_case(old_ty.trim()) {
        return out;
    }
    let same = |a: &str, b: &str| {
        a.trim().eq_ignore_ascii_case(b.trim())
            || matches!((rule_of(a, rl), rule_of(b, rl)), (Some(TypeRule::Raceway(x, _)), Some(TypeRule::Raceway(y, _))) if x == y)
    };
    let mut todo: Vec<Handle> = super::connects_of(&se);
    let mut seen: Vec<Handle> = Vec::new();
    while let Some(h) = todo.pop() {
        if seen.contains(&h) || seen.len() >= MAX_FOLLOW {
            continue;
        }
        seen.push(h);
        let Some(e) = d.model.get(h).cloned() else { continue };
        let before = props::read(&e.common.xdata);
        let kind = text(&before, ATOM_KEY);
        let hangs_on_connector = matches!(kind.as_str(), "locknut" | "bushing");
        // A transition coupling (to a piece of another type) is looked at again whatever its type.
        let joint = kind == "coupling" && before.get("joint").is_some();
        if !(STICK_FITTINGS.contains(&kind.as_str()) || hangs_on_connector) || !(joint || same(&text(&before, "type"), old_ty)) {
            continue;
        }
        let mut ps = before.clone();
        let note = format!("follows its stick {} re-typed from {} to {new_key}", stick.hex(), old_ty.trim());
        ps.set("type", Prop::new(new_key, Source::computed()).with_note(&note));
        if hangs_on_connector {
            // Its item is the same for any raceway: only its type follows the connector's.
        } else if kind == "coupling" {
            // The other pieces it joins: one still of another type makes it a transition.
            let other = super::connects_of(&e)
                .into_iter()
                .filter(|c| *c != stick)
                .filter_map(|c| d.model.get(c).map(|x| props::read(&x.common.xdata)))
                .filter(|p| RUN_PIECES.contains(&text(p, ATOM_KEY).as_str()))
                .map(|p| text(&p, "type"))
                .find(|t| !same(t, new_key));
            match other {
                Some(from) if !rl.place.joint_item.is_empty() => {
                    let from = match rule_of(&from, rl) {
                        Some(TypeRule::Raceway(k, _)) => k.to_string(),
                        _ => from,
                    };
                    let item = rl.place.joint_item.replace("{from}", &from).replace("{to}", new_key);
                    ps.set("item", Prop::new(item, rule_source(&rl.place.joint_source)).with_note(&note));
                    ps.set("joint", Prop::new(format!("{from} to {new_key}"), rule_source(&rl.place.joint_source)));
                }
                _ => {
                    ps.remove("joint");
                    let was = text(&before, "type");
                    follow_type(&mut ps, if joint { "" } else { was.as_str() }, rl);
                }
            }
        } else {
            follow_type(&mut ps, old_ty, rl);
            if kind == "connector" {
                todo.extend(super::connects_of(&e).into_iter().filter(|c| *c != stick));
            }
        }
        let item = text(&ps, "item");
        let x = super::supportfollow::retag_piece(props::write(&e.common.xdata, &ps), &kind, &item);
        if d.modify_entity(h, |e| e.common.xdata = x.into()).is_ok() {
            out.push(Followed { handle: h, kind, before, after: ps });
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::super::rules;
    use super::*;

    fn piece(kind: &str, ty: &str, item: &str) -> Props {
        let mut ps = Props::default();
        ps.set(ATOM_KEY, Prop::new(kind, Source::computed()));
        ps.set("type", Prop::new(ty, Source::user()));
        ps.set("item", Prop::new(item, Source::computed()));
        ps
    }

    #[test]
    fn each_piece_takes_its_new_types_item() {
        let rl = rules();
        let emt = match rule_of("EMT", rl) {
            Some(TypeRule::Raceway(_, w)) => w,
            _ => panic!("the rules know EMT"),
        };
        for (kind, want) in [("conduit", emt.stick.clone()), ("coupling", emt.coupling.clone()), ("connector", emt.connector.clone())] {
            let mut ps = piece(kind, "EMT", "PVC something");
            let was = follow_type(&mut ps, "PVC", rl);
            assert_eq!(text(&ps, "item"), want, "{kind}");
            assert!(was.iter().any(|(k, p)| *k == "item" && p.as_ref().is_some_and(|p| p.text() == "PVC something")), "{kind}");
            assert_eq!(ps.get("item").map(|p| p.source.clone()), Some(rule_source(&emt.stock_source)));
        }
        // An elbow keeps its angle; a lower-case type is written as the rules' name.
        let mut ps = piece("elbow", "emt", "PVC 45° elbow");
        ps.set("angle_deg", Prop::new("45", Source::computed()));
        follow_type(&mut ps, "PVC", rl);
        assert_eq!(text(&ps, "item"), emt.elbow.replace("{angle}", "45"));
        assert_eq!(text(&ps, "type"), "EMT");
        // A locknut's item is any raceway's; an unknown type changes nothing.
        let mut ps = piece("locknut", "EMT", "Locknut");
        assert!(follow_type(&mut ps, "PVC", rl).iter().all(|(k, _)| *k != "item"));
        let mut ps = piece("conduit", "Unobtainium", "PVC conduit");
        assert!(follow_type(&mut ps, "PVC", rl).is_empty());
        assert_eq!(text(&ps, "item"), "PVC conduit");
        // A cable by its first word.
        let mut ps = piece("cable", "MC 12/2 w/G", "NM-B cable");
        follow_type(&mut ps, "NM 12/2 w/G", rl);
        assert_eq!(text(&ps, "item"), "MC cable");
    }
}
