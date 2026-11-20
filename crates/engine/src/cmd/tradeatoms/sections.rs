//! The typical framing details of the structural sections, built along every wall of their
//! condition (Q6789).
//!
//! A structural sections sheet draws each floor-to-wall condition once (`2 SECTION`: an outside
//! wall the joists run beside; `4 SECTION`: a corridor wall with the rooms' joists beside it on one
//! face and the corridor's joists hung from a ledger on the other) and the plans cut it at one
//! place; the field builds it along every wall of that condition. This reads each detail's
//! callouts into its parts and the build lays them in:
//!
//! - **Blocking to the first joist** (a detail with blocking and a tie at each block): at a wall
//!   the joists run beside, blocking at its spacing from the wall over its top plate to the first
//!   joist, each with its plies and lumber, and the tie the detail names at each one (`T7 @ EA.
//!   BLOCKING MEMBER TO DOUBLE TOP PL.`).
//! - **Joists hung from a ledger** (a detail with a ledger and a hanger at each joist): at a
//!   wall the joists end against, the ledger along its face (cut to its stock) and the detail's
//!   hanger at each joist end; where the floor between that wall and the next one across has no
//!   framing at all (a corridor the joist layout leaves out), the joists the hangers carry are
//!   laid across it at the rules' spacing, of the ledger's lumber, marked inferred.
//! - The connectors (ties, hangers, angles, clips, anchors) are pieces of their own trade,
//!   `connectors`, counted by product, each linked to the members it joins.
//!
//! Which detail a wall takes: the wall's two faces are read against the floor's members (the
//! joists beside it, ending at it, or none in a strip of floor across to the next wall; outside
//! the floor) and the detail whose parts fit them, the most specific first; a detail drawn with
//! sheathing words is an outside wall's, one with masonry words a masonry wall's, and one naming
//! a place (a stair, a canopy) only that place's, so it is not laid in by the condition. The words
//! are rules data (`tradeatoms.json` `framing.section_docs_*`); nothing here names a job.

use super::*;
use cadaddy_mepfix::sheet_facts::TextItem;
use serde::{Deserialize, Serialize};

/// Most texts of one sheet looked at, details kept, parts a detail keeps (hostile sheets).
const MAX_TEXTS: usize = 50_000;
const MAX_DETAILS: usize = 128;
const MAX_PARTS: usize = 32;
/// Most lines one callout joins.
const MAX_LINES: usize = 8;
/// Most walls one floor is read against; most places along one wall's face.
const MAX_WALLS: usize = 20_000;
const MAX_STEPS: usize = 2_000;

/// One part a detail's callout names.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Part {
    /// `blocking`, `ledger`, `joist`, or a connector's kind (`hanger`, `tie`, `angle`, `clip`,
    /// `anchor`, `connector`).
    pub kind: String,
    /// The callout as printed (its lines joined).
    pub text: String,
    /// Sawn lumber (`2x8`); none: an engineered member or a connector.
    #[serde(default)]
    pub lumber: Option<String>,
    #[serde(default)]
    pub plies: u32,
    /// Its spacing (inches) where the callout gives one.
    #[serde(default)]
    pub spacing_in: Option<f64>,
    /// A connector's maker and product as printed (`SIMPSON T7`).
    #[serde(default)]
    pub product: Option<String>,
    /// What one goes at each of (`joist`, `blocking`, `stud`).
    #[serde(default)]
    pub each: Option<String>,
    /// Pieces at each place (`TOP & BOTT.`: 2).
    #[serde(default)]
    pub per_place: u32,
    /// Full-depth blocking between the joists (not blocking to the first joist).
    #[serde(default)]
    pub between: bool,
    /// Pressure-treated lumber.
    #[serde(default)]
    pub treated: bool,
    /// A member that isn't sawn lumber: its size as printed before its word (`1 3/4" LVL`).
    #[serde(default)]
    pub stock: Option<String>,
}

impl Part {
    fn is_connector(&self) -> bool {
        !matches!(self.kind.as_str(), "blocking" | "ledger" | "joist")
    }
    /// What it is bought as: `2x4 blocking, 2 plies`, `SIMPSON T7`.
    pub fn item(&self) -> String {
        if self.is_connector() {
            return self.product.clone().unwrap_or_else(|| format!("{} (product not named)", self.kind));
        }
        let Some(lumber) = self.lumber.clone() else {
            return match &self.stock {
                Some(st) => format!("{st} {}", self.kind),
                None => format!("{} (size not named)", self.kind),
            };
        };
        let pt = if self.treated { " PT" } else { "" };
        if self.plies > 1 { format!("{lumber}{pt} {}, {} plies", self.kind, self.plies) } else { format!("{lumber}{pt} {}", self.kind) }
    }
    /// Its lumber's nominal width (`2x8`: 8).
    fn nominal(&self) -> Option<u32> {
        self.lumber.as_deref().and_then(|l| l.strip_prefix("2x")).and_then(|n| n.parse().ok()).filter(|n| (3..=16).contains(n))
    }
}

/// A detail of a sections sheet: its title and the parts its callouts name.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Detail {
    /// The sheet, title and number (`S-3 SECTION 2`).
    pub source: String,
    pub parts: Vec<Part>,
    /// Drawn at an outside wall (its callouts name the wall's sheathing or an outside wall).
    #[serde(default)]
    pub exterior: bool,
    /// Drawn at a masonry wall.
    #[serde(default)]
    pub masonry: bool,
    /// The place it is for (`STAIR`): not laid in by its condition.
    #[serde(default)]
    pub place: Option<String>,
}

impl Detail {
    /// Its blocking to the first joist and the tie at each block.
    fn blocking(&self) -> Option<(&Part, Option<&Part>)> {
        let b = self.parts.iter().find(|p| p.kind == "blocking" && !p.between)?;
        let tie =
            self.parts.iter().find(|p| p.is_connector() && p.kind != "hanger" && p.each.as_deref().is_some_and(|e| e == "blocking" || e == "joist"));
        // Blocking to the first joist is tied down; without its tie it is some other blocking.
        tie.map(|t| (b, Some(t)))
    }
    /// Its ledger and the hanger at each joist end.
    fn hung(&self) -> Option<(&Part, &Part)> {
        let l = self.parts.iter().find(|p| p.kind == "ledger")?;
        let h = self.parts.iter().find(|p| p.kind == "hanger" && p.each.as_deref().is_none_or(|e| e == "joist"))?;
        Some((l, h))
    }
}

/// The sections' details a spec keeps (`trades.sections`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Docs {
    #[serde(default)]
    pub details: Vec<Detail>,
    /// The framing plans' notes naming the hanger at a beam (`PROVIDE … TOP FLANGE HANGER AT
    /// BEAM`): each a detail of one hanger part, `each` the beam.
    #[serde(default)]
    pub notes: Vec<Detail>,
}

impl Docs {
    pub fn of(sp: &BuildingSpec) -> Docs {
        sp.trades.get("sections").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
    }

    /// Keep them in the spec (replacing what an earlier read kept); none read: none kept.
    pub fn store(&self, sp: &mut BuildingSpec) {
        if !sp.trades.is_object() {
            sp.trades = json!({});
        }
        let Some(o) = sp.trades.as_object_mut() else { return };
        if self.details.is_empty() && self.notes.is_empty() {
            o.remove("sections");
        } else if let Ok(v) = serde_json::to_value(self) {
            o.insert("sections".into(), v);
        }
    }

    /// The details laid in by their condition: those with blocking to the first joist or joists
    /// hung from a ledger, not kept to a place.
    pub fn by_condition(&self) -> impl Iterator<Item = &Detail> {
        self.details.iter().filter(|d| d.place.is_none() && (d.blocking().is_some() || d.hung().is_some()))
    }

    /// The hanger the plans' notes name for joists framed into a beam, and its note.
    pub fn beam_hanger(&self) -> Option<(&Part, &str)> {
        self.notes
            .iter()
            .find_map(|d| d.parts.iter().find(|p| p.kind == "hanger" && p.each.as_deref() == Some("beam")).map(|p| (p, d.source.as_str())))
    }
}

/// The words the reader goes by (`framing.section_docs_*` of the rules).
struct Words {
    title: Vec<String>,
    blocking: Vec<String>,
    ledger: Vec<String>,
    joist: Vec<String>,
    hanger: Vec<String>,
    maker: Vec<String>,
    fastener: Vec<String>,
    kinds: Vec<(String, Vec<String>)>,
    each: Vec<String>,
    each_of: Vec<(String, Vec<String>)>,
    between: Vec<String>,
    top_bottom: Vec<String>,
    treated: Vec<String>,
    exterior: Vec<String>,
    not_exterior: Vec<String>,
    masonry: Vec<String>,
    places: Vec<String>,
    at_beam: Vec<String>,
}

