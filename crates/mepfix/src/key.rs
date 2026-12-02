//! Property names (Q6211): the keys of a built element's properties, and of the device and
//! command records that carry them, written or read in more than one place.
//!
//! Code names a property through these constants, never a bare string, so a misspelt key is a
//! compile error instead of a property nobody finds. The text of each is what is stored in a
//! model and shown in JSON, so nothing stored or shown changes. `crates/mepfix/tests/keys.rs`
//! rejects a bare copy of any of them in the engine's and this crate's non-test sources
//! (`PROPKEYS_FIX=1` on that test rewrites them).

/// The level (storey) an element stands on.
pub const LEVEL: &str = "level";
/// What an element or device is ([`crate::kind::Kind`]'s text).
pub const KIND: &str = "kind";
/// Where its kind came from (the legend or schedule row that named it).
pub const KIND_SOURCE: &str = "kind_source";
/// The IFC class its kind is.
pub const IFC_CLASS: &str = "ifc_class";
/// The room it is in.
pub const ROOM: &str = "room";
/// Its branch circuit.
pub const CIRCUIT: &str = "circuit";
/// The panel feeding it.
pub const PANEL: &str = "panel";
/// The panel or equipment it is fed from.
pub const FED_FROM: &str = "fed_from";
/// Its type mark (a schedule's row).
pub const TYPE_MARK: &str = "type_mark";
/// Its device type.
pub const DEVICE_TYPE: &str = "device_type";
/// Its device kind as read.
pub const DEVICE_KIND: &str = "device_kind";
/// A switch's or sensor's leg.
pub const SWITCH_LEG: &str = "switch_leg";
/// The element hosting it.
pub const HOST: &str = "host";
/// The wall hosting it.
pub const HOST_WALL: &str = "host_wall";
/// Its box's mud ring depth.
pub const MUD_RING: &str = "mud_ring";
/// Its mounting height.
pub const MOUNT_HEIGHT: &str = "mount_height";
/// Its mounting height in inches.
pub const MOUNT_HEIGHT_IN: &str = "mount_height_in";
/// The note its mounting height was read from.
pub const MOUNT_HEIGHT_NOTE: &str = "mount_height_note";
/// What its mounting height is measured from.
pub const MOUNT_DATUM: &str = "mount_datum";
/// How it is mounted.
pub const MOUNTING: &str = "mounting";
/// What it connects.
pub const CONNECTS: &str = "connects";
/// Its conductors.
pub const CONDUCTORS: &str = "conductors";
/// The devices it is ganged with.
pub const GANG_WITH: &str = "gang_with";
/// Its MEP element id.
pub const MEPID: &str = "mepid";
/// Its device id.
pub const DEVID: &str = "devid";
/// The element it was split from.
pub const SPLIT_OF: &str = "split_of";
/// The device whose box it is.
pub const BOX_OF: &str = "box_of";
/// How sure a check is of it.
pub const CONFIDENCE: &str = "confidence";
/// Placed where its documents don't put it.
pub const MISPLACED: &str = "misplaced";
/// What it serves.
pub const SERVES: &str = "serves";
/// A GFCI device or protection.
pub const GFCI: &str = "gfci";
/// Its dimming.
pub const DIMMING: &str = "dimming";
/// The keynote tagging it.
pub const KEYNOTE: &str = "keynote";
/// The system it belongs to.
pub const SYSTEM: &str = "system";

/// Every key here, as (constant name, text): what the bare-literal check looks for.
pub const ALL: &[(&str, &str)] = &[
    ("LEVEL", LEVEL),
    ("KIND", KIND),
    ("KIND_SOURCE", KIND_SOURCE),
    ("IFC_CLASS", IFC_CLASS),
    ("ROOM", ROOM),
    ("CIRCUIT", CIRCUIT),
    ("PANEL", PANEL),
    ("FED_FROM", FED_FROM),
    ("TYPE_MARK", TYPE_MARK),
    ("DEVICE_TYPE", DEVICE_TYPE),
    ("DEVICE_KIND", DEVICE_KIND),
    ("SWITCH_LEG", SWITCH_LEG),
    ("HOST", HOST),
    ("HOST_WALL", HOST_WALL),
    ("MUD_RING", MUD_RING),
    ("MOUNT_HEIGHT", MOUNT_HEIGHT),
    ("MOUNT_HEIGHT_IN", MOUNT_HEIGHT_IN),
    ("MOUNT_HEIGHT_NOTE", MOUNT_HEIGHT_NOTE),
    ("MOUNT_DATUM", MOUNT_DATUM),
    ("MOUNTING", MOUNTING),
    ("CONNECTS", CONNECTS),
    ("CONDUCTORS", CONDUCTORS),
    ("GANG_WITH", GANG_WITH),
    ("MEPID", MEPID),
    ("DEVID", DEVID),
    ("SPLIT_OF", SPLIT_OF),
    ("BOX_OF", BOX_OF),
    ("CONFIDENCE", CONFIDENCE),
    ("MISPLACED", MISPLACED),
    ("SERVES", SERVES),
    ("GFCI", GFCI),
    ("DIMMING", DIMMING),
    ("KEYNOTE", KEYNOTE),
    ("SYSTEM", SYSTEM),
];
