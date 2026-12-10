//! Placers (milestone 20 task 5, ADR-0032 §3): the heavy grains every
//! exposed lode sheds, carried down M14's river network and left in the
//! river gravel — gold, cassiterite ("stream tin"), garnet, and the black
//! sand of chromite and magnetite.
//!
//! Once per world, each lode that reaches the ground puts its grains into
//! the network cell it lies in, and they are followed down the receivers,
//! a share lost in every cell (gold travels far, tin little), until the
//! load is spent or the water reaches a lake or the sea, where grains
//! settle out. Each cell keeps its load of each grain and the side the
//! largest share came from. A river column's bed holds grains in
//! proportion to its cell's load, most in its lowest block, on the
//! bedrock. Above a lode there is nothing: *pan upstream until the colour
//! stops, and the lode is there*.

use std::collections::HashMap;

use vox_core::BlockId;
use vox_core::registry as r;

use crate::Generator;
use crate::drainage::{Bed, Body, DrainageMap};
use crate::elevation::mix64;
use crate::ore::{Deposit, Kind};

/// A kind of heavy grain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Grain {
    Gold,
    /// Cassiterite.
    Tin,
    Garnet,
    /// Chromite and magnetite.
    Black,
}

impl Grain {
    pub const ALL: [Grain; 4] = [Grain::Gold, Grain::Tin, Grain::Garnet, Grain::Black];

    pub fn name(self) -> &'static str {
        match self {
            Grain::Gold => "gold",
            Grain::Tin => "cassiterite",
            Grain::Garnet => "garnet",
            Grain::Black => "black sand",
        }
    }

    /// The bed block rich in it.
    pub fn block(self) -> BlockId {
        match self {
            Grain::Gold => r::GOLD_GRAVEL,
            Grain::Tin => r::TIN_GRAVEL,
            Grain::Garnet => r::GARNET_SAND,
            Grain::Black => r::BLACK_SAND,
        }
    }
}

/// The tunables (ADR-0032 §3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// The share of each grain's load carried on from a cell (128 blocks):
    /// gold, cassiterite, garnet, black sand. Half the load is gone after
    /// ~6 km for gold, garnet and black sand, ~3 for cassiterite.
    pub keep: [f32; 4],
    /// A load below this is spent.
    pub least: f32,
    /// The share of a bed's bottom block rich in a grain, per unit of load,
    /// and at most; the top block takes `top` of it.
    pub scale: f32,
    pub most: f32,
    pub top: f32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            keep: [0.985, 0.97, 0.985, 0.985],
            least: 0.05,
            scale: 0.08,
            most: 0.3,
            top: 0.4,
        }
    }
}

/// One cell's grains: each kind's load and the way to where the most of
/// it came from, a step `(di, dj)` between neighbouring cells; `(0, 0)` at
/// a source.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Load {
    pub grains: [f32; 4],
    pub from: (i8, i8),
}

/// A cell's loads while they are carried: each grain's, the largest
/// single share, and the side it came from.
type Tally = ([f32; 4], f32, (i8, i8));

/// A lode that sheds grains: where, which grain, and how much.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Source {
    pub x: i64,
    pub z: i64,
    pub grain: Grain,
    pub amount: f32,
    pub kind: Kind,
}

/// The world's placers: every cell with grains, sorted by cell.
pub struct Placers {
    nx: usize,
    cells: Vec<(u32, Load)>,
    sources: Vec<Source>,
    params: Params,
}

impl std::fmt::Debug for Placers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Placers({} sources, {} cells)",
            self.sources.len(),
            self.cells.len()
        )
    }
}

/// The grain a lode sheds, and how much for its size.
fn sheds(kind: Kind) -> Option<(Grain, f32)> {
    match kind {
        Kind::OrogenicGold | Kind::Epithermal => Some((Grain::Gold, 1.0)),
        Kind::Porphyry => Some((Grain::Gold, 0.4)),
        Kind::Greisen => Some((Grain::Tin, 1.0)),
        Kind::Kimberlite => Some((Grain::Garnet, 2.0)),
        Kind::Chromite | Kind::IronFormation => Some((Grain::Black, 0.6)),
        _ => None,
    }
}

