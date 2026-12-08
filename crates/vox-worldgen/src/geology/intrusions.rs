//! Intrusions (milestone 17 task 2, ADR-0029 §§3–4): plutons with their
//! aureoles and pegmatite, dikes and sills.
//!
//! Every body is a pure function of the seed and its own site, drawn on a
//! lattice tiled with the world, so each column works out the same body by
//! itself and chunks agree at their seams by construction. A lattice cell's
//! sites are worked out the first time a column asks for them (as the
//! datum's nodes are), from the province's weights at each site: nothing is
//! paid at world creation, and nothing is paid twice.
//!
//! At one column every body is one or two intervals of height (ADR-0029
//! §1): a pluton is everything below its roof, its aureole a shell above
//! the roof or a rind beside its wall; a dike is everything below its top
//! (the base of anything younger); a sill is a flat sheet.

use std::cell::OnceCell;
use std::sync::OnceLock;

use vox_core::registry as r;
use vox_core::{BlockId, WorldShape};

use super::{Age, Env, Geology, Unit, Units, Weights, Zone, grade_of, metamorphic_rock};
use crate::elevation::{Elevation, mix64};

/// Blocks per lattice cell, and how far a body may reach from its cell:
/// no farther than a cell, so a column reads the 3×3 cells round its own.
const PLUTON_CELL: i64 = 2_048;
const DIKE_CELL: i64 = 1_024;
const SILL_CELL: i64 = 1_024;

/// A pluton's outer shell, blocks, that holds pegmatite (granite only).
pub const PEGMATITE_SHELL: f32 = 6.0;

/// A range of values, low to high.
type Span = (f32, f32);
/// How often a pluton is kept, its rock and age, its radius and its roof's
/// depth below the envelope.
type PlutonSetting = (f32, BlockId, Age, Span, Span);
/// A cell's tries at a dike, their rock and age, half-length, and strike
/// (none: radial round a plume).
type DikePlan = (u64, BlockId, Age, Span, Option<Span>);

/// A body of magma that cooled at depth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pluton {
    pub x: i64,
    pub z: i64,
    pub radius: f32,
    /// The roof at the centre, a world height; it falls by `dome` to the
    /// edge, then the wall goes straight down to the floor.
    pub top: f32,
    pub dome: f32,
    /// The long axis, a unit vector, and how much longer than wide the
    /// body is: an arc's are drawn out along it.
    pub dir: (f32, f32),
    pub aspect: f32,
    pub rock: BlockId,
    pub age: Age,
}

/// How far the outline wanders in and out (the lobes of a batholith's
/// plutons), as a fraction of the radius.
pub const LOBES: f32 = 0.3;

impl Pluton {
    /// A column's distance from the centre, `(dx, dz)` away, measured so
    /// that the outline (before its lobes) is at `radius`.
    pub fn reach(&self, dx: f32, dz: f32) -> f32 {
        let along = dx * self.dir.0 + dz * self.dir.1;
        let across = dx * self.dir.1 - dz * self.dir.0;
        let s = self.aspect.sqrt();
        ((along / s).powi(2) + (across * s).powi(2)).sqrt()
    }

    /// The farthest a column it touches, its aureole included, can be from
    /// its centre.
    pub fn extent(&self) -> f32 {
        self.radius * self.aspect.sqrt() * (1.0 + LOBES) + self.aureole()
    }

    /// The thickness of its contact aureole, blocks: a few tens, more for
    /// a larger body (more heat to give).
    pub fn aureole(&self) -> f32 {
        16.0 + 0.05 * self.radius
    }

    pub fn pegmatite(&self) -> bool {
        self.rock == r::GRANITE
    }
}

/// A vertical sheet: true size, 1–6 blocks wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dike {
    pub x: i64,
    pub z: i64,
    /// Its strike, a unit vector.
    pub dir: (f32, f32),
    pub half_len: f32,
    pub half_width: f32,
    pub rock: BlockId,
    pub age: Age,
}

/// A flat sheet between beds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sill {
    pub x: i64,
    pub z: i64,
    pub radius: f32,
    /// Its top, a world height, and its thickness at the centre.
    pub top: f32,
    pub thick: f32,
    pub age: Age,
}

/// A lattice of cells whose sites are worked out on first use.
#[derive(Debug)]
pub(super) struct Lattice<T> {
    nx: i64,
    nz: i64,
    cell_x: f64,
    cell_z: f64,
    cells: Box<[OnceLock<Box<[T]>>]>,
}

