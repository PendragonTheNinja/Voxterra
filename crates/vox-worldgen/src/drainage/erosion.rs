//! Valley erosion (M14 task 2): rivers cut the ground they run on.
//!
//! Stream-power incision — the rate a river lowers its bed grows with its
//! discharge and its slope, `E = K·Q^m·S` — solved implicitly, outlets
//! first, as Braun & Willett (2013) do: each cell relaxes toward its
//! receiver, already lowered this pass, so a knickpoint runs upstream in one
//! sweep and no step is ever unstable. `m = ½` (the usual exponent, and a
//! square root is exact on every machine). A few passes, re-routing between
//! them.
//!
//! **Discharge, not area, drives it**: a river's power is the water it
//! carries, so the wet tropics and the mountains' windward sides are cut
//! deep, deserts hardly at all — and their closed basins survive, as
//! Earth's do (the Great Basin, the Tarim, the Sahara's depressions). A
//! hollow on wet ground is cut through at its rim instead, the river
//! draining it; erosion never fills, and never lowers a bed below the one
//! it flows into, nor below sea level at the coast.
//!
//! **Walls retreat**: where a cut leaves a valley side steeper than
//! [`MAX_WALL_SLOPE`] (and steeper than the ground was), the side is
//! lowered to it, as hillslopes fail and wash into the river — so valleys
//! widen as they deepen and stay walkable (ADR-0010). Slopes erosion did
//! not make are left alone: mountains keep their own.
//!
//! It runs on a grid half the drainage grid's resolution (256-block cells
//! on the default world), four times cheaper; what it returns is the
//! change, interpolated: the elevation's erosion stage, read by the
//! drainage grid and by chunks and the LOD alike, while climate keeps
//! reading the base (ADR-0017).

use super::flood;

/// Passes of route-then-incise.
const PASSES: usize = 8;
/// Incision per pass for a river of [`Q_REF`] m³/s over a [`STEP_REF`]
/// step: the fraction of its drop to its receiver it loses. Smaller rivers
/// cut as the square root of their discharge.
const STRENGTH: f64 = 0.1;
/// A small stream's discharge: ~40 drainage cells of temperate runoff
/// (~0.7 km²). Our discharges are honest for our areas, which are small.
const Q_REF: f64 = 0.01;
const STEP_REF: f64 = 256.0;
/// The steepest valley side erosion leaves, rise over run (~31°).
const MAX_WALL_SLOPE: f64 = 0.6;
/// Canyons (M15): where a caprock holds the walls up — flash-flood
/// uplands, by weight — rivers cut harder and the walls stand steeper, so a
/// river crossing a plateau cuts a canyon rather than opening a valley
/// (the Colorado through its plateau). Incision multiplied by up to
/// `1 + CANYON_CUT`; sides up to [`CANYON_WALL_SLOPE`] (~72°).
const CANYON_CUT: f64 = 3.0;
const CANYON_WALL_SLOPE: f64 = 3.0;

/// Glacial troughs (M15 task 3, ADR-0026 §4 step 3): where ice lay in the
/// last ice age, glaciers followed the valleys and carved them into U's.
/// Ice weight from which a cell carries ice, and from which it is full.
const ICE_FROM: f32 = 0.5;
/// Ice flux (glaciated drainage cells upstream, by weight) below which a
/// cell is a valley head, not a trough.
const ICE_FLUX_FROM: f64 = 4.0;
/// Trough depth: blocks per √flux, the most, and the share of the valley's
/// own relief (the 5×5 cells' highest ground above it) it may reach — ice
/// deepens valleys in proportion to the relief that channels it; on a
/// lowland ice sheet it only scours (the lake districts).
const TROUGH_DEPTH_PER_ROOT: f64 = 8.0;
const TROUGH_MAX_DEPTH: f64 = 400.0;
const TROUGH_RELIEF_SHARE: f64 = 0.6;
/// Trough half-width: blocks per flux^¼ (floors ~100–400 wide).
const TROUGH_WIDTH_PER_QUARTER: f64 = 30.0;
/// The relief (the rim above the valley, blocks) over which ice comes to
/// be channelled into a trough, and the flux from which a trough is full.
const TROUGH_RELIEF: (f64, f64) = (100.0, 250.0);
const TROUGH_FLUX_FULL: f64 = 16.0;
/// Inner valleys (M15 task 5): every river of [`INNER_FROM_M3S`] or more
/// runs in a valley of its own, cut at block scale along its line — the
/// erosion grid's 256-block cells could only open valleys ~500 wide, and a
/// large river sat 11–19 blocks below the ground 384 blocks off (M14's
/// carried item). Depth: [`INNER_PER_DECADE`] blocks per decade of
/// discharge above it, at most [`INNER_MAX_DEPTH`]; the floor at least
/// [`INNER_FLOOR_PER_WIDTH`]× the river's width plus [`INNER_FLOOR`]
/// across — its meander belt — and its sides no steeper than
/// [`MAX_WALL_SLOPE`]. Floors never rise downstream, so it ponds nothing.
const INNER_FROM_M3S: f64 = 0.1;
const INNER_PER_DECADE: f64 = 8.0;
const INNER_MAX_DEPTH: f64 = 30.0;
const INNER_FLOOR: f64 = 20.0;
const INNER_FLOOR_PER_WIDTH: f64 = 3.0;
/// An inner valley's cut fades out over this many of its depths beyond its
/// floor (a smoothstep: its steepest ~1.5 × share ÷ this ≈ 0.6, as
/// [`MAX_WALL_SLOPE`]), and lowers ground at most this share of its depth.
const INNER_FADE: f32 = 3.5;
const INNER_CUT_SHARE: f32 = 1.5;
/// Canyons (M15): on caprock (the flash-flood weight, from
/// [`CANYON_WEIGHT`] in full by its top) every wash of [`CANYON_FROM_M3S`]
/// or more cuts down [`CANYON_SHARE`] of the way to the floor it drains to,
/// at most [`CANYON_MAX_DEPTH`], its walls fading over [`CANYON_FADE`] of
/// its depth — near sheer. So a canyon is deepest where it leaves the
/// plateau and shallows headward into it, as the plateau's edge is eaten
/// back. Washes, not rivers: a dry upland's rivers of 0.1+ m³/s, the only
/// ones the network had cut canyons for, almost never cross it.
const CANYON_WEIGHT: (f32, f32) = (0.3, 0.7);
const CANYON_FROM_M3S: f64 = 0.001;
const CANYON_SHARE: f64 = 0.9;
const CANYON_MAX_DEPTH: f64 = 200.0;
const CANYON_FADE: f32 = 0.3;
/// How far inner valleys' lines wander either way, blocks ([`Troughs::wander`]).
const VALLEY_WANDER: f64 = 20.0;
/// Shallower than this, no inner valley is kept, blocks.
const INNER_MIN_DEPTH: f64 = 2.0;
/// The river's width per √(m³/s), as the chunks draw it
/// (`rivers::WIDTH_PER_ROOT_Q`).
const RIVER_WIDTH_PER_ROOT_Q: f64 = 8.0;

/// Shallower than this, no trough is kept, blocks.
const TROUGH_MIN_DEPTH: f64 = 3.0;
/// The widest a trough's half-width gets, blocks.
const TROUGH_MAX_HALF: f64 = 200.0;
/// A trough meeting the sea is cut to this share of its depth there: the
/// fjord's sill.
const SILL_SHARE: f64 = 0.3;

