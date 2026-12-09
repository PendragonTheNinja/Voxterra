//! Karst (M18 task 4, ADR-0030 §5): what water does to rock it dissolves.
//!
//! - **Cones and towers** (fengcong, fenglin): in the wet tropics on
//!   thick carbonate, steep hills 40–200 blocks high on a lattice: where
//!   they crowd (uplands) round-topped cones whose feet merge; where they
//!   stand apart (the plain near base level) sheer towers. Built as the
//!   inselbergs are, before the drainage network, so rivers wind between
//!   them; where the plain is below the sea they are islands.
//! - **Dolines**: bowls 10–60 across and a quarter to a third as deep,
//!   one per lattice cell where the rock dissolves; at heavy rain a site
//!   has lesser bowls leaning on it, and where they merge an **uvala**.
//!   Laid after the network (the generator's `karst`), dry.
//! - **Grikes**: the joints of a limestone pavement, a block wide and
//!   one to three deep, in two sets at right angles, the clints between
//!   them three and seven blocks across.
//!
//! Every draw is a hash of a canonical lattice cell, so the layer tiles
//! with the world (ADR-0012).

use vox_core::WorldShape;

use crate::elevation::mix64;

/// A lattice: cell size, radius and height ranges (blocks), and its salt.
struct Kind {
    cell: i64,
    radius: (f64, f64),
    salt: u64,
}

const TOWER: Kind = Kind {
    cell: 200,
    radius: (30.0, 70.0),
    salt: 0xCA_0001,
};
const DOLINE: Kind = Kind {
    cell: 64,
    radius: (5.0, 30.0),
    salt: 0xCA_0002,
};

/// A tower's or cone's height, blocks.
const TOWER_HEIGHT: (f32, f32) = (40.0, 200.0);
/// The share of tower sites kept at full weight: all where they crowd,
/// this many where they stand apart.
const TOWER_APART_DENSITY: f32 = 0.45;
/// How much wider a crowded cone is than a lone tower (its feet merge
/// with its neighbours').
const CONE_WIDER: f64 = 0.4;
/// The profile's exponent, `h = H·(1 − rᵖ)`: a lone tower's sheer walls
/// and a crowded cone's slopes.
const TOWER_POWER: f32 = 6.0;
const CONE_POWER: f32 = 1.6;
/// How much the outline wobbles, a share of the radius (a noise of about
/// 40 blocks, finer than a tower), and the short axis's length against
/// the long's: towers follow the joints, never quite round.
const OUTLINE: f64 = 0.3;
const ASPECT: (f64, f64) = (0.6, 1.0);

/// A doline's depth against its width (a quarter to a third, ADR-0030
/// §5), and the share of doline sites kept at full weight.
const DOLINE_DEPTH: (f64, f64) = (0.25, 0.33);
const DOLINE_DENSITY: f32 = 0.8;
/// A site's lesser bowls at full weight (an uvala where they merge):
/// up to this many, this far from its centre and this wide (shares of
/// its radius).
const LOBES: f32 = 2.99;
const LOBE_OFFSET: (f64, f64) = (0.8, 1.3);
const LOBE_RADIUS: (f64, f64) = (0.5, 0.9);

/// Grikes: the two joint sets' spacings (each divides the 8 192-block
/// quantum, so they tile with the world), the length of a run before its
/// joint steps aside, and the deepest grike.
const GRIKE_SPACING: (i64, i64) = (4, 8);
const GRIKE_RUN: i64 = 16;
const GRIKE_DEPTH: u64 = 3;

/// What karst made a column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KarstForm {
    /// A crowded cone (fengcong).
    Cone,
    /// A tower standing from the plain (fenglin), or from the sea.
    Tower,
    Doline,
    /// Merged dolines.
    Uvala,
    Pavement,
}

impl KarstForm {
    pub fn name(self) -> &'static str {
        match self {
            Self::Cone => "cone karst",
            Self::Tower => "tower karst",
            Self::Doline => "doline",
            Self::Uvala => "uvala",
            Self::Pavement => "limestone pavement",
        }
    }
}

