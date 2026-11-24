//! Lighting for rendered views: LIGHT objects (point, spot, distant and rectangular area lights,
//! an entity like any other: its colour is the object's colour) and the drawing's sun (SUNPROPERTIES: date, time and
//! place, so the sun stands where it would) with the exposure rendered views use
//! (RENDEREXPOSURE) and how the Realistic style finishes its image ([`Look`]).

use serde::{Deserialize, Serialize};

use crate::geom::Vec3;

/// What kind of light.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LightKind {
    /// Parallel rays along target − position (like the sun, anywhere).
    Distant,
    /// From a point, in every direction.
    #[default]
    Point,
    /// From a point towards its target, within a cone.
    Spot,
    /// A rectangle (`width` × `length`, centred on the position) that glows on the side facing
    /// its target, like a troffer or a light panel.
    Area,
}

impl LightKind {
    /// The DXF code (group 70: 1 distant, 2 point, 3 spot). DXF has no area light: one is
    /// written as a spot aimed along its face (what other programs show) and CADaddy's xdata
    /// says it is an area light and its size.
    pub fn dxf(self) -> i64 {
        match self {
            LightKind::Distant => 1,
            LightKind::Point => 2,
            LightKind::Spot | LightKind::Area => 3,
        }
    }

    /// The kind of DXF code `v`; `None` for a code DXF doesn't define.
    pub fn from_dxf(v: i64) -> Option<LightKind> {
        match v {
            1 => Some(LightKind::Distant),
            2 => Some(LightKind::Point),
            3 => Some(LightKind::Spot),
            _ => None,
        }
    }

    pub fn parse(s: &str) -> Option<LightKind> {
        match s.trim().to_ascii_lowercase().as_str() {
            "distant" | "d" => Some(LightKind::Distant),
            "point" | "p" => Some(LightKind::Point),
            "spot" | "s" => Some(LightKind::Spot),
            "area" | "a" | "rectangle" => Some(LightKind::Area),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            LightKind::Distant => "distant",
            LightKind::Point => "point",
            LightKind::Spot => "spot",
            LightKind::Area => "area",
        }
    }
}

/// How a light fades with distance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Attenuation {
    None,
    InverseLinear,
    /// Physically: 1 / d².
    #[default]
    InverseSquare,
}

impl Attenuation {
    pub fn dxf(self) -> i64 {
        match self {
            Attenuation::None => 0,
            Attenuation::InverseLinear => 1,
            Attenuation::InverseSquare => 2,
        }
    }

    pub fn from_dxf(v: i64) -> Attenuation {
        match v {
            0 => Attenuation::None,
            1 => Attenuation::InverseLinear,
            _ => Attenuation::InverseSquare,
        }
    }
}

/// A LIGHT object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Light {
    pub name: String,
    pub kind: LightKind,
    pub on: bool,
    pub position: Vec3,
    /// Where a spot or distant light points.
    pub target: Vec3,
    /// Intensity: candela for point and spot lights (at 1 m); for an area light its luminance,
    /// candela per square metre of the glowing face (so a bigger panel at the same intensity gives
    /// more light); a factor of the sun for distant lights.
    pub intensity: f64,
    pub attenuation: Attenuation,
    /// Spot cone: full brightness within the hotspot, none beyond the falloff (degrees).
    pub hotspot: f64,
    pub falloff: f64,
    pub shadows: bool,
    /// An area light's size (drawing units): `width` along its face's first axis
    /// ([`Light::area_axes`]), `length` along the second.
    pub width: f64,
    pub length: f64,
    /// An area light's turn about its face normal (radians, counterclockwise seen from the side
    /// it lights): 0 puts the width along [`Light::area_axes`]' default.
    pub twist: f64,
}

impl Default for Light {
    fn default() -> Self {
        Light {
            name: String::new(),
            kind: LightKind::Point,
            on: true,
            position: Vec3::ZERO,
            target: Vec3::new(0.0, 0.0, -1.0),
            intensity: 1500.0,
            attenuation: Attenuation::InverseSquare,
            hotspot: 45.0,
            falloff: 50.0,
            shadows: true,
            width: 1.0,
            length: 1.0,
            twist: 0.0,
        }
    }
}

