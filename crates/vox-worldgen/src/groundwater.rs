//! The water table (milestone 19 task 1, ADR-0031 §1–2).
//!
//! Groundwater stands in the rock at a surface of its own, a subdued copy
//! of the ground that meets it wherever water stands: M14's rivers, lakes
//! and sea are the table's outcrop. Under rock that lets water through
//! (an aquifer) it drains freely and lies low and flat; under tight rock
//! (an aquitard) it is held up toward the ground.
//!
//! Built from the drainage network at world creation (one level per
//! network cell, [`WaterTable::build`]) and sampled per column, so any
//! chunk can ask it alone.

use std::sync::atomic::{AtomicU8, Ordering};

use vox_core::registry as r;
use vox_core::{BlockId, WorldShape};

use crate::drainage::DrainageMap;
use crate::elevation::mix64;

/// Tunables (ADR-0031 §2): every one a world option in time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// A river carrying at least this much (m³/s) is a base level: the
    /// groundwater of every cell draining to it drains to its water.
    pub base_river_m3s: f32,
    /// How far up from its base level toward the ground the table stands
    /// under an aquifer, and under an aquitard (shares of the height).
    pub rise: (f32, f32),
}

impl Default for Params {
    fn default() -> Self {
        Self {
            base_river_m3s: 1.0,
            rise: (0.15, 0.55),
        }
    }
}

/// Whether a rock lets groundwater through (ADR-0031 §1): sandstone,
/// gravel, fractured carbonate and basalt do; shale, clay, salt and the
/// unfractured crystalline rocks hold it up. Marble is soluble but tight.
pub fn permeable(rock: BlockId) -> bool {
    matches!(
        rock,
        r::SANDSTONE
            | r::RED_SANDSTONE
            | r::CONGLOMERATE
            | r::LIMESTONE
            | r::FOSSIL_LIMESTONE
            | r::DOLOSTONE
            | r::STROMATOLITE
            | r::CHALK
            | r::FOSSIL_CHALK
            | r::TRAVERTINE
            | r::BASALT
            | r::SCORIA
            | r::PUMICE
            | r::TUFF
            | r::SAND
            | r::RED_SAND
            | r::BLACK_SAND
            | r::GRAVEL
            | r::RIVER_GRAVEL
            | r::TILL
            | r::VOLCANIC_ASH
    )
}

/// The rise of a network cell not yet asked for.
const UNKNOWN: u8 = u8::MAX;

/// The water table's network-scale fields: each cell's base level, and
/// the rise of the rock at its ground, found the first time it is asked.
pub struct WaterTable {
    params: Params,
    nx: usize,
    nz: usize,
    cell: (f64, f64),
    /// Each cell's base level, blocks.
    base: Vec<i16>,
    /// Each cell's ground, blocks: the network's eroded height.
    ground: Vec<i16>,
    /// Each cell's rise, in 254ths ([`UNKNOWN`] until asked).
    rise: Vec<AtomicU8>,
    /// Each cell's outlet: the cell whose water gave it its base level,
    /// with [`SINK`] set where the flow ends instead (a closed basin).
    outlet: Vec<u32>,
}

/// An outlet that is a closed basin's floor, not water.
const SINK: u32 = 1 << 31;

impl std::fmt::Debug for WaterTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "WaterTable({}×{} cells)", self.nx, self.nz)
    }
}

impl WaterTable {
    /// Every cell's base level: the water level of the first river of
    /// [`Params::base_river_m3s`], lake or sea its flow reaches, or its
    /// own ground where its flow ends (a closed basin's floor).
    pub fn build(d: &DrainageMap, params: Params) -> Self {
        let (nx, nz) = d.cells();
        let n = nx * nz;
        let ground: Vec<i16> = (0..n)
            .map(|c| d.cell(c % nx, c / nx).0.clamp(-32_000, 32_000) as i16)
            .collect();
        let mut base = vec![i16::MIN; n];
        let mut outlet = vec![0u32; n];
        let mut path = Vec::new();
        for start in 0..n {
            let mut c = start;
            // Down the receivers until a base level or a cell already
            // known, then every cell on the way shares it.
            let (level, out) = loop {
                if base[c] != i16::MIN {
                    break (base[c], outlet[c]);
                }
                let (i, j) = (c % nx, c / nx);
                let (h, lvl, q, (ri, rj)) = d.cell(i, j);
                let next = rj * nx + ri;
                if d.is_sea(i, j) || d.is_lake(i, j) {
                    break (lvl.clamp(-32_000, 32_000) as i16, c as u32);
                }
                if q >= params.base_river_m3s {
                    break (h.clamp(-32_000, 32_000) as i16, c as u32);
                }
                if next == c || path.len() > n {
                    break (h.clamp(-32_000, 32_000) as i16, c as u32 | SINK);
                }
                path.push(c);
                c = next;
            };
            base[c] = level;
            outlet[c] = out;
            for &p in &path {
                base[p] = level;
                outlet[p] = out;
            }
            path.clear();
        }
        Self {
            params,
            nx,
            nz,
            cell: d.cell_blocks(),
            base,
            ground,
            rise: (0..n).map(|_| AtomicU8::new(UNKNOWN)).collect(),
            outlet,
        }
    }

