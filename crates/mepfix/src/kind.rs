//! Element and device kinds as one fixed list (Q6211).
//!
//! A built element's `kind` property and a device read off a sheet are compared as [`Kind`]
//! values in the readers, the property fill, validation, takeoff and coverage: a misspelt kind
//! no longer compiles into a comparison that silently matches nothing. Each named variant has
//! exactly the text the code wrote before, so nothing stored or shown changes; text is read and
//! written only at the edges (files, JSON/MCP, the UI) with [`Kind::parse`] and [`Kind::as_str`].
//!
//! Kinds the code doesn't name stay open: a legend row's description (`legend:<desc>`, a kind
//! the documents define) is [`Kind::Legend`], anything else read from a file or a rule data file
//! is [`Kind::Other`], carried as its text and written back unchanged.
//!
//! Some kinds are spelt two ways in the code today (`plumbing_fixture` and `plumbing fixture`):
//! each spelling keeps its own variant (the `…Words` / `…Hyphen` ones) because a stored string
//! may not change here; [`Kind::SPELLING_VARIANTS`] lists the pairs.

use std::fmt;

macro_rules! kinds {
    ($($v:ident = $t:literal,)*) => {
        /// An element's or device's kind. Equality, ordering and hashing go by the text
        /// ([`Kind::as_str`]), so a kind read as text is equal to its named variant.
        #[derive(Clone, Debug)]
        pub enum Kind {
            $(#[doc = concat!("`", $t, "`")] $v,)*
            /// A kind a document defines: a legend row's description. Holds the whole text,
            /// `legend:<desc>` ([`Kind::legend`] makes one).
            Legend(Carried),
            /// A kind the code doesn't name (read from a file, a rule data file or a command's
            /// parameters), carried as its text. Empty: no kind given.
            Other(Carried),
        }

        impl Kind {
            /// Every named kind, in the list's order.
            pub const NAMED: &'static [Kind] = &[$(Kind::$v,)*];

            /// The named kind this text is, exactly as written (no case or spacing folding).
            pub fn named(text: &str) -> Option<Kind> {
                match text {
                    $($t => Some(Kind::$v),)*
                    _ => None,
                }
            }

            /// Its text: exactly what is stored and shown.
            pub fn as_str(&self) -> &str {
                match self {
                    $(Kind::$v => $t,)*
                    Kind::Legend(t) | Kind::Other(t) => &t.0,
                }
            }
        }
    };
}

kinds! {
    // general
    Device = "device",
    Equipment = "equipment",
    Fixture = "fixture",
    Atom = "atom",
    Unknown = "unknown",
    NotDevice = "not_device",
    Room = "room",
    Corridor = "corridor",
    Hoistway = "hoistway",
    Stair = "stair",
    Elevator = "elevator",
    Space = "space",
    Zone = "zone",
    // electrical
    Receptacle = "receptacle",
    GfciReceptacle = "gfci_receptacle",
    PtacReceptacle = "ptac_receptacle",
    Switch = "switch",
    ThreeWaySwitch = "3way_switch",
    Dimmer = "dimmer",
    OccupancySensor = "occupancy_sensor",
    OccupancySensorWords = "occupancy sensor",
    VacancySensor = "vacancy_sensor",
    JunctionBox = "junction_box",
    PullBox = "pull_box",
    FloorBox = "floor_box",
    Box = "box",
    Disconnect = "disconnect",
    EquipmentConnection = "equipment_connection",
    EquipmentConnectionWords = "equipment connection",
    EquipmentPowerBox = "equipment_power_box",
    DamperPower = "damper_power",
    DamperPowerBox = "damper_power_box",
    ElecDevice = "elec_device",
    Thermostat = "thermostat",
    Outlet = "outlet",
    EvCharger = "ev_charger",
    AdaPullCord = "ada_pull_cord",
    PoolAlarm = "pool_alarm",
    // lighting
    Luminaire = "luminaire",
    LightFixture = "light_fixture",
    LightingFixture = "lighting_fixture",
    WallLuminaire = "wall_luminaire",
    WallLuminaireWords = "wall luminaire",
    EmergencyLight = "emergency_light",
    ExitSign = "exit_sign",
    LightPole = "light_pole",
    Pole = "pole",
    PoleBase = "pole_base",
    HandholeBase = "handhole_base",
    Sign = "sign",
    MonumentSign = "monument_sign",
    Light = "light",
    // power
    Panel = "panel",
    Panelboard = "panelboard",
    PanelBoard = "panel_board",
    LoadCenter = "load_center",
    DistributionPanel = "distribution_panel",
    Mdp = "mdp",
    Switchboard = "switchboard",
    Switchgear = "switchgear",
    Mcc = "mcc",
    Meter = "meter",
    MeterCenter = "meter_center",
    Transformer = "transformer",
    TransformerPad = "transformer_pad",
    TransferSwitch = "transfer_switch",
    Ats = "ats",
    Generator = "generator",
    Breaker = "breaker",
    Service = "service",
    Feeder = "feeder",
    Branch = "branch",
    Homerun = "homerun",
    Circuit = "circuit",
    Wire = "wire",
    Cable = "cable",
    Conduit = "conduit",
    ElecConduit = "elec_conduit",
    ConduitFitting = "conduit_fitting",
    Wireway = "wireway",
    Tray = "tray",
    CableTray = "cable_tray",
    StubUp = "stub_up",
    Grounding = "grounding",
    GroundRod = "ground_rod",
    GroundRing = "ground_ring",
    Electrode = "electrode",
    Ufer = "ufer",
    Bond = "bond",
    GasBond = "gas_bond",
    MainBondingJumper = "main_bonding_jumper",
    SystemBondingJumper = "system_bonding_jumper",
    ConcreteEncased = "concrete_encased",
    // parts
    Coupling = "coupling",
    Connector = "connector",
    Bushing = "bushing",
    Locknut = "locknut",
    Elbow = "elbow",
    Bend = "bend",
    Strap = "strap",
    Strut = "strut",
    StrutNut = "strut_nut",
    StrutStrap = "strut_strap",
    Hanger = "hanger",
    PipeHanger = "pipe_hanger",
    RiserClamp = "riser_clamp",
    JHook = "j_hook",
    RacewaySupport = "raceway_support",
    SupportAnchor = "support_anchor",
    Anchor = "anchor",
    AnchorBolt = "anchor_bolt",
    Rod = "rod",
    Sleeve = "sleeve",
    Firestop = "firestop",
    NailPlate = "nail_plate",
    Backboard = "backboard",
    Ring = "ring",
    Fitting = "fitting",
    Saddle = "saddle",
    RiserUp = "riser_up",
    PanelMount = "panel_mount",
    // lowvoltage
    DataOutlet = "data_outlet",
    LowVoltageOutlet = "low_voltage_outlet",
    LowVoltageOutletWords = "low voltage outlet",
    Telephone = "telephone",
    Phone = "phone",
    TvOutlet = "tv_outlet",
    CableTv = "cable_tv",
    Catv = "catv",
    WifiAp = "wifi_ap",
    Camera = "camera",
    SiteCamera = "site_camera",
    CardReader = "card_reader",
    Rex = "rex",
    MagLock = "mag_lock",
    DoorContact = "door_contact",
    DoorAlarm = "door_alarm",
    Speaker = "speaker",
    NurseCallStation = "nurse_call_station",
    NurseCallDisplay = "nurse_call_display",
    PatchPanel = "patch_panel",
    Rack = "rack",
    Mdf = "mdf",
    Idf = "idf",
    // firealarm
    FireAlarmDeviceWords = "fire alarm device",
    FireAlarmDevice = "fire_alarm_device",
    FireAlarmNotification = "fire_alarm_notification",
    FireAlarmAnnunciator = "fire_alarm_annunciator",
    Annunciator = "annunciator",
    Facp = "facp",
    NacPanel = "nac_panel",
    SmokeDetector = "smoke_detector",
    HeatDetector = "heat_detector",
    CoDetector = "co_detector",
    DuctDetector = "duct_detector",
    DuctSmokeDetector = "duct_smoke_detector",
    HornStrobe = "horn_strobe",
    Strobe = "strobe",
    SpeakerStrobe = "speaker_strobe",
    PullStation = "pull_station",
    MonitorModule = "monitor_module",
    RelayModule = "relay_module",
    FaControlModule = "fa_control_module",
    FaMonitorModule = "fa_monitor_module",
    FaRemoteTestStation = "fa_remote_test_station",
    FaTamperSwitch = "fa_tamper_switch",
    FaFlowSwitch = "fa_flow_switch",
    FlowSwitch = "flow_switch",
    TamperSwitch = "tamper_switch",
    DoorHolderWords = "door holder",
    DoorHolder = "door_holder",
    MagDoorHolder = "mag_door_holder",
    ElevatorRecall = "elevator_recall",
    SprinklerHead = "sprinkler_head",
    SprinklerUpright = "sprinkler_upright",
    SprinklerSidewall = "sprinkler_sidewall",
    // mechanical
    Duct = "duct",
    DuctInsulation = "duct_insulation",
    DuctRiser = "duct_riser",
    DuctHeater = "duct_heater",
    Diffuser = "diffuser",
    SupplyDiffuser = "supply_diffuser",
    ReturnGrille = "return_grille",
    ExhaustGrille = "exhaust_grille",
    GrilleRegister = "grille_register",
    Louver = "louver",
    ReliefHood = "relief_hood",
    KitchenHood = "kitchen_hood",
    ExhaustFan = "exhaust_fan",
    Fan = "fan",
    Ahu = "ahu",
    Rtu = "rtu",
    RooftopUnit = "rooftop_unit",
    AirConditioningUnit = "air_conditioning_unit",
    AirCurtain = "air_curtain",
    CondensingUnit = "condensing_unit",
    HeatPump = "heat_pump",
    SplitSystem = "split_system",
    FanCoilUnit = "fan_coil_unit",
    Vav = "vav",
    Ptac = "ptac",
    PtacSleeve = "ptac_sleeve",
    UnitHeater = "unit_heater",
    ElectricHeater = "electric_heater",
    MakeUpAirUnit = "make_up_air_unit",
    OutdoorAirUnit = "outdoor_air_unit",
    EnergyRecoveryUnit = "energy_recovery_unit",
    FireDamper = "fire_damper",
    SmokeDamper = "smoke_damper",
    FireSmokeDamper = "fire_smoke_damper",
    CeilingRadiationDamper = "ceiling_radiation_damper",
    RatedDamper = "rated_damper",
    BackdraftDamper = "backdraft_damper",
    MotorizedDamper = "motorized_damper",
    VolumeDamper = "volume_damper",
    RoofCurb = "roof_curb",
    EquipmentStand = "equipment_stand",
    Pad = "pad",
    AccessPanel = "access_panel",
    Terminal = "terminal",
    // plumbing
    Pipe = "pipe",
    PipeInsulation = "pipe_insulation",
    WaterPipe = "water_pipe",
    PlumbingFixture = "plumbing_fixture",
    PlumbingFixtureWords = "plumbing fixture",
    PlumbingStack = "plumbing_stack",
    PlumbingStackWords = "plumbing stack",
    WaterCloset = "water_closet",
    WaterClosetWords = "water closet",
    Urinal = "urinal",
    Lavatory = "lavatory",
    Sink = "sink",
    MopSink = "mop_sink",
    Shower = "shower",
    Bathtub = "bathtub",
    Dishwasher = "dishwasher",
    WaterHeater = "water_heater",
    Pump = "pump",
    SumpPump = "sump_pump",
    RecirculationPump = "recirculation_pump",
    BackflowPreventer = "backflow_preventer",
    Cleanout = "cleanout",
    FloorDrain = "floor_drain",
    RoofDrain = "roof_drain",
    RoofDrainHyphen = "roof-drain",
    DeckDrain = "deck_drain",
    Vent = "vent",
    Vtr = "vtr",
    WallHydrant = "wall_hydrant",
    GasMeter = "gas_meter",
    ValveBox = "valve_box",
    IrrigationHead = "irrigation_head",
    // site
    CatchBasin = "catch_basin",
    Manhole = "manhole",
    DrainStructure = "drain_structure",
    FireHydrant = "fire_hydrant",
    UndergroundSewer = "underground_sewer",
    UndergroundStorm = "underground_storm",
    UndergroundWater = "underground_water",
    Paving = "paving",
    PavingAsphalt = "paving_asphalt",
    PavingConcrete = "paving_concrete",
    Sidewalk = "sidewalk",
    Driveway = "driveway",
    Striping = "striping",
    ParkingSpace = "parking_space",
    Bollard = "bollard",
    BikeRack = "bike_rack",
    Bench = "bench",
    TrashCan = "trash_can",
    DumpsterEnclosure = "dumpster_enclosure",
    Fence = "fence",
    RetainingWall = "retaining_wall",
    BuildingPad = "building_pad",
    Planter = "planter",
    Tree = "tree",
    Shrub = "shrub",
    // structure
    Wall = "wall",
    Door = "door",
    Window = "window",
    Slab = "slab",
    Footing = "footing",
    GradeBeam = "grade_beam",
    Pier = "pier",
    Column = "column",
    Beam = "beam",
    Girder = "girder",
    Joist = "joist",
    Truss = "truss",
    Header = "header",
    Ledger = "ledger",
    Stud = "stud",
    Plate = "plate",
    Blocking = "blocking",
    Backing = "backing",
    Brace = "brace",
    Bracket = "bracket",
    Clip = "clip",
    Tendon = "tendon",
    Rebar = "rebar",
    Embed = "embed",
    EmbedPlate = "embed_plate",
    BuildingSteel = "building_steel",
    StructuralGrid = "structural_grid",
    Roof = "roof",
    RoofHatch = "roof_hatch",
    RoofSupport = "roof_support",
    Cricket = "cricket",
    Curb = "curb",
    Parapet = "parapet",
    Scupper = "scupper",
    Gutter = "gutter",
    Downspout = "downspout",
    ConductorHead = "conductor_head",
    Ceiling = "ceiling",
    GridMain = "grid_main",
    GridTee = "grid_tee",
    Soffit = "soffit",
    Floor = "floor",
    Sheathing = "sheathing",
    WeatherBarrier = "weather_barrier",
    VaporBarrier = "vapor_barrier",
    Batt = "batt",
    Eifs = "eifs",
    Siding = "siding",
    Brick = "brick",
    Masonry = "masonry",
    Cmu = "cmu",
    Shingle = "shingle",
    Epdm = "epdm",
    Tpo = "tpo",
    Underlayment = "underlayment",
    Furring = "furring",
    CasingBead = "casing_bead",
    CornerBead = "corner_bead",
    Threshold = "threshold",
    Ladder = "ladder",
    Platform = "platform",
    Track = "track",
    Rim = "rim",
    Tie = "tie",
    Frame = "frame",
    // interior
    Casework = "casework",
    BaseCabinet = "base_cabinet",
    UpperCabinet = "upper_cabinet",
    Counter = "counter",
    Backsplash = "backsplash",
    Vanity = "vanity",
    Wardrobe = "wardrobe",
    Furniture = "furniture",
    Chair = "chair",
    Appliance = "appliance",
    Flooring = "flooring",
    Carpet = "carpet",
    Tile = "tile",
    ShowerRodWords = "shower rod",
    // door hardware
    Hinge = "hinge",
    ContinuousHinge = "continuous_hinge",
    Pivot = "pivot",
    Closer = "closer",
    Lockset = "lockset",
    Deadbolt = "deadbolt",
    ExitDevice = "exit_device",
    ExitTrim = "exit_trim",
    ElectricStrike = "electric_strike",
    Strike = "strike",
    FlushBolt = "flush_bolt",
    Astragal = "astragal",
    DoorBottom = "door_bottom",
    Gasketing = "gasketing",
    KickPlate = "kick_plate",
    PushPull = "push_pull",
    Stop = "stop",
    Holder = "holder",
    Silencer = "silencer",
    HardwareItem = "hardware_item",
    Storefront = "storefront",
    // more devices
    QuadReceptacle = "quad_receptacle",
    DuplexReceptacleWords = "duplex receptacle",
    CeilingReceptacle = "ceiling_receptacle",
    BdaAntennaBox = "bda_antenna_box",
    BdaRiserBox = "bda_riser_box",
    Antenna = "antenna",
    Intercom = "intercom",
    Tv = "tv",
    Horn = "horn",
    Smoke = "smoke",
    CardReaderWords = "card reader",
    DataOutletWords = "data outlet",
    EmergencyLightWords = "emergency light",
    HeatDetectorWords = "heat detector",
    SmokeDetectorWords = "smoke detector",
    PullStationWords = "pull station",
    JunctionBoxWords = "junction box",
    LoadCenterWords = "load center",
    Loadcenter = "loadcenter",
    FireAlarmPanelWords = "fire alarm panel",
    ControlPanelWords = "control panel",
    PowerSupplyWords = "power supply",
    Motor = "motor",
    MotorControlWords = "motor control",
    ElevatorDisconnect = "elevator_disconnect",
    ElevatorMachine = "elevator_machine",
    Downlight = "downlight",
    Pendant = "pendant",
    Sconce = "sconce",
    CaseworkLuminaireWords = "casework luminaire",
    Conductor = "conductor",
    Damper = "damper",
    FireSmoke = "fire_smoke",
    Sprinkler = "sprinkler",
    Insulation = "insulation",
    Accessory = "accessory",
    Fastener = "fastener",
    // plumbing and fixtures
    Toilet = "toilet",
    Wc = "wc",
    Tub = "tub",
    Eyewash = "eyewash",
    ServiceSinkWords = "service sink",
    GrabBarWords = "grab bar",
    Mirror = "mirror",
    Range = "range",
    // building pieces
    Cabinet = "cabinet",
    Millwork = "millwork",
    Table = "table",
    Railing = "railing",
    Guard = "guard",
    Post = "post",
    Holdown = "holdown",
    Sill = "sill",
    WallAngle = "wall_angle",
    WallRail = "wall_rail",
    CornerGuard = "corner_guard",
    Reinforcement = "reinforcement",
    // trade pieces
    Pour = "pour",
    Planks = "planks",
    Screws = "screws",
    Tape = "tape",
    Paint = "paint",
}

/// The text of a kind the code doesn't name. Only this module makes one ([`Kind::parse`]), so a
/// [`Kind::Other`] never holds a named kind's text and a match on the named variants is sound.
#[derive(Clone, Debug)]
pub struct Carried(String);

impl Carried {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The prefix of a kind a legend row defines.
pub const LEGEND_PREFIX: &str = "legend:";

impl Kind {
    /// Named kinds the code spells two ways, each pair as (`_` spelling, other spelling). A finding
    /// for the coordinator (Q6211): which spelling a stored model holds decides which comparisons
    /// match it, so these are kept apart here, not merged.
    pub const SPELLING_VARIANTS: &'static [(Kind, Kind)] = &[
        (Kind::OccupancySensor, Kind::OccupancySensorWords),
        (Kind::EquipmentConnection, Kind::EquipmentConnectionWords),
        (Kind::WallLuminaire, Kind::WallLuminaireWords),
        (Kind::LowVoltageOutlet, Kind::LowVoltageOutletWords),
        (Kind::FireAlarmDevice, Kind::FireAlarmDeviceWords),
        (Kind::DoorHolder, Kind::DoorHolderWords),
        (Kind::PlumbingFixture, Kind::PlumbingFixtureWords),
        (Kind::PlumbingStack, Kind::PlumbingStackWords),
        (Kind::WaterCloset, Kind::WaterClosetWords),
        (Kind::RoofDrain, Kind::RoofDrainHyphen),
        (Kind::CardReader, Kind::CardReaderWords),
        (Kind::DataOutlet, Kind::DataOutletWords),
        (Kind::EmergencyLight, Kind::EmergencyLightWords),
        (Kind::HeatDetector, Kind::HeatDetectorWords),
        (Kind::SmokeDetector, Kind::SmokeDetectorWords),
        (Kind::PullStation, Kind::PullStationWords),
        (Kind::JunctionBox, Kind::JunctionBoxWords),
        (Kind::LoadCenter, Kind::LoadCenterWords),
        (Kind::LoadCenter, Kind::Loadcenter),
    ];

    /// The kind this text is: a named kind when it is one exactly, a legend kind when it starts
    /// with `legend:`, else the text carried as it is.
    pub fn parse(text: &str) -> Kind {
        Kind::named(text).unwrap_or_else(|| Kind::carried(text.to_string()))
    }

    /// [`Kind::parse`] for an owned text (no copy when it is carried).
    pub fn from_text(text: String) -> Kind {
        Kind::named(&text).unwrap_or_else(|| Kind::carried(text))
    }

    fn carried(text: String) -> Kind {
        if text.starts_with(LEGEND_PREFIX) { Kind::Legend(Carried(text)) } else { Kind::Other(Carried(text)) }
    }

    /// The kind a legend row's description defines (`legend:<desc>`).
    pub fn legend(desc: &str) -> Kind {
        Kind::Legend(Carried(format!("{LEGEND_PREFIX}{desc}")))
    }

    /// A legend kind's description (the text after `legend:`).
    pub fn legend_desc(&self) -> Option<&str> {
        match self {
            Kind::Legend(t) => t.0.strip_prefix(LEGEND_PREFIX),
            _ => None,
        }
    }

    /// No kind given (the empty text).
    pub fn is_empty(&self) -> bool {
        self.as_str().is_empty()
    }

    /// One of the kinds the code names.
    pub fn is_named(&self) -> bool {
        !matches!(self, Kind::Legend(_) | Kind::Other(_))
    }

    /// Whether this kind is any of these.
    pub fn is_any(&self, kinds: &[Kind]) -> bool {
        kinds.iter().any(|k| k == self)
    }

    /// Whether a kind held as text (a record's field, a property's value) is exactly this kind:
    /// `Kind::Luminaire.is(&tag.kind)`.
    pub fn is(&self, text: &str) -> bool {
        self.as_str() == text
    }

    /// Whether a kind held as text is exactly one of these kinds.
    pub fn text_is_any(text: &str, kinds: &[Kind]) -> bool {
        kinds.iter().any(|k| k.is(text))
    }
}

impl Default for Kind {
    /// No kind given.
    fn default() -> Self {
        Kind::Other(Carried(String::new()))
    }
}

impl PartialEq for Kind {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for Kind {}

impl std::hash::Hash for Kind {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

impl PartialOrd for Kind {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Kind {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl AsRef<str> for Kind {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl From<&str> for Kind {
    fn from(text: &str) -> Self {
        Kind::parse(text)
    }
}

impl From<String> for Kind {
    fn from(text: String) -> Self {
        Kind::from_text(text)
    }
}

impl From<&String> for Kind {
    fn from(text: &String) -> Self {
        Kind::parse(text)
    }
}

impl From<Kind> for String {
    fn from(k: Kind) -> Self {
        match k {
            Kind::Legend(t) | Kind::Other(t) => t.0,
            named => named.as_str().to_string(),
        }
    }
}

impl std::str::FromStr for Kind {
    type Err = std::convert::Infallible;
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Ok(Kind::parse(text))
    }
}

impl serde::Serialize for Kind {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> serde::Deserialize<'de> for Kind {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d).map(Kind::from_text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_named_kind_keeps_its_text() {
        let mut seen = std::collections::HashSet::new();
        for k in Kind::NAMED {
            assert!(k.is_named(), "{k:?}");
            assert!(seen.insert(k.as_str()), "{} named twice", k.as_str());
            assert_eq!(&Kind::parse(k.as_str()), k);
            assert!(Kind::parse(k.as_str()).is_named(), "{k:?}");
            assert_eq!(String::from(k.clone()), k.as_str());
            let j = serde_json::to_string(k).unwrap_or_default();
            assert_eq!(j, format!("\"{}\"", k.as_str()));
            assert_eq!(serde_json::from_str::<Kind>(&j).ok().as_ref(), Some(k));
        }
        assert!(Kind::NAMED.len() > 300);
    }

    #[test]
    fn unknown_and_legend_kinds_are_carried_unchanged() {
        for t in ["Night Glow Marker", "receptacle ", "RECEPTACLE", "zzz_unknown", "", "legend:recessed downlight", "legend:"] {
            let k = Kind::parse(t);
            assert!(!k.is_named(), "{t:?}");
            assert_eq!(k.as_str(), t);
            assert_eq!(Kind::from_text(t.to_string()), k);
            let j = serde_json::to_string(&k).unwrap_or_default();
            assert_eq!(serde_json::from_str::<Kind>(&j).ok().map(String::from).as_deref(), Some(t));
        }
        assert_eq!(Kind::parse("legend:recessed downlight").legend_desc(), Some("recessed downlight"));
        assert_eq!(Kind::legend("x"), Kind::parse("legend:x"));
        assert!(matches!(Kind::parse("legend:x"), Kind::Legend(_)));
        assert!(Kind::default().is_empty());
        // Equality goes by the text, even for a carried copy of a named kind's text (which only
        // this module could make).
        assert_eq!(Kind::Other(Carried("receptacle".into())), Kind::Receptacle);
    }

    #[test]
    fn spelling_variants_are_distinct_kinds() {
        for (a, b) in Kind::SPELLING_VARIANTS {
            assert_ne!(a, b);
            assert!(a.is_named() && b.is_named());
        }
    }
}