/// The layer for one world.
#[derive(Clone, Copy, Debug)]
pub struct Karst {
    seed: u64,
    shape: WorldShape,
    /// Per lattice: cells around each axis, and blocks per cell.
    grids: [(i64, i64, f64, f64); 2],
}

/// A lattice site near a column: its centre, radius and its hash.
struct Site {
    x: f64,
    z: f64,
    radius: f64,
    h: [f64; 12],
}

impl Karst {
    pub fn new(seed: u64, shape: WorldShape) -> Self {
        let grid = |kind: &Kind| {
            let nx = i64::from(shape.cells_around_x(kind.cell));
            let nz = i64::from(shape.cells_around_z(kind.cell));
            (
                nx,
                nz,
                shape.size_x() as f64 / nx as f64,
                shape.size_z() as f64 / nz as f64,
            )
        };
        Self {
            seed,
            shape,
            grids: [grid(&TOWER), grid(&DOLINE)],
        }
    }

    /// The tower or cone raising a column, by how many blocks, and its
    /// site's centre, if any. `site(x, z)` gives a site centre's weight
    /// and how crowded karst is there (`[0, 1]`: 0 lone towers, 1 crowded
    /// cones); it is asked only for sites that could reach the column,
    /// and decides for the whole of a site, so none is cut off. `wobble`
    /// is a noise in `[-1, 1]` that roughens the outlines.
    pub fn tower(
        &self,
        x: i64,
        z: i64,
        wobble: f32,
        mut site: impl FnMut(i64, i64) -> (f32, f32),
    ) -> Option<(f32, KarstForm, (i64, i64))> {
        let mut best: Option<(f32, KarstForm, (i64, i64))> = None;
        let reach = TOWER.radius.1 * (1.0 + CONE_WIDER) * (1.0 + OUTLINE);
        let outline = 1.0 + OUTLINE * f64::from(wobble);
        self.sites_near(0, &TOWER, x, z, reach, |s| {
            // Along and across its long axis, the short way stretched.
            let (dx, dz) = (x as f64 + 0.5 - s.x, z as f64 + 0.5 - s.z);
            let a = s.h[2] * std::f64::consts::PI;
            let (ax, az) = (a.cos(), a.sin());
            let aspect = ASPECT.0 + (ASPECT.1 - ASPECT.0) * s.h[3];
            let along = dx * ax + dz * az;
            let across = (-dx * az + dz * ax) / aspect;
            // Out of reach even at its widest: no need to ask its weight.
            let d = (along * along + across * across).sqrt();
            if d >= s.radius * (1.0 + CONE_WIDER) * outline {
                return;
            }
            let (w, crowd) = site(s.x.floor() as i64, s.z.floor() as i64);
            let density = TOWER_APART_DENSITY + (1.0 - TOWER_APART_DENSITY) * crowd;
            if (s.h[0] as f32) >= w * density {
                return;
            }
            let radius = s.radius * (1.0 + CONE_WIDER * f64::from(crowd));
            let r = (d / (radius * outline)) as f32;
            if r >= 1.0 {
                return;
            }
            let height = TOWER_HEIGHT.0 + (TOWER_HEIGHT.1 - TOWER_HEIGHT.0) * s.h[1] as f32;
            let p = TOWER_POWER + (CONE_POWER - TOWER_POWER) * crowd;
            let h = height * (1.0 - r.powf(p));
            let form = if crowd >= 0.5 {
                KarstForm::Cone
            } else {
                KarstForm::Tower
            };
            if h >= 0.5 && best.is_none_or(|b| h > b.0) {
                best = Some((h, form, (s.x.floor() as i64, s.z.floor() as i64)));
            }
        });
        best
    }