    pub fn params(&self) -> Params {
        self.params
    }

    /// The table at a column, blocks, before it is held to the column's
    /// own ground and water ([`crate::Generator::water_table`]): the base
    /// level and the network's ground blended between cell centres, the
    /// table the rise of the way from one to the other. `rock_at` gives the
    /// rock at a column's ground, asked once per network cell.
    pub fn level(&self, x: i64, z: i64, rock_at: impl Fn(i64, i64, i64) -> BlockId) -> f32 {
        let fx = x as f64 / self.cell.0 - 0.5;
        let fz = z as f64 / self.cell.1 - 0.5;
        let (i0, j0) = (fx.floor() as i64, fz.floor() as i64);
        let (tx, tz) = ((fx - i0 as f64) as f32, (fz - j0 as f64) as f32);
        let mut table = 0.0f32;
        for (b, wb) in [(0, 1.0 - tz), (1, tz)] {
            for (a, wa) in [(0, 1.0 - tx), (1, tx)] {
                let w = wa * wb;
                if w == 0.0 {
                    continue;
                }
                let i = (i0 + a).rem_euclid(self.nx as i64) as usize;
                let j = (j0 + b).rem_euclid(self.nz as i64) as usize;
                let c = j * self.nx + i;
                let (base, ground) = (f32::from(self.base[c]), f32::from(self.ground[c]));
                let rise = self.rise_of(c, i, j, &rock_at);
                table += w * (base + rise * (ground - base).max(0.0));
            }
        }
        table
    }

    /// A cell's rise: by the rock at its centre's ground.
    fn rise_of(
        &self,
        c: usize,
        i: usize,
        j: usize,
        rock_at: &impl Fn(i64, i64, i64) -> BlockId,
    ) -> f32 {
        let mut v = self.rise[c].load(Ordering::Relaxed);
        if v == UNKNOWN {
            let x = ((i as f64 + 0.5) * self.cell.0) as i64;
            let z = ((j as f64 + 0.5) * self.cell.1) as i64;
            let rise = if permeable(rock_at(x, z, i64::from(self.ground[c]))) {
                self.params.rise.0
            } else {
                self.params.rise.1
            };
            v = (rise.clamp(0.0, 1.0) * 254.0).round() as u8;
            self.rise[c].store(v, Ordering::Relaxed);
        }
        f32::from(v) / 254.0
    }

    /// A cell's base level, blocks.
    pub fn base(&self, i: usize, j: usize) -> i64 {
        i64::from(self.base[j * self.nx + i])
    }

    /// Where the groundwater under a column comes out (ADR-0031 §5's
    /// springs): the centre of the network cell of the river, lake or sea
    /// that sets its base level, in the column's own frame (the lap of
    /// `x`, `z`, the nearer way round), and that level. `None` where the
    /// flow ends in a closed basin instead.
    pub fn outlet(&self, x: i64, z: i64) -> Option<(f64, f64, i64)> {
        let fi = (x as f64 / self.cell.0).floor() as i64;
        let fj = (z as f64 / self.cell.1).floor() as i64;
        let (nx, nz) = (self.nx as i64, self.nz as i64);
        let c = fj.rem_euclid(nz) as usize * self.nx + fi.rem_euclid(nx) as usize;
        let out = self.outlet[c];
        if out & SINK != 0 {
            return None;
        }
        let (oi, oj) = (i64::from(out) % nx, i64::from(out) / nx);
        let nearer = |d: i64, n: i64| (d + n / 2).rem_euclid(n) - n / 2;
        let di = nearer(oi - fi.rem_euclid(nx), nx);
        let dj = nearer(oj - fj.rem_euclid(nz), nz);
        Some((
            (fi + di) as f64 * self.cell.0 + self.cell.0 / 2.0,
            (fj + dj) as f64 * self.cell.1 + self.cell.1 / 2.0,
            i64::from(self.base[out as usize]),
        ))
    }
}