/// The rock a cell's river cuts, from the top down (M18, ADR-0030 §2):
/// each bed's bottom (a world height; the last goes down for ever) and its
/// erodibility, relative to sandstone's 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Hardness {
    beds: Vec<(i32, f32)>,
}

/// Erodibility at or below which a rock is resistant (ADR-0030 §1).
pub const RESISTANT: f32 = 0.6;
/// How far below its surface a caprock may lie and still hold canyon
/// walls up, blocks.
const CAPROCK_REACH: i32 = 120;

impl Hardness {
    /// Rock of one erodibility all the way down: a world without rock
    /// (the elevation field alone, tests), cut as before M18, and taken to
    /// have a caprock wherever M15's flash floods make canyons.
    pub fn uniform() -> Self {
        Self {
            beds: vec![(i32::MIN, 1.0)],
        }
    }

    /// From beds top down, `(bottom, erodibility)`; neighbours of one
    /// erodibility merged.
    pub fn from_beds(beds: impl IntoIterator<Item = (i32, f32)>) -> Self {
        let mut out: Vec<(i32, f32)> = Vec::new();
        for (bottom, k) in beds {
            match out.last_mut() {
                Some(last) if last.1 == k => last.0 = bottom,
                _ => out.push((bottom, k)),
            }
        }
        if let Some(last) = out.last_mut() {
            last.0 = i32::MIN;
        } else {
            out.push((i32::MIN, 1.0));
        }
        Self { beds: out }
    }

    /// The same rock with every erodibility multiplied by `f`.
    pub fn scaled(mut self, f: f32) -> Self {
        for b in &mut self.beds {
            b.1 *= f;
        }
        self
    }

    fn index(&self, h: f64) -> usize {
        self.beds
            .iter()
            .position(|&(bottom, _)| h > f64::from(bottom))
            .unwrap_or(self.beds.len() - 1)
    }

    /// The erodibility of the rock at height `h`.
    pub fn at(&self, h: f64) -> f32 {
        self.beds[self.index(h)].1
    }

    /// Whether a resistant bed lies within [`CAPROCK_REACH`] below `h`
    /// over weaker rock: what holds a canyon's walls up. Uniform rock
    /// counts as one (see [`Self::uniform`]).
    pub fn caprock(&self, h: f64) -> bool {
        if self.beds.len() == 1 {
            return true;
        }
        let i = self.index(h);
        let floor = h - f64::from(CAPROCK_REACH);
        let mut top = h;
        for k in i..self.beds.len() {
            if top < floor {
                break;
            }
            let (bottom, e) = self.beds[k];
            if e <= RESISTANT && self.beds.get(k + 1).is_some_and(|b| b.1 > e) {
                return true;
            }
            top = f64::from(bottom);
        }
        false
    }
}

/// The steepest wall erosion leaves in rock of erodibility `k`: steeper in
/// hard rock, gentler in soft (ADR-0030 §2).
fn wall_for(k: f32) -> f64 {
    (MAX_WALL_SLOPE / f64::from(k).max(0.01).sqrt()).clamp(0.35, 1.5)
}

/// The erosion stage: the change erosion made, on its own grid.
pub(super) struct Erosion {
    pub(super) nx: usize,
    pub(super) nz: usize,
    pub(super) cell_x: f64,
    pub(super) cell_z: f64,
    /// Blocks, never positive, at each cell's centre.
    pub(super) delta: Vec<f32>,
    /// Glacial troughs (M15): one per glaciated drainage cell, a U-shaped
    /// surface along the line from its centre to its receiver's — the
    /// ground is the lower of its own and the nearest troughs'.
    pub(super) troughs: Troughs,
    /// Rivers' inner valleys (M15 task 5), the same way: one per drainage
    /// cell a river of [`INNER_FROM_M3S`] runs through.
    pub(super) valleys: Troughs,
}

/// How a set of lines is drawn: its walls beyond the floor (rise over
/// run), how many cells around a column it is looked for, and whether its
/// heads are cirques and its lines past the last kept cell taper to their
/// own ground (a glacier's snout) or run on down to the receiver's (a
/// river's mouth, its target kept in `rim`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Style {
    pub(super) wall: f32,
    pub(super) search: i64,
    pub(super) glacial: bool,
}

/// Glacial troughs: 3:1 walls, cirques, snouts.
pub(super) const GLACIAL: Style = Style {
    wall: TROUGH_WALL,
    search: SEARCH,
    glacial: true,
};
/// Rivers' inner valleys: walkable walls; a line reaches 100 blocks or so
/// from itself, within two cells.
pub(super) const FLUVIAL: Style = Style {
    wall: MAX_WALL_SLOPE as f32,
    search: 2,
    glacial: false,
};

/// The glacial troughs, on the drainage grid (M15 task 3). Kept as lines,
/// not a grid of heights: a 128-block grid interpolated showed through as
/// squares (M14's lesson); a U about a line follows the valley.
#[derive(Default)]
pub(super) struct Troughs {
    pub(super) style: Option<Style>,
    /// Drainage cells per axis, blocks per cell.
    pub(super) grid: (usize, usize, f64, f64),
    /// Per drainage cell: its trough's index in `cells`, or `u32::MAX`.
    pub(super) index: Vec<u32>,
    /// Per drainage cell: whether any trough is within [`SEARCH`] cells.
    pub(super) near: Vec<bool>,
    pub(super) cells: Vec<Trough>,
}

/// One trough cell, the line from its centre to its receiver's: the
/// floor's level, the depth cut, the half-width and the rim (the ground
/// the U widens out to) at its centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Trough {
    pub(super) cell: u32,
    pub(super) receiver: u32,
    pub(super) floor: f32,
    pub(super) depth: f32,
    pub(super) half: f32,
    pub(super) rim: f32,
    /// Over how many of its depths an inner valley's cut fades beyond its
    /// floor (river valleys [`INNER_FADE`], canyons [`CANYON_FADE`]);
    /// unused by troughs.
    pub(super) fade: f32,
    /// Whether no trough flows into it: a glacier's head, where the trough
    /// tapers in from nothing (round caps there drew bowls on every
    /// hillside a short glacier began on).
    pub(super) head: bool,
}

/// How many cells around a column its troughs are looked for.
const SEARCH: i64 = 3;
/// A trough's walls beyond its floor's half-width, rise over run, and the
/// last stretch before the search's edge, blocks, over which they rise
/// past any ground — so no trough ever ends in a step where the search
/// stops looking.
const TROUGH_WALL: f32 = 3.0;
const TROUGH_EDGE: f32 = 32.0;

/// Cirques (M15 task 3): the bowl at a glacier's head — radius (blocks),
/// depth below the head as a share of the rim's height above it, and the
/// most and least it is cut.
const CIRQUE_RADIUS: f32 = 120.0;
const CIRQUE_RELIEF_SHARE: f32 = 0.35;
const CIRQUE_MAX_DEPTH: f32 = 80.0;
const CIRQUE_MIN_DEPTH: f32 = 8.0;
/// The most a cirque's floor lies below the ground where its glacier
/// leaves it, blocks: a tarn's lip. A cirque is an armchair open downhill;
/// cut deeper than the slope below it falls across the bowl, its downhill
/// wall stood up as a ring — a crater (found on the tectonic terrain,
/// `cirques_open_downhill`).
const CIRQUE_LIP: f32 = 6.0;

/// The shortest step from one cell index to another, across the seam.
fn step(a: i64, b: i64, n: usize) -> i64 {
    let d = (b - a).rem_euclid(n as i64);
    if d > n as i64 / 2 { d - n as i64 } else { d }
}

