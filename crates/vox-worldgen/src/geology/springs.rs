//! Hot springs and fumaroles (M17 task 4, ADR-0029 §6).
//!
//! Where the crust is hot: on a volcano's summit and flanks, in a
//! caldera, and along a continental rift's faults. A hot spring is a small
//! pool with an apron of what its water drops as it cools: travertine
//! where it rose through carbonate, siliceous sinter where it did not
//! (volcanic ground, a rift's granite). On a slope the apron steps down in
//! terraces, each holding its own shallow pool (Pamukkale, Mammoth). A
//! fumarole is a crust of sulphur round a vent. True size: a few blocks
//! to a few tens.
//!
//! Vents are kept on one lattice of small cells, each worked out on first
//! use from the volcanoes round it and its own rift draws, so a column asks
//! at most nine cells. The generator does the rest (`Generator::vent`): a
//! spring's level is its vent's ground, which only the generator knows.

use vox_core::BlockId;
use vox_core::registry as r;

use super::Geology;
use super::intrusions::{Lattice, lerp, unit_f};
use super::volcanoes::{Kind, Setting, Volcano};
use crate::elevation::{Elevation, mix64};

/// The lattice's cell, blocks: small, so a column's nine cells hold few
/// vents.
const VENT_CELL: i64 = 512;

/// The farthest any vent reaches, blocks: a spring's widest apron.
const MAX_REACH: i64 = 19;

/// Rift springs: draws a cell, and the share kept where a rift is.
const RIFT_DRAWS: u64 = 2;
const RIFT_KEEP: f32 = 0.35;

/// Blocks below a spring's vent its water is taken to have risen
/// through: carbonate within this makes travertine.
const CARBONATE_REACH: i64 = 160;

/// What comes out of a vent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VentKind {
    HotSpring,
    Fumarole,
}

/// Where a vent's heat comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VentSetting {
    Volcano,
    Rift,
}

/// One hot spring or fumarole.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vent {
    pub x: i64,
    pub z: i64,
    pub kind: VentKind,
    pub setting: VentSetting,
    /// A spring's pool radius, or a fumarole's crust's, blocks.
    pub size: f32,
    /// How far it reaches: a spring's apron, blocks.
    pub reach: f32,
    /// A spring's pool's depth, blocks.
    pub depth: i64,
    /// What it lays: travertine, sinter or sulphur.
    pub deposit: BlockId,
}

/// One world's vents.
#[derive(Debug)]
pub struct Springs {
    vents: Lattice<Vent>,
}

impl Springs {
    pub fn new(shape: vox_core::WorldShape) -> Self {
        Self {
            vents: Lattice::new(shape, VENT_CELL),
        }
    }
}

/// A random direction from a hash, without `sin`/`cos` (the platform's,
/// as `powf` is): a point in the square, kept inside the circle.
fn direction(mut h: u64) -> (f32, f32) {
    for _ in 0..8 {
        let ux = unit_f(h, 0) * 2.0 - 1.0;
        let uz = unit_f(h, 16) * 2.0 - 1.0;
        let l2 = ux * ux + uz * uz;
        if (0.04..=1.0).contains(&l2) {
            let l = l2.sqrt();
            return (ux / l, uz / l);
        }
        h = mix64(h ^ 0xD1CE);
    }
    (1.0, 0.0)
}

impl Geology {
    pub(super) fn springs(&self) -> &Springs {
        self.springs.get_or_init(|| Springs::new(self.shape))
    }

