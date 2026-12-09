//! Salt domes (milestone 18 task 5, ADR-0030 §6).
//!
//! Rock salt is lighter than the rock laid on it and flows under load:
//! where a bed of it lies deep enough, it rises through what is above it
//! as a column, a diapir (the Gulf Coast's domes, Zechstein salt under the
//! North Sea, Iran's salt mountains). Each dome stands on a lattice tiled
//! with the world, kept where its site's column holds a salt bed at least
//! [`DOME_DEPTH`] blocks down; it is that bed's own salt, its age, and it
//! pierces only what is younger (its units are edited as an intrusion's
//! are, ADR-0029 §3). On top, where water reached it, the salt dissolved
//! and left a cap of gypsum; round it the beds it pushed through are
//! bent up.
//!
//! At the surface ([`Geology::dome_at`]) a dome near the ground stands as a
//! low hill where the climate is dry and sinks as a hollow where rain
//! dissolves it — the generator's landform layer, before the network, so
//! a hollow fills as a lake.

use vox_core::registry as r;

use super::intrusions::{Lattice, edit, lerp, unit_f};
use super::{Age, Env, Geology, Unit, Units, Zone};
use crate::elevation::{Elevation, mix64};

/// Blocks per lattice cell: a dome reaches no farther than its cell.
const DOME_CELL: i64 = 4_096;
/// How many cells with a salt bed keep a dome.
const DOME_KEEP: f32 = 0.7;
/// The least depth, below the site's ground, of the top of the salt bed a
/// dome rises from, and the least thickness of the bed.
pub const DOME_DEPTH: i64 = 300;
const DOME_BED_MIN: i64 = 10;
/// A dome's radius, blocks (300–1 500 across).
const DOME_RADIUS: (f32, f32) = (150.0, 750.0);
/// How far below the site's ground its roof stops, blocks: some reach the
/// surface (a few blocks under it), most stay buried.
const DOME_COVER: (f32, f32) = (3.0, 160.0);
/// How much lower the roof is at its edge than at its centre, a share of
/// the radius: a flattish top.
const DOME_ROUND: f32 = 0.08;
/// The gypsum caprock on its roof, blocks.
const CAP: (f32, f32) = (6.0, 18.0);
/// The beds round it bent up: by at most this share of its radius at its
/// wall, fading to nothing this many radii out.
const DRAG: f32 = 0.12;
const DRAG_REACH: f32 = 0.5;
/// A dome shows at the surface only where its roof is within this many
/// blocks of the site's ground.
pub const SHOWS_WITHIN: f32 = 80.0;

/// A column of salt risen from a deep bed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SaltDome {
    pub x: i64,
    pub z: i64,
    pub radius: f32,
    /// Its roof at the centre (a world height), falling by
    /// [`DOME_ROUND`]·radius to its edge.
    pub top: f32,
    /// The top of the bed it rose from, a world height.
    pub source: i64,
    /// The site's ground (the elevation field's), which `top` is under.
    pub ground: i64,
    pub cap: f32,
    pub age: Age,
}

impl SaltDome {
    /// Its roof at distance `d` from its centre (inside its radius).
    pub fn roof(&self, d: f32) -> i64 {
        let t = d / self.radius;
        (self.top - DOME_ROUND * self.radius * t * t).round() as i64
    }

    /// Whether it reaches near enough the ground to show at the surface.
    pub fn shows(&self) -> bool {
        self.ground as f32 - self.top <= SHOWS_WITHIN
    }
}

/// The lattice of one world's domes.
#[derive(Debug)]
pub struct Domes {
    lattice: Lattice<SaltDome>,
}

impl Domes {
    pub fn new(shape: vox_core::WorldShape) -> Self {
        Self {
            lattice: Lattice::new(shape, DOME_CELL),
        }
    }
}

fn salt(age: Age) -> Unit {
    Unit {
        rock: r::ROCK_SALT,
        age,
        env: Env::Evaporite,
        protolith: r::ROCK_SALT,
        zone: Zone::Unaltered,
    }
}