/// How deep a glacier's head is cut into a cirque: a share of the rim's
/// height above it, no deeper than the ground falls across the bowl toward
/// its valley (`fall`, blocks per block, from the head to its receiver's
/// ground) and a tarn's lip.
fn cirque_cut(t: &Trough, fall: f32) -> f32 {
    let head = t.floor + t.depth;
    let share = (CIRQUE_RELIEF_SHARE * (t.rim - head)).min(CIRQUE_MAX_DEPTH);
    share.min(fall.max(0.0) * CIRQUE_RADIUS + CIRQUE_LIP)
}

/// A cirque's height above its floor at `r` blocks from its centre: flat
/// (quartic) across the floor, the trough's steep walls beyond, and the
/// same rise past any ground at the search's edge.
fn cirque_profile(r: f32, depth: f32, reach: f32) -> f32 {
    let e = (r / CIRQUE_RADIUS).min(1.0);
    let mut h = depth * e * e * e * e + TROUGH_WALL * (r - CIRQUE_RADIUS).max(0.0);
    let edge = r - (reach - TROUGH_EDGE);
    if edge > 0.0 {
        h += 100.0 * edge;
    }
    h
}

/// A trough's height above its floor at `d` blocks from its line: a
/// parabola over the floor (`depth` at `half`), steep walls beyond, and a
/// rise past any ground in the last [`TROUGH_EDGE`] blocks of `reach`.
fn u_profile(d: f32, half: f32, depth: f32, reach: f32, wall: f32) -> f32 {
    let e = (d / half).min(1.0);
    let mut h = depth * e * e + wall * (d - half).max(0.0);
    let edge = d - (reach - TROUGH_EDGE);
    if edge > 0.0 {
        h += 100.0 * edge;
    }
    h
}

impl Erosion {
    /// Erode the drainage grid's ground (`fnx`×`fnz` cells of `cell`
    /// blocks): `base` heights, the `sea`, each cell's `runoff`, m³/s, and
    /// its `canyon` weight and its `ice` weight (`[0, 1]`, M15), and the
    /// `rock` of each of its own cells (M18: half the drainage grid's
    /// resolution, `(fnx / 2) × (fnz / 2)`).
    #[allow(clippy::too_many_arguments)] // the drainage grid's fields, each its own
    pub(super) fn build(
        fnx: usize,
        fnz: usize,
        cell: (f64, f64),
        base: &[i32],
        sea: &[bool],
        runoff: &[f64],
        canyon: &[f32],
        ice: &[f32],
        rock: &[Hardness],
        ground: &(dyn Fn(f64, f64) -> f64 + Sync),
    ) -> Self {
        // Two by two drainage cells to one: the mean height, the summed
        // runoff, sea where most of it is.
        let (nx, nz) = (fnx / 2, fnz / 2);
        let n = nx * nz;
        let fine = |i: usize, j: usize, di: usize, dj: usize| (2 * j + dj) * fnx + 2 * i + di;
        let mut h = vec![0.0f64; n];
        let mut wet = vec![false; n];
        let mut shed = vec![0.0f64; n];
        let mut cap = vec![0.0f64; n];
        for j in 0..nz {
            for i in 0..nx {
                let c = j * nx + i;
                let (mut sum, mut seas) = (0i64, 0);
                for (di, dj) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let f = fine(i, j, di, dj);
                    sum += i64::from(base[f]);
                    seas += usize::from(sea[f]);
                    shed[c] += runoff[f];
                    cap[c] += 0.25 * f64::from(canyon[f]);
                }
                h[c] = sum as f64 / 4.0;
                wet[c] = seas >= 2;
            }
        }
        debug_assert_eq!(rock.len(), n);
        // Canyons need a caprock (ADR-0030 §2).
        for c in 0..n {
            if !rock[c].caprock(h[c]) {
                cap[c] = 0.0;
            }
        }
        let start = h.clone();
        let (cell_x, cell_z) = (cell.0 * 2.0, cell.1 * 2.0);
        let diagonal = (cell_x * cell_x + cell_z * cell_z).sqrt(); // sqrt, not hypot: exact everywhere
        let step = |a: usize, b: usize| {
            if a % nx == b % nx {
                cell_z
            } else if a / nx == b / nx {
                cell_x
            } else {
                diagonal
            }
        };
        let none = vec![false; n];
        let mut surface = vec![0i32; n];
        let mut q = vec![0.0f64; n];
        for _ in 0..PASSES {
            for c in 0..n {
                surface[c] = h[c].round() as i32;
            }
            let (receiver, order) = flood(nx, nz, &surface, &wet, &none, &none);
            q.copy_from_slice(&shed);
            for &c in order.iter().rev() {
                let r = receiver[c as usize] as usize;
                if r != c as usize {
                    q[r] += q[c as usize];
                }
            }
            for &c in &order {
                let c = c as usize;
                if wet[c] {
                    continue;
                }
                let r = receiver[c] as usize;
                let floor = if wet[r] { 0.0 } else { h[r] };
                if h[c] <= floor {
                    continue; // a hollow's floor: erosion does not fill
                }
                // The rock it is cutting, now (ADR-0030 §2).
                let f = STRENGTH
                    * (q[c] / Q_REF).sqrt()
                    * (STEP_REF / step(c, r))
                    * (1.0 + CANYON_CUT * cap[c])
                    * f64::from(rock[c].at(h[c]));
                h[c] = (h[c] + f * floor) / (1.0 + f);
            }
            retreat_walls(nx, nz, &mut h, &start, &wet, &cap, rock, step);
        }
        let delta = (0..n).map(|c| (h[c] - start[c]).min(0.0) as f32).collect();
        let mut erosion = Self {
            nx,
            nz,
            cell_x,
            cell_z,
            delta,
            troughs: Troughs::default(),
            valleys: Troughs::default(),
        };
        let troughs = glaciate(fnx, fnz, cell, base, sea, ice, |x, z| erosion.at(x, z));
        erosion.troughs = troughs;
        let eroded = |x: f64, z: f64, h: f64| {
            let h = h + f64::from(erosion.at(x, z));
            erosion.troughs.at(x, z).map_or(h, |t| h.min(f64::from(t)))
        };
        erosion.valleys = incise(fnx, fnz, cell, base, sea, runoff, canyon, ground, eroded);
        erosion
    }

    /// The rivers' change at a point, blocks (never positive): smooth
    /// between cell centres, on any lap of the world.
    pub(super) fn at(&self, x: f64, z: f64) -> f32 {
        // Never above the ground: the curve can overshoot a little beside a
        // deep cut, and erosion only lowers.
        interpolate(
            &self.delta,
            self.nx,
            self.nz,
            x / self.cell_x,
            z / self.cell_z,
        )
        .min(0.0)
    }

    /// The ground at a point after erosion, from its ground `h` before:
    /// cut by the rivers, then the lower of that and any glacial trough's
    /// U (M15).
    pub(super) fn apply(&self, x: f64, z: f64, h: i64) -> i64 {
        let h = h + self.at(x, z).round() as i64;
        let h = match self.troughs.at(x, z) {
            Some(t) => h.min(t.floor() as i64),
            None => h,
        };
        h - self.valleys.cut(x, z, h as f32).round() as i64
    }
}

impl Erosion {
    /// Glacier heads: node and cirque depth (tests and surveys).
    #[cfg(test)]
    pub(super) fn glacier_heads(&self) -> Vec<(f64, f64, f32)> {
        let (nx, _, cx, cz) = self.troughs.grid;
        self.troughs
            .cells
            .iter()
            .filter(|t| t.head)
            .map(|t| {
                let c = t.cell as usize;
                let (i, j) = ((c % nx) as i64, (c / nx) as i64);
                let a = super::rivers::node(c, i, j, (cx, cz));
                (a.0, a.1, cirque_cut(t, self.troughs.fall(t, (cx, cz))))
            })
            .collect()
    }
}

