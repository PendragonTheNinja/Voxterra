//! Volcanoes (M17 task 3, ADR-0029 §5).
//!
//! A landform layer before the drainage network, as M15's inselbergs are,
//! so rivers flow round them and the LOD shows them on the horizon: the
//! generator adds [`Cone::add`] to the landformed ground. And a pass over
//! the column's units (`Geology::erupt`), so a valley cut into a cone shows
//! its flows and ash lying parallel to its slopes, over a conduit of its
//! own rock down to the floor.
//!
//! Sites are drawn on four jittered lattices tiled with the world (the
//! intrusions' [`Lattice`]), kept by the province's weights at the site,
//! and worked out once per cell on first use. A volcano is a pure function
//! of the seed and its site, so chunks agree at their seams.
//!
//! ## Shapes, at ADR-0010's scale
//!
//! About a seventh of Earth's height, steeper toward the summit, as real
//! cones are. Each kind's profile is a function of the distance from its
//! centre (blocks), built from integer and half powers only: `powf` is the
//! platform's and may differ in its last bit between machines.
//!
//! ## The crater's water
//!
//! The drainage network sees ~100 blocks a cell, too coarse for a crater.
//! The volcano owns its crater and caldera lakes: the rim is raised on the
//! higher of the ground and the volcano's foot, so it stands at least
//! [`Volcano::rim`] everywhere round, and the lake's level is below that.
//! Inside the rim the network neither cuts nor floods
//! ([`Cone::erosion`]).

use std::sync::atomic::{AtomicU8, Ordering};

use vox_core::BlockId;
use vox_core::registry as r;

use super::intrusions::{Lattice, edit, lerp, unit_f};
use super::{Age, Env, Geology, Unit, Units, Zone};
use crate::climate::smoothstep;
use crate::elevation::{Elevation, mix64};

/// Lattice cells, blocks: arc volcanoes, hotspot volcanoes, cinder cones,
/// lava domes.
const ARC_CELL: i64 = 4_000;
const HOTSPOT_CELL: i64 = 4_000;
const CINDER_CELL: i64 = 1_200;
const DOME_CELL: i64 = 2_500;

/// How deep the gullies down a cone's flanks cut, as a share of its
/// height, by kind; and how far from the centre the groove noise is
/// sampled, blocks (a noise of direction alone: gullies run downhill).
const GULLY_REACH: f32 = 120.0;
/// How far a cone's flank reaches out or in by direction, as a share of
/// its length (lava ran further one way than another), and how far out
/// the outline noise is sampled (a few lobes round a cone).
const OUTLINE: f32 = 0.18;
const OUTLINE_REACH: f32 = 600.0;

/// The kinds of volcano (ADR-0029 §5's table).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Stratovolcano,
    Caldera,
    Shield,
    CinderCone,
    LavaDome,
}

impl Kind {
    pub const ALL: [Kind; 5] = [
        Kind::Stratovolcano,
        Kind::Caldera,
        Kind::Shield,
        Kind::CinderCone,
        Kind::LavaDome,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Stratovolcano => "stratovolcano",
            Self::Caldera => "caldera",
            Self::Shield => "shield volcano",
            Self::CinderCone => "cinder cone",
            Self::LavaDome => "lava dome",
        }
    }

    /// How deep its gullies cut, as a share of its height.
    fn gullies(self) -> f32 {
        match self {
            Self::Stratovolcano => 0.12,
            Self::Caldera => 0.08,
            Self::Shield => 0.05,
            Self::CinderCone | Self::LavaDome => 0.0,
        }
    }
}

/// Where a volcano stands, by the province's weights at its site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    ContinentalArc,
    IslandArc,
    /// Over a plume: an ocean island, or a continent's hotspot.
    Plume,
    /// Along a plume's track, older.
    Track,
    Rift,
    /// A flood-basalt field.
    FloodBasalt,
}

