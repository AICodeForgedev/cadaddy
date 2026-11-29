//! Walk mode: the 3D model is derived from the 2D drawing, never modelled by hand.
//!
//! [`Rules`] say where each floor plan sits (a region of the sheet, a base point, an elevation) and
//! what each layer becomes (walls extruded to a height, devices placed at their mounting height).
//! [`derive`] turns a drawing plus rules into a [`Scene`] of triangles, edges, wall segments for
//! collision and device records for picking. [`Walker`] is the first-person camera.
//!
//! World units are feet: x east, y north, z up.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]
#![forbid(unsafe_code)]

pub mod codebook;
pub mod concrete;
mod derive;
mod doors;
pub mod field;
pub mod fixtures;
pub mod fourd;
mod ground;
pub mod levels;
pub mod marks;
mod math;
mod measure;
pub mod mepties;
mod openings;
pub mod package;
mod pick;
pub mod pipeservice;
pub mod raster;
pub mod rfi;
mod rules;
mod sbox;
mod spec;
pub mod stairs;
pub mod tags;
mod takeoff;
mod tour;
pub mod validate;
pub mod validate_kinds;
pub mod video;
mod walker;
pub mod walledits;

pub use derive::{
    CloudSource, DeviceInfo, LevelInfo, Owner, Part, Room, Scene, Seg, Vertex, derive, derive_set, level_bases, rooms, set_cloud_source,
};
pub use doors::DoorLeaf;
pub use ground::Ground;
pub use levels::{Datum, DatumKind, LevelNote, ShaftMark, ShaftRun, SheetLink};
pub use math::{Mat4, V3};
pub use measure::{Dim, DimKind, measure};
pub use pick::{Hit, pick};
pub use rfi::{Rfi, RfiKind, RfiSide, RfiStatus, Severity};
pub use rules::{DeviceRules, LayerKind, LayerRule, Level, Mount, Openings, Rules};
// A room of the building spec (`derive::Room` is a room found in the plan).
pub use concrete::{
    Concrete, ConcreteElement, Depression, DesignMark, DesignPage, DesignRib, DesignTendon, Embed, FootingType, FoundationDesign, MAX_CONCRETE,
    PadDecision, Pour, Rebar, Signoff,
};
pub use spec::{
    AirDeviceType, ArcFlash, AreaMember, Assembly, AssemblyLayer, Band, BandKind, Bond, BuildingSpec, Buildings, Busbar, CeilingArea, CeilingGrid,
    CeilingItem, CeilingKind, CeilingType, Circulation, CirculationKind, Cricket, Described, DrawnTruss, DuctType, ElecDevice, Electrode,
    ElevatorData, Enclosure, Equipment, EquipmentElectrical, Exterior, ExtraCircuit, FaOutput, Facade, Family, FamilyKind, Feeder, FixtureType,
    FloorNote, FloorType, FloorTypeKind, GridColumn, GroundRequirement, Grounding, Hang, Head, HeadTo, HeadTrack, HeightRule, Hoistway, Issue,
    ItemKind, LayerRole, LayerSide, LayoutBubble, LevelParapet, LoadSummary, LoadSummaryLine, MAX_ASSEMBLY_LAYERS, Made, MarkStatus, Mep, MepEdit,
    MepEquipment, MepInvert, MepKind, MepRevision, MepRun, MepSystem, MepTerminal, MountNote, OpeningTag, PanelCircuit, PanelSchedule, PartPath,
    Pick, PointOfEntry, PoleLightType, Rcp, Role, Roof, RoofDrain, RoofFraming, RoofHatch, RoofSlope, Room as SpecRoom, RunCorrection, SPEC_VERSION,
    STAIR_OPEN_STRINGER, STAIR_SOLID, Schedule, ScheduleRow, Scupper, Service, Side, Site, SiteBuilding, Soffit, SoffitType, Stair, Surfaces,
    Termination, TrussDesign, TrussLayout, TrussLayoutPage, UferNote, ValueStatus, WallFrom, WallMark, WallType, WireLengthBand, WireLengthTable,
    feet, inches, level_at, merge, pipe_system_default_color, pitch_text,
};
pub use takeoff::{Takeoff, TakeoffRow, takeoff};
pub use tour::{Look, MAX_FRAMES, MAX_TOUR_STOPS, Pose, TOURS_VERSION, Tour, TourPath, Tours, Viewpoint};
pub use walker::Walker;
pub use walledits::WallEdit;