impl Light {
    /// Largest area light side (drawing units).
    pub const MAX_SIZE: f64 = 1e6;

    /// The light with values in range (hostile input made safe).
    pub fn sane(mut self) -> Light {
        let side = |v: f64| if v.is_finite() && v > 0.0 { v.min(Light::MAX_SIZE) } else { 1.0 };
        self.width = side(self.width);
        self.length = side(self.length);
        self.twist = if self.twist.is_finite() { self.twist.rem_euclid(std::f64::consts::TAU) } else { 0.0 };
        let ang = |v: f64, d: f64| if v.is_finite() { v.clamp(0.0, 160.0) } else { d };
        self.name = self.name.trim().chars().take(255).collect();
        self.intensity = if self.intensity.is_finite() { self.intensity.clamp(0.0, 1e9) } else { 1500.0 };
        self.hotspot = ang(self.hotspot, 45.0);
        self.falloff = ang(self.falloff, 50.0).max(self.hotspot);
        if !self.position.is_finite() {
            self.position = Vec3::ZERO;
        }
        if !self.target.is_finite() || (self.target - self.position).len() < 1e-12 {
            self.target = self.position + Vec3::new(0.0, 0.0, -1.0);
        }
        self
    }

    /// The unit direction the light points (spot and distant).
    pub fn direction(&self) -> Vec3 {
        let d = self.target - self.position;
        let l = d.len();
        if l > 1e-12 && l.is_finite() { d * (1.0 / l) } else { Vec3::new(0.0, 0.0, -1.0) }
    }

    /// An area light's face axes (unit, across its `direction`): `width` runs along the first,
    /// `length` along the second. Untwisted, facing up or down, the width runs along X; facing
    /// sideways, it runs level and the length upright. The twist turns both about the face
    /// normal.
    pub fn area_axes(&self) -> (Vec3, Vec3) {
        let n = self.direction();
        let first = if n.z.abs() > 0.9 { Vec3::new(1.0, 0.0, 0.0) - n * n.x } else { Vec3::Z.cross(n) };
        let u0 = first.normalized();
        let w0 = n.cross(u0).normalized();
        let t = if self.twist.is_finite() { self.twist } else { 0.0 };
        let u = u0 * t.cos() + w0 * t.sin();
        (u, n.cross(u).normalized())
    }

    /// Twist an area light so its width runs along `u` (projected onto its face; a `u` across the
    /// face leaves it as it is). Moves and turns keep a panel's width where they put it.
    pub fn set_width_axis(&mut self, u: Vec3) {
        let n = self.direction();
        let along = u - n * u.dot(n);
        if !(along.is_finite() && along.len() > 1e-9) {
            return;
        }
        let saved = self.twist;
        self.twist = 0.0;
        let (u0, w0) = self.area_axes();
        let t = along.dot(w0).atan2(along.dot(u0));
        self.twist = if t.is_finite() { t.rem_euclid(std::f64::consts::TAU) } else { saved };
    }

    /// An area light's corners, counterclockwise seen from the side it lights.
    pub fn area_corners(&self) -> [Vec3; 4] {
        let (u, w) = self.area_axes();
        let (a, b) = (u * (self.width / 2.0), w * (self.length / 2.0));
        let c = self.position;
        [c - a - b, c + a - b, c + a + b, c - a + b]
    }
}

/// The drawing's sun and the exposure of rendered views.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Sun {
    pub on: bool,
    /// Date as year, month (1–12), day.
    pub year: i32,
    pub month: u32,
    pub day: u32,
    /// Local clock time, minutes after midnight.
    pub minutes: u32,
    /// Degrees north (+) / south (−), east (+) / west (−); hours from UTC.
    pub latitude: f64,
    pub longitude: f64,
    pub timezone: f64,
    /// Angle (degrees, counterclockwise from +Y) of true north in the drawing.
    pub north: f64,
    /// Brightness factor of the sun and sky.
    pub intensity: f64,
    /// Exposure of rendered views (RENDEREXPOSURE), in stops: + brighter, − darker.
    pub exposure: f64,
    /// How the Realistic visual style finishes its image (VISUALSTYLES): ambient occlusion, soft
    /// shadows and the tone curve.
    pub look: Look,
}