/// One volcano.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volcano {
    pub x: i64,
    pub z: i64,
    pub kind: Kind,
    pub setting: Setting,
    /// Its rim (or summit) above its foot, blocks.
    pub height: f32,
    /// Its base's radius, blocks.
    pub radius: f32,
    /// Its crater's (or caldera's) rim radius, blocks; 0 for none.
    pub crater: f32,
    /// The crater's floor below the rim, blocks.
    pub depth: f32,
    /// The ground at its centre before it: a world height.
    pub foot: f32,
    /// Its crater or caldera lake's level, a world height, where the
    /// climate allows one (the generator decides from the rain).
    pub lake: Option<f32>,
    /// Its flows' rock, and the rock between them (ash, tuff, scoria).
    pub flow: BlockId,
    pub ash: BlockId,
    /// A caldera's lava dome: offset from the centre, radius, height.
    pub dome: Option<(f32, f32, f32, f32)>,
}

impl Volcano {
    /// The rim's height (the summit, without a crater): a world height
    /// it stands at or above all the way round.
    pub fn rim(&self) -> f32 {
        self.foot + self.height
    }

    /// The crater's share of the radius.
    fn rim_t(&self) -> f32 {
        self.crater / self.radius
    }

    /// Blocks above its reference ground at `d` from the centre, without
    /// gullies or a caldera's dome.
    pub fn profile(&self, d: f32) -> f32 {
        let t = d / self.radius;
        if t >= 1.0 {
            return 0.0;
        }
        let (h, c) = (self.height, self.rim_t());
        // Inside the crater.
        if t < c {
            let s = t / c;
            return match self.kind {
                // A caldera: a sheer wall over its last eighth, a flat floor.
                Kind::Caldera => h - self.depth * (1.0 - smoothstep(0.86, 1.0, s)),
                // A shield's pit: steep-walled.
                Kind::Shield => h - self.depth * (1.0 - s * s * s * s),
                // A bowl.
                _ => h - self.depth * (1.0 - s * s),
            };
        }
        // The flank, `u` from 1 at the rim to 0 at the foot.
        let u = (1.0 - t) / (1.0 - c);
        match self.kind {
            // Concave: steep near the summit, spreading at the foot.
            Kind::Stratovolcano => h * u * u.sqrt(),
            Kind::Caldera => h * u * u.sqrt(),
            // Convex, broad and gentle: Mauna Loa's.
            Kind::Shield => {
                let v = 1.0 - u;
                let a = 1.0 - v * v;
                h * a * a.sqrt()
            }
            // Straight-sided at its angle of rest.
            Kind::CinderCone => h * u,
            // Steep-sided, round-topped.
            Kind::LavaDome => h * (1.0 - t * t * t).max(0.0).sqrt(),
        }
    }

    /// Whether `d` from the centre is inside its crater's rim.
    pub fn in_crater(&self, d: f32) -> bool {
        d < self.crater
    }
}

/// What a volcano does to one column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cone {
    pub volcano: Volcano,
    /// Distance from its centre, blocks.
    pub d: f32,
    /// Blocks it raises the column's ground by.
    pub add: f32,
    /// How much of the drainage network's cutting the column keeps, `[0,
    /// 1]`: none inside the crater and round its rim.
    pub erosion: f32,
    /// On a caldera's lava dome.
    pub on_dome: bool,
}

/// The side of a tile of the reach mask, blocks: a divisor of every world
/// size (a multiple of 8 192).
const TILE: i64 = 512;
const TILE_UNKNOWN: u8 = 0;
const TILE_CLEAR: u8 = 1;
const TILE_REACHED: u8 = 2;

/// One world's volcanoes.
#[derive(Debug)]
pub struct Volcanoes {
    arcs: Lattice<Volcano>,
    hotspots: Lattice<Volcano>,
    cinders: Lattice<Volcano>,
    domes: Lattice<Volcano>,
    /// Per tile, whether any volcano reaches it, worked out on first use:
    /// almost every column is far from them all, and pays one lookup.
    tiles: Box<[AtomicU8]>,
    tiles_x: i64,
}

impl Volcanoes {
    pub fn new(shape: vox_core::WorldShape) -> Self {
        let (tx, tz) = (shape.size_x() / TILE, shape.size_z() / TILE);
        Self {
            arcs: Lattice::new(shape, ARC_CELL),
            hotspots: Lattice::new(shape, HOTSPOT_CELL),
            cinders: Lattice::new(shape, CINDER_CELL),
            domes: Lattice::new(shape, DOME_CELL),
            tiles: (0..tx * tz).map(|_| AtomicU8::new(TILE_UNKNOWN)).collect(),
            tiles_x: tx,
        }
    }
}

/// The volcano's site and its draws: the cell's hash and four values in
/// `[0, 1)` from it.
struct Draw {
    x: i64,
    z: i64,
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
}