impl<T> Lattice<T> {
    pub(super) fn new(shape: WorldShape, cell: i64) -> Self {
        let nx = i64::from(shape.cells_around_x(cell));
        let nz = i64::from(shape.cells_around_z(cell));
        Self {
            nx,
            nz,
            cell_x: shape.size_x() as f64 / nx as f64,
            cell_z: shape.size_z() as f64 / nz as f64,
            cells: (0..nx * nz).map(|_| OnceLock::new()).collect(),
        }
    }

    /// Cells around each axis.
    pub(super) fn cells(&self) -> (i64, i64) {
        (self.nx, self.nz)
    }

    /// The cell holding canonical `(x, z)`.
    pub(super) fn cell_of(&self, x: i64, z: i64) -> (i64, i64) {
        (
            ((x as f64 / self.cell_x).floor() as i64).rem_euclid(self.nx),
            ((z as f64 / self.cell_z).floor() as i64).rem_euclid(self.nz),
        )
    }

    /// Cell `(i, j)`'s sites, any lap, made by `make(i, j)` (canonical) the
    /// first time.
    pub(super) fn sites(&self, i: i64, j: i64, make: impl FnOnce(i64, i64) -> Vec<T>) -> &[T] {
        let (i, j) = (i.rem_euclid(self.nx), j.rem_euclid(self.nz));
        self.cells[(j * self.nx + i) as usize].get_or_init(|| make(i, j).into_boxed_slice())
    }

    /// The centre of cell `(i, j)`: canonical blocks.
    pub(super) fn centre(&self, i: i64, j: i64) -> (i64, i64) {
        (
            ((i as f64 + 0.5) * self.cell_x) as i64,
            ((j as f64 + 0.5) * self.cell_z) as i64,
        )
    }

    /// A point in cell `(i, j)` from a hash: canonical blocks.
    pub(super) fn point(&self, i: i64, j: i64, h: u64) -> (i64, i64) {
        let fx = (h & 0xFFFF) as f64 / 65_536.0;
        let fz = ((h >> 16) & 0xFFFF) as f64 / 65_536.0;
        (
            ((i as f64 + 0.1 + 0.8 * fx) * self.cell_x) as i64,
            ((j as f64 + 0.1 + 0.8 * fz) * self.cell_z) as i64,
        )
    }
}

/// One world's intrusions.
#[derive(Debug)]
pub struct Intrusions {
    plutons: Lattice<Pluton>,
    dikes: Lattice<Dike>,
    sills: Lattice<Sill>,
}

/// A hash's bits as a share in `[0, 1)`.
pub(super) fn unit_f(h: u64, shift: u32) -> f32 {
    ((h >> shift) & 0xFFFF) as f32 / 65_536.0
}

pub(super) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl Intrusions {
    pub fn new(shape: WorldShape) -> Self {
        Self {
            plutons: Lattice::new(shape, PLUTON_CELL),
            dikes: Lattice::new(shape, DIKE_CELL),
            sills: Lattice::new(shape, SILL_CELL),
        }
    }
}

