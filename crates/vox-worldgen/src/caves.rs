//! Solution caves (milestone 19 task 2, ADR-0031 §3–4).
//!
//! Rainwater, made acid by the soil, opens joints and bedding planes in
//! soluble rock on its way down to the water table and out to a spring.
//! Where the table stands a long time it cuts gently sloping passages
//! along itself; when the valley deepens and the table drops, those are
//! left dry above as a *level*, and a new one forms below. Shafts come
//! down from the sinkholes at the surface; chambers open where passages
//! meet.
//!
//! Here: a lattice of cells, each with one column where its nodes stand,
//! one node per level: level 0 at the present water table, levels 1–3 at
//! shares of the way from it up to the ground (the tables of old, higher
//! base levels). Passages join a node to the same level's node in a
//! neighbouring cell, by a hashed choice of neighbours, so systems
//! branch; climbs join one level to the next in a cell; chambers open at
//! nodes three or more passages meet; shafts come up to dolines. Every
//! shape is a capsule (a chamber is one with its ends together), and a
//! block is carved only where it is inside one and its rock is soluble,
//! so passages follow the beds. All of it is a function of the lattice and
//! the stage-1 fields: a chunk finds the shapes that cross it alone.

use vox_core::registry as r;
use vox_core::{BlockId, WorldShape};

use crate::elevation::mix64;
use crate::landform::KarstForm;
use crate::{Generator, climate};

/// Whether a part of a cave may be carved in a rock: lava tubes in
/// basalt; rock shelters in rock softer than a resistant bed (and not
/// loose sediment); the rest where water dissolves it.
pub fn carves(part: Part, rock: BlockId) -> bool {
    match part {
        Part::LavaTube => rock == r::BASALT,
        // The roof fell, whatever it was made of.
        Part::Collapse => true,
        Part::Breakdown => false,
        Part::RockShelter => {
            let e = crate::geology::erodibility(rock, 1.0);
            e > crate::drainage::RESISTANT && e < 4.0
        }
        _ => soluble(rock),
    }
}

/// Whether the block at `p`, of `rock`, is cut by these shapes: inside
/// one that carves its rock, and in no breakdown heap.
pub fn carved<'a>(
    shapes: impl Iterator<Item = &'a Shape> + Clone,
    p: [f64; 3],
    rock: BlockId,
) -> bool {
    !shapes
        .clone()
        .any(|s| s.part == Part::Breakdown && s.contains(p))
        && shapes
            .into_iter()
            .any(|s| s.contains(p) && carves(s.part, rock))
}

/// The eight directions a site looks along, unit steps.
const EIGHT: [(f64, f64); 8] = {
    const D: f64 = std::f64::consts::FRAC_1_SQRT_2;
    [
        (1.0, 0.0),
        (D, D),
        (0.0, 1.0),
        (-D, D),
        (-1.0, 0.0),
        (-D, -D),
        (0.0, -1.0),
        (D, -D),
    ]
};

/// Whether water dissolves caves out of a rock (`docs/geology.md` §11):
/// limestone, dolostone and marble; gypsum and salt.
pub fn soluble(rock: BlockId) -> bool {
    matches!(
        rock,
        r::LIMESTONE
            | r::FOSSIL_LIMESTONE
            | r::DOLOSTONE
            | r::STROMATOLITE
            | r::MARBLE
            | r::GYPSUM
            | r::ROCK_SALT
    )
}

/// Levels: the present water table's, and three older ones above it.
pub const LEVELS: usize = 4;
/// Blocks per lattice cell (roughly; the lattice tiles with the world).
const CELL: i64 = 96;
/// The former levels' heights: shares of the way from the present table
/// up to the ground at a node.
const SHARES: [f64; LEVELS - 1] = [0.25, 0.5, 0.75];
/// The present level's node stands this far over the table: its passages'
/// floors are a block under it ([`Caves::passage`]), so they carry a
/// stream a block or two deep and their roofs are dry.
const LEVEL0_LIFT: f64 = 0.0;
/// How wet (rain over Köppen's aridity threshold) a site must be for
/// caves, from nothing to the full share of nodes.
const WET: (f32, f32) = (0.6, 1.6);
/// A cell's passages to its neighbours: offset, and the share of them
/// built where both nodes exist. A cell owns those toward higher `i`
/// (and the straight one toward higher `j`), so each is built once.
const EDGES: [(i64, i64, f64); 4] = [(1, 0, 0.5), (0, 1, 0.5), (1, 1, 0.18), (1, -1, 0.18)];
/// The share of cells with nodes at two neighbouring levels where a climb
/// joins them.
const CLIMB: f64 = 0.4;
/// A passage's half-width, blocks, and its half-height as a share of
/// that: phreatic tubes round, bedding-plane passages flattened.
const RADIUS: (f64, f64) = (1.3, 6.0);
const FLAT: (f64, f64) = (0.5, 0.9);
/// How far a passage bends from the straight line, a share of its length.
const WOBBLE: f64 = 0.22;
/// A chamber's half-width, blocks, and its half-height as a share.
const CHAMBER: (f64, f64) = (8.0, 26.0);
const CHAMBER_FLAT: f64 = 0.35;
/// The least roof a chamber keeps; under it, the roof has fallen in.
const ROOF_MIN: f64 = 6.0;
/// A shaft's radius (how many there are is [`Params::shaft_share`]).
const SHAFT_RADIUS: (f64, f64) = (1.3, 2.6);
/// Karst springs (task 3): how far a node's own passage may reach to the
/// river, lake or sea that sets its base level, blocks, and the passage's
/// half-width.
const SPRING_REACH: f64 = 320.0;
const SPRING_RADIUS: (f64, f64) = (1.5, 3.0);
/// Lava tubes (task 4): where on a shield's flanks they start and end (shares of its radius), their half-width, the rock
/// over their roofs, and how far each segment of one turns, radians.
const TUBE_START: f64 = 0.06;
const TUBE_END: (f64, f64) = (0.4, 0.8);
const TUBE_RADIUS: (f64, f64) = (1.5, 4.5);
const TUBE_COVER: (f64, f64) = (1.0, 8.0);
const TUBE_SEGMENTS: usize = 24;
const TUBE_TURN: f64 = 0.35;
/// Rock shelters (task 5): a lattice of candidate sites, and a shelter's
/// depth into the hill, height and length along the cliff.
const SHELTER_CELL: i64 = 40;
const SHELTER_DEPTH: f64 = 3.0;
const SHELTER_HEIGHT: (f64, f64) = (1.5, 2.5);
const SHELTER_LENGTH: (f64, f64) = (8.0, 22.0);
const SALT: u64 = 0xCA7E_0019;
const TUBE_SALT: u64 = 0x7B0E_0019;

/// What part of a system a shape is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Passage,
    Chamber,
    Shaft,
    /// The present level's way out to its spring (task 3).
    Spring,
    /// A lava tube under a basalt shield's flank (task 4).
    LavaTube,
    /// A rock shelter: soft rock worn back under a hard bed in a cliff
    /// (task 5).
    RockShelter,
    /// A chamber's fallen roof: the throat from the chamber up through
    /// every bed over it to the sky, a collapse doline (or a cenote,
    /// where the chamber floods).
    Collapse,
    /// The fallen rock heaped on a collapsed chamber's floor: no block in
    /// it is carved, whatever else would carve it.
    Breakdown,
}