impl Geology {
    pub(super) fn volcanoes(&self) -> &Volcanoes {
        self.volcanoes.get_or_init(|| Volcanoes::new(self.shape))
    }

    fn draw(&self, lat: &Lattice<Volcano>, salt: u64, i: i64, j: i64, k: u64) -> Draw {
        let h = self.cell_hash(salt, i, j, k);
        let (x, z) = lat.point(i, j, h);
        let h2 = mix64(h ^ 0x0A5A);
        Draw {
            x,
            z,
            a: unit_f(h, 32),
            b: unit_f(h, 48),
            c: unit_f(h2, 0),
            d: unit_f(h2, 16),
            e: unit_f(h2, 32),
        }
    }

    /// The volcanoes of one cell of each lattice (`which`: 0 arcs, 1
    /// hotspots, 2 cinder cones, 3 lava domes).
    fn make_volcanoes(&self, elevation: &Elevation, which: usize, i: i64, j: i64) -> Vec<Volcano> {
        let v = self.volcanoes();
        let density = self.params.volcano_density;
        let mut out = Vec::new();
        let foot_of = |x: i64, z: i64| elevation.surface(x, z).height as f32;
        match which {
            0 => {
                // The volcanic front: one site a cell, most kept, so an arc
                // has a volcano every few kilometres.
                let mut s = self.draw(&v.arcs, 0x7011_C000, i, j, 0);
                // Onto the front: up the arc's weight from the site, so a
                // cell an arc crosses anywhere has its volcano on it.
                let arc_of = |x: i64, z: i64| {
                    let w = self.weights(elevation, x, z);
                    w.arc.max(w.island_arc)
                };
                let mut best = arc_of(s.x, s.z);
                for step in [600, 500, 400, 300, 200, 150, 100, 60] {
                    let here = (s.x, s.z);
                    for (dx, dz) in [(step, 0), (-step, 0), (0, step), (0, -step)] {
                        let a = arc_of(here.0 + dx, here.1 + dz);
                        if a > best {
                            best = a;
                            (s.x, s.z) = (here.0 + dx, here.1 + dz);
                        }
                    }
                }
                (s.x, s.z) = (self.shape.canonical_x(s.x), self.shape.canonical_z(s.z));
                let w = self.weights(elevation, s.x, s.z);
                if best < 0.55 || s.a >= 0.85 * density {
                    return out;
                }
                let continental = w.arc >= w.island_arc && w.continental;
                let setting = if continental {
                    Setting::ContinentalArc
                } else {
                    Setting::IslandArc
                };
                let foot = foot_of(s.x, s.z);
                let caldera = s.b < if continental { 0.15 } else { 0.05 };
                if caldera {
                    out.push(self.caldera(s.x, s.z, setting, foot, &s));
                } else {
                    // Above the sea where it rises from the sea floor.
                    let above = lerp(150.0, 420.0, s.b);
                    let height = if foot < 0.0 {
                        -foot + lerp(80.0, 320.0, s.b)
                    } else {
                        above
                    };
                    let radius = (height * 1.9).clamp(400.0, 700.0) * lerp(0.9, 1.15, s.c)
                        + if foot < 0.0 { -foot * 1.5 } else { 0.0 };
                    let crater = radius * lerp(0.06, 0.1, s.d);
                    let depth = lerp(15.0, 40.0, s.e);
                    let lake = (s.c < 0.45).then(|| foot + height - lerp(4.0, depth * 0.6, s.d));
                    out.push(Volcano {
                        x: s.x,
                        z: s.z,
                        kind: Kind::Stratovolcano,
                        setting,
                        height,
                        radius,
                        crater,
                        depth,
                        foot,
                        lake,
                        flow: if continental && s.e < 0.4 {
                            r::DACITE
                        } else {
                            r::ANDESITE
                        },
                        ash: r::TUFF,
                        dome: None,
                    });
                }
            }
            1 => {
                let mut s = self.draw(&v.hotspots, 0x5417_E1D0, i, j, 0);
                // Every plume has its volcano over it: the hotspot in this
                // cell, if one is; else the cell's site along a track.
                let spot = elevation
                    .tectonics()
                    .hotspots()
                    .iter()
                    .find(|h| v.hotspots.cell_of(h.x, h.z) == (i, j));
                if let Some(h) = spot {
                    (s.x, s.z) = (h.x, h.z);
                }
                let w = self.weights(elevation, s.x, s.z);
                let setting = if spot.is_some() {
                    Setting::Plume
                } else if w.track > 0.5 && !w.continental && s.a < 0.6 * density {
                    Setting::Track
                } else {
                    return out;
                };
                let foot = foot_of(s.x, s.z);
                if w.continental && foot > 0.0 {
                    // A continent's hotspot: Yellowstone's caldera.
                    out.push(self.caldera(s.x, s.z, setting, foot, &s));
                    return out;
                }
                // An ocean island, or along its track, older and sunk: some
                // still islands, some seamounts.
                let above = if setting == Setting::Plume {
                    lerp(150.0, 350.0, s.b)
                } else {
                    lerp(-100.0, 200.0, s.b)
                };
                let height = (-foot).max(0.0) + above;
                if height < 60.0 {
                    return out;
                }
                let radius = (height * 4.5).clamp(1_000.0, 3_000.0) * lerp(0.9, 1.1, s.c);
                out.push(Volcano {
                    x: s.x,
                    z: s.z,
                    kind: Kind::Shield,
                    setting,
                    height,
                    radius,
                    crater: radius * 0.03,
                    depth: lerp(10.0, 25.0, s.d),
                    foot,
                    lake: None,
                    flow: r::BASALT,
                    ash: r::SCORIA,
                    dome: None,
                });
            }
            2 => {
                // Fields of cinder cones: rifts, flood basalts, a hotspot's
                // flanks.
                for k in 0..3u64 {
                    let s = self.draw(&v.cinders, 0xC1DE_2000, i, j, k);
                    let w = self.weights(elevation, s.x, s.z);
                    let setting = if w.rift > 0.5 && w.continental {
                        Setting::Rift
                    } else if w.track > 0.4 && w.continental {
                        Setting::FloodBasalt
                    } else if w.plume > 0.3 {
                        Setting::Plume
                    } else {
                        continue;
                    };
                    if s.a >= 0.35 * density {
                        continue;
                    }
                    let height = lerp(20.0, 70.0, s.b);
                    let radius = height * lerp(1.7, 2.2, s.c);
                    out.push(Volcano {
                        x: s.x,
                        z: s.z,
                        kind: Kind::CinderCone,
                        setting,
                        height,
                        radius,
                        crater: radius * 0.3,
                        depth: height * 0.35,
                        foot: foot_of(s.x, s.z),
                        lake: None,
                        flow: r::BASALT,
                        ash: r::SCORIA,
                        dome: None,
                    });
                }
            }
            _ => {
                let s = self.draw(&v.domes, 0xD0E5_3000, i, j, 0);
                let w = self.weights(elevation, s.x, s.z);
                let setting = if w.arc > 0.55 && w.arc >= w.island_arc && w.continental {
                    Setting::ContinentalArc
                } else if w.plume > 0.4 && w.continental {
                    Setting::Plume
                } else {
                    return out;
                };
                if s.a >= 0.3 * density {
                    return out;
                }
                let height = lerp(30.0, 90.0, s.b);
                let rock = if setting == Setting::ContinentalArc {
                    r::DACITE
                } else {
                    r::RHYOLITE
                };
                out.push(Volcano {
                    x: s.x,
                    z: s.z,
                    kind: Kind::LavaDome,
                    setting,
                    height,
                    radius: height * lerp(1.6, 2.2, s.c),
                    crater: 0.0,
                    depth: 0.0,
                    foot: foot_of(s.x, s.z),
                    lake: None,
                    flow: rock,
                    ash: r::OBSIDIAN,
                    dome: None,
                });
            }
        }
        out
    }

