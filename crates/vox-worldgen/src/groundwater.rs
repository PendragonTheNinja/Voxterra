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

use vox_core::BlockId;
use vox_core::registry as r;

use crate::drainage::DrainageMap;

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
}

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
        let mut path = Vec::new();
        for start in 0..n {
            let mut c = start;
            // Down the receivers until a base level or a cell already
            // known, then every cell on the way shares it.
            let level = loop {
                if base[c] != i16::MIN {
                    break base[c];
                }
                let (i, j) = (c % nx, c / nx);
                let (h, lvl, q, (ri, rj)) = d.cell(i, j);
                let next = rj * nx + ri;
                if d.is_sea(i, j) || d.is_lake(i, j) {
                    break lvl.clamp(-32_000, 32_000) as i16;
                }
                if q >= params.base_river_m3s || next == c || path.len() > n {
                    break h.clamp(-32_000, 32_000) as i16;
                }
                path.push(c);
                c = next;
            };
            base[c] = level;
            for &p in &path {
                base[p] = level;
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