    /// How deep the dolines cut a column, and whether more than one bowl
    /// of a site does (an uvala). `weight(x, z)` is how readily the rock
    /// dissolves at a site's centre, `[0, 1]`; it is asked only for sites
    /// that could reach the column.
    pub fn doline(
        &self,
        x: i64,
        z: i64,
        mut weight: impl FnMut(i64, i64) -> f32,
    ) -> Option<(f32, KarstForm)> {
        let mut best: Option<(f32, KarstForm)> = None;
        let reach = DOLINE.radius.1 * (LOBE_OFFSET.1 + LOBE_RADIUS.1);
        self.sites_near(1, &DOLINE, x, z, reach, |s| {
            // A site keeps a bowl only below this draw: none at all above
            // full density, and none reaching the column unless it is in
            // reach of its widest lobes.
            if (s.h[0] as f32) >= DOLINE_DENSITY {
                return;
            }
            let (dx, dz) = (x as f64 + 0.5 - s.x, z as f64 + 0.5 - s.z);
            if (dx * dx + dz * dz).sqrt() >= s.radius * (LOBE_OFFSET.1 + LOBE_RADIUS.1) {
                return;
            }
            let w = weight(s.x.floor() as i64, s.z.floor() as i64);
            if (s.h[0] as f32) >= w * DOLINE_DENSITY {
                return;
            }
            let frac = DOLINE_DEPTH.0 + (DOLINE_DEPTH.1 - DOLINE_DEPTH.0) * s.h[1];
            let bowl = |cx: f64, cz: f64, radius: f64| {
                let (dx, dz) = (x as f64 + 0.5 - cx, z as f64 + 0.5 - cz);
                let r = (dx * dx + dz * dz) / (radius * radius);
                (r < 1.0).then_some((2.0 * radius * frac * (1.0 - r)) as f32)
            };
            let mut cut = bowl(s.x, s.z, s.radius);
            let mut bowls = u32::from(cut.is_some());
            let lobes = (LOBES * w * s.h[2] as f32) as usize;
            for l in 0..lobes {
                let a = s.h[3 + 3 * l] * std::f64::consts::TAU;
                let off =
                    s.radius * (LOBE_OFFSET.0 + (LOBE_OFFSET.1 - LOBE_OFFSET.0) * s.h[4 + 3 * l]);
                let radius =
                    s.radius * (LOBE_RADIUS.0 + (LOBE_RADIUS.1 - LOBE_RADIUS.0) * s.h[5 + 3 * l]);
                if let Some(c) = bowl(s.x + a.cos() * off, s.z + a.sin() * off, radius) {
                    bowls += 1;
                    cut = Some(cut.map_or(c, |b| b.max(c)));
                }
            }
            let Some(c) = cut.filter(|&c| c >= 0.5) else {
                return;
            };
            let form = if bowls > 1 {
                KarstForm::Uvala
            } else {
                KarstForm::Doline
            };
            if best.is_none_or(|b| c > b.0) {
                best = Some((c, form));
            }
        });
        best
    }

    /// The centres of the doline sites round a column that could hold a
    /// bowl, nearest first (milestone 19: where a cave's shaft comes up).
    /// Whether one does is the dolines' own question ([`Self::doline`]).
    pub fn doline_centres(&self, x: i64, z: i64) -> Vec<(i64, i64)> {
        let mut out = Vec::new();
        self.sites_near(1, &DOLINE, x, z, f64::INFINITY, |s| {
            if (s.h[0] as f32) < DOLINE_DENSITY {
                out.push((s.x.floor() as i64, s.z.floor() as i64));
            }
        });
        out.sort_by_key(|&(sx, sz)| (sx - x).pow(2) + (sz - z).pow(2));
        out
    }

    /// How deep a pavement's grike is at a column: 0 on a clint.
    pub fn grike(&self, x: i64, z: i64) -> i64 {
        let (x, z) = (self.shape.canonical_x(x), self.shape.canonical_z(z));
        let shift = |run: i64, salt: u64| {
            mix64(self.seed ^ 0xCA_0003 ^ salt ^ (run as u64).wrapping_mul(0x9E37_79B9))
        };
        // Each set's joints step aside every run, as real joints do.
        let a = (x + (shift(z.div_euclid(GRIKE_RUN), 1) % GRIKE_SPACING.0 as u64) as i64)
            .rem_euclid(GRIKE_SPACING.0)
            == 0;
        let b = (z + (shift(x.div_euclid(GRIKE_RUN), 2) % GRIKE_SPACING.1 as u64) as i64)
            .rem_euclid(GRIKE_SPACING.1)
            == 0;
        if !(a || b) {
            return 0;
        }
        let k = mix64(self.seed ^ 0xCA_0004 ^ (x as u64) ^ ((z as u64) << 32));
        1 + (k % GRIKE_DEPTH) as i64
    }

