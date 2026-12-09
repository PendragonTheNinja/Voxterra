//! Mineral systems (milestone 20, ADR-0032).
//!
//! Ore is the end of a system — a source of metal, a fluid that carries
//! it, a trap that drops it — so each deposit type is a process placed
//! only where its system can run: in its province, in its host rock, with
//! its own shape. Each type has a lattice of candidate sites, a share of
//! them kept by its abundance ([`Params`]), each kept only where its
//! setting holds at the site; a deposit is then a body in plan (a disc
//! with a ragged edge) whose blocks are chosen in the column by the beds
//! (the top of a lava flow, the top of a salt bed, the peat of a bog).
//! Inside the body a share of the host's blocks — the grade, falling off
//! toward the edge — are the ore mineral (ADR-0032 §1). All of it is a
//! function of the lattice, the seed and the stage-1 fields: a chunk finds
//! the deposits that cross it alone (ADR-0031 §6's way).
//!
//! Task 1's deposits need no new process: native copper in the tops of
//! old basalt flows, bog iron in wetlands, potash at the tops of salt
//! beds, and clinker where a coal seam near the ground once burned.

use vox_core::registry as r;
use vox_core::{BlockId, SEA_LEVEL_BLOCKS, WorldShape};

use crate::Generator;
use crate::drainage::Body;
use crate::elevation::mix64;
use crate::geology::{self, Province, Strata};

/// The deposit types (`docs/geology.md` §13).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// Metal in the bubbly tops of old basalt flows (Michigan's
    /// Keweenaw), malachite where a flow top meets the air.
    NativeCopper,
    /// Limonite crust and nodules in a wetland's peat and mud, on ground
    /// that is not limestone (Viking-age Scandinavia).
    BogIron,
    /// Sylvite, the last salt to come out of a drying sea, at the tops of
    /// rock-salt beds (the Zechstein).
    Potash,
    /// Where a coal seam near the ground caught fire, the beds over it
    /// baked brick-red (the Powder River's clinker).
    Clinker,
}

impl Kind {
    pub const ALL: [Kind; 4] = [
        Kind::NativeCopper,
        Kind::BogIron,
        Kind::Potash,
        Kind::Clinker,
    ];

    /// For maps, the readout and the assay.
    pub fn name(self) -> &'static str {
        match self {
            Kind::NativeCopper => "native copper in basalt flow tops",
            Kind::BogIron => "bog iron",
            Kind::Potash => "potash in rock salt",
            Kind::Clinker => "burnt coal seam (clinker)",
        }
    }

    /// How far below the ground at its column a deposit's body reaches,
    /// blocks: lets a chunk wholly below every body skip the lattice.
    pub fn depth(self) -> i64 {
        match self {
            Kind::NativeCopper => 160,
            Kind::BogIron => 4,
            Kind::Potash => 400,
            Kind::Clinker => 16,
        }
    }

    fn salt(self) -> u64 {
        0x0E5E_0020 ^ ((self as u64 + 1) << 40)
    }
}

/// One type's lattice and body: cell size (blocks), the share of cells
/// holding a site (its abundance), the body's radius (least, most) and
/// grade at its centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lattice {
    pub cell: i64,
    pub share: f64,
    pub radius: (f64, f64),
    pub grade: f64,
}

/// The tunables (ADR-0032 §2): each type's lattice. Every world uses
/// [`Params::default`] until world options are saved with the world
/// (`docs/geology.md` §3); abundance is the knob the reach guarantee
/// turns (§5).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    pub native_copper: Lattice,
    pub bog_iron: Lattice,
    pub potash: Lattice,
    pub clinker: Lattice,
    /// Native copper: a flood basalt's flows are this thick (least, most),
    /// and the top this many blocks of each is vesicular, the ore's host.
    pub flow: (i64, i64),
    pub flow_top: i64,
    /// The share of a flow top's outcrop stained green with malachite.
    pub stain: f64,
    /// Potash: how many blocks at the top of a salt bed.
    pub potash_top: i64,
    /// Clinker: how far above a burnt seam the beds are baked, and how
    /// near the ground the seam must come to have caught fire.
    pub bake: i64,
    pub burn_depth: i64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            native_copper: Lattice {
                cell: 1_200,
                share: 0.8,
                radius: (120.0, 260.0),
                grade: 0.06,
            },
            bog_iron: Lattice {
                cell: 160,
                share: 0.8,
                radius: (25.0, 60.0),
                grade: 0.45,
            },
            potash: Lattice {
                cell: 2_000,
                share: 0.3,
                radius: (200.0, 500.0),
                grade: 0.6,
            },
            clinker: Lattice {
                cell: 400,
                share: 0.3,
                radius: (40.0, 90.0),
                grade: 0.9,
            },
            flow: (8, 16),
            flow_top: 2,
            stain: 0.35,
            potash_top: 3,
            bake: 5,
            burn_depth: 10,
        }
    }
}