    /// A caldera: a rim round a basin, a lake in it, often a dome.
    fn caldera(&self, x: i64, z: i64, setting: Setting, foot: f32, s: &Draw) -> Volcano {
        let crater = lerp(200.0, 450.0, s.c);
        // An island's caldera rises from the sea floor (Santorini's).
        let height = lerp(60.0, 150.0, s.b) + (-foot).max(0.0);
        // Its floor sank below the ground round it (Crater Lake's is
        // half a kilometre down).
        let depth = height - (-foot).max(0.0) + lerp(30.0, 120.0, s.d);
        let fill = lerp(0.35, 0.85, s.e);
        let dome = (s.e < 0.6).then(|| {
            let (ox, oz) = (s.d - 0.5, s.c - 0.5);
            (
                ox * crater * 0.8,
                oz * crater * 0.8,
                lerp(40.0, 90.0, s.b),
                lerp(20.0, 60.0, s.a).min(depth * 1.1),
            )
        });
        Volcano {
            x,
            z,
            kind: Kind::Caldera,
            setting,
            height,
            radius: crater * lerp(2.0, 2.6, s.a),
            crater,
            depth,
            foot,
            lake: Some(foot + height - depth + fill * depth),
            flow: r::RHYOLITE,
            ash: r::TUFF,
            dome,
        }
    }