impl Placers {
    /// Find every exposed lode and carry its grains down the network.
    pub fn build(g: &Generator, params: Params) -> Self {
        let (sx, sz) = (g.shape().size_x(), g.shape().size_z());
        let mut deposits: Vec<Deposit> = Vec::new();
        for kind in Kind::ALL.into_iter().filter(|&k| sheds(k).is_some()) {
            deposits.extend(g.ores().near_of(g, kind, 0, 0, sx, sz));
        }
        // Each once (a site near the world's edge is found on both sides),
        // in a fixed order, so the sums are the same on every run.
        deposits.sort_by_key(|d| (d.kind, d.id));
        deposits.dedup_by_key(|d| (d.kind, d.id));
        let sources: Vec<Source> = deposits
            .iter()
            .filter(|d| exposed(g, d))
            .map(|d| {
                let (grain, weight) = sheds(d.kind).expect("a shedding kind");
                Source {
                    x: (d.x as i64).rem_euclid(sx),
                    z: (d.z as i64).rem_euclid(sz),
                    grain,
                    amount: weight * (d.r as f32 / 100.0),
                    kind: d.kind,
                }
            })
            .collect();
        Self::carry(g.drainage(), sources, params)
    }

    /// Carry each source's grains down the network (the test's entry: any
    /// sources on any network).
    pub fn carry(d: &DrainageMap, sources: Vec<Source>, params: Params) -> Self {
        let (nx, nz) = d.cells();
        // Per cell: the loads, the largest single share and its side.
        let mut acc: HashMap<u32, Tally> = HashMap::new();
        for s in &sources {
            let k = s.grain as usize;
            let (mut i, mut j) = d.cell_of(s.x, s.z);
            let mut load = s.amount;
            let mut from = (0i8, 0i8);
            for _ in 0..nx * nz {
                let c = (j * nx + i) as u32;
                let e = acc.entry(c).or_insert(([0.0; 4], 0.0, (0, 0)));
                e.0[k] += load;
                if load > e.1 {
                    e.1 = load;
                    e.2 = from;
                }
                // Grains settle where the current dies: a lake or the sea.
                if d.is_sea(i, j) || d.is_lake(i, j) {
                    break;
                }
                let (_, _, _, (ri, rj)) = d.cell(i, j);
                if (ri, rj) == (i, j) {
                    break;
                }
                load *= params.keep[k];
                if load < params.least {
                    break;
                }
                // The step back upstream, across the seam too.
                let step = |a: usize, b: usize, n: usize| -> i8 {
                    let t = (a as i64 - b as i64).rem_euclid(n as i64);
                    if t == 0 {
                        0
                    } else if t == 1 {
                        1
                    } else {
                        -1
                    }
                };
                from = (step(i, ri, nx), step(j, rj, nz));
                (i, j) = (ri, rj);
            }
        }
        let mut cells: Vec<(u32, Load)> = acc
            .into_iter()
            .map(|(c, (grains, _, from))| (c, Load { grains, from }))
            .collect();
        cells.sort_unstable_by_key(|&(c, _)| c);
        Self {
            nx,
            cells,
            sources,
            params,
        }
    }

    /// The grains in a column's cell, on any lap.
    pub fn at(&self, d: &DrainageMap, x: i64, z: i64) -> Option<Load> {
        let (i, j) = d.cell_of(x, z);
        self.cell(i, j)
    }

    /// The grains in a cell.
    pub fn cell(&self, i: usize, j: usize) -> Option<Load> {
        let c = (j * self.nx + i) as u32;
        self.cells
            .binary_search_by_key(&c, |&(k, _)| k)
            .ok()
            .map(|k| self.cells[k].1)
    }

    /// Every cell with grains, `(index, load)`, sorted.
    pub fn cells(&self) -> &[(u32, Load)] {
        &self.cells
    }

    /// The lodes that shed them.
    pub fn sources(&self) -> &[Source] {
        &self.sources
    }

    pub fn params(&self) -> &Params {
        &self.params
    }

