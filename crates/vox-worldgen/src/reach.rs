//! The reach guarantee (M20 criterion 6, `docs/geology.md` §13,
//! ADR-0032 §5): from any spawn, how far to the nearest of each thing a
//! player needs, at the ground. A ceiling over many seeds and spawns,
//! not a distance anyone must walk.
//!
//! "At the ground" is what a player can find without a mine: a stratum
//! within [`DIG`] blocks of the surface (a valley side, a pit), a lode
//! whose body reaches that close, or a placer a pan finds.

use crate::Generator;
use crate::ore::{Deposit, Kind};
use crate::placer::Grain;
use rayon::prelude::*;
use vox_core::registry as r;
use vox_core::{BlockId, SEA_LEVEL_BLOCKS};

/// How deep a player digs or a valley side shows.
pub(crate) const DIG: i64 = 6;

/// Ground sprint (CLAUDE.md), blocks per minute.
pub(crate) const SPRINT_PER_MIN: f64 = 5.612 * 60.0;

/// What a player needs, by the stage that needs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Need {
    /// Stone to knap: flint in chalk, chert, obsidian.
    ToolStone,
    /// Clay, for pots and moulds.
    Clay,
    /// A first metal without a furnace: native copper or bog iron.
    FirstMetal,
    Copper,
    Tin,
    Iron,
    Coal,
    Gold,
    /// Diamond or garnet.
    Gems,
    /// Chromium, lead–zinc, nickel, aluminium.
    Industrial,
}

impl Need {
    pub(crate) const ALL: [Need; 10] = [
        Need::ToolStone,
        Need::Clay,
        Need::FirstMetal,
        Need::Copper,
        Need::Tin,
        Need::Iron,
        Need::Coal,
        Need::Gold,
        Need::Gems,
        Need::Industrial,
    ];

    /// The ceiling, in minutes of ground sprint (§13).
    pub(crate) fn minutes(self) -> f64 {
        match self {
            Need::ToolStone | Need::Clay | Need::FirstMetal => 10.0,
            Need::Copper | Need::Tin => 45.0,
            Need::Iron | Need::Coal => 60.0,
            Need::Gold | Need::Gems | Need::Industrial => 180.0,
        }
    }

    /// The lodes that serve it.
    fn kinds(self) -> &'static [Kind] {
        match self {
            Need::ToolStone | Need::Clay => &[],
            Need::FirstMetal => &[Kind::NativeCopper, Kind::BogIron],
            Need::Copper => &[
                Kind::NativeCopper,
                Kind::Porphyry,
                Kind::Skarn,
                Kind::Vms,
                Kind::SedimentCopper,
            ],
            Need::Tin => &[Kind::Greisen],
            Need::Iron => &[Kind::BogIron, Kind::IronFormation],
            Need::Coal => &[Kind::Clinker],
            Need::Gold => &[Kind::OrogenicGold, Kind::Epithermal],
            Need::Gems => &[Kind::Kimberlite],
            Need::Industrial => &[Kind::Chromite, Kind::Mvt, Kind::Laterite],
        }
    }

    /// The placer grains that serve it.
    fn grains(self) -> &'static [Grain] {
        match self {
            Need::Tin => &[Grain::Tin],
            Need::Gold => &[Grain::Gold],
            Need::Gems => &[Grain::Garnet],
            _ => &[],
        }
    }

    /// The strata that serve it, within [`DIG`] of the ground.
    fn rocks(self) -> &'static [BlockId] {
        match self {
            Need::ToolStone => &[r::CHALK, r::FOSSIL_CHALK, r::CHERT, r::OBSIDIAN],
            Need::Clay => &[r::CLAY],
            Need::Coal => &[r::COAL, r::FOSSIL_COAL],
            _ => &[],
        }
    }
}