impl Words {
    fn of(r: &Rules) -> Words {
        let w = |k: &str| r.words(&format!("framing.section_docs_{k}"));
        let pairs = |k: &str| -> Vec<(String, Vec<String>)> {
            r.get(&format!("framing.section_docs_{k}"))
                .and_then(Value::as_object)
                .map(|o| {
                    o.iter()
                        .take(16)
                        .map(|(name, v)| {
                            let ws = v
                                .as_array()
                                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_ascii_uppercase).take(32).collect())
                                .unwrap_or_default();
                            (name.clone(), ws)
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        Words {
            title: w("title"),
            blocking: w("blocking"),
            ledger: w("ledger"),
            joist: w("joist"),
            hanger: w("hanger"),
            maker: w("maker"),
            fastener: w("fastener"),
            kinds: pairs("connector_kinds"),
            each: w("each"),
            each_of: pairs("each_of"),
            between: w("between"),
            top_bottom: w("top_bottom"),
            treated: w("treated"),
            exterior: w("exterior"),
            not_exterior: w("not_exterior"),
            masonry: w("masonry"),
            places: w("places"),
            at_beam: w("at_beam"),
        }
    }
}

/// A text's upper case with its runs of spaces made one.
fn up(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase()
}

/// The words of an upper-case text (letters, digits and the marks inside a product name).
fn tokens(u: &str) -> Vec<&str> {
    u.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '/'))
        .map(|t| t.trim_matches(|c: char| c == '.' || c == '-' || c == '/'))
        .filter(|t| !t.is_empty())
        .collect()
}

/// Where the first of `words` stands in `u` as a whole word (or phrase); its byte offset.
fn find_word(u: &str, words: &[String]) -> Option<usize> {
    words
        .iter()
        .filter(|w| !w.is_empty())
        .filter_map(|w| {
            let mut from = 0;
            while let Some(i) = u.get(from..).and_then(|r| r.find(w.as_str())).map(|i| i + from) {
                let before = u.get(..i).and_then(|b| b.chars().last()).is_none_or(|c| !c.is_ascii_alphanumeric());
                let after = u.get(i + w.len()..).and_then(|a| a.chars().next()).is_none_or(|c| !c.is_ascii_alphanumeric());
                if before && after {
                    return Some(i);
                }
                from = i + w.len().max(1);
            }
            None
        })
        .min()
}

fn has(u: &str, words: &[String]) -> bool {
    find_word(u, words).is_some()
}

/// A `2xN` in a text (`2X6`, `PT2X8`, `2"X12"`): its offset and N.
fn two_by(u: &str) -> Option<(usize, u32)> {
    let clean = u.replace('"', "");
    let b = clean.as_bytes();
    let mut i = 0;
    while i + 2 < b.len() {
        let before_ok = i == 0 || !b.get(i - 1).is_some_and(u8::is_ascii_digit);
        if before_ok && b.get(i) == Some(&b'2') && b.get(i + 1) == Some(&b'X') {
            let n: String = clean.get(i + 2..).unwrap_or_default().chars().take_while(char::is_ascii_digit).take(2).collect();
            if let Ok(v) = n.parse::<u32>()
                && (3..=16).contains(&v)
            {
                // The offset of its `2` in the text as printed (a `"` after it moves it).
                let at = u.find(&format!("2X{v}")).or_else(|| u.find(&format!("2\"X{v}"))).unwrap_or(i);
                return Some((at, v));
            }
        }
        i += 1;
    }
    None
}

/// A count in brackets just before `at` (`(2) 2X4`): the nearest `(n)` before it.
fn plies_before(u: &str, at: usize) -> Option<u32> {
    let head = u.get(..at)?.trim_end();
    let head = head.strip_suffix(')')?;
    let open = head.rfind('(')?;
    head.get(open + 1..)?.trim().parse::<u32>().ok().filter(|n| (1..=6).contains(n))
}

/// The spacing a callout gives (`@ 24" OC`, `@ 2'-0" O.C.`, `@24" OC`), inches.
fn spacing_in(u: &str) -> Option<f64> {
    let mut from = 0;
    while let Some(i) = u.get(from..).and_then(|r| r.find('@')).map(|i| i + from) {
        let rest = u.get(i + 1..).unwrap_or_default().trim_start();
        let oc = rest.find("OC").or_else(|| rest.find("O.C"));
        if let Some(e) = oc.filter(|e| *e <= 16) {
            let v = rest.get(..e).unwrap_or_default().trim();
            let inches = if v.contains('\'') {
                let (ft, inch) = v.split_once('\'').unwrap_or((v, ""));
                let ft: f64 = ft.trim().parse().unwrap_or(f64::NAN);
                let inch = inch.trim_start_matches('-').trim().trim_end_matches('"').trim();
                let inch = if inch.is_empty() { 0.0 } else { super::docs::whole_and_fraction(inch).unwrap_or(f64::NAN) };
                ft * 12.0 + inch
            } else {
                super::docs::whole_and_fraction(v.trim_end_matches('"').trim()).unwrap_or(f64::NAN)
            };
            if inches.is_finite() && (4.0..=96.0).contains(&inches) {
                return Some(inches);
            }
        }
        from = i + 1;
    }
    None
}

/// The product named after a maker's word (`SIMPSON T7`): the maker and its product; none
/// when the product is a fastener (screws, nails, bolts).
fn product_of(u: &str, w: &Words) -> Option<(usize, String, bool)> {
    let toks = tokens(u);
    let at = toks.iter().position(|t| w.maker.iter().any(|m| m == t))?;
    let maker = toks.get(at)?;
    let product = toks.get(at + 1).filter(|p| p.chars().any(|c| c.is_ascii_digit()) || p.len() >= 2)?;
    // A fastener when a fastener's word follows its product within the next words.
    let fastener = toks.iter().skip(at + 2).take(3).any(|t| w.fastener.iter().any(|f| f == t));
    let offset = u.find(maker).unwrap_or(0);
    Some((offset, format!("{maker} {product}"), fastener))
}

/// The part one callout names; none when it names no part the build lays in.
fn part_of(text: &str, w: &Words) -> Option<Part> {
    let u = up(text);
    let member = [("blocking", &w.blocking), ("ledger", &w.ledger), ("joist", &w.joist)]
        .into_iter()
        .filter_map(|(k, ws)| find_word(&u, ws).map(|i| (i, k)))
        .min_by_key(|(i, _)| *i);
    let product = product_of(&u, w);
    let hanger_at = find_word(&u, &w.hanger);
    let connector_first = match (&member, &product) {
        (Some((mi, _)), Some((pi, _, fastener))) => !fastener && pi < mi,
        (None, Some((_, _, fastener))) => !fastener,
        _ => false,
    };
    let each = find_word(&u, &w.each).and_then(|i| {
        let after = u.get(i..).unwrap_or_default();
        let next: Vec<&str> = tokens(after).into_iter().skip(1).take(2).collect();
        w.each_of.iter().find(|(_, ws)| next.iter().any(|t| ws.iter().any(|x| x == t))).map(|(k, _)| k.clone())
    });
    let per_place = if has(&u, &w.top_bottom) { 2 } else { 1 };
    let mut p = Part {
        text: text.trim().chars().take(240).collect(),
        per_place,
        each,
        treated: has(&u, &w.treated) || u.contains("PT2X"),
        ..Part::default()
    };
    if connector_first || (member.is_none() && hanger_at.is_some()) {
        p.kind = if hanger_at.is_some() {
            "hanger".into()
        } else {
            w.kinds.iter().find(|(_, ws)| has(&u, ws)).map_or_else(|| "connector".into(), |(k, _)| k.clone())
        };
        p.product = product.map(|(_, name, _)| name);
        p.spacing_in = spacing_in(&u);
        return Some(p);
    }
    let (at, kind) = member?;
    p.kind = kind.into();
    // The lumber before its word, else anywhere before a fastener's maker.
    let lumber = two_by(u.get(..at + 1).unwrap_or_default()).or_else(|| two_by(&u).filter(|(i, _)| product.as_ref().is_none_or(|(pi, _, _)| i < pi)));
    if let Some((li, n)) = lumber {
        p.lumber = Some(format!("2x{n}"));
        p.plies = plies_before(&u, li).unwrap_or(1);
    } else {
        p.plies = 1;
        // Its size as printed before its word, the run's words (`CONT.`, `FULL DEPTH`) left out.
        let head = u.get(..at).unwrap_or_default().replace("FULL DEPTH", " ").replace("FULL-DEPTH", " ");
        let st = head.split_whitespace().filter(|t| !matches!(t.trim_end_matches('.'), "CONT" | "CONTINUOUS")).collect::<Vec<_>>().join(" ");
        p.stock = (!st.is_empty() && st.chars().any(|c| c.is_ascii_digit())).then(|| st.chars().take(40).collect());
    }
    p.between = has(&u, &w.between);
    p.spacing_in = spacing_in(&u);
    if kind == "joist" && hanger_at.is_some() {
        p.product = product.filter(|(_, _, f)| !f).map(|(_, name, _)| name);
    }
    Some(p)
}

fn level(t: &TextItem) -> bool {
    t.rotation.sin().abs() < 0.05 && t.rotation.cos() > 0.0
}

/// A text's centre along the sheet's x (its lettering's width estimated from its height).
fn cx(t: &TextItem) -> f64 {
    t.at.x + 0.3 * t.height * t.value.chars().count() as f64
}

/// The details a sections sheet draws: each title (`SECTION`, `DETAIL` in lettering larger than
/// the notes', its number in the bubble beside it) takes the callouts over it, nearest it across,
/// in the row of titles nearest under them; a callout's lines are the texts stacked under one
/// another at one left edge. Details with no part are dropped.
pub(crate) fn read_details(texts: &[TextItem], sheet: &str, r: &Rules) -> Vec<Detail> {
    let w = Words::of(r);
    let texts: Vec<&TextItem> = texts.iter().take(MAX_TEXTS).filter(|t| level(t) && t.at.is_finite() && t.height > 0.0).collect();
    let mut hs: Vec<f64> = texts.iter().map(|t| t.height).collect();
    hs.sort_by(f64::total_cmp);
    let Some(note_h) = hs.get(hs.len() / 2).copied() else { return Vec::new() };
    let is_title = |t: &TextItem| {
        let u = up(&t.value);
        t.height >= 1.5 * note_h && u.split_whitespace().count() <= 6 && w.title.iter().any(|x| u.split_whitespace().any(|y| y == x))
    };
    let titles: Vec<&TextItem> = texts.iter().copied().filter(|t| is_title(t)).take(MAX_DETAILS).collect();
    if titles.is_empty() {
        return Vec::new();
    }
    // Each title's number: the short number printed just left of it, on its line.
    let number = |t: &TextItem| -> String {
        texts
            .iter()
            .filter(|n| n.value.trim().len() <= 3 && n.value.trim().chars().all(|c| c.is_ascii_digit()) && !n.value.trim().is_empty())
            .filter(|n| (n.at.y - t.at.y).abs() < t.height && n.at.x < t.at.x && t.at.x - n.at.x < 3.0 * t.height)
            .min_by(|a, b| (t.at.x - a.at.x).total_cmp(&(t.at.x - b.at.x)))
            .map(|n| n.value.trim().to_string())
            .unwrap_or_default()
    };
    let mut lines: Vec<Vec<&TextItem>> = vec![Vec::new(); titles.len()];
    for t in texts.iter().copied().filter(|t| !is_title(t)) {
        let below: Vec<(usize, f64)> = titles
            .iter()
            .enumerate()
            .map(|(i, x)| (i, t.at.y - x.at.y))
            .filter(|(i, dy)| titles.get(*i).is_some_and(|x| *dy > 0.5 * x.height))
            .collect();
        let Some(near) = below.iter().map(|(_, dy)| *dy).min_by(f64::total_cmp) else { continue };
        let row: Vec<usize> = below.iter().filter(|(i, dy)| titles.get(*i).is_some_and(|x| *dy <= near + 3.0 * x.height)).map(|(i, _)| *i).collect();
        let pick = row
            .iter()
            .copied()
            .filter_map(|i| titles.get(i).map(|x| (i, (cx(t) - cx(x)).abs(), x.height)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .filter(|(_, dx, h)| *dx <= 40.0 * h);
        if let Some((i, _, _)) = pick
            && let Some(l) = lines.get_mut(i)
        {
            l.push(t);
        }
    }
    let mut out = Vec::new();
    for (title, mut ls) in titles.iter().zip(lines) {
        ls.sort_by(|a, b| b.at.y.total_cmp(&a.at.y).then(a.at.x.total_cmp(&b.at.x)));
        // The callouts: lines stacked at one left edge, each under the last.
        let mut callouts: Vec<(Vec2, f64, String, usize)> = Vec::new();
        for t in ls {
            let joined = callouts.iter_mut().rev().find(|(last, h, _, n)| {
                *n < MAX_LINES && (t.at.x - last.x).abs() <= 0.6 * h && last.y - t.at.y > 0.2 * h && last.y - t.at.y <= 2.2 * h
            });
            match joined {
                Some(c) => {
                    c.0 = t.at;
                    c.2.push(' ');
                    c.2.push_str(t.value.trim());
                    c.3 += 1;
                }
                None => callouts.push((t.at, t.height, t.value.trim().to_string(), 1)),
            }
        }
        let all = up(&callouts.iter().map(|c| c.2.as_str()).collect::<Vec<_>>().join(" | "));
        let parts: Vec<Part> = callouts.iter().filter_map(|c| part_of(&c.2, &w)).take(MAX_PARTS).collect();
        if parts.is_empty() {
            continue;
        }
        let exterior = callouts.iter().any(|c| {
            let u = up(&c.2);
            has(&u, &w.exterior) && !has(&u, &w.not_exterior)
        });
        let n = number(title);
        out.push(Detail {
            source: format!("{sheet} {}{}", up(&title.value), if n.is_empty() { String::new() } else { format!(" {n}") }),
            parts,
            exterior,
            masonry: has(&all, &w.masonry),
            place: w.places.iter().find(|p| has(&all, std::slice::from_ref(*p))).cloned(),
        });
        if out.len() >= MAX_DETAILS {
            break;
        }
    }
    out
}

/// The framing plans' notes naming the hanger for joists framed into a beam (`4. PROVIDE
/// SIMPSON HB9 TOP FLANGE HANGER AT BEAM.`): a note with a maker's product, a hanger's word
/// and the beam's words, not at a masonry wall.
pub(crate) fn read_notes(texts: &[TextItem], sheet: &str, r: &Rules) -> Vec<Detail> {
    let w = Words::of(r);
    let mut out: Vec<Detail> = Vec::new();
    for t in texts.iter().take(MAX_TEXTS).filter(|t| level(t)) {
        let u = up(&t.value);
        if !(has(&u, &w.hanger) && has(&u, &w.at_beam)) || has(&u, &w.masonry) {
            continue;
        }
        let Some((_, product, false)) = product_of(&u, &w) else { continue };
        if out.iter().any(|d| d.parts.iter().any(|p| p.product.as_deref() == Some(product.as_str()))) {
            continue;
        }
        let part = Part {
            kind: "hanger".into(),
            text: t.value.trim().chars().take(240).collect(),
            product: Some(product),
            each: Some("beam".into()),
            per_place: 1,
            ..Part::default()
        };
        out.push(Detail { source: format!("{sheet} note"), parts: vec![part], ..Detail::default() });
        if out.len() >= MAX_DETAILS {
            break;
        }
    }
    out
}

// ─── Laying them in ──────────────────────────────────────────────────────────

/// A floor member the details are laid against (a piece the floor's framing made).
#[derive(Clone, Copy, Debug)]
struct Mem {
    index: usize,
    kind: &'static str,
    a: Vec2,
    b: Vec2,
    w: f64,
    z0: f64,
    z1: f64,
}

impl Mem {
    fn dir(&self) -> Vec2 {
        let l = self.a.dist(self.b);
        if l > 1e-9 { (self.b - self.a) / l } else { Vec2::new(1.0, 0.0) }
    }
}

/// What one face of a wall meets.
#[derive(Clone, Debug, PartialEq)]
enum Face {
    /// The joists run beside it: at each place along it the first joist (its member) and how far
    /// from the wall's centreline its near face is.
    Beside(Vec<(f64, usize, f64)>),
    /// Joists end just off it (hung, not bearing on it): each end's place along the wall and its
    /// member.
    Hung(Vec<(f64, usize)>),
    /// No framing across to the next wall (its index), this far between the faces.
    Gap(usize, f64),
    /// Outside the floor.
    Outside,
    /// Anything else.
    Other,
}

/// Whether a plan point is inside a polygon (even-odd).
fn inside(poly: &[Vec2], p: Vec2) -> bool {
    let n = poly.len();
    let mut c = false;
    for i in 0..n {
        let (Some(a), Some(b)) = (poly.get(i), poly.get((i + n - 1) % n)) else { continue };
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            c = !c;
        }
    }
    c
}

/// Whether a plan point is inside the floor's outline (its holes taken out).
fn on_floor(polys: &[Vec<Vec2>], p: Vec2) -> bool {
    polys.iter().filter(|q| inside(q, p)).count() % 2 == 1
}

/// Whether a member from `a` to `b` (in a face's frame: along the wall, across from it), `half`
/// its half width, has any part in the box `along` × `across` (Liang–Barsky on the box grown by
/// the half width).
fn in_band(a: (f64, f64), b: (f64, f64), half: f64, along: (f64, f64), across: (f64, f64)) -> bool {
    let (x0, x1, y0, y1) = (along.0 - half, along.1 + half, across.0 - half, across.1 + half);
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [(-dx, a.0 - x0), (dx, x1 - a.0), (-dy, a.1 - y0), (dy, y1 - a.1)] {
        if p.abs() < 1e-12 {
            if q < 0.0 {
                return false;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                t0 = t0.max(r);
            } else {
                t1 = t1.min(r);
            }
            if t0 > t1 {
                return false;
            }
        }
    }
    true
}

/// The places along a wall at `step` on its line's one layout: measured from one origin along
/// one direction (so the walls a line is cut into keep one layout and a place where two meet is
/// one wall's, the one it starts), `edge` in from the ends.
fn grid(w: &super::walls::Wall, step: f64, edge: f64) -> Vec<f64> {
    if !(step > 0.0 && step.is_finite()) {
        return Vec::new();
    }
    // `line(s)` = `canon · (o·u + s)`: the line's coordinate of the place `s` along the wall.
    let canon = if w.u.x > 1e-9 || (w.u.x.abs() <= 1e-9 && w.u.y > 0.0) { 1.0 } else { -1.0 };
    let base = w.o.dot(w.u);
    let (a, b) = (canon * (base + w.s0), canon * (base + w.s1));
    let (c0, c1) = (a.min(b) + edge, a.max(b) - edge);
    let k0 = (c0 / step).ceil();
    let mut out = Vec::new();
    let mut k = k0;
    // Half open: a place at the line's coordinate where this wall ends is the next wall's.
    while k * step < c1 - 1e-6 * step && out.len() < MAX_STEPS {
        out.push(canon * k * step - base);
        k += 1.0;
    }
    out
}

struct Ctx<'a> {
    level: &'a str,
    host: Handle,
    polys: &'a [Vec<Vec2>],
    walls: &'a [&'a super::walls::Wall],
    mems: Vec<Mem>,
    /// The level's rooms that are open through the floor (a stair, a shaft): their outlines.
    open: Vec<&'a [Vec2]>,
    upf: f64,
}