/// One deposit: its type, its centre and radius in plan, its grade at the
/// centre, and the numbers its body draws from its site.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Deposit {
    pub kind: Kind,
    pub x: f64,
    pub z: f64,
    pub r: f64,
    pub grade: f64,
    /// The site's own hash: the ragged edge, the scatter of ore blocks.
    pub id: u64,
    /// Native copper: its flows' thickness.
    pub flow: i64,
}

impl Deposit {
    /// The body's reach in plan at `(x, z)`: 0 at the centre, 1 at the
    /// ragged edge, over 1 outside.
    pub fn reach(&self, x: f64, z: f64) -> f64 {
        let (dx, dz) = (x - self.x, z - self.z);
        let d2 = dx * dx + dz * dz;
        if d2 > self.r * self.r {
            return 2.0;
        }
        // Three lobes, turned by the site: no deposit is a circle.
        let phase = (self.id >> 20) as f64 / (1u64 << 44) as f64 * std::f64::consts::TAU;
        let edge = self.r * (0.82 + 0.18 * (3.0 * dz.atan2(dx) + phase).sin());
        d2.sqrt() / edge
    }

    /// The grade at a reach: full at the centre, nothing at the edge.
    fn grade_at(&self, reach: f64) -> f64 {
        if reach >= 1.0 {
            0.0
        } else {
            self.grade * (1.0 - reach * reach)
        }
    }
}

/// A block of a column, what a deposit needs to know of it.
pub struct Here<'a> {
    pub x: i64,
    pub y: i64,
    pub z: i64,
    /// The block the generator made there before any ore.
    pub base: BlockId,
    pub strata: &'a Strata,
    /// The column's ground and its water.
    pub ground: i64,
    pub body: Body,
}

/// The mineral a type is known by: its colour on maps and in sections.
pub fn mineral(kind: Kind) -> BlockId {
    match kind {
        Kind::NativeCopper => r::NATIVE_COPPER,
        Kind::BogIron => r::LIMONITE,
        Kind::Potash => r::SYLVITE,
        Kind::Clinker => r::CLINKER,
    }
}

/// What the deposits make of a block, if any does (ADR-0032 §1–2): ore
/// replaces its host only — never water, air or a cave, never soil over a
/// crust.
pub fn ore_block<'a>(
    deposits: impl IntoIterator<Item = &'a Deposit>,
    params: &Params,
    here: &Here,
) -> Option<BlockId> {
    let (px, pz) = (here.x as f64 + 0.5, here.z as f64 + 0.5);
    for d in deposits {
        if here.y > here.ground || here.y < here.ground - d.kind.depth() {
            continue;
        }
        let reach = d.reach(px, pz);
        if reach >= 1.0 {
            continue;
        }
        if let Some(b) = body(d, params, here, reach) {
            return Some(b);
        }
    }
    None
}

/// The deposit a block is in, and its grade there: the assay's answer
/// (ADR-0032 §4). A block outside every body answers `None`, ore or not.
pub fn deposit_of<'a>(
    deposits: impl IntoIterator<Item = &'a Deposit>,
    params: &Params,
    here: &Here,
) -> Option<(Kind, f64)> {
    let (px, pz) = (here.x as f64 + 0.5, here.z as f64 + 0.5);
    deposits.into_iter().find_map(|d| {
        if here.y > here.ground || here.y < here.ground - d.kind.depth() {
            return None;
        }
        let reach = d.reach(px, pz);
        (reach < 1.0 && in_host(d, params, here)).then(|| (d.kind, d.grade_at(reach)))
    })
}