impl Troughs {
    /// How steeply the ground falls from a trough cell's node to its
    /// receiver's (blocks per block; the receiver's ground is its own where
    /// no trough runs on), as [`Self::at`] reads it for a cirque.
    #[cfg(test)]
    fn fall(&self, t: &Trough, (cx, cz): (f64, f64)) -> f32 {
        let nx = self.grid.0;
        let nz = self.grid.1;
        let (c, r) = (t.cell as usize, t.receiver as usize);
        let (ci, cj) = ((c % nx) as i64, (c / nx) as i64);
        let (ri, rj) = ((r % nx) as i64, (r / nx) as i64);
        let a = super::rivers::node(c, ci, cj, (cx, cz));
        let b = super::rivers::node(r, ci + step(ci, ri, nx), cj + step(cj, rj, nz), (cx, cz));
        let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt() as f32;
        let head = t.floor + t.depth;
        let to_ground = match self.index[r] {
            u32::MAX => head,
            n => self.cells[n as usize].floor + self.cells[n as usize].depth,
        };
        (head - to_ground) / len.max(1.0)
    }

    /// The troughs from their cells (ascending), with the index and the
    /// search flags rebuilt.
    pub(super) fn from_cells(
        style: Style,
        (nx, nz): (usize, usize),
        (cx, cz): (f64, f64),
        cells: Vec<Trough>,
    ) -> Self {
        let n = nx * nz;
        let mut index = vec![u32::MAX; n];
        let mut near = vec![false; n];
        let at = |i: i64, j: i64| {
            (j.rem_euclid(nz as i64) as usize) * nx + i.rem_euclid(nx as i64) as usize
        };
        for (k, t) in cells.iter().enumerate() {
            let c = t.cell as usize;
            index[c] = k as u32;
            let (i, j) = ((c % nx) as i64, (c / nx) as i64);
            for dj in -style.search..=style.search {
                for di in -style.search..=style.search {
                    near[at(i + di, j + dj)] = true;
                }
            }
        }
        Self {
            style: Some(style),
            grid: (nx, nz, cx, cz),
            index,
            near,
            cells,
        }
    }

    /// The half-width of the floor of drainage cell `c`'s line, if it has
    /// one, blocks.
    pub(super) fn half_at(&self, c: usize) -> Option<f32> {
        match self.index.get(c) {
            Some(&k) if k != u32::MAX => Some(self.cells[k as usize].half),
            _ => None,
        }
    }