impl Ctx<'_> {
    fn inch(&self, v: f64) -> f64 {
        v / 12.0 * self.upf
    }

    /// From wall `wi`'s face `sgn` at `s` along it, the strip of floor across to the next wall
    /// parallel to it when nothing frames it: wider than `reach` (narrower is a joist bay), at
    /// most `hung_max` between the faces, on the floor, not in a room open through it, crossed by
    /// no member. Its width and the wall across.
    fn open_strip(&self, wi: usize, sgn: f64, s: f64, reach: f64, hung_max: f64) -> Option<(f64, usize)> {
        let w = self.walls.get(wi)?;
        let nrm = w.n * sgn;
        let p = w.at(s, sgn * w.t / 2.0);
        let (gap, j) = self
            .walls
            .iter()
            .enumerate()
            .filter(|(j, o)| *j != wi && o.u.dot(w.u).abs() >= 0.98)
            .filter_map(|(j, o)| {
                let d = (o.o - p).dot(nrm);
                let so = (p - o.o).dot(o.u);
                let gap = d - o.t / 2.0;
                (gap > reach.max(self.inch(36.0)) && gap <= hung_max && so >= o.s0 && so <= o.s1).then_some((gap, j))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))?;
        let mid = p + nrm * (gap / 2.0);
        // Framed when any member lies in the strip's band here (a joist across it or along it).
        let band = (reach / 2.0).max(self.inch(12.0));
        let framed = self.mems.iter().any(|m| {
            let to = |x: Vec2| ((x - p).dot(w.u), (x - p).dot(nrm));
            in_band(to(m.a), to(m.b), m.w / 2.0, (-band, band), (self.inch(1.0), gap - self.inch(1.0)))
        });
        let open = self.open.iter().any(|o| inside(o, mid));
        (on_floor(self.polys, mid) && !framed && !open).then_some((gap, j))
    }

    /// What wall `wi`'s face `sgn` (+1: its normal's side) meets, read at `step` along it.
    fn face(&self, wi: usize, sgn: f64, step: f64, reach: f64, hung_max: f64) -> Face {
        let Some(w) = self.walls.get(wi) else { return Face::Other };
        let nrm = w.n * sgn;
        let half = w.t / 2.0;
        let mid = (w.s0 + w.s1) / 2.0;
        let probe = w.at(mid, sgn * (half + self.inch(12.0)));
        if !on_floor(self.polys, probe) {
            return Face::Outside;
        }
        // Joists hung at this face: their body on this side, an end just off it (a hung joist
        // stops at its ledger; one ending on the wall bears on it).
        let mut ends = Vec::new();
        for m in &self.mems {
            if m.dir().dot(w.n).abs() < 0.98 {
                continue;
            }
            for (e, o) in [(m.a, m.b), (m.b, m.a)] {
                let (de, dother) = ((e - w.o).dot(nrm), (o - w.o).dot(nrm));
                let s = (e - w.o).dot(w.u);
                if s >= w.s0 && s <= w.s1 && de >= half + self.inch(0.75) && de <= half + self.inch(4.0) && dother > de + self.inch(12.0) {
                    ends.push((s, m.index));
                }
            }
        }
        if !ends.is_empty() {
            return Face::Hung(ends);
        }
        // The first joist beside the face at each place along it.
        let at = grid(w, step, 0.0);
        let mut beside = Vec::new();
        let mut gaps = Vec::new();
        for s in at.iter().copied() {
            let first = self
                .mems
                .iter()
                .filter(|m| m.dir().dot(w.u).abs() >= 0.98)
                .filter_map(|m| {
                    let (sa, sb) = ((m.a - w.o).dot(w.u), (m.b - w.o).dot(w.u));
                    let near = (m.a.mid(m.b) - w.o).dot(nrm) - m.w / 2.0;
                    (s >= sa.min(sb) && s <= sa.max(sb) && near > half && near <= half + reach).then_some((near, m.index))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((near, i)) = first {
                beside.push((s, i, near));
                continue;
            }
            // No joist beside: a strip with no framing across to the next wall.
            if let Some((gap, j)) = self.open_strip(wi, sgn, s, reach, hung_max) {
                gaps.push((j, gap));
            }
        }
        let places = at.len().max(1);
        if beside.len() * 2 >= places {
            return Face::Beside(beside);
        }
        if gaps.len() * 2 >= places {
            // The wall across most places see.
            let mut by: BTreeMap<usize, (usize, f64)> = BTreeMap::new();
            for (j, g) in gaps {
                let e = by.entry(j).or_insert((0, 0.0));
                e.0 += 1;
                e.1 += g;
            }
            if let Some((j, (c, sum))) = by.into_iter().max_by_key(|(_, (c, _))| *c) {
                return Face::Gap(j, sum / c as f64);
            }
        }
        Face::Other
    }
}

/// Lay the sections' details in along the walls under one framed floor: `first` is the first
/// piece of the floor's framing in `batch` (its joists, rims and beams are what the details are
/// laid against).
#[allow(clippy::too_many_arguments)]
pub(super) fn lay_in(
    level: &str,
    host: Handle,
    polys: &[Vec<Vec2>],
    walls: &[&super::walls::Wall],
    rooms: &[RoomEl],
    r: &Rules,
    first: usize,
    upf: f64,
    batch: &mut Batch,
) {
    let details: Vec<&Detail> = r.sections.by_condition().collect();
    if details.is_empty() && r.sections.beam_hanger().is_none() {
        return;
    }
    let mems: Vec<Mem> = batch
        .pieces
        .iter()
        .enumerate()
        .skip(first)
        .filter(|(_, p)| p.trade == "framing" && matches!(p.kind, "joist" | "rim" | "beam") && p.level.eq_ignore_ascii_case(level))
        .filter_map(|(i, p)| p.blocks.first().map(|b| Mem { index: i, kind: p.kind, a: b.a, b: b.b, w: b.t, z0: b.z0, z1: b.z1 }))
        .filter(|m| m.a.dist(m.b) > 1e-9)
        .collect();
    let Some(deck) = mems.iter().filter(|m| batch.pieces.get(m.index).is_some_and(|p| p.kind == "joist")).map(|m| m.z1).max_by(f64::total_cmp) else {
        return;
    };
    // The walls of masonry: those the layout gave masonry, or none of its studs.
    let mut studded: BTreeSet<Handle> = BTreeSet::new();
    let mut masonry: BTreeSet<Handle> = BTreeSet::new();
    for p in &batch.pieces {
        if let Some(h) = p.host {
            if p.trade == "masonry" {
                masonry.insert(h);
            } else if p.kind == "stud" {
                studded.insert(h);
            }
        }
    }
    let framing_built = !studded.is_empty();
    let walls: Vec<&super::walls::Wall> = walls.iter().copied().filter(|w| w.s1 - w.s0 >= 2.0 * upf).take(MAX_WALLS).collect();
    let open_words = r.words("framing.section_open_rooms");
    let open: Vec<&[Vec2]> = rooms
        .iter()
        .filter(|x| x.level.eq_ignore_ascii_case(level) && has(&up(&x.name), &open_words))
        .map(|x| x.outline.as_slice())
        .take(MAX_WALLS)
        .collect();
    let c = Ctx { level, host, polys, walls: &walls, mems, open, upf };
    let reach = c.inch(r.num("framing.section_first_joist_reach_in", 36.0));
    let hung_max = r.num("framing.section_hung_max_span_ft", 16.0) * upf;
    let hung_spacing = r.num("framing.section_hung_joist_spacing_in", 16.0);
    // Read every wall's faces before laying anything in (what is laid in is not read again).
    let mut plans: Vec<(usize, &Detail, [Face; 2])> = Vec::new();
    let mut unmatched: BTreeMap<String, usize> = BTreeMap::new();
    for (wi, w) in walls.iter().enumerate() {
        let is_masonry = masonry.contains(&w.handle) || (framing_built && !studded.contains(&w.handle));
        let step = details.iter().filter_map(|d| d.blocking().and_then(|(b, _)| b.spacing_in)).fold(24.0f64, f64::min).max(8.0);
        let faces = [c.face(wi, 1.0, c.inch(step), reach, hung_max), c.face(wi, -1.0, c.inch(step), reach, hung_max)];
        let beside = faces.iter().any(|f| matches!(f, Face::Beside(_)));
        let hung = faces.iter().any(|f| matches!(f, Face::Hung(_) | Face::Gap(..)));
        let outside = faces.contains(&Face::Outside);
        if !beside && !hung {
            continue;
        }
        // The details whose parts fit the faces; the most parts fitted, then an outside wall's
        // for an outside wall, then the first drawn.
        let pick = details
            .iter()
            .copied()
            .filter(|d| d.masonry == is_masonry && d.exterior == outside)
            .filter_map(|d| {
                let (wb, wh) = (d.blocking().is_some(), d.hung().is_some());
                let ok = (!wb || beside) && (!wh || hung);
                ok.then_some((usize::from(wb) + usize::from(wh), d))
            })
            .max_by(|a, b| a.0.cmp(&b.0).then(std::cmp::Ordering::Greater));
        match pick {
            Some((_, d)) => plans.push((wi, d, faces)),
            None => {
                let what = format!(
                    "{}{} wall {} the joists",
                    if is_masonry { "masonry " } else { "" },
                    if outside { "outside" } else { "inside" },
                    if beside && hung {
                        "beside and hung from"
                    } else if beside {
                        "beside"
                    } else {
                        "hung from"
                    }
                );
                *unmatched.entry(what).or_default() += 1;
            }
        }
    }
    let mut tally: BTreeMap<String, usize> = BTreeMap::new();
    // The hung joists laid so far (a strip's two walls both hang them; the wall across may be
    // cut in other places than this one).
    let mut laid: Vec<usize> = Vec::new();
    for (wi, d, faces) in &plans {
        let Some(w) = walls.get(*wi) else { continue };
        let src = Source::from_doc(SourceKind::Note, &format!("{} (typical at the walls of its condition)", d.source));
        for (face, sgn) in faces.iter().zip([1.0, -1.0]) {
            match face {
                Face::Beside(places) => {
                    if let Some((b, tie)) = d.blocking() {
                        blocking(&c, w, sgn, places, deck, b, tie, &src, &mut tally, batch);
                    }
                }
                Face::Hung(ends) => {
                    if let Some((l, h)) = d.hung() {
                        let ledger = ledger(&c, w, sgn, deck, l, &src, batch);
                        for (s, j) in ends {
                            hanger(&c, w, sgn, *s, deck, h, &src, &ledger, Some(*j), batch);
                            *tally.entry(h.item()).or_default() += h.per_place.max(1) as usize;
                        }
                        *tally.entry(format!("{} ledger runs", l.item())).or_default() += 1;
                    }
                }
                Face::Gap(_, _) => {
                    let Some((l, h)) = d.hung() else { continue };
                    let joists = hung_joists(&c, wi_of(&walls, w), sgn, l, hung_spacing, reach, hung_max, r, &src, &mut laid, batch);
                    if joists.is_empty() {
                        continue;
                    }
                    *tally.entry("hung joists laid where the floor has no framing".into()).or_default() += joists.iter().filter(|j| j.2).count();
                    let ledger = ledger(&c, w, sgn, deck, l, &src, batch);
                    for (i, s, _) in &joists {
                        hanger(&c, w, sgn, *s, deck, h, &src, &ledger, Some(*i), batch);
                        *tally.entry(h.item()).or_default() += h.per_place.max(1) as usize;
                    }
                    *tally.entry(format!("{} ledger runs", l.item())).or_default() += 1;
                }
                Face::Outside | Face::Other => {}
            }
        }
    }
    if let Some((h, note)) = r.sections.beam_hanger() {
        let src = Source::from_doc(SourceKind::Note, &format!("{note}: {}", h.text));
        let n = beam_hangers(&c, h, &src, batch);
        if n > 0 {
            *tally.entry(format!("{} at joists framed into a beam", h.item())).or_default() += n;
        }
    }
    let by: Vec<String> = tally.iter().map(|(k, n)| format!("{n} {k}")).collect();
    let used: BTreeSet<&str> = plans.iter().map(|(_, d, _)| d.source.as_str()).collect();
    batch.notes.push(format!(
        "{level}: the sections' typical details laid in along {} walls by their condition ({}): {}",
        plans.len(),
        used.into_iter().collect::<Vec<_>>().join(", "),
        if by.is_empty() { "nothing".into() } else { by.join(", ") }
    ));
    if !unmatched.is_empty() {
        batch.notes.push(format!(
            "{level}: walls no typical detail fits (none laid in): {}",
            unmatched.iter().map(|(k, n)| format!("{n} {k}")).collect::<Vec<_>>().join(", ")
        ));
    }
}

/// A hanger at each joist end framed into the side of a beam flush with it (the joist's top
/// within an inch of the beam's, its end at the beam's face, the joist running off it): how many.
fn beam_hangers(c: &Ctx, h: &Part, src: &Source, batch: &mut Batch) -> usize {
    let beams: Vec<&Mem> = c.mems.iter().filter(|m| m.kind == "beam").collect();
    let mut n = 0;
    for j in c.mems.iter().filter(|m| m.kind == "joist") {
        let dj = j.dir();
        for (e, o) in [(j.a, j.b), (j.b, j.a)] {
            let hit = beams.iter().find(|b| {
                let db = b.dir();
                let nb = db.perp();
                let (de, dother) = ((e - b.a).dot(nb), (o - b.a).dot(nb));
                let along = (e - b.a).dot(db);
                let side = b.w / 2.0;
                dj.dot(db).abs() < 0.3
                    && (-c.inch(1.0)..=b.a.dist(b.b) + c.inch(1.0)).contains(&along)
                    && de.abs() >= side - c.inch(0.5)
                    && de.abs() <= side + c.inch(1.5)
                    && de.signum() == dother.signum()
                    && dother.abs() > de.abs() + c.inch(12.0)
                    && (j.z1 - b.z1).abs() <= c.inch(1.0)
            });
            if let Some(b) = hit {
                connector(c, h, e, b.dir(), j.z0, j.z1, src, &[j.index, b.index], batch);
                n += h.per_place.max(1) as usize;
            }
        }
    }
    n
}

/// A connector piece: `n` of `part` in a small box at `at`, linked to the members it joins.
#[allow(clippy::too_many_arguments)]
fn connector(c: &Ctx, part: &Part, at: Vec2, along: Vec2, z0: f64, z1: f64, src: &Source, joins: &[usize], batch: &mut Batch) {
    let kind: &'static str = match part.kind.as_str() {
        "hanger" => "hanger",
        "tie" => "tie",
        "angle" => "angle",
        "clip" => "clip",
        "anchor" => "anchor",
        "strap" => "strap",
        _ => "connector",
    };
    let mut p = Piece::new("connectors", kind, part.item(), c.level, src.clone());
    p.host = Some(c.host);
    p.ty = part.product.clone().unwrap_or_default();
    if part.per_place > 1 {
        p.qty = f64::from(part.per_place);
    }
    p = p.with("detail_callout", part.text.clone(), src.clone());
    if let Some(e) = &part.each {
        p = p.with("each", e.clone(), src.clone());
    }
    let half = c.inch(1.0);
    p.blocks.push(Block::new(at - along * half, at + along * half, c.inch(1.5), z0, z1.max(z0 + c.inch(0.5))));
    let i = batch.push(p);
    for j in joins {
        batch.link(i, *j);
    }
}