/// A hash in `[0, 1)` of a block and a deposit.
fn hash3(x: i64, y: i64, z: i64, id: u64) -> f64 {
    let v = mix64(
        id ^ (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
            ^ (z as u64).wrapping_mul(0x1656_67B1_9E37_79F9),
    );
    (v >> 11) as f64 / (1u64 << 53) as f64
}

/// Whether the block is the part of its column a deposit's body takes:
/// the host, before the grade is rolled.
fn in_host(d: &Deposit, p: &Params, h: &Here) -> bool {
    match d.kind {
        Kind::NativeCopper => {
            if h.base != r::BASALT || h.strata.rock(h.y) != r::BASALT {
                return false;
            }
            // Flows counted up from the pile's base: the top blocks of each
            // are the vesicular ones that took the copper.
            let (bottom, _) = h.strata.bed(h.y);
            let from = if bottom == i64::MIN { 0 } else { bottom };
            (h.y - from).rem_euclid(d.flow) >= d.flow - p.flow_top
        }
        Kind::BogIron => {
            matches!(h.body, Body::Wetland)
                && matches!(h.base, r::PEAT | r::MUD)
                && h.y >= h.ground - Kind::BogIron.depth()
        }
        Kind::Potash => {
            if h.base != r::ROCK_SALT {
                return false;
            }
            let (_, top) = h.strata.bed(h.y);
            top != i64::MAX && h.y > top - p.potash_top
        }
        Kind::Clinker => {
            if geology::rock_class(h.base) == geology::RockClass::Other || h.base == r::COAL {
                return false;
            }
            // A seam within `bake` under the block, its top near the ground.
            (1..=p.bake).any(|k| {
                let y = h.y - k;
                if !matches!(h.strata.rock(y), r::COAL | r::FOSSIL_COAL) {
                    return false;
                }
                let (_, top) = h.strata.bed(y);
                top >= h.ground - p.burn_depth
            })
        }
    }
}

/// The block a deposit makes of one in its host.
fn body(d: &Deposit, p: &Params, h: &Here, reach: f64) -> Option<BlockId> {
    if !in_host(d, p, h) {
        return None;
    }
    // From the deposit's centre, which is in the asking frame: the same
    // block on every lap of the world.
    let roll = hash3(
        h.x - d.x.floor() as i64,
        h.y,
        h.z - d.z.floor() as i64,
        d.id,
    );
    match d.kind {
        // Where a flow top meets the air it weathers green.
        Kind::NativeCopper if h.y >= h.ground - 1 && roll < p.stain * (1.0 - reach) => {
            Some(r::MALACHITE)
        }
        Kind::NativeCopper => (roll < d.grade_at(reach)).then_some(r::NATIVE_COPPER),
        Kind::BogIron => (roll < d.grade_at(reach)).then_some(r::LIMONITE),
        Kind::Potash => (roll < d.grade_at(reach)).then_some(r::SYLVITE),
        // Baked through near the middle, patchy toward the edge.
        Kind::Clinker => (roll < d.grade * (1.0 - reach * reach * reach)).then_some(r::CLINKER),
    }
}

/// The ore lattices of one world.
#[derive(Clone, Copy, Debug)]
pub struct Ores {
    seed: u64,
    size: (i64, i64),
    params: Params,
}

impl Ores {
    pub fn new(seed: u64, shape: WorldShape) -> Self {
        Self::with_params(seed, shape, Params::default())
    }

    pub fn with_params(seed: u64, shape: WorldShape, params: Params) -> Self {
        Self {
            seed,
            size: (shape.size_x(), shape.size_z()),
            params,
        }
    }

    pub fn params(&self) -> &Params {
        &self.params
    }

    fn lattice(&self, kind: Kind) -> &Lattice {
        match kind {
            Kind::NativeCopper => &self.params.native_copper,
            Kind::BogIron => &self.params.bog_iron,
            Kind::Potash => &self.params.potash,
            Kind::Clinker => &self.params.clinker,
        }
    }

    /// A hash in `[0, 1)` for a cell of a type's lattice (any lap).
    fn h(&self, kind: Kind, i: i64, j: i64, n: u64) -> f64 {
        let cell = self.lattice(kind).cell;
        let (nx, nz) = ((self.size.0 / cell).max(1), (self.size.1 / cell).max(1));
        let (li, lj) = (i.rem_euclid(nx) as u64, j.rem_euclid(nz) as u64);
        let v = mix64(
            self.seed ^ kind.salt() ^ (li << 32) ^ lj ^ n.wrapping_mul(0x9E37_79B9_7F4A_7C15),
        );
        (v >> 11) as f64 / (1u64 << 53) as f64
    }

    /// The deposits of every type whose bodies could reach the box of
    /// blocks `x0..x1`, `z0..z1` (any lap), in its frame.
    pub fn near(&self, g: &Generator, x0: i64, z0: i64, x1: i64, z1: i64) -> Vec<Deposit> {
        Kind::ALL
            .iter()
            .flat_map(|&k| self.near_of(g, k, x0, z0, x1, z1))
            .collect()
    }

    /// [`Self::near`] for one type.
    pub fn near_of(
        &self,
        g: &Generator,
        kind: Kind,
        x0: i64,
        z0: i64,
        x1: i64,
        z1: i64,
    ) -> Vec<Deposit> {
        let l = *self.lattice(kind);
        let (cw, ch) = (
            self.size.0 as f64 / (self.size.0 / l.cell).max(1) as f64,
            self.size.1 as f64 / (self.size.1 / l.cell).max(1) as f64,
        );
        let reach = l.radius.1;
        let i0 = ((x0 as f64 - reach) / cw).floor() as i64;
        let i1 = ((x1 as f64 + reach) / cw).floor() as i64;
        let j0 = ((z0 as f64 - reach) / ch).floor() as i64;
        let j1 = ((z1 as f64 + reach) / ch).floor() as i64;
        let mut out = Vec::new();
        for j in j0..=j1 {
            for i in i0..=i1 {
                if self.h(kind, i, j, 0) >= l.share {
                    continue;
                }
                let x = (i as f64 + 0.15 + 0.7 * self.h(kind, i, j, 1)) * cw;
                let z = (j as f64 + 0.15 + 0.7 * self.h(kind, i, j, 2)) * ch;
                let rad = l.radius.0 + (l.radius.1 - l.radius.0) * self.h(kind, i, j, 3);
                // Wholly outside the box: not asked about its setting.
                let (nx, nz) = (x.clamp(x0 as f64, x1 as f64), z.clamp(z0 as f64, z1 as f64));
                if (nx - x).powi(2) + (nz - z).powi(2) > rad * rad {
                    continue;
                }
                if !self.setting(g, kind, x as i64, z as i64) {
                    continue;
                }
                let (fl, fh) = self.params.flow;
                // The cell's own, on every lap.
                let (nx, nz) = ((self.size.0 / l.cell).max(1), (self.size.1 / l.cell).max(1));
                let id = mix64(
                    self.seed
                        ^ kind.salt()
                        ^ ((i.rem_euclid(nx) as u64) << 24)
                        ^ (j.rem_euclid(nz) as u64),
                );
                out.push(Deposit {
                    kind,
                    x,
                    z,
                    r: rad,
                    grade: l.grade * (0.7 + 0.6 * self.h(kind, i, j, 4)),
                    id,
                    flow: fl + (self.h(kind, i, j, 5) * (fh - fl + 1) as f64) as i64,
                });
            }
        }
        out
    }

    /// Whether a type's system can run at a site (ADR-0032 §2): judged
    /// once, at the site's column.
    fn setting(&self, g: &Generator, kind: Kind, x: i64, z: i64) -> bool {
        match kind {
            Kind::NativeCopper => {
                if !matches!(g.province(x, z), Province::FloodBasalt | Province::Rift) {
                    return false;
                }
                let h = g.surface_height(x, z);
                let strata = g.geology().strata(g.elevation(), x, z);
                let mut basalt = false;
                strata.runs(h - Kind::NativeCopper.depth(), h, |_, _, rock| {
                    basalt |= rock == r::BASALT;
                });
                basalt
            }
            Kind::BogIron => {
                let (s, w) = g.ground(x, z);
                if w.body != Body::Wetland || s.height <= SEA_LEVEL_BLOCKS {
                    return false;
                }
                // Iron-bearing ground: not over limestone, whose water
                // carries no iron.
                let rock = g.geology().strata(g.elevation(), x, z).rock(s.height - 8);
                !geology::is_carbonate(rock)
            }
            Kind::Potash => {
                let h = g.surface_height(x, z);
                let strata = g.geology().strata(g.elevation(), x, z);
                let mut salt = false;
                strata.runs(h - Kind::Potash.depth(), h, |_, _, rock| {
                    salt |= rock == r::ROCK_SALT;
                });
                salt
            }
            Kind::Clinker => {
                let h = g.surface_height(x, z);
                if h <= SEA_LEVEL_BLOCKS {
                    return false;
                }
                let strata = g.geology().strata(g.elevation(), x, z);
                // A seam whose top comes within reach of the air, where a
                // grass fire or a lightning strike can light it.
                let mut coal = false;
                strata.runs(h - self.params.burn_depth, h, |_, _, rock| {
                    coal |= matches!(rock, r::COAL | r::FOSSIL_COAL);
                });
                coal
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rayon::prelude::*;

    const SEEDS: [u64; 3] = [0x7e22ac0de, 0x51DE_0001, 0x0BAD_5EED];

    /// A deposit of each type in the first world, near a place the survey
    /// found one.
    fn one_of(g: &Generator, kind: Kind) -> Deposit {
        let (x, z) = match kind {
            Kind::NativeCopper => (114_019, 9_204),
            Kind::BogIron => (43_286, 1_051),
            Kind::Potash => (33_721, 1_311),
            Kind::Clinker => (34_609, 3_528),
        };
        let found = g
            .ores
            .near_of(g, kind, x - 2_000, z - 2_000, x + 2_000, z + 2_000);
        *found
            .iter()
            .min_by_key(|d| ((d.x - x as f64).abs() + (d.z - z as f64).abs()) as i64)
            .unwrap_or_else(|| panic!("no {kind:?} near ({x}, {z})"))
    }

    /// The minerals a type lays.
    fn minerals(kind: Kind) -> &'static [BlockId] {
        match kind {
            Kind::NativeCopper => &[r::NATIVE_COPPER, r::MALACHITE],
            Kind::BogIron => &[r::LIMONITE],
            Kind::Potash => &[r::SYLVITE],
            Kind::Clinker => &[r::CLINKER],
        }
    }

    /// Ore lies only in its host, in its setting (M20 criterion 3), and
    /// a chunk lays the same ore alone as after its neighbours, on another
    /// lap of the world too; `block_at` and the assay agree with it.
    #[test]
    fn ore_lies_in_its_host_however_a_chunk_is_reached() {
        use vox_core::{ChunkPos, LocalPos};
        let shape = WorldShape::DEFAULT;
        let fresh = || Generator::new(0x7e22ac0de, shape);
        let g = fresh();
        let p = *g.ores.params();
        let lap = shape.size_x() >> 5;
        for kind in Kind::ALL {
            let d = one_of(&g, kind);
            let (cx, cz) = ((d.x as i64) >> 5, (d.z as i64) >> 5);
            let h = g.surface_height(d.x as i64, d.z as i64);
            let (lo, hi) = ((h - kind.depth()) >> 5, h >> 5);
            let mut ore = 0;
            // A world that has generated nothing near: each chunk alone.
            let cold = fresh();
            for cy in lo..=hi {
                let pos = ChunkPos::new(cx, cy, cz);
                let chunk = g.generate_chunk(pos);
                if !LocalPos::iter().any(|at| minerals(kind).contains(&chunk.get(at))) {
                    continue;
                }
                let alone = cold.generate_chunk(pos);
                let other_lap = g.generate_chunk(ChunkPos::new(cx + lap, cy, cz));
                let o = pos.origin();
                for at in LocalPos::iter() {
                    let b = chunk.get(at);
                    assert_eq!(b, alone.get(at), "{kind:?} {pos:?} {at:?}");
                    assert_eq!(b, other_lap.get(at), "{kind:?} {pos:?} {at:?}, next lap");
                    if !minerals(kind).contains(&b) {
                        continue;
                    }
                    let (x, y, z) = (
                        o.x + i64::from(at.x()),
                        o.y + i64::from(at.y()),
                        o.z + i64::from(at.z()),
                    );
                    ore += 1;
                    let strata = g.geology().strata(g.elevation(), x, z);
                    let (s, w) = g.ground(x, z);
                    match kind {
                        Kind::NativeCopper => {
                            assert_eq!(strata.rock(y), r::BASALT, "({x}, {y}, {z})");
                            assert!(matches!(
                                g.province(x, z),
                                Province::FloodBasalt | Province::Rift
                            ));
                        }
                        Kind::BogIron => {
                            assert_eq!(w.body, Body::Wetland, "({x}, {y}, {z})");
                            assert!(y > s.height - 5 && y <= s.height, "({x}, {y}, {z})");
                        }
                        Kind::Potash => {
                            assert_eq!(strata.rock(y), r::ROCK_SALT, "({x}, {y}, {z})");
                            let (_, top) = strata.bed(y);
                            assert!(y > top - p.potash_top, "({x}, {y}, {z})");
                        }
                        Kind::Clinker => assert!(
                            (1..=p.bake)
                                .any(|k| matches!(strata.rock(y - k), r::COAL | r::FOSSIL_COAL)),
                            "({x}, {y}, {z})"
                        ),
                    }
                    if ore % 23 == 1 {
                        assert_eq!(g.block_at(x, y, z), b, "({x}, {y}, {z})");
                        assert_eq!(
                            g.deposit_at(x, y, z).map(|(k, _)| k),
                            Some(kind),
                            "({x}, {y}, {z})"
                        );
                    }
                }
            }
            println!("{kind:?} at ({:.0}, {:.0}): {ore} ore blocks", d.x, d.z);
            assert!(ore > 0, "{kind:?} at ({}, {}) laid nothing", d.x, d.z);
        }
    }

    /// Where an indicator is the top block, the LOD's top is full
    /// resolution's at stride 1 (M20 criterion 7).
    #[test]
    fn indicators_at_the_ground_are_the_lods_top() {
        let g = Generator::new(0x7e22ac0de, WorldShape::DEFAULT);
        let mut shown = 0;
        for kind in [Kind::BogIron, Kind::NativeCopper] {
            let d = one_of(&g, kind);
            let (ox, oz) = (((d.x as i64) >> 5) << 5, ((d.z as i64) >> 5) << 5);
            for (dx, dz) in [(-32, 0), (0, 0), (32, 0), (0, 32)] {
                let (heights, tops, ..) =
                    g.lod_surface(ox + dx, oz + dz, 1, crate::LodSampling::Exact);
                for k in 0..tops.len() {
                    let (x, z) = (ox + dx + (k % 32) as i64, oz + dz + (k / 32) as i64);
                    assert_eq!(
                        tops[k],
                        g.block_at(x, i64::from(heights[k]), z),
                        "({x}, {z})"
                    );
                    shown += usize::from(minerals(kind).contains(&tops[k]));
                }
            }
        }
        assert!(shown > 0, "no indicator at the ground");
    }

    /// Tool: every deposit type over every world (M20 criterion 2): how
    /// many, and the first few of each (`cargo test -p vox-worldgen
    /// --release ore_survey -- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn ore_survey() {
        for seed in SEEDS {
            let g = Generator::new(seed, WorldShape::DEFAULT);
            let (sx, sz) = (g.shape().size_x(), g.shape().size_z());
            let started = std::time::Instant::now();
            let tile = 4_096;
            let deposits: Vec<Deposit> = (0..(sx / tile) * (sz / tile))
                .into_par_iter()
                .flat_map_iter(|t| {
                    let (x0, z0) = ((t % (sx / tile)) * tile, (t / (sx / tile)) * tile);
                    g.ores
                        .near(&g, x0, z0, x0 + tile, z0 + tile)
                        .into_iter()
                        // Each once: the tile its centre is in.
                        .filter(move |d| {
                            (d.x as i64).rem_euclid(sx) / tile * tile == x0
                                && (d.z as i64).rem_euclid(sz) / tile * tile == z0
                        })
                })
                .collect();
            println!(
                "seed {seed:#x}: {} deposits in {:.1} s",
                deposits.len(),
                started.elapsed().as_secs_f64()
            );
            for k in Kind::ALL {
                let of: Vec<&Deposit> = deposits.iter().filter(|d| d.kind == k).collect();
                let first: Vec<(i64, i64)> = of
                    .iter()
                    .take(4)
                    .map(|d| (d.x as i64, d.z as i64))
                    .collect();
                println!("  {:<36} {:>6}  e.g. {first:?}", k.name(), of.len());
            }
        }
    }
}