/// Contact springs (milestone 19 task 3, ADR-0031 §5): where a valley
/// side cuts the base of an aquifer resting on an aquitard, and the water
/// table stands at the ground, water comes out along the contact. One
/// candidate site a lattice cell, jittered inside it so its pool never
/// reaches the next cell; [`crate::Generator`] decides whether it flows.
#[derive(Clone, Copy, Debug)]
pub struct Seeps {
    seed: u64,
    nx: i64,
    nz: i64,
    cw: f64,
    ch: f64,
}

/// Blocks per contact-spring lattice cell, roughly.
const SEEP_CELL: i64 = 160;
/// The share of cells with a candidate site.
const SEEP_SHARE: f64 = 1.0;
/// A pool's radius, blocks.
pub const SEEP_RADIUS: (f64, f64) = (1.5, 3.0);
const SEEP_SALT: u64 = 0x5EE9_0019;

/// A contact spring's candidate site: its column and pool radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeepSite {
    pub x: i64,
    pub z: i64,
    pub radius: f64,
}

impl Seeps {
    pub fn new(seed: u64, shape: WorldShape) -> Self {
        let nx = shape.cells_around_x(SEEP_CELL) as i64;
        let nz = shape.cells_around_z(SEEP_CELL) as i64;
        Self {
            seed,
            nx,
            nz,
            cw: shape.size_x() as f64 / nx as f64,
            ch: shape.size_z() as f64 / nz as f64,
        }
    }

    fn h(&self, i: i64, j: i64, n: u64) -> f64 {
        let (li, lj) = (i.rem_euclid(self.nx) as u64, j.rem_euclid(self.nz) as u64);
        let v =
            mix64(self.seed ^ SEEP_SALT ^ (li << 32) ^ lj ^ n.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        (v >> 11) as f64 / (1u64 << 53) as f64
    }

    /// A cell's candidate site, if it has one.
    fn site(&self, i: i64, j: i64) -> Option<SeepSite> {
        (self.h(i, j, 0) < SEEP_SHARE).then(|| SeepSite {
            x: ((i as f64 + 0.1 + 0.8 * self.h(i, j, 1)) * self.cw).floor() as i64,
            z: ((j as f64 + 0.1 + 0.8 * self.h(i, j, 2)) * self.ch).floor() as i64,
            radius: SEEP_RADIUS.0 + (SEEP_RADIUS.1 - SEEP_RADIUS.0) * self.h(i, j, 3),
        })
    }

    /// Every candidate site whose cell starts in `x0..x1`, `z0..z1`.
    pub fn sites_in(&self, x0: i64, z0: i64, x1: i64, z1: i64) -> Vec<SeepSite> {
        let (i0, i1) = (
            (x0 as f64 / self.cw).ceil() as i64,
            (x1 as f64 / self.cw).ceil() as i64,
        );
        let (j0, j1) = (
            (z0 as f64 / self.ch).ceil() as i64,
            (z1 as f64 / self.ch).ceil() as i64,
        );
        (j0..j1)
            .flat_map(|j| (i0..i1).map(move |i| (i, j)))
            .filter_map(|(i, j)| self.site(i, j))
            .collect()
    }

    /// The site whose pool or rim may hold the column `(x, z)`, in its
    /// frame: within its radius plus one.
    pub fn site_near(&self, x: i64, z: i64) -> Option<SeepSite> {
        let i = (x as f64 / self.cw).floor() as i64;
        let j = (z as f64 / self.ch).floor() as i64;
        let site = self.site(i, j)?;
        let reach = site.radius + 1.5;
        let (dx, dz) = ((x - site.x) as f64, (z - site.z) as f64);
        (dx * dx + dz * dz <= reach * reach).then_some(site)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aquifers_and_aquitards() {
        for rock in [r::SANDSTONE, r::LIMESTONE, r::BASALT, r::GRAVEL] {
            assert!(permeable(rock), "{rock:?}");
        }
        for rock in [r::SHALE, r::GRANITE, r::ROCK_SALT, r::MARBLE, r::CLAY] {
            assert!(!permeable(rock), "{rock:?}");
        }
    }
}