/// The curve that turns the light a view gathers into the colours shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToneMap {
    /// A filmic curve (the ACES fitted curve): soft highlights, rich contrast.
    #[default]
    Filmic,
    /// Reinhard's curve: gentle, a little flat.
    Reinhard,
    /// A neutral curve that keeps base colours as they are up to the highlights.
    Neutral,
    /// None: light clipped at white.
    Linear,
}

impl ToneMap {
    pub const ALL: [ToneMap; 4] = [ToneMap::Filmic, ToneMap::Reinhard, ToneMap::Neutral, ToneMap::Linear];

    pub fn as_str(self) -> &'static str {
        match self {
            ToneMap::Filmic => "filmic",
            ToneMap::Reinhard => "reinhard",
            ToneMap::Neutral => "neutral",
            ToneMap::Linear => "linear",
        }
    }

    pub fn parse(s: &str) -> Option<ToneMap> {
        match s.trim().to_ascii_lowercase().as_str() {
            "filmic" | "aces" | "f" => Some(ToneMap::Filmic),
            "reinhard" | "r" => Some(ToneMap::Reinhard),
            "neutral" | "n" => Some(ToneMap::Neutral),
            "linear" | "none" | "clip" | "l" => Some(ToneMap::Linear),
            _ => None,
        }
    }
}

/// How the Realistic visual style finishes its image.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Look {
    /// Screen-space ambient occlusion: how much the sky's light fades in corners and creases
    /// (0 off … 2 strong).
    pub ambient_occlusion: f64,
    /// How far (drawing units) a surface looks for what shades it; 0: by the model's size.
    pub ao_radius: f64,
    /// The sun's apparent size in degrees, which widens shadow edges with the distance from the
    /// object casting them (0: sharp shadows).
    pub soft_shadows: f64,
    pub tone_map: ToneMap,
}

impl Default for Look {
    fn default() -> Self {
        Look { ambient_occlusion: 1.0, ao_radius: 0.0, soft_shadows: 1.0, tone_map: ToneMap::Filmic }
    }
}

impl Look {
    /// Most ambient occlusion strength, sun size (degrees).
    pub const MAX_AO: f64 = 2.0;
    pub const MAX_SOFT: f64 = 10.0;

    pub fn sane(mut self) -> Look {
        let fin = |v: f64, d: f64| if v.is_finite() { v } else { d };
        self.ambient_occlusion = fin(self.ambient_occlusion, 1.0).clamp(0.0, Look::MAX_AO);
        self.ao_radius = fin(self.ao_radius, 0.0).clamp(0.0, 1e12);
        self.soft_shadows = fin(self.soft_shadows, 1.0).clamp(0.0, Look::MAX_SOFT);
        self
    }
}

impl Default for Sun {
    fn default() -> Self {
        // An afternoon around the equinox at a mid latitude: a useful sun angle.
        Sun {
            on: true,
            year: 2026,
            month: 9,
            day: 21,
            minutes: 15 * 60,
            latitude: 40.0,
            longitude: -95.0,
            timezone: -6.0,
            north: 0.0,
            intensity: 1.0,
            exposure: 0.0,
            look: Look::default(),
        }
    }
}

impl Sun {
    pub fn sane(mut self) -> Sun {
        let fin = |v: f64, d: f64| if v.is_finite() { v } else { d };
        self.year = self.year.clamp(1, 9999);
        self.month = self.month.clamp(1, 12);
        self.day = self.day.clamp(1, 31);
        self.minutes = self.minutes.min(24 * 60 - 1);
        self.latitude = fin(self.latitude, 40.0).clamp(-90.0, 90.0);
        self.longitude = fin(self.longitude, 0.0).clamp(-180.0, 180.0);
        self.timezone = fin(self.timezone, 0.0).clamp(-14.0, 14.0);
        self.north = fin(self.north, 0.0).rem_euclid(360.0);
        self.intensity = fin(self.intensity, 1.0).clamp(0.0, 100.0);
        self.exposure = fin(self.exposure, 0.0).clamp(-20.0, 20.0);
        self.look = self.look.sane();
        self
    }