    /// The block a river's bed makes of its grains at `(x, y, z)`, `depth`
    /// blocks under the bed's top (0 or 1), if any: the bed block rich in
    /// one grain.
    pub fn block(&self, load: &Load, (x, y, z): (i64, i64, i64), depth: i64) -> Option<BlockId> {
        let p = &self.params;
        let share = if depth == 0 { p.top } else { 1.0 };
        // Within the world-size quantum: the same block on every lap.
        let (tx, tz) = (crate::geology::tile(x), crate::geology::tile(z));
        for grain in Grain::ALL {
            let chance = (load.grains[grain as usize] * p.scale).min(p.most) * share;
            if chance <= 0.0 {
                continue;
            }
            let v = mix64(
                0x91AC_E500
                    ^ ((grain as u64) << 56)
                    ^ (tx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
                    ^ (tz as u64).wrapping_mul(0x1656_67B1_9E37_79F9),
            );
            if ((v >> 11) as f64 / (1u64 << 53) as f64) < f64::from(chance) {
                return Some(grain.block());
            }
        }
        None
    }
}

/// Whether a river column's bed at this depth can hold grains: gravel or
/// sand, the top two blocks.
pub fn in_bed(body: Body, base: BlockId, depth: i64) -> bool {
    matches!(body, Body::River(Bed::Gravel | Bed::Sand))
        && (0..2).contains(&depth)
        && matches!(base, r::RIVER_GRAVEL | r::SAND)
}

/// Whether a lode reaches the ground, where water can wear it: veins and
/// pipes always do; the rest if their host is within a few blocks of it
/// at the centre.
pub(crate) fn exposed(g: &Generator, d: &Deposit) -> bool {
    match d.kind {
        Kind::OrogenicGold | Kind::Epithermal | Kind::Kimberlite => true,
        _ => {
            let (x, z) = (d.x as i64, d.z as i64);
            let h = g.surface_height(x, z);
            (h - 8..=h).any(|y| g.deposit_at(x, y, z).is_some_and(|(k, _)| k == d.kind))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vox_core::WorldShape;

    /// A real lode's train, alone on the network: the load falls with
    /// every cell downstream, and nothing lies upstream of its source or
    /// off its path (M20 criterion 5: richer upstream until the source is
    /// passed).
    #[test]
    fn a_train_fades_downstream_and_stops_at_its_source() {
        let g = Generator::new(0x7e22ac0de, WorldShape::DEFAULT);
        let d = g.drainage();
        let (nx, _) = d.cells();
        // The orogenic gold swarm of the ore tests.
        let source = Source {
            x: 39_945,
            z: 597,
            grain: Grain::Gold,
            amount: 3.0,
            kind: Kind::OrogenicGold,
        };
        let p = Placers::carry(d, vec![source], Params::default());
        // Walk the path from the source down.
        let (mut i, mut j) = d.cell_of(source.x, source.z);
        let mut path = vec![(i, j)];
        let mut last = f32::INFINITY;
        while let Some(load) = p.cell(i, j) {
            let gold = load.grains[Grain::Gold as usize];
            assert!(gold < last, "({i}, {j}): {gold} after {last}");
            assert_eq!(load.grains[Grain::Tin as usize], 0.0);
            last = gold;
            let (_, _, _, r) = d.cell(i, j);
            if r == (i, j) || path.contains(&r) {
                break;
            }
            // Each cell names the one it came from.
            if path.len() > 1 {
                let (fi, fj) = load.from;
                let back = (
                    (i as i64 + i64::from(fi)).rem_euclid(nx as i64) as usize,
                    (j as i64 + i64::from(fj)).rem_euclid(d.cells().1 as i64) as usize,
                );
                assert_eq!(back, path[path.len() - 2], "({i}, {j})");
            }
            (i, j) = r;
            path.push((i, j));
        }
        assert!(path.len() > 10, "a train of {} cells", path.len());
        for &(c, _) in p.cells() {
            let at = (c as usize % nx, c as usize / nx);
            assert!(path.contains(&at), "{at:?} is off the train");
        }
        println!("a train of {} cells, {last:.3} at its end", path.len());
    }

    /// Placer blocks lie only in a river's bed of gravel or sand, where
    /// its cell has grains; a chunk lays the same alone, after its
    /// neighbours and on the next lap; `block_at` and the LOD's top agree.
    #[test]
    fn placers_lie_in_river_beds_however_a_chunk_is_reached() {
        use vox_core::{ChunkPos, LocalPos};
        let shape = WorldShape::DEFAULT;
        let g = Generator::new(0x7e22ac0de, shape);
        let d = g.drainage();
        let (nx, _) = d.cells();
        let (cw, ch) = d.cell_blocks();
        let p = g.placers();
        let lap = shape.size_x() >> 5;
        let blocks: Vec<BlockId> = Grain::ALL.iter().map(|g| g.block()).collect();
        let mut tried = 0;
        let mut laid = [0usize; 4];
        // The richest cells of each grain, down to a few that have a river.
        for grain in Grain::ALL {
            let k = grain as usize;
            let mut rich: Vec<&(u32, Load)> = p
                .cells()
                .iter()
                .filter(|(_, l)| l.grains[k] > 0.5)
                .collect();
            rich.sort_by(|a, b| b.1.grains[k].total_cmp(&a.1.grains[k]));
            let mut found = 0;
            for &(c, _) in rich.iter().take(60) {
                let (i, j) = (*c as usize % nx, *c as usize / nx);
                let (x0, z0) = ((i as f64 * cw) as i64, (j as f64 * ch) as i64);
                // A river column in the cell.
                let Some((x, z)) = (0..cw as i64)
                    .step_by(4)
                    .flat_map(|dx| (0..ch as i64).step_by(4).map(move |dz| (x0 + dx, z0 + dz)))
                    .find(|&(x, z)| {
                        matches!(g.ground(x, z).1.body, Body::River(Bed::Gravel | Bed::Sand))
                    })
                else {
                    continue;
                };
                tried += 1;
                println!("{} at ({x}, {z})", grain.name());
                let cold = Generator::new(0x7e22ac0de, shape);
                let h = g.surface_height(x, z);
                let (cx, cz) = (x >> 5, z >> 5);
                for cy in [(h - 1) >> 5, h >> 5] {
                    let pos = ChunkPos::new(cx, cy, cz);
                    let chunk = g.generate_chunk(pos);
                    let alone = cold.generate_chunk(pos);
                    let other = g.generate_chunk(ChunkPos::new(cx + lap, cy, cz));
                    let o = pos.origin();
                    for at in LocalPos::iter() {
                        let b = chunk.get(at);
                        assert_eq!(b, alone.get(at), "{pos:?} {at:?}");
                        assert_eq!(b, other.get(at), "{pos:?} {at:?}, next lap");
                        let Some(n) = blocks.iter().position(|&q| q == b) else {
                            continue;
                        };
                        let (wx, wy, wz) = (
                            o.x + i64::from(at.x()),
                            o.y + i64::from(at.y()),
                            o.z + i64::from(at.z()),
                        );
                        let (s, w) = g.ground(wx, wz);
                        // Black sand is also a beach's (M17): only a river's
                        // counts.
                        if !matches!(w.body, Body::River(_)) {
                            assert_eq!(b, r::BLACK_SAND, "({wx}, {wy}, {wz})");
                            continue;
                        }
                        assert!(s.height - wy < 2, "({wx}, {wy}, {wz}) under the bed");
                        assert!(
                            p.at(d, wx, wz).is_some_and(|l| l.grains[n] > 0.0),
                            "({wx}, {wy}, {wz}) without grains"
                        );
                        assert_eq!(g.block_at(wx, wy, wz), b, "({wx}, {wy}, {wz})");
                        laid[n] += 1;
                    }
                }
                // The LOD's top over the chunk column, at stride 1.
                let (ox, oz) = (cx << 5, cz << 5);
                let (heights, tops, ..) = g.lod_surface(ox, oz, 1, crate::LodSampling::Exact);
                for q in 0..tops.len() {
                    let (tx, tz) = (ox + (q % 32) as i64, oz + (q / 32) as i64);
                    assert_eq!(
                        tops[q],
                        g.block_at(tx, i64::from(heights[q]), tz),
                        "({tx}, {tz})"
                    );
                }
                found += 1;
                if found == 3 {
                    break;
                }
            }
        }
        println!("{tried} river cells; laid {laid:?} (gold, tin, garnet, black)");
        assert!(laid[Grain::Gold as usize] > 0, "no gold in any bed");
        assert!(laid[Grain::Tin as usize] > 0, "no cassiterite in any bed");
    }

    /// Tool: the placer pass over every world — its time, its sources by
    /// type and its trains by grain (`cargo test -p vox-worldgen --release
    /// placer_survey -- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn placer_survey() {
        for seed in [0x7e22ac0de, 0x51DE_0001, 0x0BAD_5EED] {
            let g = Generator::new(seed, WorldShape::DEFAULT);
            g.drainage();
            let t = std::time::Instant::now();
            let p = Placers::build(&g, Params::default());
            println!(
                "seed {seed:#x}: {} sources, {} cells, {:.1} s",
                p.sources().len(),
                p.cells().len(),
                t.elapsed().as_secs_f64()
            );
            for kind in Kind::ALL.into_iter().filter(|&k| sheds(k).is_some()) {
                let n = p.sources().iter().filter(|s| s.kind == kind).count();
                println!("  {:<36} {n}", kind.name());
            }
            let (cw, _) = g.drainage().cell_blocks();
            for grain in Grain::ALL {
                let k = grain as usize;
                let cells = p.cells().iter().filter(|(_, l)| l.grains[k] > 0.0).count();
                let rich = p.cells().iter().filter(|(_, l)| l.grains[k] > 1.0).count();
                println!(
                    "  {:<12} {cells:>7} cells ({:.0} km of train), {rich} richer than 1",
                    grain.name(),
                    cells as f64 * cw / 1000.0
                );
            }
        }
    }
}