    /// A smooth wander for inner valleys' lines (M15 task 6): value noise
    /// on the drainage grid's corners, hashed by their wrapped index (so it
    /// tiles with the world), smoothstepped between — each axis in
    /// `[-1, 1]`. Straight node-to-node valleys and canyons read as cuts
    /// ruled across the land, and the streams in them, bent to the low
    /// ground, ran off their floors.
    fn wander(&self, x: f64, z: f64) -> (f64, f64) {
        let (nx, nz, cx, cz) = self.grid;
        let (u, v) = (x / cx, z / cz);
        let (i, j) = (u.floor() as i64, v.floor() as i64);
        let (fu, fv) = (u - i as f64, v - j as f64);
        let s = |f: f64| f * f * (3.0 - 2.0 * f);
        let (su, sv) = (s(fu), s(fv));
        let corner = |di: i64, dj: i64, salt: u64| {
            let ii = (i + di).rem_euclid(nx as i64) as u64;
            let jj = (j + dj).rem_euclid(nz as i64) as u64;
            let h = super::mix(salt ^ (jj << 32 | ii));
            (h >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
        };
        let at = |salt: u64| {
            let a = corner(0, 0, salt) + (corner(1, 0, salt) - corner(0, 0, salt)) * su;
            let b = corner(0, 1, salt) + (corner(1, 1, salt) - corner(0, 1, salt)) * su;
            a + (b - a) * sv
        };
        (at(0x5A11_E701), at(0x5A11_E702))
    }

    /// How far a river's inner valleys lower ground `h` at a point, blocks
    /// (never negative): along each line near, the ground within the
    /// floor's half-width goes down to the floor, and beyond it the cut
    /// fades out smoothly over [`INNER_FADE`] depths — the most it lowers
    /// anywhere [`INNER_CUT_SHARE`] of the depth. Lowered, not clipped to
    /// a surface: a U about straight lines between the network's nodes,
    /// taken as the lower of it and the ground, sliced ridged hillsides
    /// into flat facets with straight edges; lowered, the hillside keeps
    /// its ridges down to the floor.
    pub(super) fn cut(&self, x: f64, z: f64, h: f32) -> f32 {
        let Some(style) = self.style.filter(|_| !self.cells.is_empty()) else {
            return 0.0;
        };
        let (nx, nz, cx, cz) = self.grid;
        let (fi, fj) = ((x / cx).floor() as i64, (z / cz).floor() as i64);
        let wrap0 = |i: i64, j: i64| {
            (j.rem_euclid(nz as i64) as usize) * nx + i.rem_euclid(nx as i64) as usize
        };
        if !self.near[wrap0(fi, fj)] {
            return 0.0;
        }
        // The column, wandered: every line near bends the same way here.
        let (wx, wz) = self.wander(x, z);
        let (x, z) = (x + VALLEY_WANDER * wx, z + VALLEY_WANDER * wz);
        let wrap = |i: i64, j: i64| {
            (j.rem_euclid(nz as i64) as usize) * nx + i.rem_euclid(nx as i64) as usize
        };
        if !self.near[wrap(fi, fj)] {
            return 0.0;
        }
        let mut most = 0.0f32;
        for dj in -style.search..=style.search {
            for di in -style.search..=style.search {
                let (ci, cj) = (fi + di, fj + dj);
                let k = self.index[wrap(ci, cj)];
                if k == u32::MAX {
                    continue;
                }
                let t = self.cells[k as usize];
                let r = t.receiver as usize;
                let (ri, rj) = ((r % nx) as i64, (r / nx) as i64);
                let a = super::rivers::node(t.cell as usize, ci, cj, (cx, cz));
                let b =
                    super::rivers::node(r, ci + step(ci, ri, nx), cj + step(cj, rj, nz), (cx, cz));
                let (vx, vz) = (b.0 - a.0, b.1 - a.1);
                let len2 = vx * vx + vz * vz;
                let raw_u = if len2 > 0.0 {
                    ((x - a.0) * vx + (z - a.1) * vz) / len2
                } else {
                    0.0
                };
                let u = raw_u.clamp(0.0, 1.0);
                let (px, pz) = (a.0 + u * vx - x, a.1 + u * vz - z);
                let d = (px * px + pz * pz).sqrt() as f32;
                let next = self.index[r];
                let (to_ground, to_depth, to_half, to_fade) = if next == u32::MAX {
                    (t.rim, 0.0, t.half, t.fade)
                } else {
                    let n = self.cells[next as usize];
                    (n.floor + n.depth, n.depth, n.half, n.fade)
                };
                let u = u as f32;
                let fade = t.fade + (to_fade - t.fade) * u;
                let ground = t.floor + t.depth + (to_ground - t.floor - t.depth) * u;
                let mut depth = t.depth + (to_depth - t.depth) * u;
                if t.head {
                    depth *= if raw_u <= 0.0 { 0.0 } else { u };
                }
                if depth <= 0.0 {
                    continue;
                }
                let half = t.half + (to_half - t.half) * u;
                let e = ((d - half) / (fade * depth)).clamp(0.0, 1.0);
                let w = 1.0 - e * e * (3.0 - 2.0 * e);
                if w <= 0.0 {
                    continue;
                }
                let floor = ground - depth;
                let cut = (h - floor).clamp(0.0, INNER_CUT_SHARE * depth) * w;
                most = most.max(cut);
            }
        }
        most
    }

    /// The lowest trough surface at a point, blocks, if a trough reaches
    /// it: the U `floor + depth·(d / half)²` about each trough line near,
    /// out to its rim. Along a line its values run from the cell's to its
    /// receiver's — or, past the snout, taper to nothing.
    pub(super) fn at(&self, x: f64, z: f64) -> Option<f32> {
        let style = self.style.filter(|_| !self.cells.is_empty())?;
        let (nx, nz, cx, cz) = self.grid;
        let reach = style.search as f32 * cx.min(cz) as f32;
        let (fi, fj) = ((x / cx).floor() as i64, (z / cz).floor() as i64);
        let wrap = |i: i64, j: i64| {
            (j.rem_euclid(nz as i64) as usize) * nx + i.rem_euclid(nx as i64) as usize
        };
        if !self.near[wrap(fi, fj)] {
            return None;
        }
        let mut best: Option<f32> = None;
        for dj in -style.search..=style.search {
            for di in -style.search..=style.search {
                let (ci, cj) = (fi + di, fj + dj);
                let k = self.index[wrap(ci, cj)];
                if k == u32::MAX {
                    continue;
                }
                let t = self.cells[k as usize];
                let r = t.receiver as usize;
                let (ri, rj) = ((r % nx) as i64, (r / nx) as i64);
                let (si, sj) = (step(ci, ri, nx), step(cj, rj, nz));
                // The line in this column's lap, between the network's own
                // jittered nodes, so the river runs on the trough's floor.
                let a = super::rivers::node(t.cell as usize, ci, cj, (cx, cz));
                let b = super::rivers::node(r, ci + si, cj + sj, (cx, cz));
                let (vx, vz) = (b.0 - a.0, b.1 - a.1);
                let len2 = vx * vx + vz * vz;
                let raw_u = if len2 > 0.0 {
                    ((x - a.0) * vx + (z - a.1) * vz) / len2
                } else {
                    0.0
                };
                let u = raw_u.clamp(0.0, 1.0);
                let (px, pz) = (a.0 + u * vx - x, a.1 + u * vz - z);
                let d = (px * px + pz * pz).sqrt() as f32;
                // Along the line, the ground before the ice and the depth
                // cut run from this cell's to its receiver's trough — or,
                // past the snout, the depth to nothing; the floor is the one
                // less the other, so a tapering trough rises to the ground
                // rather than leaving its floor deep.
                let next = self.index[r];
                let ground = t.floor + t.depth;
                let (to_ground, to_depth, to_half) = if next == u32::MAX {
                    // A glacier's snout rises to its own ground; a river's
                    // valley runs on down to its receiver's (the sea's, a
                    // lake's), so it never ends in a dam.
                    (if style.glacial { ground } else { t.rim }, 0.0, t.half)
                } else {
                    let n = self.cells[next as usize];
                    (n.floor + n.depth, n.depth, n.half)
                };
                let u = u as f32;
                let ground = ground + (to_ground - ground) * u;
                let mut depth = t.depth + (to_depth - t.depth) * u;
                if t.head && style.glacial {
                    // Nothing behind a glacier's head; it deepens from there.
                    depth *= if raw_u <= 0.0 { 0.0 } else { u };
                    // And its head is a cirque: a bowl about the node, its
                    // flat floor below the lip where the trough leaves it
                    // (a tarn's basin), its headwall cut steep into the
                    // mountain behind.
                    let head = t.floor + t.depth;
                    let fall = (head - to_ground) / (len2.sqrt() as f32).max(1.0);
                    let cut = cirque_cut(&t, fall);
                    if cut >= CIRQUE_MIN_DEPTH {
                        let (rx, rz) = (x - a.0, z - a.1);
                        let r = (rx * rx + rz * rz).sqrt() as f32;
                        let bowl = head - cut + cirque_profile(r, cut, reach);
                        if best.is_none_or(|b| bowl < b) {
                            best = Some(bowl);
                        }
                    }
                }
                if t.head && !style.glacial {
                    // A stream's valley starts from nothing at its head.
                    depth *= if raw_u <= 0.0 { 0.0 } else { u };
                }
                if depth <= 0.0 {
                    continue;
                }
                let half = (t.half + (to_half - t.half) * u).max(1.0);
                let floor = ground - depth;
                let surface = floor + u_profile(d, half, depth, reach, style.wall);
                if best.is_none_or(|b| surface < b) {
                    best = Some(surface);
                }
            }
        }
        best
    }
}

/// Catmull–Rom between the centres of a wrapping `nx`×`nz` grid, at
/// `(u, v)` in cells: through every centre's value and smooth across cell
/// edges. Bilinear was continuous but creased at every edge, and in steep
/// mountains the 256-block grid showed through as squares (M15, found in
/// the glaciated ranges).
fn interpolate(field: &[f32], nx: usize, nz: usize, u: f64, v: f64) -> f32 {
    let (u, v) = (u - 0.5, v - 0.5);
    let (fu, fv) = (u.floor(), v.floor());
    let (tu, tv) = ((u - fu) as f32, (v - fv) as f32);
    let wrap = |a: i64, n: usize| a.rem_euclid(n as i64) as usize;
    let (i0, j0) = (fu as i64, fv as i64);
    let weights = |t: f32| {
        let (t2, t3) = (t * t, t * t * t);
        [
            0.5 * (-t3 + 2.0 * t2 - t),
            0.5 * (3.0 * t3 - 5.0 * t2 + 2.0),
            0.5 * (-3.0 * t3 + 4.0 * t2 + t),
            0.5 * (t3 - t2),
        ]
    };
    let (wu, wv) = (weights(tu), weights(tv));
    let mut sum = 0.0;
    for (b, wb) in wv.iter().enumerate() {
        let j = wrap(j0 - 1 + b as i64, nz);
        let mut row = 0.0;
        for (a, wa) in wu.iter().enumerate() {
            row += wa * field[j * nx + wrap(i0 - 1 + a as i64, nx)];
        }
        sum += wb * row;
    }
    sum
}

/// Find the glacial troughs on the drainage grid's ground (M15 task 3):
/// `base` heights cut by the rivers (`fluvial`), the `sea`, and each
/// cell's ice weight. Ice follows the valleys the rivers made, its flux
/// the glaciated catchment upstream; each trough cell's floor is cut to a
/// depth that grows with √flux (as a glacier's thickness does), its U as
/// wide as flux^¼, out to the valley's rim. Ice may cut below its outlet
/// (rivers may not): the basins it leaves are found by the routing that
/// follows and fill as ribbon lakes; a trough below sea level at the
/// coast is a fjord, its mouth cut shallower — the sill. A small valley
/// joining a large one is cut less deep and is left hanging.
fn glaciate(
    fnx: usize,
    fnz: usize,
    (cx, cz): (f64, f64),
    base: &[i32],
    sea: &[bool],
    ice: &[f32],
    fluvial: impl Fn(f64, f64) -> f32,
) -> Troughs {
    if ice.iter().all(|&w| w < ICE_FROM) {
        return Troughs::default();
    }
    let n = fnx * fnz;
    let centre = |c: usize| ((c % fnx) as f64 + 0.5, (c / fnx) as f64 + 0.5);
    let start: Vec<f64> = (0..n)
        .map(|c| {
            let (u, v) = centre(c);
            f64::from(base[c]) + f64::from(fluvial(u * cx, v * cz))
        })
        .collect();
    let surface: Vec<i32> = start.iter().map(|&h| h.round() as i32).collect();
    let none = vec![false; n];
    let (receiver, order) = flood(fnx, fnz, &surface, sea, &none, &none);
    // Ice flux, down the valleys while they stay glaciated (the snout is
    // where the weight ends).
    let mut flux: Vec<f64> = ice
        .iter()
        .map(|&w| if w >= ICE_FROM { f64::from(w) } else { 0.0 })
        .collect();
    for &c in order.iter().rev() {
        let (c, r) = (c as usize, receiver[c as usize] as usize);
        if r != c && flux[c] > 0.0 && ice[r] >= ICE_FROM {
            flux[r] += flux[c];
        }
    }
    let at = |i: i64, j: i64| {
        (j.rem_euclid(fnz as i64) as usize) * fnx + i.rem_euclid(fnx as i64) as usize
    };
    let mut cells = Vec::new();
    let mut kept = vec![false; n];
    let reach = SEARCH as f64 * cx.min(cz);
    for c in 0..n {
        let r = receiver[c] as usize;
        if flux[c] < ICE_FLUX_FROM || sea[c] || r == c {
            continue;
        }
        let (i, j) = ((c % fnx) as i64, (c / fnx) as i64);
        // The valley's rim: the highest ground around it.
        let mut rim = start[c];
        for dj in -2..=2 {
            for di in -2..=2 {
                rim = rim.max(start[at(i + di, j + dj)]);
            }
        }
        // Only valleys with relief to channel the ice: a lowland ice sheet
        // scours (M14's lake districts), it does not dig troughs — and its
        // grid-routed lines across flat ground drew a lattice of grooves.
        // Ramps, not thresholds: a cell just over one beside cells just
        // under it stood alone as a short groove with rounded ends.
        let ramp = |lo: f64, hi: f64, v: f64| {
            let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let full = ramp(f64::from(ICE_FROM), 1.0, f64::from(ice[c]))
            * ramp(TROUGH_RELIEF.0, TROUGH_RELIEF.1, rim - start[c])
            * ramp(ICE_FLUX_FROM, TROUGH_FLUX_FULL, flux[c]);
        let mut depth = (TROUGH_DEPTH_PER_ROOT * flux[c].sqrt())
            .min(TROUGH_MAX_DEPTH)
            .min(TROUGH_RELIEF_SHARE * (rim - start[c]))
            * full;
        if sea[r] {
            depth *= SILL_SHARE;
        }
        if depth < TROUGH_MIN_DEPTH {
            continue;
        }
        let floor = start[c] - depth;
        let half = (TROUGH_WIDTH_PER_QUARTER * flux[c].sqrt().sqrt()).min(TROUGH_MAX_HALF);
        // The U meets the rim within the search, or stops there.
        rim = rim.min(floor + depth * (reach / half).powi(2));
        kept[c] = true;
        cells.push(Trough {
            cell: c as u32,
            receiver: r as u32,
            floor: floor as f32,
            depth: depth as f32,
            half: half as f32,
            rim: rim as f32,
            fade: 0.0,
            head: true,
        });
    }
    // A head is a trough no kept trough flows into.
    let mut fed = vec![false; n];
    for t in &cells {
        if kept[t.receiver as usize] {
            fed[t.receiver as usize] = true;
        }
    }
    for t in &mut cells {
        t.head = !fed[t.cell as usize];
    }
    Troughs::from_cells(GLACIAL, (fnx, fnz), (cx, cz), cells)
}

/// The rivers' inner valleys (M15 task 5), on the drainage grid: routed
/// over the ground the erosion stage and the ice left (`cut(x, z)`: the
/// rivers' change and any trough's floor there), each cell a river of
/// [`INNER_FROM_M3S`] or more runs through gets a valley along its line,
/// its floor never rising downstream.
#[allow(clippy::too_many_arguments)] // the drainage grid's fields, each its own
fn incise(
    fnx: usize,
    fnz: usize,
    (cx, cz): (f64, f64),
    base: &[i32],
    sea: &[bool],
    runoff: &[f64],
    canyon: &[f32],
    ground: &(dyn Fn(f64, f64) -> f64 + Sync),
    eroded: impl Fn(f64, f64, f64) -> f64,
) -> Troughs {
    let n = fnx * fnz;
    let centre = |c: usize| ((c % fnx) as f64 + 0.5, (c / fnx) as f64 + 0.5);
    // Routed over the cells' centres, as the network is (their heights
    // after erosion: the base less the rivers' change and the troughs').
    let surface: Vec<i32> = (0..n)
        .map(|c| {
            let (u, v) = centre(c);
            let (x, z) = (u * cx, v * cz);
            eroded(x, z, f64::from(base[c])).round() as i32
        })
        .collect();
    let none = vec![false; n];
    let (receiver, order) = flood(fnx, fnz, &surface, sea, &none, &none);
    let mut q = runoff.to_vec();
    for &c in order.iter().rev() {
        let (c, r) = (c as usize, receiver[c as usize] as usize);
        if r != c {
            q[r] += q[c];
        }
    }
    // The ground at a cell's node, where its river runs, after erosion:
    // asked only of rivers' cells and their receivers. (From the centre,
    // up to ~40 blocks off the river on its valley's side, a floor came
    // out only a few blocks under the river.)
    let mut start = vec![f64::NAN; n];
    let mut at_node = |c: usize| {
        if start[c].is_nan() {
            let (i, j) = ((c % fnx) as i64, (c / fnx) as i64);
            let (x, z) = super::rivers::node(c, i, j, (cx, cz));
            start[c] = eroded(x, z, ground(x, z));
        }
        start[c]
    };
    // How much of a canyon a cell's wash cuts (0 off caprock).
    let cap = |c: usize| {
        let w =
            ((canyon[c] - CANYON_WEIGHT.0) / (CANYON_WEIGHT.1 - CANYON_WEIGHT.0)).clamp(0.0, 1.0);
        f64::from(w * w * (3.0 - 2.0 * w))
    };
    let river = |c: usize| {
        !sea[c]
            && receiver[c] as usize != c
            && (q[c] >= INNER_FROM_M3S || (q[c] >= CANYON_FROM_M3S && cap(c) > 0.0))
    };
    // The floor each river asks for: its node's ground less its depth.
    let mut floor = vec![f64::NAN; n];
    for c in (0..n).filter(|&c| river(c)) {
        let depth =
            (INNER_PER_DECADE * (q[c] / INNER_FROM_M3S).log10()).clamp(0.0, INNER_MAX_DEPTH);
        floor[c] = at_node(c) - depth;
    }
    // Carved on down, sources first: no floor above one upstream of it. A
    // node on its valley's side reads a few blocks high, and floors held
    // to it had stood the whole river on it — three quarters of large
    // rivers' cells cut only a few blocks.
    for &c in order.iter().rev() {
        let (c, r) = (c as usize, receiver[c as usize] as usize);
        if river(c) && river(r) {
            floor[r] = floor[r].min(floor[c]);
        }
    }
    // Then, outlets first, never below the floor it flows on into (or the
    // sea's level, or a receiver's ground with no valley) and never more
    // than the deepest a valley is cut: every valley falls all the way to
    // its mouth, and ponds nothing.
    let mut cells = Vec::new();
    let mut kept = vec![false; n];
    for &c in &order {
        let (c, r) = (c as usize, receiver[c as usize] as usize);
        if !river(c) {
            continue;
        }
        let below = if sea[r] {
            0.0
        } else if kept[r] {
            floor[r]
        } else {
            at_node(r)
        };
        let here = at_node(c);
        // A canyon: most of the way down to the floor below.
        let w = cap(c);
        let deepest = INNER_MAX_DEPTH + (CANYON_MAX_DEPTH - INNER_MAX_DEPTH) * w;
        let gorge = if w > 0.0 {
            below + (here - below) * (1.0 - CANYON_SHARE * w)
        } else {
            f64::INFINITY
        };
        let f = floor[c].min(gorge).max(here - deepest).max(below);
        if here - f < INNER_MIN_DEPTH {
            continue;
        }
        let width = RIVER_WIDTH_PER_ROOT_Q * q[c].sqrt();
        let depth = here - f;
        let half = 0.5 * (INNER_FLOOR + INNER_FLOOR_PER_WIDTH * width);
        floor[c] = f;
        kept[c] = true;
        cells.push(Trough {
            cell: c as u32,
            receiver: r as u32,
            floor: f as f32,
            depth: depth as f32,
            half: half as f32,
            // Where its line runs on to past the last kept cell: the
            // receiver's floor, or its ground, or the sea's level.
            rim: below as f32,
            fade: INNER_FADE + (CANYON_FADE - INNER_FADE) * w as f32,
            head: true,
        });
    }
    cells.sort_by_key(|t| t.cell);
    let mut fed = vec![false; n];
    for t in &cells {
        if kept[t.receiver as usize] {
            fed[t.receiver as usize] = true;
        }
    }
    for t in &mut cells {
        t.head = !fed[t.cell as usize];
    }
    Troughs::from_cells(FLUVIAL, (fnx, fnz), (cx, cz), cells)
}

/// Lower valley sides left steeper than their rock allows ([`wall_for`];
/// [`MAX_WALL_SLOPE`] in sandstone) by the cutting,
/// never below the slope the ground already had: two raster sweeps, each
/// taking the neighbours already swept.
#[allow(clippy::too_many_arguments)] // the erosion grid's fields, each its own
fn retreat_walls(
    nx: usize,
    nz: usize,
    h: &mut [f64],
    start: &[f64],
    wet: &[bool],
    cap: &[f64],
    rock: &[Hardness],
    step: impl Fn(usize, usize) -> f64,
) {
    let at = |i: usize, j: usize, di: isize, dj: isize| {
        let ii = (i as isize + di).rem_euclid(nx as isize) as usize;
        let jj = (j as isize + dj).rem_euclid(nz as isize) as usize;
        jj * nx + ii
    };
    let mut relax = |i: usize, j: usize, back: bool| {
        let c = j * nx + i;
        if wet[c] {
            return;
        }
        let s: isize = if back { 1 } else { -1 };
        for (di, dj) in [(s, 0), (s, s), (0, s), (-s, s)] {
            let nb = at(i, j, di, dj);
            let below = if wet[nb] { 0.0 } else { h[nb] };
            // The rock the wall stands in (ADR-0030 §2).
            let base = wall_for(rock[c].at(h[c]));
            let wall = base + (CANYON_WALL_SLOPE - base).max(0.0) * cap[c];
            let allowed = (wall * step(c, nb)).max(start[c] - start[nb]);
            if h[c] > below + allowed {
                h[c] = below + allowed;
            }
        }
    };
    for j in 0..nz {
        for i in 0..nx {
            relax(i, j, false);
        }
    }
    for j in (0..nz).rev() {
        for i in (0..nx).rev() {
            relax(i, j, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ground anywhere from a grid of 128-block cells' heights: its
    /// cell's (the tests' worlds are sampled only at cells).
    fn cell_ground(base: &[i32], nx: usize, nz: usize) -> impl Fn(f64, f64) -> f64 + Sync + '_ {
        move |x, z| {
            let i = ((x / 128.0).floor() as i64).rem_euclid(nx as i64) as usize;
            let j = ((z / 128.0).floor() as i64).rem_euclid(nz as i64) as usize;
            f64::from(base[j * nx + i])
        }
    }

    /// Canyons (M15): the same plateau, the same rain — with a caprock
    /// (flash-flood weight 1) its river cuts deeper and its walls stand
    /// steeper than without.
    #[test]
    fn caprock_cuts_canyons() {
        // 64×64 drainage cells of 128 blocks: a plateau 300 high falling
        // gently east to the sea in the last columns, a shallow trough
        // along its middle row so one river forms.
        let (fnx, fnz) = (64usize, 64usize);
        let mut base = vec![0i32; fnx * fnz];
        let mut sea = vec![false; fnx * fnz];
        for j in 0..fnz {
            for i in 0..fnx {
                let c = j * fnx + i;
                if i >= fnx - 4 {
                    sea[c] = true;
                    base[c] = -20;
                } else {
                    let trough = (j as i32 - 32).abs().min(6);
                    base[c] = 300 - 2 * i as i32 + 3 * trough;
                }
            }
        }
        let runoff = vec![0.000_05f64; fnx * fnz];
        let nearest = cell_ground(&base, fnx, fnz);
        let erode = |w: f32| {
            Erosion::build(
                fnx,
                fnz,
                (128.0, 128.0),
                &base,
                &sea,
                &runoff,
                &vec![w; fnx * fnz],
                &vec![0.0; fnx * fnz],
                &vec![Hardness::uniform(); (fnx / 2) * (fnz / 2)],
                &nearest,
            )
        };
        let (plain, capped) = (erode(0.0), erode(1.0));
        let deepest = |e: &Erosion| e.delta.iter().copied().fold(0.0f32, f32::min);
        assert!(
            deepest(&capped) < 1.15 * deepest(&plain),
            "canyon {} against valley {}",
            deepest(&capped),
            deepest(&plain)
        );
    }

    /// The plateau of [`caprock_cuts_canyons`] eroded with the rock
    /// `rock` gives every erosion cell (M18).
    fn plateau_in(rock: Hardness) -> Erosion {
        let (fnx, fnz) = (64usize, 64usize);
        let mut base = vec![0i32; fnx * fnz];
        let mut sea = vec![false; fnx * fnz];
        for j in 0..fnz {
            for i in 0..fnx {
                let c = j * fnx + i;
                if i >= fnx - 4 {
                    sea[c] = true;
                    base[c] = -20;
                } else {
                    let trough = (j as i32 - 32).abs().min(6);
                    base[c] = 300 - 2 * i as i32 + 3 * trough;
                }
            }
        }
        let runoff = vec![0.000_05f64; fnx * fnz];
        Erosion::build(
            fnx,
            fnz,
            (128.0, 128.0),
            &base,
            &sea,
            &runoff,
            &vec![0.0; fnx * fnz],
            &vec![0.0; fnx * fnz],
            &vec![rock; (fnx / 2) * (fnz / 2)],
            &cell_ground(&base, fnx, fnz),
        )
    }

    /// Rock in the erosion stage (M18, ADR-0030 §2): the same river cuts
    /// shale deeper than sandstone and sandstone deeper than granite; and a
    /// hard bed under soft rock holds it up, so the cut through the shale
    /// above it stops near the bed's top instead of going on down.
    #[test]
    fn rivers_cut_soft_rock_faster_than_hard() {
        let deepest = |e: &Erosion| e.delta.iter().copied().fold(0.0f32, f32::min);
        let one = |k: f32| plateau_in(Hardness::from_beds([(i32::MIN, k)]));
        let (shale, sandstone, granite) =
            (deepest(&one(2.0)), deepest(&one(1.0)), deepest(&one(0.4)));
        assert!(
            shale < sandstone && sandstone < granite && granite < 0.0,
            "shale {shale}, sandstone {sandstone}, granite {granite}"
        );
        // Shale down to 250, quartzite below it: the cut stops near 250.
        let bedded = plateau_in(Hardness::from_beds([(250, 2.0), (i32::MIN, 0.25)]));
        let soft = one(2.0);
        let held = bedded
            .delta
            .iter()
            .zip(&soft.delta)
            .filter(|(b, s)| **b > **s + 1.0)
            .count();
        assert!(held > 0, "the bed held nothing up");
        assert!(
            deepest(&bedded) > deepest(&soft),
            "{} {}",
            deepest(&bedded),
            deepest(&soft)
        );
    }

    /// Valleys open wide in soft rock and stand steep in hard (M18): the
    /// steepest wall each rock leaves.
    #[test]
    fn walls_stand_steeper_in_hard_rock() {
        assert!(wall_for(0.25) > wall_for(0.4) && wall_for(0.4) > wall_for(1.0));
        assert!(wall_for(1.0) > wall_for(2.0) && wall_for(2.0) > wall_for(4.0));
        assert_eq!(wall_for(1.0), MAX_WALL_SLOPE);
    }

    /// A caprock is a resistant bed near the surface over weaker rock.
    #[test]
    fn a_caprock_is_hard_over_soft() {
        // Shale above 400, a hard bed from 400 to 260, shale below.
        let cap = Hardness::from_beds([(400, 2.0), (260, 0.5), (i32::MIN, 2.0)]);
        assert!(cap.caprock(300.0), "standing on it");
        assert!(cap.caprock(500.0), "100 blocks of shale over it");
        assert!(!cap.caprock(600.0), "too far down");
        assert!(!cap.caprock(200.0), "below it");
        assert!(!Hardness::from_beds([(260, 2.0), (i32::MIN, 0.5)]).caprock(300.0));
        assert!(Hardness::uniform().caprock(0.0));
    }

    /// Glacial troughs (M15 task 3): a river's V in glaciated mountains is
    /// carved into a U — a floor several times wider at the bottom — and
    /// the carving only ever lowers the ground and leaves no step.
    #[test]
    fn ice_carves_a_valley_into_a_u() {
        // 64×64 drainage cells of 128 blocks: two mountain sides 0.5 rise
        // over run falling to a valley along the middle row, which falls
        // gently west to the sea.
        let (fnx, fnz) = (64usize, 64usize);
        let mut base = vec![0i32; fnx * fnz];
        let mut sea = vec![false; fnx * fnz];
        for j in 0..fnz {
            for i in 0..fnx {
                let c = j * fnx + i;
                if i < 2 {
                    sea[c] = true;
                    base[c] = -50;
                } else {
                    base[c] = 200 + 3 * i as i32 + 64 * (j as i32 - 32).abs();
                }
            }
        }
        let runoff = vec![0.000_01f64; fnx * fnz];
        let nearest = cell_ground(&base, fnx, fnz);
        let erode = |ice: f32| {
            Erosion::build(
                fnx,
                fnz,
                (128.0, 128.0),
                &base,
                &sea,
                &runoff,
                &vec![0.0; fnx * fnz],
                &vec![ice; fnx * fnz],
                &vec![Hardness::uniform(); (fnx / 2) * (fnz / 2)],
                &nearest,
            )
        };
        let (river, glacier) = (erode(0.0), erode(1.0));
        assert!(river.troughs.cells.is_empty() && !glacier.troughs.cells.is_empty());
        // Across the valley at x = 40 cells: the ground before (the V the
        // rivers left) and after.
        let x = 40.5 * 128.0;
        let before = |z: i64| {
            let h = f64::from(base[32 * fnx + 40]) + 0.5 * (z as f64 - 32.5 * 128.0).abs();
            river.apply(x, z as f64, h as i64)
        };
        let after = |z: i64| glacier.apply(x, z as f64, before(z));
        let zs = (24 * 128..41 * 128).step_by(1).collect::<Vec<i64>>();
        let floor = |f: &dyn Fn(i64) -> i64| {
            let low = zs.iter().map(|&z| f(z)).min().unwrap();
            zs.iter().filter(|&&z| f(z) <= low + 10).count()
        };
        let (v, u) = (floor(&before), floor(&after));
        assert!(
            u >= 3 * v,
            "floor within 10 blocks of the bottom: {u} blocks wide against the V's {v}"
        );
        // Its heads are cirques: at each node the ground is cut deep (at
        // least half the depth measured from the cell centre's ground)
        // below what the rivers left.
        let heads = glacier.glacier_heads();
        assert!(heads.iter().any(|h| h.2 >= CIRQUE_MIN_DEPTH));
        for &(hx, hz, cut) in heads.iter().filter(|h| h.2 >= CIRQUE_MIN_DEPTH) {
            let (i, j) = ((hx / 128.0) as usize, (hz / 128.0) as usize);
            let rivers = river.apply(hx, hz, i64::from(base[j * fnx + i]));
            let carved = glacier.apply(hx, hz, i64::from(base[j * fnx + i]));
            assert!(
                rivers - carved >= (cut * 0.5) as i64,
                "a cirque {} deep, cut {cut}",
                rivers - carved
            );
        }
        for w in zs.windows(2) {
            assert!(after(w[0]) <= before(w[0]));
            let step = (after(w[1]) - after(w[0])).abs();
            assert!(step <= 4, "a step of {step} at z = {}", w[0]);
        }
    }

    /// The rivers' erosion has no crease on its grid (M15: the 256-block
    /// grid showed as squares in steep mountains): the slope just either
    /// side of a cell's centre is nearly the same.
    #[test]
    fn erosion_is_smooth_across_its_grid() {
        // One deep cell among shallow ones.
        let (nx, nz) = (8usize, 8usize);
        let mut field = vec![-5.0f32; nx * nz];
        field[4 * nx + 4] = -300.0;
        let at = |u: f64| interpolate(&field, nx, nz, u, 4.5);
        // Bilinear creased at every cell centre: at cell 3's (u = 3.5),
        // beside the deep cell, it ran flat on one side and fell on the other.
        let e = 1e-3;
        let left = (at(3.5 - e) - at(3.5 - 2.0 * e)) / e as f32;
        let right = (at(3.5 + 2.0 * e) - at(3.5 + e)) / e as f32;
        assert!(
            (left - right).abs() < 0.05 * left.abs().max(1.0),
            "{left} against {right}"
        );
    }

    /// Canyon walls (M15): beside a cut 500 deep, a valley side retreats to
    /// 0.6 rise over run; under a caprock it stands at 3.
    #[test]
    fn caprock_holds_walls_steep() {
        let (nx, nz) = (9usize, 9usize);
        let start = vec![500.0f64; nx * nz];
        let centre = 4 * nx + 4;
        let side = |cap: f64| {
            let mut h = start.clone();
            h[centre] = 0.0;
            let step = |_: usize, _: usize| 100.0;
            retreat_walls(
                nx,
                nz,
                &mut h,
                &start,
                &vec![false; nx * nz],
                &vec![cap; nx * nz],
                &vec![Hardness::uniform(); nx * nz],
                step,
            );
            h[centre + 1]
        };
        assert_eq!(side(0.0), 0.6 * 100.0);
        assert_eq!(side(1.0), 3.0 * 100.0);
    }
}