impl Geology {
    pub(super) fn cell_hash(&self, salt: u64, i: i64, j: i64, k: u64) -> u64 {
        mix64(
            self.seed
                ^ salt
                ^ (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                ^ (j as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
                ^ k.wrapping_mul(0x1656_67B1_9E37_79F9),
        )
    }

    /// The strike of a boundary at a point: along it, across the gradient
    /// of a weight's distance from it.
    pub(super) fn strike(
        &self,
        elevation: &Elevation,
        x: i64,
        z: i64,
        field: &dyn Fn(&Weights) -> f32,
    ) -> (f32, f32) {
        let e = 64;
        let gx =
            field(&self.weights(elevation, x + e, z)) - field(&self.weights(elevation, x - e, z));
        let gz =
            field(&self.weights(elevation, x, z + e)) - field(&self.weights(elevation, x, z - e));
        let len = (gx * gx + gz * gz).sqrt();
        if len < 1e-3 {
            (1.0, 0.0)
        } else {
            (-gz / len, gx / len)
        }
    }

    /// The plutons of one cell (ADR-0029 §3's table): by the weights at
    /// each site, a body's rock, age, size and depth.
    fn make_plutons(&self, elevation: &Elevation, i: i64, j: i64) -> Vec<Pluton> {
        let lat = &self.intrusions().plutons;
        let mut out = Vec::new();
        let density = self.params.pluton_density;
        // Batholiths are many plutons side by side: two tries a cell.
        for k in 0..2u64 {
            let h = self.cell_hash(0x9107_0000, i, j, k);
            let (x, z) = lat.point(i, j, h);
            let w = self.weights(elevation, x, z);
            let roll = unit_f(h, 32);
            let size = unit_f(h, 48);
            let depth_roll = unit_f(mix64(h), 0);
            let pick = unit_f(mix64(h), 16);
            let arc = w.arc.max(w.island_arc);
            // (keep, rock, age, radius range, roof depth below the datum)
            let setting: Option<PlutonSetting> = if arc > 0.5 {
                let rock = if w.island_arc > w.arc {
                    if pick < 0.6 {
                        r::DIORITE
                    } else {
                        r::GRANODIORITE
                    }
                } else if pick < 0.6 {
                    r::GRANODIORITE
                } else if pick < 0.85 {
                    r::DIORITE
                } else {
                    r::GRANITE
                };
                // An arc is lifted and worn as it builds: its batholith's
                // roofs are near the ground (the Sierra Nevada's granite).
                Some((0.85, rock, Age::Orean, (350.0, 900.0), (0.0, 260.0)))
            } else if w.core > 0.5 && w.suture < 0.5 && w.continental {
                Some((0.6, r::GRANITE, Age::Orean, (250.0, 700.0), (-60.0, 220.0)))
            } else if w.old > 0.5 && w.suture < 0.5 && w.continental {
                let age = w.old_age.unwrap_or(Age::Thalassian);
                // Worn down to its roots: most of its plutons are bare.
                Some((0.5, r::GRANITE, age, (300.0, 800.0), (-120.0, 150.0)))
            } else if w.shield > 0.5 && w.continental && w.suture < 0.5 {
                // A shield's granites, the oldest crust's (granite and
                // greenstone): eroded through, the roof above the ground.
                Some((0.5, r::GRANITE, Age::Eoan, (300.0, 900.0), (-150.0, 80.0)))
            } else if k > 0 {
                // Gabbros are single bodies; batholiths are many.
                None
            } else if w.rift > 0.5 && w.continental {
                Some((0.3, r::GABBRO, Age::Orean, (150.0, 450.0), (80.0, 320.0)))
            } else if w.plume > 0.5 {
                Some((0.5, r::GABBRO, Age::Nivean, (200.0, 500.0), (120.0, 300.0)))
            } else if w.track > 0.5 && w.continental {
                Some((0.3, r::GABBRO, Age::Rhexian, (150.0, 450.0), (60.0, 300.0)))
            } else {
                None
            };
            let Some((keep, rock, age, (r0, r1), (d0, d1))) = setting else {
                continue;
            };
            if roll >= keep * density {
                continue;
            }
            let radius = lerp(r0, r1, size);
            let top = self.envelope(elevation, x, z) - lerp(d0, d1, depth_roll);
            let shape_roll = unit_f(mix64(h ^ 0x5A), 0);
            let (dir, aspect) = if arc > 0.5 {
                // Strung out along the arc, as the Sierra Nevada's are.
                (
                    self.strike(elevation, x, z, &|w| w.arc_over),
                    lerp(1.6, 3.0, shape_roll),
                )
            } else {
                let a = unit_f(mix64(h ^ 0xA5), 0) * 2.0 - 1.0;
                let b = unit_f(mix64(h ^ 0xA5), 16) * 2.0 - 1.0;
                let len = (a * a + b * b).sqrt().max(1e-3);
                ((a / len, b / len), lerp(1.0, 1.8, shape_roll))
            };
            out.push(Pluton {
                x,
                z,
                radius,
                top,
                dome: (0.15 * radius).clamp(30.0, 120.0),
                dir,
                aspect,
                rock,
                age,
            });
        }
        out
    }

    /// The dikes of one cell: swarms by setting, each true size.
    fn make_dikes(&self, elevation: &Elevation, i: i64, j: i64) -> Vec<Dike> {
        let lat = &self.intrusions().dikes;
        let density = self.params.dike_density;
        let h0 = self.cell_hash(0xD1CE_0000, i, j, 0);
        let (cx, cz) = lat.point(i, j, h0);
        let w = self.weights(elevation, cx, cz);
        let tectonics = elevation.tectonics();
        // (tries, rock, age, half-length range, strike)
        let craton = w.continental && tectonics.terranes()[w.terrane as usize].craton;
        let strike_of = |field: &dyn Fn(&Weights) -> f32| self.strike(elevation, cx, cz, field);
        let plan: Option<DikePlan> = if w.rift > 0.4 && w.continental {
            let s = strike_of(&|w| w.rift_over);
            Some((3, r::DOLERITE, Age::Orean, (200.0, 900.0), Some(s)))
        } else if w.arc > 0.4 || w.island_arc > 0.4 {
            let s = strike_of(&|w| w.arc_over);
            Some((2, r::ANDESITE, Age::Orean, (150.0, 600.0), Some(s)))
        } else if w.plume > 0.2 {
            Some((3, r::DOLERITE, Age::Nivean, (200.0, 800.0), None))
        } else if w.track > 0.4 && w.continental {
            let p =
                tectonics.plates()[tectonics.terranes()[w.terrane as usize].plate as usize].drift;
            let len = ((p.0 * p.0 + p.1 * p.1) as f32).sqrt().max(1e-6);
            let s = (p.0 as f32 / len, p.1 as f32 / len);
            Some((2, r::DOLERITE, Age::Rhexian, (300.0, 1_000.0), Some(s)))
        } else if craton && w.shield > 0.2 {
            // A giant swarm across a shield (the Mackenzie swarm): one
            // strike per continent, Ferrian.
            let c = tectonics.terranes()[w.terrane as usize]
                .continent
                .unwrap_or(0);
            let hc = mix64(self.seed ^ 0xC2A7 ^ u64::from(c));
            // A direction from the hash without trigonometry: a point
            // on the unit square's edge, normalised.
            let (a, b) = (unit_f(hc, 0) * 2.0 - 1.0, unit_f(hc, 16) * 2.0 - 1.0);
            let len = (a * a + b * b).sqrt().max(1e-3);
            Some((
                2,
                r::DOLERITE,
                Age::Ferrian,
                (500.0, 1_000.0),
                Some((a / len, b / len)),
            ))
        } else {
            None
        };
        let Some((tries, rock, age, (l0, l1), strike)) = plan else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for k in 1..=tries {
            let h = self.cell_hash(0xD1CE_0000, i, j, k);
            if unit_f(h, 48) >= 0.8 * density {
                continue;
            }
            let (x, z) = lat.point(i, j, h);
            let dir = strike.unwrap_or_else(|| {
                // Radial round the plume.
                let spot = tectonics
                    .hotspots()
                    .iter()
                    .min_by_key(|s| {
                        let dx = self.shape.delta_x(s.x, x);
                        let dz = self.shape.delta_z(s.z, z);
                        dx * dx + dz * dz
                    })
                    .copied();
                spot.map_or((1.0, 0.0), |s| {
                    let dx = self.shape.delta_x(s.x, x) as f32;
                    let dz = self.shape.delta_z(s.z, z) as f32;
                    let len = (dx * dx + dz * dz).sqrt().max(1.0);
                    (dx / len, dz / len)
                })
            });
            out.push(Dike {
                x,
                z,
                dir,
                half_len: lerp(l0, l1, unit_f(h, 32)),
                half_width: lerp(0.5, 3.0, unit_f(mix64(h), 0).powi(2)),
                rock,
                age,
            });
        }
        out
    }

    /// The sills of one cell: dolerite sheets in a rift's or a flood-basalt
    /// province's sedimentary cover (the Karoo, the Palisades).
    fn make_sills(&self, elevation: &Elevation, i: i64, j: i64) -> Vec<Sill> {
        let lat = &self.intrusions().sills;
        let h = self.cell_hash(0x5111_0000, i, j, 0);
        let (x, z) = lat.point(i, j, h);
        let w = self.weights(elevation, x, z);
        if !w.continental || unit_f(h, 32) >= 0.6 * self.params.dike_density {
            return Vec::new();
        }
        let age = if w.rift > 0.5 {
            Age::Orean
        } else if w.track > 0.4 {
            Age::Rhexian
        } else {
            return Vec::new();
        };
        let depth = lerp(15.0, 160.0, unit_f(h, 48));
        vec![Sill {
            x,
            z,
            radius: lerp(200.0, 700.0, unit_f(mix64(h), 0)),
            top: self.envelope(elevation, x, z) - depth,
            thick: lerp(3.0, 14.0, unit_f(mix64(h), 16)),
            age,
        }]
    }

    /// Every intrusion's edit to a column's units (ADR-0029 §1, step 2):
    /// plutons and their aureoles, then sills, then dikes, each cutting
    /// only what is older than itself.
    pub(super) fn intrude(&self, elevation: &Elevation, x: i64, z: i64, units: &mut Units) {
        let shape = self.shape;
        let (cx, cz) = (shape.canonical_x(x), shape.canonical_z(z));
        let intrusions = self.intrusions();
        let floor = units.bottom[units.len - 2];
        let dist = |sx: i64, sz: i64| -> (f32, f32) {
            (shape.delta_x(sx, cx) as f32, shape.delta_z(sz, cz) as f32)
        };
        // Plutons: an outline that wanders (lobes), the same at every
        // column since the noise is a function of place.
        // Worked out only for a column some pluton may reach.
        let wobble = OnceCell::new();
        let wobble = || {
            *wobble.get_or_init(|| {
                1.0 + 0.5
                    * LOBES
                    * (self.noise(elevation, x, z, &self.jitter)
                        + self.noise(elevation, x, z, &self.banding))
            })
        };
        let (pi, pj) = intrusions.plutons.cell_of(cx, cz);
        let mut plutons: Vec<Pluton> = Vec::new();
        for dj in -1..=1 {
            for di in -1..=1 {
                let sites = intrusions
                    .plutons
                    .sites(pi + di, pj + dj, |i, j| self.make_plutons(elevation, i, j));
                plutons.extend_from_slice(sites);
            }
        }
        // Older first: a younger body cuts an older one, never the reverse.
        plutons.sort_by_key(|p| p.age);
        for p in &plutons {
            let (dx, dz) = dist(p.x, p.z);
            let reach = p.radius * (1.0 + LOBES) + p.aureole();
            if dx.abs().max(dz.abs()) * p.aspect.sqrt().recip() > reach {
                continue; // beyond the outline at its farthest
            }
            let d = p.reach(dx, dz);
            if d >= reach {
                continue;
            }
            let radius = p.radius * wobble();
            let a = p.aureole();
            let body = unit(p.rock, p.age);
            if d < radius {
                let t = d / radius;
                let roof = (p.top - p.dome * t * t).round() as i64;
                edit(units, floor, roof, |u| older(u, p.age).then_some(body));
                if p.pegmatite() {
                    let shell = roof - PEGMATITE_SHELL as i64;
                    let peg = unit(r::PEGMATITE, p.age);
                    edit(units, shell, roof, |u| (*u == body).then_some(peg));
                }
                let top = roof + a.round() as i64;
                edit(units, roof, top, |u| baked(u, p.age));
            } else if d < radius + a {
                // Beside the wall: a rind to the floor, thinning outward.
                let edge = p.top - p.dome;
                let top = (edge + a * (1.0 - (d - radius) / a)).round() as i64;
                edit(units, floor, top, |u| baked(u, p.age));
            }
        }
        // Sills: sheets in sedimentary cover, thinning to their edges.
        let (si, sj) = intrusions.sills.cell_of(cx, cz);
        for dj in -1..=1 {
            for di in -1..=1 {
                let sites = intrusions
                    .sills
                    .sites(si + di, sj + dj, |i, j| self.make_sills(elevation, i, j));
                for s in sites {
                    let (dx, dz) = dist(s.x, s.z);
                    let d2 = (dx * dx + dz * dz) / (s.radius * s.radius);
                    if d2 >= 1.0 {
                        continue;
                    }
                    let thick = (s.thick * (1.0 - d2).sqrt()).round() as i64;
                    if thick < 1 {
                        continue;
                    }
                    let top = s.top.round() as i64;
                    let sheet = unit(r::DOLERITE, s.age);
                    edit(units, top - thick, top, |u| {
                        (older(u, s.age)
                            && super::rock_class(u.rock) == super::RockClass::Sedimentary)
                            .then_some(sheet)
                    });
                }
            }
        }
        // Dikes: from the floor up through everything older.
        let (di0, dj0) = intrusions.dikes.cell_of(cx, cz);
        for dj in -1..=1 {
            for di in -1..=1 {
                let sites = intrusions
                    .dikes
                    .sites(di0 + di, dj0 + dj, |i, j| self.make_dikes(elevation, i, j));
                for k in sites {
                    // The column's centre against the sheet's.
                    let (dx, dz) = dist(k.x, k.z);
                    let (dx, dz) = (dx - 0.5, dz - 0.5);
                    let along = dx * k.dir.0 + dz * k.dir.1;
                    let across = (dx * k.dir.1 - dz * k.dir.0).abs();
                    // It thins out over its last 40 blocks.
                    let taper = ((k.half_len - along.abs()) / 40.0).clamp(0.0, 1.0);
                    if across > k.half_width * taper {
                        continue;
                    }
                    let sheet = unit(k.rock, k.age);
                    edit(units, floor, i64::MAX, |u| older(u, k.age).then_some(sheet));
                }
            }
        }
    }

    pub(super) fn intrusions(&self) -> &Intrusions {
        self.intrusions.get_or_init(|| Intrusions::new(self.shape))
    }

    /// The plutons whose cells lie round a column (instruments and tests).
    pub fn plutons_near(&self, elevation: &Elevation, x: i64, z: i64) -> Vec<Pluton> {
        let lat = &self.intrusions().plutons;
        let (i, j) = lat.cell_of(self.shape.canonical_x(x), self.shape.canonical_z(z));
        let mut out = Vec::new();
        for dj in -1..=1 {
            for di in -1..=1 {
                out.extend_from_slice(
                    lat.sites(i + di, j + dj, |i, j| self.make_plutons(elevation, i, j)),
                );
            }
        }
        out
    }
}

fn unit(rock: BlockId, age: Age) -> Unit {
    Unit {
        rock,
        age,
        env: Env::Intrusive,
        protolith: rock,
        zone: Zone::Unaltered,
    }
}

/// Whether a unit is older than a body of `age`, so that it can cut it:
/// older, or of its own age and not laid down after it (lavas, flysch,
/// basement and other bodies of its age; not its age's molasse or
/// lake beds).
pub fn older(u: &Unit, age: Age) -> bool {
    u.env != Env::Deep
        && (u.age < age
            || (u.age == age
                && matches!(
                    u.env,
                    Env::DeepSea
                        | Env::Volcanic
                        | Env::Crystalline
                        | Env::OceanCrust
                        | Env::Intrusive
                )))
}

/// A unit baked by a body of `age` (ADR-0029 §4): hornfels, marble or
/// quartzite from country rock older than it and not already past the
/// aureole's grade. Bodies are not baked: their rock is already igneous.
fn baked(u: &Unit, age: Age) -> Option<Unit> {
    if !older(u, age) || u.env == Env::Intrusive || grade_of(u.rock) >= Zone::Contact.rank() {
        return None;
    }
    metamorphic_rock(u.protolith, Zone::Contact).map(|rock| Unit {
        rock,
        zone: Zone::Contact,
        ..*u
    })
}

/// Replaces, in the blocks above `lo` up to `hi`, every unit `f` gives a
/// new one for, splitting units at `lo` and `hi`. Pieces `f` made that
/// come out alike and touch are one unit. Leaves the column as it was if
/// the result would not fit.
pub fn edit(units: &mut Units, lo: i64, hi: i64, f: impl Fn(&Unit) -> Option<Unit>) {
    if hi <= lo {
        return;
    }
    let n = units.len;
    let mut unit_out = [units.unit[0]; super::MAX_UNITS];
    let mut bottom_out = [i64::MIN; super::MAX_UNITS];
    let mut len = 0usize;
    let mut last_edited = false;
    let mut overflow = false;
    let mut push = |u: Unit, bottom: i64, edited: bool, len: &mut usize| {
        if *len > 0 && edited && last_edited && unit_out[*len - 1] == u {
            bottom_out[*len - 1] = bottom;
        } else if *len < super::MAX_UNITS {
            unit_out[*len] = u;
            bottom_out[*len] = bottom;
            *len += 1;
        } else {
            overflow = true;
        }
        last_edited = edited;
    };
    for i in 0..n {
        let u = units.unit[i];
        let bottom = units.bottom[i];
        let top = if i == 0 {
            i64::MAX
        } else {
            units.bottom[i - 1]
        };
        // The part of the unit inside (lo, hi].
        let (a, b) = (bottom.max(lo), top.min(hi));
        let new = if a < b { f(&u) } else { None };
        match new {
            None => push(u, bottom, false, &mut len),
            Some(v) => {
                if top > b {
                    push(u, b, false, &mut len);
                }
                push(v, a, true, &mut len);
                if a > bottom {
                    push(u, bottom, false, &mut len);
                }
            }
        }
    }
    if !overflow {
        units.unit = unit_out;
        units.bottom = bottom_out;
        units.len = len;
    }
}