    /// Whether any volcano reaches a column: a lattice scan without the
    /// ground, so a column far from all of them costs no elevation sample.
    pub fn near_volcano(&self, elevation: &Elevation, x: i64, z: i64) -> bool {
        let shape = self.shape;
        let (cx, cz) = (shape.canonical_x(x), shape.canonical_z(z));
        self.tile_reached(elevation, cx, cz) && self.reaches(elevation, cx, cz, 0.0)
    }

    /// Whether the mask's tile holding canonical `(cx, cz)` is reached by a
    /// volcano: one that reaches within half a tile's diagonal of its
    /// centre.
    fn tile_reached(&self, elevation: &Elevation, cx: i64, cz: i64) -> bool {
        let v = self.volcanoes();
        let k = ((cz / TILE) * v.tiles_x + cx / TILE) as usize;
        match v.tiles[k].load(Ordering::Relaxed) {
            TILE_CLEAR => false,
            TILE_REACHED => true,
            _ => {
                let (mx, mz) = ((cx / TILE) * TILE + TILE / 2, (cz / TILE) * TILE + TILE / 2);
                // Half the diagonal, and a block to spare.
                let margin = TILE as f32 * 0.7072 + 1.0;
                let hit = self.reaches(elevation, mx, mz, margin);
                let flag = if hit { TILE_REACHED } else { TILE_CLEAR };
                v.tiles[k].store(flag, Ordering::Relaxed);
                hit
            }
        }
    }