/// Blocking from the wall over its top plate to the first joist at each place, and its tie.
#[allow(clippy::too_many_arguments)]
fn blocking(
    c: &Ctx,
    w: &super::walls::Wall,
    sgn: f64,
    places: &[(f64, usize, f64)],
    deck: f64,
    b: &Part,
    tie: Option<&Part>,
    src: &Source,
    tally: &mut BTreeMap<String, usize>,
    batch: &mut Batch,
) {
    let nominal = b.nominal().unwrap_or(4);
    let plies = b.plies.max(1);
    // Flat under the deck: each ply its lumber's thickness, its width across.
    let width = c.inch(super::headers::lumber_depth(nominal));
    let z0 = deck - c.inch(1.5 * f64::from(plies));
    let spacing = b.spacing_in.unwrap_or(24.0);
    for (s, j, near) in places {
        let a = w.at(*s, 0.0);
        let e = w.at(*s, sgn * near);
        let mut p = Piece::new("framing", "blocking", b.item(), c.level, src.clone());
        p.host = Some(c.host);
        p.size = b.lumber.clone().unwrap_or_default();
        p.ty = "flat blocking to the first joist".into();
        p.length_ft = a.dist(e) / c.upf;
        if plies > 1 {
            p.qty = f64::from(plies);
        }
        p = p.with("spacing_in", num_text(spacing), src.clone()).with("detail_callout", b.text.clone(), src.clone()).with(
            "wall",
            w.handle.hex(),
            Source::computed(),
        );
        p.blocks.push(Block::new(a, e, width, z0, deck));
        let bi = batch.push(p);
        batch.link(bi, *j);
        *tally.entry(b.item()).or_default() += 1;
        if let Some(t) = tie {
            connector(c, t, w.at(*s, sgn * (w.t / 2.0 + c.inch(0.75))), w.n * sgn, z0 - c.inch(4.0), z0, src, &[bi, *j], batch);
            bears_on(batch, w.handle);
            *tally.entry(t.item()).or_default() += t.per_place.max(1) as usize;
        }
    }
}