impl Part {
    pub fn name(self) -> &'static str {
        match self {
            Part::Passage => "passage",
            Part::Chamber => "chamber",
            Part::Shaft => "shaft",
            Part::Spring => "spring passage",
            Part::LavaTube => "lava tube",
            Part::RockShelter => "rock shelter",
            Part::Collapse => "collapse doline",
            Part::Breakdown => "breakdown",
        }
    }
}

/// A capsule stretched in y: the points within `rh` of the segment `a`–`b`
/// once heights are scaled by `rh / rv`. A chamber's ends coincide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub a: [f64; 3],
    pub b: [f64; 3],
    pub rh: f64,
    pub rv: f64,
    pub part: Part,
    /// The level it was cut at (a shaft or climb: the lower).
    pub level: u8,
}

impl Shape {
    pub fn contains(&self, p: [f64; 3]) -> bool {
        let s = self.rh / self.rv;
        let d = [
            self.b[0] - self.a[0],
            (self.b[1] - self.a[1]) * s,
            self.b[2] - self.a[2],
        ];
        let q = [p[0] - self.a[0], (p[1] - self.a[1]) * s, p[2] - self.a[2]];
        let dd = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
        let t = if dd > 0.0 {
            ((q[0] * d[0] + q[1] * d[1] + q[2] * d[2]) / dd).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let e = [q[0] - t * d[0], q[1] - t * d[1], q[2] - t * d[2]];
        e[0] * e[0] + e[1] * e[1] + e[2] * e[2] <= self.rh * self.rh
    }

    /// The box holding it: least and greatest corner.
    pub fn bounds(&self) -> ([f64; 3], [f64; 3]) {
        let r = [self.rh, self.rv, self.rh];
        (
            core::array::from_fn(|k| self.a[k].min(self.b[k]) - r[k]),
            core::array::from_fn(|k| self.a[k].max(self.b[k]) + r[k]),
        )
    }
}

/// One lattice cell's column and its nodes' heights.
#[derive(Clone, Copy, Debug)]
struct Cell {
    x: f64,
    z: f64,
    levels: [Option<f64>; LEVELS],
}

/// The tunables (ADR-0031 §5): how much of each kind of cave a world
/// holds. Every world uses [`Params::default`] until world options are
/// saved with the world (`docs/geology.md` §3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// Of the cells where the rock is soluble and wet, the share holding a
    /// node at each level.
    pub keep: f64,
    /// The least rock over a solution cave's node, blocks.
    pub min_cover: f64,
    /// The share of cells whose highest node is joined by a shaft to a
    /// doline above it.
    pub shaft_share: f64,
    /// The share of the present level's nodes whose water comes out by a
    /// passage of its own to its base level: a karst spring.
    pub spring_share: f64,
    /// How many lava tubes a basalt shield's flanks hold, least and most,
    /// and the share of a tube's nodes where its roof has fallen in.
    pub tubes: (u64, u64),
    pub tube_skylight: f64,
    /// The share of rock-shelter sites that hold one, and the least rise
    /// of a riser over 5 blocks for one.
    pub shelter_share: f64,
    pub shelter_rise: i64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            keep: 0.5,
            min_cover: 12.0,
            shaft_share: 0.5,
            spring_share: 0.5,
            tubes: (2, 5),
            tube_skylight: 0.2,
            shelter_share: 1.0,
            shelter_rise: 6,
        }
    }
}

/// The cave lattice of one world.
#[derive(Clone, Copy, Debug)]
pub struct Caves {
    seed: u64,
    nx: i64,
    nz: i64,
    cw: f64,
    ch: f64,
    size: (i64, i64),
    params: Params,
}

impl Caves {
    pub fn new(seed: u64, shape: WorldShape) -> Self {
        Self::with_params(seed, shape, Params::default())
    }

    pub fn with_params(seed: u64, shape: WorldShape, params: Params) -> Self {
        let nx = shape.cells_around_x(CELL) as i64;
        let nz = shape.cells_around_z(CELL) as i64;
        Self {
            seed,
            nx,
            nz,
            cw: shape.size_x() as f64 / nx as f64,
            ch: shape.size_z() as f64 / nz as f64,
            size: (shape.size_x(), shape.size_z()),
            params,
        }
    }

    /// The lava tubes that could reach the box of blocks `x0..x1`,
    /// `z0..z1` (any lap), in its frame (ADR-0031 §5): under the flanks of
    /// basalt shields, a few from near each summit down its slope, each a
    /// chain of capsules a few blocks under the ground, turning as a flow
    /// does, ending where the ground stops falling; at some nodes the roof
    /// has fallen in, a skylight.
    pub fn tubes_near(&self, g: &Generator, x0: i64, z0: i64, x1: i64, z1: i64) -> Vec<Shape> {
        let (cx, cz) = ((x0 + x1) / 2, (z0 + z1) / 2);
        let pad = TUBE_RADIUS.1 + 2.0;
        let mut shapes = Vec::new();
        for v in g.geology().volcanoes_near(g.elevation(), cx, cz) {
            if v.flow != r::BASALT || v.kind != crate::geology::VolcanoKind::Shield {
                continue;
            }
            // Into the box's lap, the nearer way round.
            let near = |d: i64, n: i64| (d + n / 2).rem_euclid(n) - n / 2;
            let vx = (cx + near(v.x - cx, self.size.0)) as f64;
            let vz = (cz + near(v.z - cz, self.size.1)) as f64;
            let reach = f64::from(v.radius) * TUBE_END.1 + pad;
            if vx + reach < x0 as f64
                || vx - reach > x1 as f64
                || vz + reach < z0 as f64
                || vz - reach > z1 as f64
            {
                continue;
            }
            let hv = |t: u64, n: u64| {
                let k = mix64(
                    self.seed
                        ^ TUBE_SALT
                        ^ ((v.x as u64) << 32)
                        ^ (v.z as u64)
                        ^ (t * 64 + n).wrapping_mul(0x9E37_79B9_7F4A_7C15),
                );
                (k >> 11) as f64 / (1u64 << 53) as f64
            };
            let radius = f64::from(v.radius);
            let tubes = self.params.tubes;
            let count = tubes.0 + (hv(0, 0) * (tubes.1 - tubes.0 + 1) as f64) as u64;
            for t in 1..=count {
                let d0 = f64::from(v.crater).max(radius * TUBE_START) + 8.0;
                let d1 = radius * (TUBE_END.0 + (TUBE_END.1 - TUBE_END.0) * hv(t, 1));
                let mut angle = std::f64::consts::TAU * hv(t, 2);
                let rh = TUBE_RADIUS.0 + (TUBE_RADIUS.1 - TUBE_RADIUS.0) * hv(t, 3);
                let rv = rh * 0.7;
                // Its path in plan first, cheaply; the ground only if it
                // comes near the box.
                // A flow's heading wanders, pulled back toward straight
                // down the slope (away from the summit).
                let step = (d1 - d0) / TUBE_SEGMENTS as f64;
                let mut at = (vx + d0 * angle.cos(), vz + d0 * angle.sin());
                let mut path = vec![at];
                for k in 1..=TUBE_SEGMENTS {
                    let down = (at.1 - vz).atan2(at.0 - vx);
                    let off = (angle - down + std::f64::consts::PI)
                        .rem_euclid(std::f64::consts::TAU)
                        - std::f64::consts::PI;
                    angle += TUBE_TURN * (2.0 * hv(t, 10 + k as u64) - 1.0) - 0.3 * off;
                    at = (at.0 + step * angle.cos(), at.1 + step * angle.sin());
                    path.push(at);
                }
                let (mut lo, mut hi) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
                for &(x, z) in &path {
                    lo = (lo.0.min(x), lo.1.min(z));
                    hi = (hi.0.max(x), hi.1.max(z));
                }
                if hi.0 + pad < x0 as f64
                    || lo.0 - pad > x1 as f64
                    || hi.1 + pad < z0 as f64
                    || lo.1 - pad > z1 as f64
                {
                    continue;
                }
                // Down the flank until the flow met the sea, or ground
                // that does not fall (lava runs downhill).
                let mut nodes: Vec<[f64; 3]> = Vec::new();
                let mut last = i64::MAX;
                for (k, &(x, z)) in path.iter().enumerate() {
                    let ground = g.surface_height(x.floor() as i64, z.floor() as i64);
                    if ground <= vox_core::SEA_LEVEL_BLOCKS + 2 || ground > last {
                        break;
                    }
                    last = ground;
                    let cover = TUBE_COVER.0 + (TUBE_COVER.1 - TUBE_COVER.0) * hv(t, 40 + k as u64);
                    nodes.push([x, ground as f64 - cover - rv, z]);
                    // A skylight: the roof fallen in over the tube.
                    if k > 0 && hv(t, 80 + k as u64) < self.params.tube_skylight {
                        let r = rh.min(2.5);
                        shapes.push(Shape {
                            a: [x, ground as f64 - cover - rv, z],
                            b: [x, ground as f64 + r, z],
                            rh: r,
                            rv: r,
                            part: Part::LavaTube,
                            level: 0,
                        });
                    }
                }
                for w in nodes.windows(2) {
                    shapes.push(Shape {
                        a: w[0],
                        b: w[1],
                        rh,
                        rv,
                        part: Part::LavaTube,
                        level: 0,
                    });
                }
            }
        }
        shapes
    }