    /// The sun's elevation above the horizon and azimuth (clockwise from north), degrees, by the
    /// NOAA solar position equations (fractional-year form).
    pub fn elevation_azimuth(&self) -> (f64, f64) {
        let s = self.clone().sane();
        let leap = (s.year % 4 == 0 && s.year % 100 != 0) || s.year % 400 == 0;
        let days_before = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
        let doy = days_before.get((s.month - 1) as usize).copied().unwrap_or(0) + s.day + u32::from(leap && s.month > 2);
        let hours = f64::from(s.minutes) / 60.0;
        let year_days = if leap { 366.0 } else { 365.0 };
        let g = 2.0 * std::f64::consts::PI / year_days * (f64::from(doy) - 1.0 + (hours - 12.0) / 24.0);
        let eqtime = 229.18 * (0.000075 + 0.001868 * g.cos() - 0.032077 * g.sin() - 0.014615 * (2.0 * g).cos() - 0.040849 * (2.0 * g).sin());
        let decl = 0.006918 - 0.399912 * g.cos() + 0.070257 * g.sin() - 0.006758 * (2.0 * g).cos() + 0.000907 * (2.0 * g).sin()
            - 0.002697 * (3.0 * g).cos()
            + 0.00148 * (3.0 * g).sin();
        let time_offset = eqtime + 4.0 * s.longitude - 60.0 * s.timezone;
        let tst = f64::from(s.minutes) + time_offset;
        let ha = (tst / 4.0 - 180.0).to_radians();
        let lat = s.latitude.to_radians();
        let cos_zen = (lat.sin() * decl.sin() + lat.cos() * decl.cos() * ha.cos()).clamp(-1.0, 1.0);
        let zen = cos_zen.acos();
        let elevation = 90.0 - zen.to_degrees();
        let sin_zen = zen.sin().max(1e-12);
        let cos_az = ((lat.sin() * cos_zen - decl.sin()) / (lat.cos() * sin_zen).max(1e-12)).clamp(-1.0, 1.0);
        let mut az = 180.0 - cos_az.acos().to_degrees();
        if ha > 0.0 {
            az = 360.0 - az;
        }
        (elevation, az.rem_euclid(360.0))
    }

    /// The unit direction towards the sun in drawing coordinates (+Z up, north at `north`
    /// degrees counterclockwise from +Y).
    pub fn direction(&self) -> Vec3 {
        let (el, az) = self.elevation_azimuth();
        let (el, az) = (el.to_radians(), az.to_radians());
        // Azimuth clockwise from north; north is +Y turned by `north` counterclockwise.
        let a = az - self.north.to_radians();
        Vec3::new(el.cos() * a.sin(), el.cos() * a.cos(), el.sin())
    }
}

/// The kind of background a rendered view shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum BackgroundKind {
    /// The analytic sky computed from the sun's position (the default).
    #[default]
    Sky,
    /// A solid colour.
    Solid {
        /// Linear RGB, 0–1.
        color: [f64; 3],
    },
    /// A two-colour gradient from the bottom to the top of the view.
    Gradient {
        /// Linear RGB, 0–1.
        bottom: [f64; 3],
        /// Linear RGB, 0–1.
        top: [f64; 3],
    },
    /// An image file (JPEG, PNG, or HDR) mapped to the view's background.
    Image { path: String },
}

/// Fog / depth cue: objects farther from the viewer fade towards a colour.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Fog {
    pub enabled: bool,
    /// The colour objects fade towards (linear RGB, 0–1).
    pub color: [f64; 3],
    /// Distance from the viewer where the fog starts (0 = at the viewer; fraction of the scene
    /// depth range when ≤ 1, drawing units when > 1).
    pub near: f64,
    /// Distance where the fog is fully opaque.
    pub far: f64,
}

impl Default for Fog {
    fn default() -> Self {
        Fog { enabled: false, color: [1.0, 1.0, 1.0], near: 0.2, far: 1.0 }
    }
}

impl Fog {
    pub fn sane(mut self) -> Fog {
        let fin = |v: f64, d: f64| if v.is_finite() { v } else { d };
        for c in &mut self.color {
            *c = fin(*c, 1.0).clamp(0.0, 1.0);
        }
        self.near = fin(self.near, 0.2).clamp(0.0, 1e9);
        self.far = fin(self.far, 1.0).clamp(self.near + 1e-6, 1e9);
        self
    }
}