/// The ledger along a wall's face, cut to its stock; its pieces.
fn ledger(c: &Ctx, w: &super::walls::Wall, sgn: f64, deck: f64, l: &Part, src: &Source, batch: &mut Batch) -> Vec<usize> {
    // Sawn lumber its depth; a full-depth one the joists' (the deepest member under the deck).
    let full = c.mems.iter().map(|m| m.z1 - m.z0).fold(0.0f64, f64::max) / c.upf * 12.0;
    let depth = match l.nominal() {
        Some(n) => super::headers::lumber_depth(n),
        None if l.between && full > 0.0 => full,
        None => super::headers::lumber_depth(8),
    };
    let plies = l.plies.max(1);
    let thick = c.inch(1.5 * f64::from(plies));
    let off = sgn * (w.t / 2.0 + thick / 2.0);
    let stock = c.inch(12.0 * 16.0);
    let len = w.s1 - w.s0;
    let mut out = Vec::new();
    let cuts = super::floors::lapped_pieces(len / c.upf, stock / c.upf, 0.0);
    let mut s = w.s0;
    for cut in cuts.into_iter().take(MAX_STEPS) {
        let e = (s + cut * c.upf).min(w.s1);
        let mut p = Piece::new("framing", "ledger", l.item(), c.level, src.clone());
        p.host = Some(w.handle);
        p.size = l.lumber.clone().unwrap_or_default();
        p.ty = "ledger".into();
        p.length_ft = (e - s) / c.upf;
        if plies > 1 {
            p.qty = f64::from(plies);
        }
        p = p.with("detail_callout", l.text.clone(), src.clone());
        p.blocks.push(Block::new(w.at(s, off), w.at(e, off), thick, deck - c.inch(depth), deck));
        out.push(batch.push(p));
        s = e;
    }
    out
}