    /// The sites of the 3×3 lattice cells around a column that could
    /// reach it (within `reach` blocks), in its lap.
    fn sites_near(
        &self,
        k: usize,
        kind: &Kind,
        x: i64,
        z: i64,
        reach: f64,
        mut each: impl FnMut(Site),
    ) {
        let (nx, nz, cw, ch) = self.grids[k];
        let (ci, cj) = (
            (x as f64 / cw).floor() as i64,
            (z as f64 / ch).floor() as i64,
        );
        let (px, pz) = (x as f64 + 0.5, z as f64 + 0.5);
        for dj in -1..=1 {
            for di in -1..=1 {
                let (i, j) = (ci + di, cj + dj);
                let (li, lj) = (i.rem_euclid(nx) as u64, j.rem_euclid(nz) as u64);
                let h = |n: u64| unit(mix64(self.seed ^ kind.salt ^ (li << 32) ^ lj ^ (n << 56)));
                let radius = kind.radius.0 + (kind.radius.1 - kind.radius.0) * h(1);
                let sx = (i as f64 + 0.15 + 0.7 * h(2)) * cw;
                let sz = (j as f64 + 0.15 + 0.7 * h(3)) * ch;
                if (px - sx).abs() > reach + 1.0 || (pz - sz).abs() > reach + 1.0 {
                    continue;
                }
                each(Site {
                    x: sx,
                    z: sz,
                    radius,
                    h: core::array::from_fn(|n| h(4 + n as u64)),
                });
            }
        }
    }
}

/// A hash's top 53 bits as a share in `[0, 1)`.
fn unit(h: u64) -> f64 {
    (h >> 11) as f64 / (1u64 << 53) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer() -> Karst {
        Karst::new(0x5EED, WorldShape::DEFAULT)
    }

    /// Nothing without weight; with it, towers 40–200 high, dolines
    /// between a quarter and a third as deep as they are wide.
    #[test]
    fn forms_within_their_ranges() {
        let k = layer();
        let (mut towers, mut dolines, mut uvalas) = (0, 0, 0);
        for z in (0..4_000).step_by(3) {
            for x in (0..4_000).step_by(3) {
                assert!(k.tower(x, z, 0.0, |_, _| (0.0, 0.0)).is_none());
                assert!(k.doline(x, z, |_, _| 0.0).is_none());
                if let Some((h, _, _)) = k.tower(x, z, 0.0, |_, _| (1.0, 0.5)) {
                    assert!(h <= TOWER_HEIGHT.1);
                    towers += 1;
                }
                if let Some((d, f)) = k.doline(x, z, |_, _| 1.0) {
                    // At most 2·30·0.33 deep.
                    assert!(d <= 20.0, "{d}");
                    dolines += 1;
                    uvalas += u32::from(f == KarstForm::Uvala);
                }
            }
        }
        assert!(towers > 10_000 && dolines > 50_000, "{towers} {dolines}");
        assert!(uvalas > 1_000, "{uvalas} uvala columns");
    }

    /// Grikes are a block wide: no two neighbours across a joint set's
    /// line are both grikes of that set, and most ground is clint.
    #[test]
    fn grikes_are_narrow() {
        let k = layer();
        let n = (0..64i64)
            .flat_map(|z| (0..64i64).map(move |x| (x, z)))
            .filter(|&(x, z)| k.grike(x, z) > 0)
            .count();
        assert!((800..2_400).contains(&n), "{n} of 4096 grikes");
        for z in 0..64 {
            for x in 0..64 {
                assert!(k.grike(x, z) <= GRIKE_DEPTH as i64);
            }
        }
    }
}