/// White balance: a colour-temperature shift applied after tone mapping.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WhiteBalance {
    /// Colour temperature in kelvin (6500 = daylight, lower = warmer, higher = cooler).
    pub temperature: f64,
    /// Green–magenta tint, −1 to +1 (0 = neutral).
    pub tint: f64,
}

impl Default for WhiteBalance {
    fn default() -> Self {
        WhiteBalance { temperature: 6500.0, tint: 0.0 }
    }
}

impl WhiteBalance {
    pub fn sane(mut self) -> WhiteBalance {
        let fin = |v: f64, d: f64| if v.is_finite() { v } else { d };
        self.temperature = fin(self.temperature, 6500.0).clamp(1000.0, 40000.0);
        self.tint = fin(self.tint, 0.0).clamp(-1.0, 1.0);
        self
    }

    pub fn is_neutral(&self) -> bool {
        (self.temperature - 6500.0).abs() < 1.0 && self.tint.abs() < 0.001
    }
}

/// The render environment saved with a view: background, fog, image-based lighting, exposure
/// and white balance (RENDERENVIRONMENT).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RenderEnvironment {
    pub background: BackgroundKind,
    pub fog: Fog,
    /// Path to a Radiance .hdr file for image-based lighting; `None` uses the analytic sky.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ibl: Option<String>,
    /// Exposure override in stops (added to the drawing's RENDEREXPOSURE).
    pub exposure: f64,
    pub white_balance: WhiteBalance,
}