/// The hanger at one joist end against a wall's ledger.
#[allow(clippy::too_many_arguments)]
fn hanger(
    c: &Ctx,
    w: &super::walls::Wall,
    sgn: f64,
    s: f64,
    deck: f64,
    h: &Part,
    src: &Source,
    ledger: &[usize],
    joist: Option<usize>,
    batch: &mut Batch,
) {
    // The ledger piece it hangs on: the one whose run holds `s`.
    let on = ledger
        .iter()
        .copied()
        .find(|i| {
            batch.pieces.get(*i).and_then(|p| p.blocks.first()).is_some_and(|b| {
                let (sa, sb) = ((b.a - w.o).dot(w.u), (b.b - w.o).dot(w.u));
                s >= sa.min(sb) - 1e-6 && s <= sa.max(sb) + 1e-6
            })
        })
        .or_else(|| ledger.first().copied());
    let thick = batch.pieces.get(on.unwrap_or(usize::MAX)).and_then(|p| p.blocks.first()).map_or(c.inch(1.5), |b| b.t);
    let at = w.at(s, sgn * (w.t / 2.0 + thick + c.inch(0.5)));
    let joins: Vec<usize> = on.into_iter().chain(joist).collect();
    connector(c, h, at, w.u, deck - c.inch(6.0), deck, src, &joins, batch);
    bears_on(batch, w.handle);
}

/// The connector just laid names the wall it is set against (`wall`, as the blocking does): it
/// follows that wall when the wall is edited (Q6839).
fn bears_on(batch: &mut Batch, wall: Handle) {
    if let Some(p) = batch.pieces.last_mut().filter(|p| p.trade == "connectors" && !p.extra.iter().any(|(k, ..)| *k == "wall")) {
        p.extra.push(("wall", wall.hex(), Source::computed()));
    }
}

/// The index of a wall among the floor's walls (by its handle).
fn wi_of(walls: &[&super::walls::Wall], w: &super::walls::Wall) -> usize {
    walls.iter().position(|x| x.handle == w.handle).unwrap_or(usize::MAX)
}