impl Geology {
    /// The dome of one cell, if its site's column holds a salt bed deep
    /// enough: rising from the shallowest such bed.
    fn make_domes(&self, elevation: &Elevation, i: i64, j: i64) -> Vec<SaltDome> {
        let lat = &self.domes().lattice;
        let h = self.cell_hash(0xD0_3E00, i, j, 0);
        if unit_f(h, 32) >= DOME_KEEP {
            return Vec::new();
        }
        let (x, z) = lat.point(i, j, h);
        let units = self.unpierced(elevation, x, z);
        let ground = elevation.height(x, z);
        let mut found = None;
        for k in 0..units.len {
            let u = units.unit[k];
            let top = if k == 0 { ground } else { units.bottom[k - 1] };
            if u.rock == r::ROCK_SALT
                && ground - top >= DOME_DEPTH
                && top - units.bottom[k] >= DOME_BED_MIN
            {
                found = Some((top, u.age));
                break;
            }
        }
        let Some((source, age)) = found else {
            return Vec::new();
        };
        let h2 = mix64(h);
        let top = ground as f32 - lerp(DOME_COVER.0, DOME_COVER.1, unit_f(h2, 0));
        vec![SaltDome {
            x,
            z,
            radius: lerp(DOME_RADIUS.0, DOME_RADIUS.1, unit_f(h2, 16)),
            top,
            source,
            ground,
            cap: lerp(CAP.0, CAP.1, unit_f(h2, 32)),
            age,
        }]
    }

    fn domes(&self) -> &Domes {
        self.domes.get_or_init(|| Domes::new(self.shape))
    }

    /// The domes whose cells lie round a column.
    pub fn domes_near(&self, elevation: &Elevation, x: i64, z: i64) -> Vec<SaltDome> {
        let lat = &self.domes().lattice;
        let (i, j) = lat.cell_of(self.shape.canonical_x(x), self.shape.canonical_z(z));
        let mut out = Vec::new();
        for dj in -1..=1 {
            for di in -1..=1 {
                out.extend_from_slice(
                    lat.sites(i + di, j + dj, |i, j| self.make_domes(elevation, i, j)),
                );
            }
        }
        out
    }

    /// Every dome in the world (instruments and tests): builds every cell.
    pub fn all_domes(&self, elevation: &Elevation) -> Vec<SaltDome> {
        let lat = &self.domes().lattice;
        let (nx, nz) = lat.cells();
        let mut out = Vec::new();
        for j in 0..nz {
            for i in 0..nx {
                out.extend_from_slice(lat.sites(i, j, |i, j| self.make_domes(elevation, i, j)));
            }
        }
        out
    }

    /// The dome a column stands over that shows at the surface, and the
    /// column's distance from its centre.
    pub fn dome_at(&self, elevation: &Elevation, x: i64, z: i64) -> Option<(SaltDome, f32)> {
        let (cx, cz) = (self.shape.canonical_x(x), self.shape.canonical_z(z));
        self.domes_near(elevation, x, z).into_iter().find_map(|d| {
            let dx = self.shape.delta_x(d.x, cx) as f32;
            let dz = self.shape.delta_z(d.z, cz) as f32;
            let r = (dx * dx + dz * dz).sqrt();
            (d.shows() && r < d.radius).then_some((d, r))
        })
    }

    /// Every dome's edit to a column's units: inside it, its salt from its
    /// bed up to its roof through everything as young as the salt or
    /// younger, under its gypsum cap; round it, the beds above its bed
    /// bent up.
    pub(super) fn pierce(&self, elevation: &Elevation, x: i64, z: i64, units: &mut Units) {
        let (cx, cz) = (self.shape.canonical_x(x), self.shape.canonical_z(z));
        for d in self.domes_near(elevation, x, z) {
            let dx = self.shape.delta_x(d.x, cx) as f32;
            let dz = self.shape.delta_z(d.z, cz) as f32;
            let r = (dx * dx + dz * dz).sqrt();
            if r < d.radius {
                let roof = d.roof(r);
                let body = salt(d.age);
                edit(units, d.source, roof, |u| {
                    (u.age >= d.age && u.env != Env::Deep && *u != body).then_some(body)
                });
                let cap = Unit {
                    rock: r::GYPSUM,
                    protolith: r::GYPSUM,
                    ..body
                };
                edit(units, roof - d.cap.round() as i64, roof, |u| {
                    (*u == body).then_some(cap)
                });
            } else if r < d.radius * (1.0 + DRAG_REACH) {
                let s = (r - d.radius) / (d.radius * DRAG_REACH);
                let lift = (DRAG * d.radius * (1.0 - s) * (1.0 - s)).round() as i64;
                if lift > 0 {
                    // Bed by bed from the deepest up, so none rises past
                    // the one above it.
                    for k in (0..units.len - 1).rev() {
                        if units.bottom[k] > d.source {
                            units.bottom[k] += lift;
                            if k > 0 {
                                units.bottom[k] = units.bottom[k].min(units.bottom[k - 1]);
                            }
                        }
                    }
                }
            }
        }
    }
}