impl RenderEnvironment {
    pub fn sane(mut self) -> RenderEnvironment {
        let fin = |v: f64, d: f64| if v.is_finite() { v } else { d };
        self.fog = self.fog.sane();
        self.exposure = fin(self.exposure, 0.0).clamp(-20.0, 20.0);
        self.white_balance = self.white_balance.sane();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_look_is_kept_and_made_safe() {
        // A sun saved before the look existed reads with the default look.
        let old: Sun = serde_json::from_str(r#"{"on":true,"exposure":1.5}"#).unwrap();
        assert_eq!(old.look, Look::default());
        let l = Look { ambient_occlusion: f64::NAN, ao_radius: -3.0, soft_shadows: 1e9, tone_map: ToneMap::Reinhard }.sane();
        assert_eq!((l.ambient_occlusion, l.ao_radius, l.soft_shadows), (1.0, 0.0, Look::MAX_SOFT));
        let s = Sun { look: Look { tone_map: ToneMap::Neutral, ..Look::default() }, ..Sun::default() };
        let back: Sun = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.look.tone_map, ToneMap::Neutral);
        for t in ToneMap::ALL {
            assert_eq!(ToneMap::parse(t.as_str()), Some(t));
        }
        assert_eq!(ToneMap::parse("aces"), Some(ToneMap::Filmic));
        assert_eq!(ToneMap::parse("sepia"), None);
    }

    #[test]
    fn the_sun_stands_where_it_should() {
        // Clock noon at the equinox on the equator at its own meridian: nearly overhead (the
        // equation of time puts solar noon about 7 minutes later, ~1.9° short).
        let eq = Sun { year: 2026, month: 3, day: 20, minutes: 12 * 60, latitude: 0.0, longitude: 0.0, timezone: 0.0, ..Sun::default() };
        assert!(eq.elevation_azimuth().0 > 87.0, "{:?}", eq.elevation_azimuth());
        // Noon at 40° N near the September equinox: about 50° up, due south.
        let s = Sun { month: 9, day: 22, minutes: 12 * 60, latitude: 40.0, longitude: 0.0, timezone: 0.0, ..Sun::default() };
        let (el, az) = s.elevation_azimuth();
        assert!((el - 50.0).abs() < 1.5 && (az - 180.0).abs() < 3.0, "{el} {az}");
        // Midsummer noon at 40° N: about 73°; midwinter about 27°.
        let summer = Sun { month: 6, day: 21, ..s.clone() };
        let winter = Sun { month: 12, day: 21, ..s.clone() };
        assert!((summer.elevation_azimuth().0 - 73.4).abs() < 1.5);
        assert!((winter.elevation_azimuth().0 - 26.6).abs() < 1.5);
        // Morning: east; evening: west; night: below the horizon.
        let morning = Sun { minutes: 8 * 60, ..s.clone() };
        let evening = Sun { minutes: 16 * 60, ..s.clone() };
        let night = Sun { minutes: 0, ..s.clone() };
        assert!(morning.elevation_azimuth().1 < 180.0 && evening.elevation_azimuth().1 > 180.0);
        assert!(night.elevation_azimuth().0 < 0.0);
        // In the drawing: due south at noon is −Y (north +Y), and up.
        let d = s.direction();
        assert!(d.y < -0.5 && d.z > 0.7 && d.x.abs() < 0.1, "{d:?}");
        // North turned 90° counterclockwise: south is now +X.
        let turned = Sun { north: 90.0, ..s }.direction();
        assert!(turned.x > 0.5, "{turned:?}");
    }

    #[test]
    fn hostile_values_are_safe() {
        let s = Sun { month: 0, day: 99, minutes: 99_999, latitude: f64::NAN, exposure: 1e9, ..Sun::default() }.sane();
        assert_eq!((s.month, s.day, s.minutes, s.latitude, s.exposure), (1, 31, 1439, 40.0, 20.0));
        let (el, az) = Sun { latitude: f64::INFINITY, ..Sun::default() }.elevation_azimuth();
        assert!(el.is_finite() && az.is_finite());
        let l = Light { intensity: f64::NAN, hotspot: 300.0, falloff: 10.0, position: Vec3::new(f64::NAN, 0.0, 0.0), ..Light::default() }.sane();
        assert_eq!((l.intensity, l.hotspot, l.falloff, l.position), (1500.0, 160.0, 160.0, Vec3::ZERO));
        assert!((l.direction().len() - 1.0).abs() < 1e-12);
        assert_eq!(LightKind::from_dxf(LightKind::Spot.dxf()), Some(LightKind::Spot));
        assert_eq!(LightKind::from_dxf(9), None);
        // Area light sizes: none, negative, not a number or huge are made safe.
        for (bad, want) in [(0.0, 1.0), (-2.0, 1.0), (f64::NAN, 1.0), (1e300, Light::MAX_SIZE), (2.5, 2.5)] {
            let a = Light { kind: LightKind::Area, width: bad, length: bad, ..Light::default() }.sane();
            assert_eq!((a.width, a.length), (want, want), "{bad}");
        }
    }

    #[test]
    fn an_area_light_faces_its_target() {
        // Facing down: the width along X, corners counterclockwise seen from below.
        let down = Light {
            kind: LightKind::Area,
            position: Vec3::new(1.0, 2.0, 3.0),
            target: Vec3::new(1.0, 2.0, 0.0),
            width: 2.0,
            length: 4.0,
            ..Light::default()
        };
        let (u, w) = down.area_axes();
        assert!((u - Vec3::new(1.0, 0.0, 0.0)).len() < 1e-12, "{u:?}");
        assert!((u.cross(w) - down.direction()).len() < 1e-12);
        let c = down.area_corners();
        let normal = (c[1] - c[0]).cross(c[2] - c[0]).normalized();
        assert!((normal - down.direction()).len() < 1e-12, "{normal:?}");
        assert!(((c[2] - c[0]).len() - 20f64.sqrt()).abs() < 1e-12);
        // Facing sideways: the width level, the length upright.
        let side = Light { target: Vec3::new(5.0, 2.0, 3.0), ..down.clone() };
        let (u, w) = side.area_axes();
        assert!(u.z.abs() < 1e-12 && w.z.abs() > 0.999, "{u:?} {w:?}");
        // Twisted to run its width along Y; a width axis across the face changes nothing.
        let mut turned = down;
        turned.set_width_axis(Vec3::new(0.0, 1.0, 0.0));
        assert!((turned.area_axes().0 - Vec3::new(0.0, 1.0, 0.0)).len() < 1e-9, "{:?}", turned.area_axes());
        let before = turned.twist;
        turned.set_width_axis(Vec3::Z);
        assert_eq!(turned.twist, before);
    }
}