/// The joists hung from wall `wi`'s face `sgn` across the strips of floor no framing crosses:
/// those another wall's face already hung that end at this one, and new ones at the places of the
/// rules' spacing along the wall's line (measured from one origin, so the walls of a line keep one
/// layout) that none of those is at, laid across to the wall facing it, of the ledger's lumber
/// (the hangers carry them). Each: its piece, its place along the wall, whether laid here.
#[allow(clippy::too_many_arguments)]
fn hung_joists(
    c: &Ctx,
    wi: usize,
    sgn: f64,
    l: &Part,
    spacing_in: f64,
    reach: f64,
    hung_max: f64,
    r: &Rules,
    src: &Source,
    laid: &mut Vec<usize>,
    batch: &mut Batch,
) -> Vec<(usize, f64, bool)> {
    let Some(w) = c.walls.get(wi) else { return Vec::new() };
    let nominal = l.nominal().unwrap_or(8);
    let depth = super::headers::lumber_depth(nominal);
    let ledger_t = c.inch(1.5 * f64::from(l.plies.max(1)));
    let spacing = c.inch(spacing_in.clamp(8.0, 48.0));
    let deck = c.mems.iter().map(|m| m.z1).fold(f64::NEG_INFINITY, f64::max);
    if !deck.is_finite() {
        return Vec::new();
    }
    let nrm = w.n * sgn;
    let half = w.t / 2.0;
    let mut out: Vec<(usize, f64, bool)> = Vec::new();
    // Those laid from the wall across that end at this face.
    for i in laid.iter().copied() {
        let Some(b) = batch.pieces.get(i).and_then(|p| p.blocks.first()) else { continue };
        for e in [b.a, b.b] {
            let de = (e - w.o).dot(nrm);
            let s = (e - w.o).dot(w.u);
            if s >= w.s0 && s <= w.s1 && de >= half - c.inch(0.5) && de <= half + ledger_t + c.inch(1.0) {
                out.push((i, s, false));
            }
        }
    }
    let edge = c.inch(2.0);
    let basis = format!(
        "{}: the floor between this wall and the one across has no framing in the documents' layout; the detail hangs its joists from the ledger at each joist, so they are laid at {} of the ledger's lumber ({})",
        src.doc.as_deref().unwrap_or_default(),
        inches_text(spacing_in),
        r.source_text("framing.section_hung_joist_spacing_in")
    );
    let lumber = format!("2x{nominal}");
    for s in grid(w, spacing, edge) {
        if out.iter().any(|(_, x, _)| (x - s).abs() < spacing / 2.0) {
            continue;
        }
        let Some((gap, _)) = c.open_strip(wi, sgn, s, reach, hung_max) else { continue };
        let a = w.at(s, sgn * (half + ledger_t));
        let b = w.at(s, sgn * (half + gap - ledger_t));
        let mut p = Piece::new("framing", "joist", format!("{lumber} joist"), c.level, src.clone());
        p.host = Some(c.host);
        p.size = lumber.clone();
        p.ty = "hung joist".into();
        p.length_ft = a.dist(b) / c.upf;
        p = p.with("spacing_in", num_text(spacing_in), r.source("framing.section_hung_joist_spacing_in")).computed("depth_in", num_text(depth));
        p.inferred = Some(basis.clone());
        p.blocks.push(Block::new(a, b, c.inch(1.5), deck - c.inch(depth), deck));
        let i = batch.push(p);
        if i == usize::MAX {
            break;
        }
        laid.push(i);
        out.push((i, s, true));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(v: &str, x: f64, y: f64, h: f64) -> TextItem {
        TextItem { value: v.into(), at: Vec2::new(x, y), height: h, rotation: 0.0 }
    }

    /// A sections sheet with two details side by side: an outside wall the joists run beside
    /// (blocking and a tie at each block) and an inside wall with the joists beside it on one face
    /// and hung from a ledger on the other. Its notes in another order than any real sheet's.
    pub(crate) fn sheet_texts() -> Vec<TextItem> {
        let h = 1.5;
        let mut v = vec![
            // Detail 7: outside wall.
            t("WOOD", 20.0, 120.0, h),
            t("SHEATHING", 20.0, 117.6, h),
            t("(2) 2X4 FLAT BLOCKING", 60.0, 140.0, h),
            t("W/ (4) 10D NAILS @ 2'-0\" OC.", 60.0, 137.6, h),
            t("SIMPSON T7 TIE @ EA.", 60.0, 110.0, h),
            t("BLOCKING TO TOP PLATE", 60.0, 107.6, h),
            t("FIN. FLR.", 90.0, 130.0, h),
            t("DETAIL", 40.0, 90.0, 4.0),
            t("7", 34.0, 90.0, 2.0),
            // Detail 9: inside wall.
            t("SIMPSON HG8 HANGER", 170.0, 120.0, h),
            t("@ EACH JOIST", 170.0, 117.6, h),
            t("CONT. 2X10 LEDGER W/ (3)", 170.0, 112.0, h),
            t("SIMPSON SD3 SCREWS @ EA. STUD", 170.0, 109.6, h),
            t("(2) 2X4 FLAT BLOCKING @ 24\" OC.", 220.0, 140.0, h),
            t("SIMPSON T7 TIE @ EA. BLOCKING", 220.0, 110.0, h),
            t("DETAIL", 200.0, 90.0, 4.0),
            t("9", 194.0, 90.0, 2.0),
            // Detail 11: a stair's (kept to it).
            t("2X12 LEDGER @ STAIR", 320.0, 120.0, h),
            t("SIMPSON HG12 HANGER @ EA. JOIST", 320.0, 110.0, h),
            t("DETAIL", 330.0, 90.0, 4.0),
            t("11", 324.0, 90.0, 2.0),
        ];
        // A drawing title block's lettering far off to one side.
        v.push(t("SECTIONS", 600.0, 20.0, 2.0));
        v
    }

    #[test]
    fn a_sections_sheet_reads_into_its_details_parts() {
        let r = Rules::default();
        let ds = read_details(&sheet_texts(), "S-9", &r);
        assert_eq!(ds.len(), 3, "{ds:#?}");
        let d7 = ds.iter().find(|d| d.source.ends_with("DETAIL 7")).unwrap_or_else(|| panic!("{ds:#?}"));
        assert!(d7.exterior && !d7.masonry && d7.place.is_none(), "{d7:#?}");
        let (b, tie) = d7.blocking().unwrap_or_else(|| panic!("{d7:#?}"));
        assert_eq!((b.lumber.as_deref(), b.plies, b.spacing_in), (Some("2x4"), 2, Some(24.0)));
        let tie = tie.unwrap_or_else(|| panic!("no tie"));
        assert_eq!((tie.kind.as_str(), tie.product.as_deref(), tie.each.as_deref()), ("tie", Some("SIMPSON T7"), Some("blocking")));
        assert!(d7.hung().is_none());
        let d9 = ds.iter().find(|d| d.source.ends_with("DETAIL 9")).unwrap_or_else(|| panic!("{ds:#?}"));
        assert!(!d9.exterior);
        let (l, h) = d9.hung().unwrap_or_else(|| panic!("{d9:#?}"));
        assert_eq!((l.lumber.as_deref(), l.plies, l.kind.as_str()), (Some("2x10"), 1, "ledger"));
        assert_eq!((h.kind.as_str(), h.product.as_deref(), h.each.as_deref()), ("hanger", Some("SIMPSON HG8"), Some("joist")));
        // The ledger's screws are its fastening, not a connector of their own.
        assert!(!d9.parts.iter().any(|p| p.product.as_deref() == Some("SIMPSON SD3")), "{d9:#?}");
        assert!(d9.blocking().is_some());
        let d11 = ds.iter().find(|d| d.source.ends_with("DETAIL 11")).unwrap_or_else(|| panic!("{ds:#?}"));
        assert_eq!(d11.place.as_deref(), Some("STAIR"));
        let docs = Docs { details: ds, ..Docs::default() };
        assert_eq!(docs.by_condition().count(), 2, "the stair's detail is kept to the stair");
    }

    #[test]
    fn spacings_and_counts_read_as_printed() {
        assert_eq!(spacing_in("(2) 2X4 BLOCKING W/ (4) NAILS @ 2'-0\" OC."), Some(24.0));
        assert_eq!(spacing_in("2X8 BLOCKING @24\" O.C."), Some(24.0));
        assert_eq!(spacing_in("2X8 BLOCKING @ 16\" OC"), Some(16.0));
        assert_eq!(spacing_in("BLOCKING @ EA. JOIST"), None);
        let w = Words::of(&Rules::default());
        let lvl = part_of("FULL DEPTH 1 3/4\" LVL LEDGER. ATTACH TO EA. STUD", &w).unwrap_or_default();
        assert_eq!((lvl.kind.as_str(), lvl.item(), lvl.between), ("ledger", "1 3/4\" LVL ledger".to_string(), true));
        let pt = part_of("CONT. PT2X8 LEDGER", &w).unwrap_or_default();
        assert_eq!(pt.item(), "2x8 PT ledger");
        assert_eq!(two_by("CONT. PT2X8 LEDGER").map(|x| x.1), Some(8));
        assert_eq!(two_by("CONT. (2) 2\"X12\" LEDGER").map(|x| x.1), Some(12));
        let u = "(3) 2X12 LEDGER";
        let (at, _) = two_by(u).unwrap_or_default();
        assert_eq!(plies_before(u, at), Some(3));
    }

    #[test]
    fn the_details_keep_in_the_spec() {
        let mut sp = BuildingSpec::default();
        let docs = Docs { details: read_details(&sheet_texts(), "S-9", &Rules::default()), ..Docs::default() };
        docs.store(&mut sp);
        assert_eq!(Docs::of(&sp), docs);
        Docs::default().store(&mut sp);
        assert!(sp.trades.get("sections").is_none());
    }

    fn wall(h: u64, a: Vec2, b: Vec2) -> super::super::walls::Wall {
        let len = a.dist(b);
        let u = (b - a) / len;
        super::super::walls::Wall {
            handle: Handle(h),
            level: "1".into(),
            wall_type: "W1".into(),
            o: a,
            u,
            n: u.perp(),
            s0: 0.0,
            s1: len,
            t: 5.5,
            zf: 0.0,
            zt: 100.0,
            holes: Vec::new(),
        }
    }

    fn joist(batch: &mut Batch, a: Vec2, b: Vec2) -> usize {
        let mut p = Piece::new("framing", "joist", "11 7/8\" I-joist", "2", Source::computed());
        p.blocks.push(Block::new(a, b, 2.5, 100.0, 111.875));
        batch.push(p)
    }

    fn part(kind: &str, lumber: Option<&str>, plies: u32, product: Option<&str>, each: Option<&str>, spacing: Option<f64>) -> Part {
        Part {
            kind: kind.into(),
            text: format!("{kind} callout"),
            lumber: lumber.map(str::to_string),
            plies,
            spacing_in: spacing,
            product: product.map(str::to_string),
            each: each.map(str::to_string),
            per_place: 1,
            ..Part::default()
        }
    }

    fn rules(details: Vec<Detail>) -> Rules {
        Rules { sections: Docs { details, ..Docs::default() }, ..Rules::default() }
    }

    fn count(batch: &Batch, trade: &str, kind: &str) -> usize {
        batch.pieces.iter().filter(|p| p.trade == trade && p.kind == kind).count()
    }

    /// A corridor: two walls 6' apart, the rooms' joists running beside them, nothing framing the
    /// corridor. Its detail (blocking to the first joist on the room face, a ledger and a hanger at
    /// each joist on the corridor face) lays the blocking and ties along both walls, a ledger on
    /// each corridor face, the corridor's joists once at 16" and a hanger at each of their ends.
    #[test]
    fn a_corridor_detail_hangs_the_corridors_joists_from_ledgers_on_both_walls() {
        let detail = Detail {
            source: "S-9 SECTION 4".into(),
            parts: vec![
                part("blocking", Some("2x4"), 2, None, None, Some(24.0)),
                part("tie", None, 1, Some("SIMPSON T7"), Some("blocking"), None),
                part("ledger", Some("2x8"), 1, None, None, None),
                part("hanger", None, 1, Some("SIMPSON HG8"), Some("joist"), None),
            ],
            ..Detail::default()
        };
        let r = rules(vec![detail]);
        let mut batch = Batch::default();
        for k in 1..=8 {
            let y = 24.0 * f64::from(k);
            joist(&mut batch, Vec2::new(0.0, -y), Vec2::new(480.0, -y));
            joist(&mut batch, Vec2::new(0.0, 72.0 + y), Vec2::new(480.0, 72.0 + y));
        }
        let joists = batch.pieces.len();
        let (south, north) = (wall(1, Vec2::new(0.0, 0.0), Vec2::new(480.0, 0.0)), wall(2, Vec2::new(480.0, 72.0), Vec2::new(0.0, 72.0)));
        let walls = [&south, &north];
        let floor = vec![vec![Vec2::new(-10.0, -230.0), Vec2::new(490.0, -230.0), Vec2::new(490.0, 300.0), Vec2::new(-10.0, 300.0)]];
        lay_in("2", Handle(9), &floor, &walls, &[], &r, 0, 12.0, &mut batch);
        // 40' at 24" on the line's layout: 20 places a wall, a tie at each.
        assert_eq!(batch.pieces.iter().filter(|p| p.kind == "blocking").count(), 40, "{:?}", batch.notes);
        assert_eq!(count(&batch, "connectors", "tie"), 40);
        // The same wall cut in two keeps the one layout (no second place where the halves meet).
        let (w1, w2) = (wall(3, Vec2::new(0.0, 0.0), Vec2::new(200.0, 0.0)), wall(4, Vec2::new(200.0, 0.0), Vec2::new(480.0, 0.0)));
        let mut cut = Batch::default();
        for p in batch.pieces.iter().take(joists) {
            cut.push(p.clone());
        }
        lay_in("2", Handle(9), &floor, &[&w1, &w2, &north], &[], &r, 0, 12.0, &mut cut);
        assert_eq!(cut.pieces.iter().filter(|p| p.kind == "blocking").count(), 40, "{:?}", cut.notes);
        assert_eq!(cut.pieces.iter().skip(joists).filter(|p| p.kind == "joist").count(), 29);
        // The corridor's joists: at 16" from the line's origin, laid once (29 across 40').
        let hung: Vec<&Piece> = batch.pieces.iter().skip(joists).filter(|p| p.kind == "joist").collect();
        assert_eq!(hung.len(), 29, "{:?}", batch.notes);
        assert!(hung.iter().all(|p| p.inferred.is_some() && p.item == "2x8 joist" && (p.length_ft - (72.0 - 5.5 - 3.0) / 12.0).abs() < 1e-6));
        assert_eq!(count(&batch, "connectors", "hanger"), 58, "a hanger at each end");
        // A ledger along each corridor face, cut to 16' stock: 3 pieces a wall.
        assert_eq!(count(&batch, "framing", "ledger"), 6);
        // Each hanger joins its ledger and its joist.
        assert!(
            batch.pieces.iter().filter(|p| p.kind == "hanger").all(|p| p.links.len() == 2),
            "{:?}",
            batch.pieces.iter().find(|p| p.kind == "hanger")
        );
        // Laid in again from the other wall first: the same.
        let mut again = Batch::default();
        for p in batch.pieces.iter().take(joists) {
            again.push(p.clone());
        }
        lay_in("2", Handle(9), &floor, &[&north, &south], &[], &r, 0, 12.0, &mut again);
        assert_eq!(again.pieces.iter().skip(joists).filter(|p| p.kind == "joist").count(), 29);
        // A stair across the strip: nothing hung over it.
        let stair = RoomEl {
            level: "2".into(),
            name: "STAIR 2".into(),
            number: String::new(),
            finish: String::new(),
            outline: vec![Vec2::new(-5.0, 5.0), Vec2::new(485.0, 5.0), Vec2::new(485.0, 67.0), Vec2::new(-5.0, 67.0)],
            z: 0.0,
            handle: Handle(77),
            guest: false,
            bare_walls: false,
        };
        let mut open = Batch::default();
        for p in batch.pieces.iter().take(joists) {
            open.push(p.clone());
        }
        lay_in("2", Handle(9), &floor, &walls, std::slice::from_ref(&stair), &r, 0, 12.0, &mut open);
        assert_eq!(count(&open, "connectors", "hanger"), 0);
        assert_eq!(open.pieces.iter().skip(joists).filter(|p| p.kind == "joist").count(), 0);
    }

    /// A wall the joists end against on both faces takes a ledger on each face and the detail's
    /// hanger at each joist end; joists bearing on a wall (ending over it) take none, nor does an
    /// outside wall a detail for inside walls is drawn for.
    #[test]
    fn joists_ending_against_a_wall_hang_on_its_ledger_and_bearing_ones_do_not() {
        let detail = Detail {
            source: "S-9 SECTION 8".into(),
            parts: vec![part("ledger", Some("2x10"), 1, None, None, None), part("hanger", None, 1, Some("SIMPSON HG10"), None, None)],
            ..Detail::default()
        };
        let r = rules(vec![detail]);
        let mut batch = Batch::default();
        let face = 2.75 + 1.5 + 0.25;
        for k in 0..10 {
            let y = 12.0 + 16.0 * f64::from(k);
            joist(&mut batch, Vec2::new(face, y), Vec2::new(200.0, y));
            joist(&mut batch, Vec2::new(-200.0, y), Vec2::new(-face, y));
            // Bearing on the wall across at x 300 (ending over its centre).
            joist(&mut batch, Vec2::new(200.0 + 4.0, y), Vec2::new(300.0, y));
        }
        let mid = wall(1, Vec2::new(0.0, 0.0), Vec2::new(0.0, 170.0));
        let bearing = wall(2, Vec2::new(300.0, 0.0), Vec2::new(300.0, 170.0));
        let floor = vec![vec![Vec2::new(-210.0, -10.0), Vec2::new(400.0, -10.0), Vec2::new(400.0, 180.0), Vec2::new(-210.0, 180.0)]];
        lay_in("2", Handle(9), &floor, &[&mid, &bearing], &[], &r, 0, 12.0, &mut batch);
        assert_eq!(count(&batch, "connectors", "hanger"), 20, "{:?}", batch.notes);
        assert!(batch.pieces.iter().filter(|p| p.kind == "ledger").all(|p| p.host == Some(Handle(1)) && p.item == "2x10 ledger"));
        assert_eq!(batch.pieces.iter().filter(|p| p.kind == "ledger").count(), 2, "one 14' run a face");
    }

    /// A framing plan's note naming the hanger at a beam reads (one at a masonry wall doesn't),
    /// and each joist framed flush into a beam's side gets it; a joist bearing over a beam (its
    /// top under the beam's) or running past it gets none.
    #[test]
    fn a_plan_notes_beam_hanger_goes_at_each_joist_framed_into_a_beam() {
        let notes = read_notes(
            &[
                t("3. PROVIDE SIMPSON HB9 TOP FLANGE HANGER AT BEAM.", 0.0, 50.0, 1.5),
                t("4. PROVIDE SIMPSON HG5 HANGER AT BEAM ATTACHMENT TO CMU WALL.", 0.0, 47.0, 1.5),
                t("5. ALL EXTERIOR WALL STUDS ARE TO BE 2X6 @ 16\" OC.", 0.0, 44.0, 1.5),
            ],
            "S-2",
            &Rules::default(),
        );
        assert_eq!(notes.len(), 1, "{notes:#?}");
        let r = Rules { sections: Docs { notes, ..Docs::default() }, ..Rules::default() };
        assert_eq!(r.sections.beam_hanger().and_then(|(p, _)| p.product.clone()), Some("SIMPSON HB9".into()));
        let mut batch = Batch::default();
        let mut beam = Piece::new("framing", "beam", "beam", "2", Source::computed());
        beam.blocks.push(Block::new(Vec2::new(100.0, 0.0), Vec2::new(100.0, 200.0), 3.5, 100.0, 111.875));
        batch.push(beam);
        for k in 0..6 {
            let y = 16.0 + 24.0 * f64::from(k);
            joist(&mut batch, Vec2::new(0.0, y), Vec2::new(98.25, y));
            joist(&mut batch, Vec2::new(101.75, y), Vec2::new(300.0, y));
        }
        // Bearing over the beam's top (its top under the beam's would be flush: this one is lower).
        let mut low = Piece::new("framing", "joist", "j", "2", Source::computed());
        low.blocks.push(Block::new(Vec2::new(0.0, 190.0), Vec2::new(98.25, 190.0), 2.5, 80.0, 91.875));
        batch.push(low);
        let floor = vec![vec![Vec2::new(-10.0, -10.0), Vec2::new(310.0, -10.0), Vec2::new(310.0, 210.0), Vec2::new(-10.0, 210.0)]];
        lay_in("2", Handle(9), &floor, &[], &[], &r, 0, 12.0, &mut batch);
        assert_eq!(count(&batch, "connectors", "hanger"), 12, "{:?}", batch.notes);
        assert!(batch.pieces.iter().filter(|p| p.kind == "hanger").all(|p| p.item == "SIMPSON HB9" && p.links.len() == 2));
    }
}