    /// Whether a volcano reaches within `margin` of canonical `(cx, cz)`.
    fn reaches(&self, elevation: &Elevation, cx: i64, cz: i64, margin: f32) -> bool {
        let shape = self.shape;
        let v = self.volcanoes();
        for (which, lat) in [&v.arcs, &v.hotspots, &v.cinders, &v.domes]
            .into_iter()
            .enumerate()
        {
            let (ci, cj) = lat.cell_of(cx, cz);
            for dj in -1..=1 {
                for di in -1..=1 {
                    let sites = lat.sites(ci + di, cj + dj, |i, j| {
                        self.make_volcanoes(elevation, which, i, j)
                    });
                    for vol in sites {
                        let reach = vol.radius * (1.0 + OUTLINE) + margin;
                        let dx = shape.delta_x(vol.x, cx) as f32;
                        let dz = shape.delta_z(vol.z, cz) as f32;
                        if dx * dx + dz * dz < reach * reach {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// The volcano that raises a column most, and by how much, over base
    /// ground at `ground`; `None` where none reaches it.
    pub fn cone(&self, elevation: &Elevation, x: i64, z: i64, ground: i64) -> Option<Cone> {
        let shape = self.shape;
        let (cx, cz) = (shape.canonical_x(x), shape.canonical_z(z));
        if !self.tile_reached(elevation, cx, cz) {
            return None;
        }
        let v = self.volcanoes();
        let mut best: Option<Cone> = None;
        let g0 = ground as f32;
        for (which, lat) in [&v.arcs, &v.hotspots, &v.cinders, &v.domes]
            .into_iter()
            .enumerate()
        {
            let (ci, cj) = lat.cell_of(cx, cz);
            for dj in -1..=1 {
                for di in -1..=1 {
                    let sites = lat.sites(ci + di, cj + dj, |i, j| {
                        self.make_volcanoes(elevation, which, i, j)
                    });
                    for vol in sites {
                        let dx = shape.delta_x(vol.x, cx) as f32;
                        let dz = shape.delta_z(vol.z, cz) as f32;
                        let reach = vol.radius * (1.0 + OUTLINE);
                        if dx.abs() >= reach || dz.abs() >= reach {
                            continue;
                        }
                        let d = (dx * dx + dz * dz).sqrt();
                        if d >= reach {
                            continue;
                        }
                        let cone = self.raise(elevation, vol, dx, dz, d, g0);
                        let counts = cone.add > 0.0 || (cone.add < 0.0 && vol.in_crater(d));
                        if counts && best.is_none_or(|b| cone.add > b.add) {
                            best = Some(cone);
                        }
                    }
                }
            }
        }
        best
    }

    /// What `vol` does to a column `(dx, dz)` from its centre.
    fn raise(
        &self,
        elevation: &Elevation,
        vol: &Volcano,
        dx: f32,
        dz: f32,
        d: f32,
        g0: f32,
    ) -> Cone {
        // The whole cone stretched or shrunk by direction, crater and rim
        // with it: `d` is measured in its own, round frame from here on,
        // so the rim is still one closed contour round its crater.
        let dir = |reach: f32| {
            let k = reach / d.max(1.0);
            (
                vol.x + (dx * k).round() as i64,
                vol.z + (dz * k).round() as i64,
            )
        };
        let d = if vol.kind != Kind::LavaDome && vol.kind != Kind::CinderCone {
            let (ox, oz) = dir(OUTLINE_REACH);
            d / (1.0 + OUTLINE * self.noise(elevation, ox, oz, &self.jitter))
        } else {
            d
        };
        let t = d / vol.radius;
        let c = vol.rim_t();
        let mut rise = vol.profile(d);
        // Gullies down the flanks, none at the rim or the foot.
        let g = vol.kind.gullies();
        if g > 0.0 && t > c {
            let u = (t - c) / (1.0 - c);
            let flank = (4.0 * u * (1.0 - u)).clamp(0.0, 1.0);
            let (gx, gz) = dir(GULLY_REACH);
            let noise = self.noise(elevation, gx, gz, &self.gullies);
            let cut = 0.5 + 0.5 * noise;
            rise -= g * vol.height * flank * cut * cut;
        }
        // The pile is built on the higher of the ground and its foot from
        // the rim inward, the ground alone at its edge: a cone on a slope
        // fills the low side, and its rim stands at `rim()` or higher.
        let fill = (vol.foot - g0).max(0.0) * (1.0 - smoothstep(c, 1.0, t));
        let mut add = rise + fill;
        let mut on_dome = false;
        if let Some((ox, oz, dr, dh)) = vol.dome {
            let (ex, ez) = (dx - ox, dz - oz);
            let s = (ex * ex + ez * ez).sqrt() / dr;
            if s < 1.0 {
                let floor = vol.foot + vol.height - vol.depth;
                let top = floor + dh * (1.0 - s * s * s).max(0.0).sqrt();
                if top > g0 + add {
                    add = top - g0;
                    on_dome = true;
                }
            }
        }
        let erosion = if vol.crater > 0.0 {
            smoothstep(vol.crater * 1.15, vol.crater * 1.6, d)
        } else {
            1.0
        };
        // A caldera collapsed: inside its rim it may sink below the ground
        // it stands on. Everything else only builds.
        let collapse = vol.kind == Kind::Caldera && vol.in_crater(d);
        Cone {
            volcano: *vol,
            d,
            add: if collapse { add } else { add.max(0.0) },
            erosion,
            on_dome,
        }
    }

    /// Every volcano in the world (instruments, tests): each lattice's
    /// every cell, worked out if it has not been.
    pub fn all_volcanoes(&self, elevation: &Elevation) -> Vec<Volcano> {
        let v = self.volcanoes();
        let mut out = Vec::new();
        for (which, lat) in [&v.arcs, &v.hotspots, &v.cinders, &v.domes]
            .into_iter()
            .enumerate()
        {
            let (nx, nz) = lat.cells();
            for j in 0..nz {
                for i in 0..nx {
                    out.extend_from_slice(
                        lat.sites(i, j, |i, j| self.make_volcanoes(elevation, which, i, j)),
                    );
                }
            }
        }
        out
    }

    /// Every volcano whose cell lies round a column (instruments, tests).
    pub fn volcanoes_near(&self, elevation: &Elevation, x: i64, z: i64) -> Vec<Volcano> {
        let (cx, cz) = (self.shape.canonical_x(x), self.shape.canonical_z(z));
        let v = self.volcanoes();
        let mut out = Vec::new();
        for (which, lat) in [&v.arcs, &v.hotspots, &v.cinders, &v.domes]
            .into_iter()
            .enumerate()
        {
            let (ci, cj) = lat.cell_of(cx, cz);
            for dj in -1..=1 {
                for di in -1..=1 {
                    out.extend_from_slice(lat.sites(ci + di, cj + dj, |i, j| {
                        self.make_volcanoes(elevation, which, i, j)
                    }));
                }
            }
        }
        out.sort_by_key(|v| (v.x, v.z));
        out.dedup_by_key(|v| (v.x, v.z));
        out
    }

    /// A volcano's pile in a column's units (ADR-0029 §5): above the
    /// ground it stands on, its flows and ash parallel to its slopes, a
    /// skin of ash (or obsidian on a dome) on top; under its crater a
    /// conduit of its rock from the floor up. Young: Nivean.
    pub(super) fn erupt(&self, elevation: &Elevation, x: i64, z: i64, units: &mut Units) {
        // Cheap first: no volcano near, no elevation sample.
        if !self.near_volcano(elevation, x, z) {
            return;
        }
        let ground = elevation.surface(x, z).height;
        let Some(cone) = self.cone(elevation, x, z, ground) else {
            return;
        };
        let vol = cone.volcano;
        let top = ground + cone.add.round() as i64;
        let floor = units.bottom[units.len - 2];
        let layer = |rock: BlockId| Unit {
            rock,
            age: Age::Nivean,
            env: Env::Volcanic,
            protolith: rock,
            zone: Zone::Unaltered,
        };
        let conduit = (vol.crater * 0.3).max(4.0);
        let neck = vol.crater > 0.0 && cone.d < conduit && vol.kind != Kind::Caldera;
        if top < ground {
            // A caldera's floor: the tuff that filled it as it sank.
            let fill = layer(vol.ash);
            edit(units, top - 12, i64::MAX, |_| Some(fill));
            return;
        }
        // The pile: flows and ash in turn, each `thick` blocks, counted
        // down from the cone's surface; an ash skin on top.
        let (skin, skin_rock, beds): (i64, BlockId, &[BlockId]) = match vol.kind {
            Kind::Stratovolcano => (3, r::VOLCANIC_ASH, &[vol.flow, vol.ash]),
            Kind::Caldera if cone.on_dome => (3, r::OBSIDIAN, &[vol.flow]),
            Kind::Caldera => (2, r::PUMICE, &[vol.ash, vol.ash, vol.flow]),
            Kind::Shield => (0, vol.flow, &[vol.flow, vol.ash]),
            Kind::CinderCone => (2, r::VOLCANIC_ASH, &[vol.ash]),
            Kind::LavaDome => (3, r::OBSIDIAN, &[vol.flow]),
        };
        let thick = match vol.kind {
            Kind::Shield => (vol.height / 5.0).max(15.0),
            Kind::CinderCone | Kind::LavaDome => vol.height,
            _ => (vol.height / 6.0).max(12.0),
        } as i64;
        // From the bottom up, so each bed's edit splits only what it cuts.
        let mut bands: Vec<(i64, i64, BlockId)> = Vec::new();
        let mut hi = top - skin;
        let mut k = 0usize;
        while hi > ground {
            let lo = (hi - thick).max(ground);
            // A shield's scoria is a thin parting between its flows.
            let rock = beds[k % beds.len()];
            let lo = if vol.kind == Kind::Shield && rock == vol.ash {
                (hi - 2).max(ground)
            } else {
                lo
            };
            bands.push((lo, hi, rock));
            hi = lo;
            k += 1;
        }
        if skin > 0 {
            bands.insert(0, ((top - skin).max(ground), top, skin_rock));
        }
        for &(lo, hi, rock) in bands.iter().rev() {
            let bed = layer(rock);
            let hi = if hi == top { i64::MAX } else { hi };
            edit(units, lo, hi, |_| Some(bed));
        }
        // The conduit, under the crater: its rock from the floor up through
        // the pile, cutting everything.
        if neck {
            let rock = Unit {
                env: Env::Intrusive,
                ..layer(vol.flow)
            };
            edit(units, floor, i64::MAX, |_| Some(rock));
        }
    }
}