/// The distance, in blocks, from `(x, z)` to the nearest source of
/// `need` within `limit`; `None` if there is none that near.
pub(crate) fn nearest(g: &Generator, need: Need, x: i64, z: i64, limit: i64) -> Option<f64> {
    let shape = g.shape();
    let dist = |px: i64, pz: i64| -> f64 {
        let (dx, dz) = (shape.delta_x(x, px), shape.delta_z(z, pz));
        ((dx * dx + dz * dz) as f64).sqrt()
    };
    let mut best = f64::INFINITY;
    // Lodes: the lattices over the box, each body that reaches the ground.
    for &kind in need.kinds() {
        let mut found: Vec<Deposit> =
            g.ores()
                .near_of(g, kind, x - limit, z - limit, x + limit, z + limit);
        found.sort_by(|a, b| dist(a.x as i64, a.z as i64).total_cmp(&dist(b.x as i64, b.z as i64)));
        for d in found {
            let at = dist(d.x as i64, d.z as i64);
            if at >= best {
                break;
            }
            if crate::placer::exposed(g, &d) {
                best = at;
            }
        }
    }
    // Placers: any cell whose load a pan finds.
    if !need.grains().is_empty() {
        let placers = g.placers();
        let dr = g.drainage();
        let (nx, _) = dr.cells();
        let (cx, cz) = dr.cell_blocks();
        for &(c, load) in placers.cells() {
            if need
                .grains()
                .iter()
                .all(|&k| load.grains[k as usize] < placers.params().least)
            {
                continue;
            }
            let (i, j) = (c as usize % nx, c as usize / nx);
            let at = dist(
                ((i as f64 + 0.5) * cx) as i64,
                ((j as f64 + 0.5) * cz) as i64,
            );
            best = best.min(at);
        }
    }
    // Strata and lake clay: a grid over the box, rings outward.
    if !need.rocks().is_empty() {
        let step = (limit / 96).clamp(32, 256);
        let n = limit / step;
        let mut cells: Vec<(i64, i64, f64)> = (-n..=n)
            .flat_map(|i| (-n..=n).map(move |k| (x + i * step, z + k * step)))
            .map(|(px, pz)| (px, pz, dist(px, pz)))
            .filter(|&(_, _, d)| d <= limit as f64 && d < best)
            .collect();
        cells.sort_by(|a, b| a.2.total_cmp(&b.2));
        // In rings of a few hundred, so the nearest find stops the search.
        for ring in cells.chunks(512) {
            if ring[0].2 >= best {
                break;
            }
            let hit = ring
                .par_iter()
                .filter(|&&(px, pz, _)| holds(g, need, px, pz))
                .map(|&(_, _, d)| d)
                .reduce(|| f64::INFINITY, f64::min);
            best = best.min(hit);
        }
    }
    (best <= limit as f64).then_some(best)
}

/// Whether a column holds a stratum source of `need` within reach.
fn holds(g: &Generator, need: Need, x: i64, z: i64) -> bool {
    if need == Need::Clay {
        let d = g.drainage();
        let (i, j) = d.cell_of(x, z);
        if d.is_lake(i, j) {
            return true;
        }
    }
    let h = g.surface_height(x, z);
    if h <= SEA_LEVEL_BLOCKS {
        return false;
    }
    let mut hit = false;
    g.geology()
        .strata(g.elevation(), x, z)
        .runs(h - DIG, h, |_, _, rock| hit |= need.rocks().contains(&rock));
    hit
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elevation::mix64;
    use vox_core::WorldShape;

    /// Land spawns, scattered by hash.
    fn spawns(g: &Generator, n: usize) -> Vec<(i64, i64)> {
        let (sx, sz) = (g.shape().size_x(), g.shape().size_z());
        let mut out = Vec::new();
        let mut k = 0u64;
        while out.len() < n {
            let h = mix64(g.seed() ^ k.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            k += 1;
            let (x, z) = ((h % sx as u64) as i64, ((h >> 32) % sz as u64) as i64);
            if g.surface_height(x, z) > SEA_LEVEL_BLOCKS {
                out.push((x, z));
            }
        }
        out
    }

    /// Prints the nearest of every need from spawns over several worlds,
    /// in minutes of ground sprint, against each need's ceiling. Release:
    /// `cargo test -p vox-worldgen --release reach_survey -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn reach_survey() {
        for seed in 0..3u64 {
            let g = Generator::new(
                seed.wrapping_mul(0x0051_7CC1_B727) ^ 0x000B_103E,
                WorldShape::DEFAULT,
            );
            let t = std::time::Instant::now();
            g.placers();
            println!("seed {:#x}: placers in {:?}", g.seed(), t.elapsed());
            let mut worst = [0.0f64; Need::ALL.len()];
            let mut misses = [0u32; Need::ALL.len()];
            for (x, z) in spawns(&g, 12) {
                let mut line = format!("  ({x:>6},{z:>6})");
                for (n, need) in Need::ALL.into_iter().enumerate() {
                    let limit = (need.minutes() * 2.0 * SPRINT_PER_MIN) as i64;
                    let m = nearest(&g, need, x, z, limit).map(|d| d / SPRINT_PER_MIN);
                    match m {
                        Some(m) => {
                            worst[n] = worst[n].max(m);
                            if m > need.minutes() {
                                misses[n] += 1;
                            }
                            line += &format!(" {:?}={m:.0}", need);
                        }
                        None => {
                            worst[n] = f64::INFINITY;
                            misses[n] += 1;
                            line += &format!(" {:?}=-", need);
                        }
                    }
                }
                println!("{line}");
            }
            for (n, need) in Need::ALL.into_iter().enumerate() {
                println!(
                    "  {:?}: worst {:.0} min (ceiling {}), {} over",
                    need,
                    worst[n],
                    need.minutes(),
                    misses[n]
                );
            }
        }
    }
}