    /// A hash in `[0, 1)` for a site of one of the near-surface
    /// lattices (`cell` blocks, `salt` its kind).
    fn site_hash(&self, cell: i64, salt: u64, i: i64, j: i64, n: u64) -> f64 {
        let (nx, nz) = ((self.size.0 / cell).max(1), (self.size.1 / cell).max(1));
        let (li, lj) = (i.rem_euclid(nx) as u64, j.rem_euclid(nz) as u64);
        let v = mix64(self.seed ^ salt ^ (li << 32) ^ lj ^ n.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        (v >> 11) as f64 / (1u64 << 53) as f64
    }

    /// The sites of a near-surface lattice whose shapes could reach the
    /// box, grown by `reach`: their cell, and column.
    fn sites(
        &self,
        cell: i64,
        salt: u64,
        share: f64,
        reach: i64,
        (x0, z0, x1, z1): (i64, i64, i64, i64),
    ) -> Vec<(i64, i64, i64, i64)> {
        let (cw, ch) = (
            self.size.0 as f64 / (self.size.0 / cell).max(1) as f64,
            self.size.1 as f64 / (self.size.1 / cell).max(1) as f64,
        );
        let i0 = ((x0 - reach) as f64 / cw).floor() as i64;
        let i1 = ((x1 + reach) as f64 / cw).floor() as i64;
        let j0 = ((z0 - reach) as f64 / ch).floor() as i64;
        let j1 = ((z1 + reach) as f64 / ch).floor() as i64;
        let mut out = Vec::new();
        for j in j0..=j1 {
            for i in i0..=i1 {
                if self.site_hash(cell, salt, i, j, 0) >= share {
                    continue;
                }
                let x = ((i as f64 + 0.15 + 0.7 * self.site_hash(cell, salt, i, j, 1)) * cw) as i64;
                let z = ((j as f64 + 0.15 + 0.7 * self.site_hash(cell, salt, i, j, 2)) * ch) as i64;
                out.push((i, j, x, z));
            }
        }
        out
    }

    /// Rock shelters that could reach the box (ADR-0031 §5): where a site
    /// at a riser's foot has a resistant bed over a softer one in the
    /// riser, a notch in the soft bed under the hard bed's base, along the
    /// cliff, a few blocks deep.
    pub fn shelters_near(&self, g: &Generator, x0: i64, z0: i64, x1: i64, z1: i64) -> Vec<Shape> {
        let reach = SHELTER_LENGTH.1 as i64 / 2 + 12;
        let mut shapes = Vec::new();
        for (i, j, x, z) in self.sites(
            SHELTER_CELL,
            SALT ^ 0x5E1,
            self.params.shelter_share,
            reach,
            (x0, z0, x1, z1),
        ) {
            let h = g.surface_height(x, z);
            if h <= vox_core::SEA_LEVEL_BLOCKS + 2 {
                continue;
            }
            // Uphill: the steepest of eight directions, 5 blocks out.
            let (rise, (dx, dz)) = EIGHT
                .iter()
                .map(|&(dx, dz)| {
                    let up = g.surface_height(
                        x + (dx * 5.0).round() as i64,
                        z + (dz * 5.0).round() as i64,
                    );
                    (up - h, (dx, dz))
                })
                .max_by_key(|&(rise, _)| rise)
                .expect("eight");
            if rise < self.params.shelter_rise {
                continue;
            }
            // The contact in the riser: a caprock on a bed at least twice as
            // erodible (ADR-0030's caprock is relative too).
            let (ux, uz) = (x + (dx * 5.0).round() as i64, z + (dz * 5.0).round() as i64);
            let strata = g.geology().strata(g.elevation(), ux, uz);
            let contact = (h + 3..h + rise - 1).rev().find(|&c| {
                let (hard, soft) = (strata.rock(c), strata.rock(c - 1));
                let (eh, es) = (
                    crate::geology::erodibility(hard, 1.0),
                    crate::geology::erodibility(soft, 1.0),
                );
                carves(Part::RockShelter, soft) && es >= 2.0 * eh
            });
            let Some(c) = contact else {
                continue;
            };
            // The face: the first column uphill whose ground reaches the
            // hard bed.
            let Some(f) = (1..=5).find(|&k| {
                g.surface_height(
                    x + (dx * k as f64).round() as i64,
                    z + (dz * k as f64).round() as i64,
                ) >= c
            }) else {
                continue;
            };
            let hs = |n| self.site_hash(SHELTER_CELL, SALT ^ 0x5E1, i, j, n);
            let rv = SHELTER_HEIGHT.0 + (SHELTER_HEIGHT.1 - SHELTER_HEIGHT.0) * hs(3);
            let half = (SHELTER_LENGTH.0 + (SHELTER_LENGTH.1 - SHELTER_LENGTH.0) * hs(4)) / 2.0;
            let (fx, fz) = (
                x as f64 + 0.5 + dx * (f as f64 + 0.5),
                z as f64 + 0.5 + dz * (f as f64 + 0.5),
            );
            let y = c as f64 - rv;
            shapes.push(Shape {
                a: [fx - dz * half, y, fz + dx * half],
                b: [fx + dz * half, y, fz - dx * half],
                rh: SHELTER_DEPTH,
                rv,
                part: Part::RockShelter,
                level: 0,
            });
        }
        shapes
    }

    /// A hash in `[0, 1)` for a cell (any lap) and a purpose.
    fn h(&self, i: i64, j: i64, n: u64) -> f64 {
        let (li, lj) = (i.rem_euclid(self.nx) as u64, j.rem_euclid(self.nz) as u64);
        let v = mix64(self.seed ^ SALT ^ (li << 32) ^ lj ^ n.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        (v >> 11) as f64 / (1u64 << 53) as f64
    }

    /// A cell's column and nodes. Coordinates are in the frame of `i`, `j`
    /// (any lap), so shapes built from them sit where the asking chunk is.
    fn column(&self, i: i64, j: i64) -> (f64, f64) {
        (
            (i as f64 + 0.2 + 0.6 * self.h(i, j, 1)) * self.cw,
            (j as f64 + 0.2 + 0.6 * self.h(i, j, 2)) * self.ch,
        )
    }

    fn cell(&self, g: &Generator, i: i64, j: i64) -> Cell {
        let (x, z) = self.column(i, j);
        let mut cell = Cell {
            x,
            z,
            levels: [None; LEVELS],
        };
        let (xi, zi) = (x.floor() as i64, z.floor() as i64);
        let (s, _) = g.ground(xi, zi);
        if s.height <= vox_core::SEA_LEVEL_BLOCKS {
            return cell;
        }
        let ground = s.height as f64;
        let wet = climate::smoothstep(WET.0, WET.1, g.wetness(xi, zi, s.height)) as f64;
        if wet <= 0.0 {
            return cell;
        }
        let geology = g.geology();
        let units = geology.units(g.elevation(), xi, zi);
        let table = g
            .groundwater()
            .level(xi, zi, |x, z, h| {
                geology.units(g.elevation(), x, z).at(h).rock
            })
            .min(ground as f32 - 1.0) as f64;
        for k in 0..LEVELS {
            let y = if k == 0 {
                table + LEVEL0_LIFT
            } else {
                table + SHARES[k - 1] * (ground - table)
            };
            if self.h(i, j, 10 + k as u64) < self.params.keep * wet
                && y <= ground - self.params.min_cover
                && soluble(units.at(y.round() as i64).rock)
            {
                cell.levels[k] = Some(y);
            }
        }
        cell
    }

    /// Every shape that could reach the box of blocks `x0..x1`, `z0..z1`
    /// (any lap), in that box's frame.
    pub fn shapes_near(&self, g: &Generator, x0: i64, z0: i64, x1: i64, z1: i64) -> Vec<Shape> {
        // A passage spans at most a diagonal cell, bent by WOBBLE, and is
        // owned by the cell at its lower `i`: a ring of two cells round
        // the box covers every owner, and one more their neighbours.
        let reach = CHAMBER.1.max(RADIUS.1) + 2.0;
        let i_lo = ((x0 as f64 - reach) / self.cw).floor() as i64 - 2;
        let i_hi = ((x1 as f64 + reach) / self.cw).floor() as i64 + 1;
        let j_lo = ((z0 as f64 - reach) / self.ch).floor() as i64 - 2;
        let j_hi = ((z1 as f64 + reach) / self.ch).floor() as i64 + 2;
        let w = (i_hi - i_lo + 1) as usize;
        let cells: Vec<Cell> = (j_lo..=j_hi)
            .flat_map(|j| (i_lo..=i_hi).map(move |i| (i, j)))
            .map(|(i, j)| self.cell(g, i, j))
            .collect();
        let at = |i: i64, j: i64| -> Option<&Cell> {
            (i >= i_lo && i <= i_hi && j >= j_lo && j <= j_hi)
                .then(|| &cells[(j - j_lo) as usize * w + (i - i_lo) as usize])
        };
        let mut shapes = Vec::new();
        let (bx0, bz0, bx1, bz1) = (
            x0 as f64 - reach,
            z0 as f64 - reach,
            x1 as f64 + reach,
            z1 as f64 + reach,
        );
        let near = |s: &Shape| {
            let (lo, hi) = s.bounds();
            hi[0] >= bx0 && lo[0] <= bx1 && hi[2] >= bz0 && lo[2] <= bz1
        };
        for j in j_lo + 1..j_hi {
            for i in i_lo + 1..i_hi {
                let c = at(i, j).expect("inside");
                for k in 0..LEVELS {
                    let Some(y) = c.levels[k] else {
                        continue;
                    };
                    let a = [c.x, y, c.z];
                    let mut degree = 0;
                    // Its own passages, then those its neighbours own.
                    for (e, &(di, dj, p)) in EDGES.iter().enumerate() {
                        for (oi, oj, owner) in [(i, j, true), (i - di, j - dj, false)] {
                            let (ni, nj) = if owner { (i + di, j + dj) } else { (oi, oj) };
                            let Some(nb) = at(ni, nj) else {
                                continue;
                            };
                            let Some(ny) = nb.levels[k] else {
                                continue;
                            };
                            if self.h(oi, oj, 100 + 10 * e as u64 + k as u64) >= p {
                                continue;
                            }
                            degree += 1;
                            if owner {
                                let s = self.passage(oi, oj, e, k, a, [nb.x, ny, nb.z]);
                                shapes.extend(s.into_iter().filter(near));
                            }
                        }
                    }
                    if degree >= 3 {
                        let rh = CHAMBER.0 + (CHAMBER.1 - CHAMBER.0) * self.h(i, j, 30 + k as u64);
                        let rv = (rh * CHAMBER_FLAT).max(3.0);
                        let centre = [c.x, y + rv * 0.6, c.z];
                        let s = Shape {
                            a: centre,
                            b: centre,
                            rh,
                            rv,
                            part: Part::Chamber,
                            level: k as u8,
                        };
                        if near(&s) {
                            shapes.push(s);
                            shapes.extend(self.collapse(g, &s));
                        }
                    }
                    // A climb to the level above, a narrow canyon.
                    if k + 1 < LEVELS
                        && let Some(up) = c.levels[k + 1]
                        && self.h(i, j, 40 + k as u64) < CLIMB
                    {
                        let r = SHAFT_RADIUS.0
                            + (SHAFT_RADIUS.1 - SHAFT_RADIUS.0) * self.h(i, j, 50 + k as u64);
                        let s = Shape {
                            a,
                            b: [c.x + 4.0 * r, up, c.z],
                            rh: r,
                            rv: r,
                            part: Part::Shaft,
                            level: k as u8,
                        };
                        if near(&s) {
                            shapes.push(s);
                        }
                    }
                }
                // A shaft from a doline nearby down to a level under it.
                if c.levels.iter().any(Option::is_some)
                    && self.h(i, j, 60) < self.params.shaft_share
                {
                    shapes.extend(self.shaft(g, i, j, c).into_iter().filter(near));
                }
            }
        }
        // Springs reach farther than passages: their cells are looked at
        // over a wider ring, cheaply first (the hash, then the outlet's
        // place), and only those that could reach the box build their
        // cell.
        let ring = (SPRING_REACH / self.cw.min(self.ch)).ceil() as i64 + 1;
        for j in j_lo + 1 - ring..j_hi + ring {
            for i in i_lo + 1 - ring..i_hi + ring {
                if self.h(i, j, 70) >= self.params.spring_share {
                    continue;
                }
                let (x, z) = self.column(i, j);
                let Some(out) = self.outlet(g, x, z) else {
                    continue;
                };
                let pad = RADIUS.1.max(SPRING_RADIUS.1) + WOBBLE * SPRING_REACH;
                if x.max(out.0) + pad < bx0
                    || x.min(out.0) - pad > bx1
                    || z.max(out.1) + pad < bz0
                    || z.min(out.1) - pad > bz1
                {
                    continue;
                }
                let c = match at(i, j) {
                    Some(c) => *c,
                    None => self.cell(g, i, j),
                };
                let Some(y) = c.levels[0] else {
                    continue;
                };
                shapes.extend(
                    self.spring(i, j, [c.x, y, c.z], out)
                        .into_iter()
                        .filter(near),
                );
            }
        }
        shapes
    }

    /// Where a node's water comes out: its outlet's place and level, if
    /// that is a river, lake or sea within [`SPRING_REACH`] and no higher
    /// than the node can be.
    fn outlet(&self, g: &Generator, x: f64, z: f64) -> Option<(f64, f64, f64)> {
        let (ox, oz, level) = g.groundwater().outlet(x.floor() as i64, z.floor() as i64)?;
        let d = (ox - x).hypot(oz - z);
        (8.0..=SPRING_REACH)
            .contains(&d)
            .then_some((ox, oz, level as f64))
    }

    /// A karst spring's passage (task 3): from the present level's node
    /// to its outlet, falling to the outlet's water level, bent as a
    /// passage is. Where the valley side cuts it, it opens: the spring.
    fn spring(&self, i: i64, j: i64, a: [f64; 3], out: (f64, f64, f64)) -> [Shape; 2] {
        let b = [out.0, out.2.min(a[1]), out.1];
        let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
        let bend = WOBBLE * (2.0 * self.h(i, j, 71) - 1.0);
        let m = [
            (a[0] + b[0]) / 2.0 - dz * bend,
            (a[1] + b[1]) / 2.0,
            (a[2] + b[2]) / 2.0 + dx * bend,
        ];
        let rh = SPRING_RADIUS.0 + (SPRING_RADIUS.1 - SPRING_RADIUS.0) * self.h(i, j, 72);
        let rv = rh * FLAT.1;
        let lift = |p: [f64; 3]| [p[0], p[1] + rv - 1.0, p[2]];
        let part = |a, b| Shape {
            a: lift(a),
            b: lift(b),
            rh,
            rv,
            part: Part::Spring,
            level: 0,
        };
        [part(a, m), part(m, b)]
    }

    /// A passage between two nodes: two capsules, bent at the middle.
    fn passage(&self, i: i64, j: i64, e: usize, k: usize, a: [f64; 3], b: [f64; 3]) -> [Shape; 2] {
        let n = 200 + 10 * e as u64 + k as u64;
        let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
        let bend = WOBBLE * (2.0 * self.h(i, j, n) - 1.0);
        let m = [
            (a[0] + b[0]) / 2.0 - dz * bend,
            (a[1] + b[1]) / 2.0,
            (a[2] + b[2]) / 2.0 + dx * bend,
        ];
        let rh = RADIUS.0 + (RADIUS.1 - RADIUS.0) * self.h(i, j, n + 1).powi(2);
        let rv = rh * (FLAT.0 + (FLAT.1 - FLAT.0) * self.h(i, j, n + 2));
        // The floor, not the middle, on the level: the stream runs on it.
        let lift = |p: [f64; 3]| [p[0], p[1] + rv - 1.0, p[2]];
        let part = |a, b| Shape {
            a: lift(a),
            b: lift(b),
            rh,
            rv,
            part: Part::Passage,
            level: k as u8,
        };
        [part(a, m), part(m, b)]
    }

    /// A chamber's roof, if it is thinner than [`ROOF_MIN`], has fallen
    /// in (ADR-0031 §3): a throat from the chamber up through the ground,
    /// and the fallen rock heaped on its floor under it.
    fn collapse(&self, g: &Generator, c: &Shape) -> Vec<Shape> {
        let (x, y, z) = (c.a[0], c.a[1], c.a[2]);
        let ground = g.surface_height(x.floor() as i64, z.floor() as i64);
        if ground as f64 - (y + c.rv) >= ROOF_MIN {
            return Vec::new();
        }
        // Most of the roof: an overhanging rim is left, as a cenote has.
        let r = (c.rh * 0.8).clamp(3.0, 12.0);
        let floor = y - c.rv;
        vec![
            Shape {
                a: [x, y, z],
                b: [x, ground as f64 + 2.0, z],
                rh: r,
                rv: r,
                part: Part::Collapse,
                level: c.level,
            },
            Shape {
                a: [x, floor, z],
                b: [x, floor, z],
                rh: c.rh * 0.75,
                rv: c.rv * 0.7,
                part: Part::Breakdown,
                level: c.level,
            },
        ]
    }

    /// A shaft from the floor of a doline within reach of a cell, if one
    /// has a bowl there, down its middle to the highest of the cell's
    /// levels under the floor, and along that level to its node.
    fn shaft(&self, g: &Generator, i: i64, j: i64, c: &Cell) -> Vec<Shape> {
        let (xi, zi) = (c.x.floor() as i64, c.z.floor() as i64);
        let centre = g
            .karst
            .doline_centres(xi, zi)
            .into_iter()
            .find(|&(dx, dz)| {
                (dx - xi).abs() < self.cw as i64 / 2
                    && (dz - zi).abs() < self.ch as i64 / 2
                    && matches!(
                        g.karst_form(dx, dz),
                        Some(KarstForm::Doline | KarstForm::Uvala)
                    )
            });
        let Some((dx, dz)) = centre else {
            return Vec::new();
        };
        let ground = g.surface_height(dx, dz);
        let top = ground as f64 + 2.0;
        let r = SHAFT_RADIUS.0 + (SHAFT_RADIUS.1 - SHAFT_RADIUS.0) * self.h(i, j, 61);
        let (sx, sz) = (dx as f64 + 0.5, dz as f64 + 0.5);
        // Down to the highest level under the doline's floor: the ground
        // at the doline is lower than at the node's own column, so the
        // cell's highest node may stand level with it or above.
        let Some((k, y)) = (0..LEVELS).rev().find_map(|k| {
            c.levels[k]
                .filter(|&y| y + r - 1.0 <= (ground - 4) as f64)
                .map(|y| (k, y))
        }) else {
            return Vec::new();
        };
        let floor = y + r - 1.0;
        // Water cut it only through rock it dissolves: a shaft is there
        // only if every bed from the doline's floor down to the level is.
        let strata = g.geology().strata(g.elevation(), dx, dz);
        let mut open = true;
        strata.runs(y.floor() as i64, ground, |_, _, rock| open &= soluble(rock));
        if !open {
            return Vec::new();
        }
        vec![
            Shape {
                a: [sx, floor, sz],
                b: [sx, top, sz],
                rh: r,
                rv: r,
                part: Part::Shaft,
                level: k as u8,
            },
            Shape {
                a: [sx, floor, sz],
                b: [c.x, floor, c.z],
                rh: r + 0.5,
                rv: r,
                part: Part::Passage,
                level: k as u8,
            },
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capsules_hold_what_they_should() {
        let s = Shape {
            a: [0.0, 0.0, 0.0],
            b: [10.0, 0.0, 0.0],
            rh: 3.0,
            rv: 1.5,
            part: Part::Passage,
            level: 0,
        };
        assert!(s.contains([5.0, 1.4, 0.0]));
        assert!(!s.contains([5.0, 1.6, 0.0]), "flattened in y");
        assert!(s.contains([5.0, 0.0, 2.9]));
        assert!(!s.contains([5.0, 0.0, 3.1]));
        assert!(s.contains([12.9, 0.0, 0.0]) && !s.contains([13.1, 0.0, 0.0]));
        let (lo, hi) = s.bounds();
        assert_eq!((lo, hi), ([-3.0, -1.5, -3.0], [13.0, 1.5, 3.0]));
    }

    #[test]
    fn only_soluble_rock_takes_caves() {
        assert!(soluble(r::LIMESTONE) && soluble(r::GYPSUM) && soluble(r::MARBLE));
        assert!(!soluble(r::GRANITE) && !soluble(r::SANDSTONE) && !soluble(r::SHALE));
    }
}

#[cfg(test)]
mod world_tests {
    use super::*;
    use crate::{SEA_LEVEL_BLOCKS, blocks};
    use rayon::prelude::*;
    use vox_core::{CHUNK_SIZE, ChunkPos, LocalPos, WorldShape};

    /// A chunk carves the same caves alone as after its neighbours (M19
    /// criterion 9), on another lap of the world too, and `block_at`
    /// agrees with it.
    #[test]
    fn caves_are_the_same_however_a_chunk_is_reached() {
        let shape = WorldShape::DEFAULT;
        let fresh = || Generator::new(0x7e22ac0de, shape);
        let g = fresh();
        let (x0, z0) = (147_000, 37_000);
        let shapes = g.caves.shapes_near(&g, x0, z0, x0 + 1_000, z0 + 1_000);
        let picks: Vec<ChunkPos> = shapes
            .iter()
            .filter(|s| s.part == Part::Passage)
            .step_by(9)
            .take(3)
            .map(|s| {
                ChunkPos::new(
                    (s.a[0] as i64) >> 5,
                    (s.a[1] as i64) >> 5,
                    (s.a[2] as i64) >> 5,
                )
            })
            .collect();
        assert!(!picks.is_empty());
        let lap = shape.size_x() >> 5;
        // One world reached through the neighbours (and on the next lap),
        // and for each chunk a cold one that has generated nothing.
        let after = fresh();
        for pos in picks {
            let alone = fresh().generate_chunk(pos);
            for d in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                after.generate_chunk(ChunkPos::new(pos.x + d.0, pos.y, pos.z + d.1));
            }
            let near = after.generate_chunk(pos);
            let other_lap = after.generate_chunk(ChunkPos::new(pos.x + lap, pos.y, pos.z));
            let o = pos.origin();
            let mut carved = 0;
            for p in LocalPos::iter() {
                assert_eq!(alone.get(p), near.get(p), "{pos:?} {p:?}");
                assert_eq!(alone.get(p), other_lap.get(p), "{pos:?} {p:?}, next lap");
                let (wx, wy, wz) = (
                    o.x + i64::from(p.x()),
                    o.y + i64::from(p.y()),
                    o.z + i64::from(p.z()),
                );
                if g.cave_at(wx, wy, wz).is_some() {
                    carved += 1;
                    if carved % 7 == 0 {
                        assert_eq!(alone.get(p), g.block_at(wx, wy, wz), "({wx}, {wy}, {wz})");
                    }
                }
            }
            assert!(carved > 0, "{pos:?} has no cave");
        }
    }

    /// Karst springs (M19 criterion 6): each spring passage runs from a
    /// node of the present level to the water that sets its base level,
    /// and where it is open, its mouth is on a valley side below the hill
    /// over its node, at most a passage's height over the water table
    /// there, and its water stands at the table.
    #[test]
    fn karst_springs_open_on_valley_sides() {
        let g = Generator::new(0x7e22ac0de, WorldShape::DEFAULT);
        let (x0, z0, size) = (145_200, 35_120, 4_000);
        let shapes = g.caves.shapes_near(&g, x0, z0, x0 + size, z0 + size);
        // A spring's two capsules share their size.
        let mut springs: Vec<Vec<&Shape>> = Vec::new();
        for s in shapes.iter().filter(|s| s.part == Part::Spring) {
            assert_eq!(s.level, 0);
            match springs
                .iter_mut()
                .find(|v| v[0].rh == s.rh && v[0].rv == s.rv)
            {
                Some(v) => v.push(s),
                None => springs.push(vec![s]),
            }
        }
        let mut open = 0;
        for spring in &springs {
            let node = spring
                .iter()
                .map(|s| s.a)
                .find(|a| !spring.iter().any(|t| t.b == *a))
                .expect("a spring starts at a node");
            let hill = g.ground(node[0] as i64, node[2] as i64).0.height;
            let mut mouth = None;
            for s in spring {
                let len = (s.b[0] - s.a[0]).hypot(s.b[2] - s.a[2]).ceil() as usize;
                for k in 0..=len {
                    let t = k as f64 / len.max(1) as f64;
                    let (x, z) = (
                        (s.a[0] + (s.b[0] - s.a[0]) * t).floor() as i64,
                        (s.a[2] + (s.b[2] - s.a[2]) * t).floor() as i64,
                    );
                    let (gs, gw) = g.ground(x, z);
                    if gw.body == crate::drainage::Body::Dry
                        && g.cave_at(x, gs.height, z)
                            .is_some_and(|c| c.0 == Part::Spring)
                    {
                        mouth.get_or_insert((x, gs.height, z));
                    }
                }
            }
            let Some((x, y, z)) = mouth else {
                continue;
            };
            open += 1;
            assert!(
                y < hill,
                "spring mouth ({x}, {y}, {z}) not below its hill {hill}"
            );
            let table = g.water_table(x, z);
            let top = spring
                .iter()
                .map(|s| s.a[1].max(s.b[1]) + s.rv)
                .fold(f64::MIN, f64::max);
            assert!((y as f64) <= top, "({x}, {y}, {z}) over the passage");
            for wy in table - 3..=y {
                if g.cave_at(x, wy, z).is_some() {
                    let b = g.block_at(x, wy, z);
                    let want = if wy <= table {
                        blocks::WATER
                    } else {
                        blocks::AIR
                    };
                    assert_eq!(b, want, "({x}, {wy}, {z}), table {table}");
                }
            }
        }
        eprintln!("{} spring passages, {open} open", springs.len());
        assert!(open >= 5, "{open} of {} springs open", springs.len());
    }

    /// Lava tubes (M19 criterion 4): under the flanks of basalt shields on
    /// land, every carved block of one is basalt at or under the ground, its
    /// water only at or below the table; some roofs are open (skylights).
    #[test]
    fn lava_tubes_only_in_basalt_under_shields() {
        let g = Generator::new(0x7e22ac0de, WorldShape::DEFAULT);
        let shields: Vec<_> = g
            .geology()
            .all_volcanoes(g.elevation())
            .into_iter()
            .filter(|v| {
                v.kind == crate::geology::VolcanoKind::Shield
                    && v.flow == r::BASALT
                    && v.foot + v.height > (SEA_LEVEL_BLOCKS + 100) as f32
            })
            .take(3)
            .collect();
        assert!(!shields.is_empty(), "no basalt shield on land");
        let (mut tubes, mut carved, mut skylights) = (0, 0, 0);
        for v in &shields {
            let r = v.radius as i64;
            let shapes = g.caves.tubes_near(&g, v.x - r, v.z - r, v.x + r, v.z + r);
            tubes += shapes.len();
            let mut chunks: Vec<ChunkPos> = shapes
                .iter()
                .step_by(5)
                .map(|s| {
                    ChunkPos::new(
                        (s.a[0] as i64) >> 5,
                        (s.a[1] as i64) >> 5,
                        (s.a[2] as i64) >> 5,
                    )
                })
                .collect();
            chunks.sort_by_key(|p| (p.x, p.y, p.z));
            chunks.dedup();
            let counts: Vec<(usize, usize)> = chunks
                .par_iter()
                .map(|&pos| {
                    let (cut, plain) = (g.generate_chunk(pos), g.generate_uncarved(pos));
                    let o = pos.origin();
                    let (mut n, mut sky) = (0, 0);
                    for p in LocalPos::iter() {
                        if cut.get(p) == plain.get(p) {
                            continue;
                        }
                        let (wx, wy, wz) = (
                            o.x + i64::from(p.x()),
                            o.y + i64::from(p.y()),
                            o.z + i64::from(p.z()),
                        );
                        let (s, _) = g.ground(wx, wz);
                        let rock = g.geology().strata(g.elevation(), wx, wz).rock(wy);
                        assert!(wy <= s.height, "({wx}, {wy}, {wz}) over the ground");
                        if g.cave_at(wx, wy, wz).is_some_and(|c| c.0 == Part::LavaTube) {
                            assert_eq!(rock, r::BASALT, "({wx}, {wy}, {wz})");
                        }
                        if cut.get(p) == blocks::WATER {
                            assert!(wy <= g.water_table(wx, wz), "({wx}, {wy}, {wz}) water");
                        }
                        n += 1;
                        sky += usize::from(wy == s.height);
                    }
                    (n, sky)
                })
                .collect();
            for (n, sky) in counts {
                carved += n;
                skylights += sky;
            }
        }
        for v in &shields {
            eprintln!("shield at ({}, {}), radius {}", v.x, v.z, v.radius);
        }
        eprintln!(
            "{} shields, {tubes} tube segments, {carved} blocks carved, {skylights} open to the sky",
            shields.len()
        );
        assert!(
            carved > 1_000 && skylights > 0,
            "{carved} carved, {skylights} skylights"
        );
    }

    /// Rock shelters (M19 criterion 4): each is a notch in a soft bed
    /// under a caprock at least half as erodible, in a riser, carved only
    /// in the soft bed and under the ground, and open to the air at the
    /// cliff's face.
    /// A chamber keeps a roof at least `ROOF_MIN` thick, or its roof has
    /// fallen in: open to the sky over its middle (a collapse doline, or
    /// a cenote where the chamber floods), with the fallen rock heaped on
    /// its floor. Version 41 had chambers under 2 blocks of roof.
    #[test]
    fn thin_roofs_fall_in() {
        let g = Generator::new(0x7e22ac0de, WorldShape::DEFAULT);
        let (x0, z0, size) = (145_200, 35_120, 4_000);
        let shapes = g.caves.shapes_near(&g, x0, z0, x0 + size, z0 + size);
        let (mut thick, mut fallen) = (0, 0);
        for c in shapes.iter().filter(|s| s.part == Part::Chamber) {
            let (x, z) = (c.a[0].floor() as i64, c.a[2].floor() as i64);
            if x < x0 || x >= x0 + size || z < z0 || z >= z0 + size {
                continue;
            }
            let ground = g.surface_height(x, z);
            let roof = ground as f64 - (c.a[1] + c.rv);
            if roof >= ROOF_MIN {
                thick += 1;
                continue;
            }
            fallen += 1;
            let open = |y: i64| {
                let b = g.block_at(x, y, z);
                b == blocks::AIR || b == blocks::WATER
            };
            assert!(
                (c.a[1].ceil() as i64..=ground).all(open),
                "chamber at ({x}, {z}) under {roof:.1} of roof, not open to the sky"
            );
            let floor = (c.a[1] - c.rv).floor() as i64;
            assert!(
                !open(floor + 1),
                "chamber at ({x}, {z}): no breakdown on its floor at {}",
                floor + 1
            );
        }
        eprintln!("{thick} chambers under a thick roof, {fallen} fallen in");
        assert!(fallen > 0, "no chamber has fallen in");
    }

    #[test]
    fn rock_shelters_lie_under_caprock() {
        let g = Generator::new(0x7e22ac0de, WorldShape::DEFAULT);
        let mut shelters = Vec::new();
        for (x, z) in [(37_600, 15_200), (128_000, 38_000), (30_000, 0)] {
            shelters.extend(g.caves.shelters_near(&g, x, z, x + 4_000, z + 4_000));
        }
        let tallies: Vec<(usize, bool)> = shelters
            .par_iter()
            .map(|s| {
                let mid = [(s.a[0] + s.b[0]) / 2.0, s.a[1], (s.a[2] + s.b[2]) / 2.0];
                let pos = ChunkPos::new(
                    (mid[0] as i64) >> 5,
                    (mid[1] as i64) >> 5,
                    (mid[2] as i64) >> 5,
                );
                let (cut, plain) = (g.generate_chunk(pos), g.generate_uncarved(pos));
                let o = pos.origin();
                let (mut n, mut open) = (0, false);
                for p in LocalPos::iter() {
                    if cut.get(p) == plain.get(p) {
                        continue;
                    }
                    let (wx, wy, wz) = (
                        o.x + i64::from(p.x()),
                        o.y + i64::from(p.y()),
                        o.z + i64::from(p.z()),
                    );
                    if g.cave_at(wx, wy, wz)
                        .is_none_or(|c| c.0 != Part::RockShelter)
                    {
                        continue;
                    }
                    n += 1;
                    let strata = g.geology().strata(g.elevation(), wx, wz);
                    let (rock, top) = (strata.rock(wy), (s.a[1] + s.rv).round() as i64);
                    assert!(
                        carves(Part::RockShelter, rock),
                        "({wx}, {wy}, {wz}) {rock:?}"
                    );
                    assert!(wy < top, "({wx}, {wy}, {wz}) over the shelter's roof {top}");
                    assert!(
                        wy <= g.ground(wx, wz).0.height,
                        "({wx}, {wy}, {wz}) over the ground"
                    );
                    open |= [(1, 0), (-1, 0), (0, 1), (0, -1)]
                        .iter()
                        .any(|&(dx, dz)| g.ground(wx + dx, wz + dz).0.height < wy);
                }
                (n, open)
            })
            .collect();
        let carved = tallies.iter().filter(|t| t.0 > 0).count();
        let open = tallies.iter().filter(|t| t.1).count();
        eprintln!(
            "{} shelters, {carved} carved in their middle chunk, {open} open",
            shelters.len()
        );
        assert!(
            carved >= 30 && open * 2 >= carved,
            "{carved} carved, {open} open"
        );
    }

    /// Caves need a reason (M19 criteria 4 and 5): in chunks through the
    /// shapes of a karst region, every carved block is in soluble rock and
    /// at or below the ground; it is water at or below its column's water
    /// table and air above, so no carved column holds water over air; the
    /// present level's passages carry water and the older ones are dry.
    #[test]
    fn caves_only_in_soluble_rock_and_water_only_below_the_table() {
        let g = Generator::new(0x7e22ac0de, WorldShape::DEFAULT);
        let (x0, z0, size) = (145_200, 35_120, 4_000);
        let shapes = g.caves.shapes_near(&g, x0, z0, x0 + size, z0 + size);
        let mut chunks: Vec<ChunkPos> = shapes
            .iter()
            .filter(|s| s.part != Part::Shaft)
            .step_by(7)
            .map(|s| {
                let c = [
                    (s.a[0] + s.b[0]) / 2.0,
                    s.a[1].min(s.b[1]),
                    (s.a[2] + s.b[2]) / 2.0,
                ];
                ChunkPos::new((c[0] as i64) >> 5, (c[1] as i64) >> 5, (c[2] as i64) >> 5)
            })
            .collect();
        chunks.sort_by_key(|p| (p.x, p.y, p.z));
        chunks.dedup();
        let n = CHUNK_SIZE as i64;
        let tallies: Vec<[usize; 4]> = chunks
            .par_iter()
            .map(|&pos| {
                let carved = g.generate_chunk(pos);
                let plain = g.generate_uncarved(pos);
                let origin = pos.origin();
                let mut t = [0usize; 4]; // air, water, level-0 water, older-level water
                for lz in 0..n {
                    for lx in 0..n {
                        let (wx, wz) = (origin.x + lx, origin.z + lz);
                        let (s, w) = g.ground(wx, wz);
                        let table = g.table_of(wx, wz, &s, &w);
                        let strata = g.geology().strata(g.elevation(), wx, wz);
                        let mut below_air = false;
                        for ly in 0..n {
                            let wy = origin.y + ly;
                            let p = LocalPos::new(lx as u8, ly as u8, lz as u8);
                            let (b, was) = (carved.get(p), plain.get(p));
                            if b == was {
                                below_air = false;
                                continue;
                            }
                            // Or a fallen roof, whatever its rock (criterion 4).
                            let p = [wx as f64 + 0.5, wy as f64 + 0.5, wz as f64 + 0.5];
                            assert!(
                                soluble(strata.rock(wy))
                                    || shapes
                                        .iter()
                                        .any(|s| s.part == Part::Collapse && s.contains(p)),
                                "({wx}, {wy}, {wz}) carved {:?}",
                                strata.rock(wy)
                            );
                            assert!(wy <= s.height, "({wx}, {wy}, {wz}) carved over the ground");
                            if b == blocks::WATER {
                                assert!(
                                    wy <= table,
                                    "({wx}, {wy}, {wz}) water over the table {table}"
                                );
                                assert!(!below_air, "({wx}, {wy}, {wz}) water over air");
                                t[1] += 1;
                                let level = shapes
                                    .iter()
                                    .filter(|s| {
                                        s.contains([
                                            wx as f64 + 0.5,
                                            wy as f64 + 0.5,
                                            wz as f64 + 0.5,
                                        ])
                                    })
                                    .map(|s| s.level)
                                    .min();
                                t[if level == Some(0) { 2 } else { 3 }] += 1;
                            } else {
                                assert_eq!(b, blocks::AIR);
                                assert!(
                                    wy > table || s.height < SEA_LEVEL_BLOCKS,
                                    "({wx}, {wy}, {wz}) air under the table {table}"
                                );
                                t[0] += 1;
                                below_air = true;
                            }
                        }
                    }
                }
                t
            })
            .collect();
        let t = tallies
            .iter()
            .fold([0; 4], |a, b| core::array::from_fn(|k| a[k] + b[k]));
        eprintln!(
            "{} shapes, {} chunks: carved {} air, {} water ({} on the present level, {} on older ones)",
            shapes.len(),
            chunks.len(),
            t[0],
            t[1],
            t[2],
            t[3]
        );
        assert!(t[0] > 10_000, "only {} blocks of passage", t[0]);
        // Shafts (criterion 5): each comes down from the ground at its
        // doline to its level, open all the way.
        let shafts: Vec<&Shape> = shapes
            .iter()
            .filter(|s| s.part == Part::Shaft && s.a[0] == s.b[0] && s.a[2] == s.b[2])
            .collect();
        for s in &shafts {
            let (x, z) = (s.a[0].floor() as i64, s.a[2].floor() as i64);
            let ground = g.surface_height(x, z);
            // Down from the doline's floor: a node level with it or above
            // has no shaft (version 40 had them, upside down).
            assert!(
                s.a[1] <= (ground - 4) as f64,
                "shaft at ({x}, {z}) goes nowhere: floor {} under ground {ground}",
                s.a[1]
            );
            for y in (s.a[1].ceil() as i64)..=ground {
                let b = g.block_at(x, y, z);
                assert!(
                    b == blocks::AIR || b == blocks::WATER,
                    "shaft at ({x}, {z}) blocked at {y} by {b:?} (ground {ground})"
                );
            }
        }
        eprintln!(
            "{} shafts, every one open from its doline to its level",
            shafts.len()
        );
        // Most of version 40's 45 here were upside down (a node above its
        // doline's floor) and carved nothing; the rest are what this
        // glaciated pavement's few dolines allow.
        assert!(shafts.len() >= 5, "only {} shafts", shafts.len());
        assert!(t[2] > 0, "no stream on the present level");
        assert!(t[3] * 10 <= t[1].max(1), "older levels hold water: {t:?}");
    }
}