    /// A volcano's vents (before the cell they fall in is decided), each a
    /// pure function of the volcano: fumaroles round its summit or in its
    /// caldera, hot springs low on its flanks or on a caldera's floor.
    /// Extinct volcanoes along a track and monogenetic cinder cones have
    /// none.
    fn volcano_vents(&self, vol: &Volcano) -> Vec<Vent> {
        let mut h = mix64(
            self.seed
                ^ 0x5B21_6000
                ^ (vol.x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                ^ (vol.z as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F),
        );
        let mut next = || {
            h = mix64(h.wrapping_add(0x6A09_E667_F3BC_C909));
            h
        };
        // (kind, count, distance from the centre as a range, blocks)
        let (c, rad) = (vol.crater, vol.radius);
        let plan: [(VentKind, u32, f32, f32); 2] = match (vol.kind, vol.setting) {
            (Kind::CinderCone, _) | (_, Setting::Track) => return Vec::new(),
            (Kind::Stratovolcano, _) => [
                (
                    VentKind::Fumarole,
                    2 + (next() % 3) as u32,
                    0.5 * c,
                    2.6 * c,
                ),
                (
                    VentKind::HotSpring,
                    (next() % 3) as u32,
                    0.45 * rad,
                    0.85 * rad,
                ),
            ],
            (Kind::Caldera, _) => [
                (
                    VentKind::Fumarole,
                    1 + (next() % 3) as u32,
                    0.2 * c,
                    0.95 * c,
                ),
                (
                    VentKind::HotSpring,
                    2 + (next() % 4) as u32,
                    0.25 * c,
                    1.6 * c,
                ),
            ],
            (Kind::Shield, _) => [
                (
                    VentKind::Fumarole,
                    1 + (next() % 2) as u32,
                    1.0 * c,
                    2.5 * c,
                ),
                (
                    VentKind::HotSpring,
                    (next() % 2) as u32,
                    0.3 * rad,
                    0.7 * rad,
                ),
            ],
            (Kind::LavaDome, _) => [
                (VentKind::Fumarole, 1, 0.0, 0.25 * rad),
                (VentKind::HotSpring, 0, 0.0, 0.0),
            ],
        };
        let mut out = Vec::new();
        for (kind, n, near, far) in plan {
            for _ in 0..n {
                let (ux, uz) = direction(next());
                let k = next();
                let d = lerp(near, far, unit_f(k, 0));
                let x = vol.x + (ux * d).round() as i64;
                let z = vol.z + (uz * d).round() as i64;
                out.push(self.vent(kind, VentSetting::Volcano, x, z, k));
            }
        }
        out
    }

    /// A vent's shape from its draws, and its deposit from its kind.
    fn vent(&self, kind: VentKind, setting: VentSetting, x: i64, z: i64, k: u64) -> Vent {
        let (a, b) = (unit_f(k, 16), unit_f(k, 32));
        match kind {
            VentKind::Fumarole => {
                let size = lerp(1.5, 4.0, a);
                Vent {
                    x,
                    z,
                    kind,
                    setting,
                    size,
                    reach: size * 1.3,
                    depth: 0,
                    deposit: r::SULPHUR,
                }
            }
            VentKind::HotSpring => Vent {
                x,
                z,
                kind,
                setting,
                size: lerp(1.5, 3.5, a),
                reach: lerp(8.0, 18.0, b), // under MAX_REACH
                depth: 1 + ((k >> 48) & 1) as i64,
                deposit: r::SINTER, // until the cell decides from its rock
            },
        }
    }

    /// The deposit a spring at `(x, z)` lays: travertine where carbonate
    /// lies within [`CARBONATE_REACH`] below its ground, sinter elsewhere.
    pub fn spring_deposit(&self, elevation: &Elevation, x: i64, z: i64) -> BlockId {
        let base = elevation.surface(x, z).height;
        let top = base
            + self
                .cone(elevation, x, z, base)
                .map_or(0, |c| c.add.round() as i64);
        let strata = self.strata(elevation, x, z);
        let mut carbonate = false;
        strata.runs(top - CARBONATE_REACH, top, |_, _, rock| {
            carbonate |= is_carbonate(rock);
        });
        if carbonate { r::TRAVERTINE } else { r::SINTER }
    }

    /// The vents whose sites fall in cell `(i, j)`.
    fn make_vents(&self, elevation: &Elevation, i: i64, j: i64) -> Vec<Vent> {
        let lat = &self.springs().vents;
        let (cx, cz) = lat.centre(i, j);
        let mine = |x: i64, z: i64| {
            lat.cell_of(self.shape.canonical_x(x), self.shape.canonical_z(z)) == (i, j)
        };
        let mut out: Vec<Vent> = Vec::new();
        for vol in self.volcanoes_near(elevation, cx, cz) {
            out.extend(
                self.volcano_vents(&vol)
                    .into_iter()
                    .filter(|v| mine(v.x, v.z)),
            );
        }
        // Along a continental rift's faults.
        for k in 0..RIFT_DRAWS {
            let h = self.cell_hash(0x5B21_7000, i, j, k);
            if unit_f(h, 32) >= RIFT_KEEP {
                continue;
            }
            let (x, z) = lat.point(i, j, h);
            let w = self.weights(elevation, x, z);
            if w.rift > 0.5 && w.continental {
                out.push(self.vent(VentKind::HotSpring, VentSetting::Rift, x, z, mix64(h)));
            }
        }
        for v in &mut out {
            if v.kind == VentKind::HotSpring {
                v.deposit = self.spring_deposit(elevation, v.x, v.z);
            }
        }
        out
    }

    /// The vent that reaches a column, and its distance: the nearest. A
    /// spring's distance is in its apron's lobed frame; a fumarole's crust
    /// has a ragged edge.
    pub fn vent_at(&self, elevation: &Elevation, x: i64, z: i64) -> Option<(Vent, f32)> {
        let shape = self.shape;
        let (cx, cz) = (shape.canonical_x(x), shape.canonical_z(z));
        let lat = &self.springs().vents;
        // Only the cells within a vent's reach: almost always just one.
        let (i0, j0) = lat.cell_of(cx - MAX_REACH, cz - MAX_REACH);
        let (i1, j1) = lat.cell_of(cx + MAX_REACH, cz + MAX_REACH);
        let (nx, nz) = lat.cells();
        let mut best: Option<(Vent, f32)> = None;
        for dj in 0..=(j1 - j0).rem_euclid(nz) {
            for di in 0..=(i1 - i0).rem_euclid(nx) {
                for v in lat.sites(i0 + di, j0 + dj, |i, j| self.make_vents(elevation, i, j)) {
                    let dx = shape.delta_x(v.x, cx) as f32;
                    let dz = shape.delta_z(v.z, cz) as f32;
                    if dx.abs() >= v.reach || dz.abs() >= v.reach {
                        continue;
                    }
                    let d = (dx * dx + dz * dz).sqrt();
                    let (d, reach) = match v.kind {
                        // Measured in the apron's own frame: lobed, so its
                        // terraces are not circles.
                        VentKind::HotSpring => (d / lobes(v, dx, dz, d), v.reach),
                        VentKind::Fumarole => {
                            let n = unit_f(mix64(self.seed ^ 0xF0_3A01 ^ cell_key(cx, cz)), 0);
                            (d, v.size * (0.7 + 0.6 * n))
                        }
                    };
                    if d < reach && best.is_none_or(|(_, bd)| d < bd) {
                        best = Some((*v, d));
                    }
                }
            }
        }
        best
    }

    /// Every vent in the world (instruments, tests).
    pub fn all_vents(&self, elevation: &Elevation) -> Vec<Vent> {
        let lat = &self.springs().vents;
        let (nx, nz) = lat.cells();
        let mut out = Vec::new();
        for j in 0..nz {
            for i in 0..nx {
                out.extend_from_slice(lat.sites(i, j, |i, j| self.make_vents(elevation, i, j)));
            }
        }
        out
    }
}

/// A spring apron's stretch toward `(dx, dz)` (at `d`), within ±18%: a
/// first and a second harmonic of the direction from the vent's own hash,
/// with no trigonometry.
fn lobes(v: &Vent, dx: f32, dz: f32, d: f32) -> f32 {
    if d < 1.0 {
        return 1.0;
    }
    let (ux, uz) = (dx / d, dz / d);
    let h = mix64((v.x as u64) ^ (v.z as u64).rotate_left(29) ^ 0x10BE);
    let c = |s: u32| unit_f(h, s) * 2.0 - 1.0;
    1.0 + 0.1 * (c(0) * ux + c(16) * uz)
        + 0.08 * (c(32) * (ux * ux - uz * uz) + c(48) * 2.0 * ux * uz)
}

fn cell_key(x: i64, z: i64) -> u64 {
    (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (z as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
}

/// Limestone, dolostone, chalk and marble: rock hot water dissolves and
/// drops again as travertine.
pub fn is_carbonate(rock: BlockId) -> bool {
    matches!(
        rock,
        r::LIMESTONE | r::FOSSIL_LIMESTONE | r::DOLOSTONE | r::CHALK | r::FOSSIL_CHALK | r::MARBLE
    )
}
