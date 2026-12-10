//! Provinces, ages and strata (milestone 16 tasks 3–4, ADR-0028).
//!
//! The rock under every column: which province it is in
//! (`docs/geology.md` §6), and the units stacked there, each with its rock,
//! its age (§7) and the environment it was laid down in, from the
//! youngest at the top to the floor of plastic rock (§5).
//!
//! ## How a column is worked out
//!
//! 1. **Weights, not labels.** The tectonic framework says what boundaries
//!    are near the column and how far across each it is
//!    ([`crate::tectonics::Column::boundaries`]). From them come smooth
//!    weights in `[0, 1]`: how much of an orogen's core it is, of a fold
//!    belt, a foreland, a rift, an arc, a passive margin, a basin, a
//!    shield. The stack is built from the weights, so a foreland's molasse
//!    thins out toward its edge instead of stopping at a line, and the
//!    province is only the name of the strongest of them ([`Province`]).
//! 2. **The datum** ([`Geology::datum`]): where the top of the youngest
//!    bed lay before erosion. The envelope of the base terrain, on a
//!    lattice a kilometre apart, blended smoothly — so beds rise over
//!    ranges and sink under basins, and know nothing of valleys, canyons
//!    and landforms, which cut into them (§8 step 2). Structure bends it:
//!    a gentle regional dip, folds in fold belts, tilted fault blocks in
//!    rifts, a bowl in basins.
//! 3. **Units down from the datum**, youngest first, each group ordered
//!    by age, then the basement, then — at the floor — plastic rock.
//!
//! Everything is a pure function of the seed and the column, deterministic
//! on every machine: hashes, value noise, `+ − × ÷` and `floor`, no
//! trigonometry (the folds use a smoothstep wave).

use std::sync::OnceLock;

mod domes;
mod intrusions;
mod springs;
mod volcanoes;
pub use domes::{DOME_DEPTH, SaltDome};
pub use intrusions::{Dike, Intrusions, PEGMATITE_SHELL, Pluton, Sill, edit, older};
pub use springs::{Springs, Vent, VentKind, VentSetting, is_carbonate};
pub use volcanoes::{Cone, Kind as VolcanoKind, Setting as VolcanoSetting, Volcano, Volcanoes};

use vox_core::registry as r;
use vox_core::{BlockId, WorldShape};

use crate::elevation::{Elevation, LandformNoise, RIFT_WANDER, mix64};
use crate::tectonics::{
    ARC_SETBACK, Age, BELT_HALF_WIDTH, Boundary, COAST_REACH, Convergence, Crust, Tectonics,
};

/// The geological provinces (`docs/geology.md` §6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Province {
    Shield,
    Platform,
    IntracratonicBasin,
    PassiveMargin,
    Rift,
    ForelandBasin,
    FoldThrustBelt,
    OrogenCore,
    Suture,
    ContinentalArc,
    IslandArc,
    OceanFloor,
    FloodBasalt,
    HotspotChain,
    OldOrogen,
}

impl Province {
    pub const ALL: [Province; 15] = [
        Province::Shield,
        Province::Platform,
        Province::IntracratonicBasin,
        Province::PassiveMargin,
        Province::Rift,
        Province::ForelandBasin,
        Province::FoldThrustBelt,
        Province::OrogenCore,
        Province::Suture,
        Province::ContinentalArc,
        Province::IslandArc,
        Province::OceanFloor,
        Province::FloodBasalt,
        Province::HotspotChain,
        Province::OldOrogen,
    ];

    /// For maps and the readout.
    pub fn name(self) -> &'static str {
        match self {
            Province::Shield => "shield",
            Province::Platform => "platform",
            Province::IntracratonicBasin => "intracratonic basin",
            Province::PassiveMargin => "passive margin",
            Province::Rift => "rift",
            Province::ForelandBasin => "foreland basin",
            Province::FoldThrustBelt => "fold-and-thrust belt",
            Province::OrogenCore => "orogen core",
            Province::Suture => "suture",
            Province::ContinentalArc => "continental arc",
            Province::IslandArc => "island arc",
            Province::OceanFloor => "ocean floor",
            Province::FloodBasalt => "flood basalt",
            Province::HotspotChain => "hotspot chain",
            Province::OldOrogen => "old orogen",
        }
    }
}

/// Where a unit was laid down, or how it formed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Env {
    /// Gneiss, granite, schist: rock that crystallised or recrystallised
    /// at depth.
    Crystalline,
    /// Shallow sea over a continent: sandstone, shale, limestone.
    Shelf,
    /// The open ocean: its clay, chalk and chert.
    DeepSea,
    /// A coal swamp: humid lowland forest.
    Swamp,
    /// Dry land: wind and flash-flood deposits, the redbeds.
    Desert,
    /// Rivers and fans: conglomerate, river sandstone.
    River,
    /// A lake: dark shale.
    Lake,
    /// A drying sea or lake: gypsum, salt.
    Evaporite,
    /// Lava.
    Volcanic,
    /// The ocean's own crust: basalt, gabbro, the mantle under it.
    OceanCrust,
    /// Below the floor (§5): rock that flows.
    Deep,
    /// A body that rose through the rest: a pluton, dike or sill
    /// (ADR-0029 §§3–4). It cuts across the order of the beds.
    Intrusive,
}

/// One unit of a column: what it is, when and where it was made, and what
/// heat and pressure have made of it since (ADR-0029 §2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unit {
    pub rock: BlockId,
    pub age: Age,
    pub env: Env,
    /// The rock it was laid down or crystallised as: `rock` unless it has
    /// been metamorphosed.
    pub protolith: BlockId,
    pub zone: Zone,
}

/// A metamorphic zone (ADR-0029 §2): the Barrovian series, by rising
/// temperature, and the high-pressure, low-temperature series of a
/// subduction zone beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Zone {
    Unaltered,
    Slate,
    Phyllite,
    Schist,
    Gneiss,
    Migmatite,
    Blueschist,
    Eclogite,
    /// Baked beside a pluton: its contact aureole (ADR-0029 §4).
    Contact,
}

impl Zone {
    pub fn name(self) -> &'static str {
        match self {
            Self::Unaltered => "unaltered",
            Self::Slate => "slate zone",
            Self::Phyllite => "phyllite zone",
            Self::Schist => "schist zone",
            Self::Gneiss => "gneiss zone",
            Self::Migmatite => "migmatite zone",
            Self::Blueschist => "blueschist zone",
            Self::Eclogite => "eclogite zone",
            Self::Contact => "contact aureole",
        }
    }

    /// The Barrovian zone for a grade `t` (zone units, ADR-0029 §2).
    fn of(t: f32) -> Self {
        match t {
            t if t < 1.0 => Self::Unaltered,
            t if t < 2.0 => Self::Slate,
            t if t < 3.0 => Self::Phyllite,
            t if t < 4.0 => Self::Schist,
            t if t < 5.0 => Self::Gneiss,
            _ => Self::Migmatite,
        }
    }

    /// Rank in its own series, for the order with depth: the
    /// high-pressure zones rank with the Barrovian zones they replace.
    pub fn rank(self) -> u8 {
        match self {
            Self::Unaltered => 0,
            Self::Slate => 1,
            Self::Phyllite | Self::Contact => 2,
            Self::Schist | Self::Blueschist => 3,
            Self::Gneiss | Self::Eclogite => 4,
            Self::Migmatite => 5,
        }
    }
}

/// What a rock was before metamorphism, as far as what it becomes goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protolith {
    /// Mud: shale, siltstone, and the rocks mud becomes.
    Pelite,
    /// Sand and silica: sandstone, conglomerate, chert, quartzite.
    Psammite,
    /// Lime: limestone, dolostone, chalk, marble.
    Carbonate,
    /// Basalt and its kin.
    Mafic,
    /// The mantle's rock.
    Ultramafic,
    /// Granite and its kin.
    Felsic,
    /// Left as it is: salt, coal, banded iron, ice-age deposits.
    Inert,
}

pub fn protolith_class(rock: BlockId) -> Protolith {
    match rock {
        r::SHALE
        | r::FOSSIL_SHALE
        | r::SILTSTONE
        | r::SLATE
        | r::PHYLLITE
        | r::SCHIST
        | r::GNEISS
        | r::MIGMATITE
        | r::HORNFELS => Protolith::Pelite,
        r::SANDSTONE | r::RED_SANDSTONE | r::CONGLOMERATE | r::CHERT | r::QUARTZITE => {
            Protolith::Psammite
        }
        r::LIMESTONE
        | r::FOSSIL_LIMESTONE
        | r::DOLOSTONE
        | r::STROMATOLITE
        | r::CHALK
        | r::FOSSIL_CHALK
        | r::MARBLE => Protolith::Carbonate,
        r::BASALT
        | r::ANDESITE
        | r::GABBRO
        | r::GREENSTONE
        | r::AMPHIBOLITE
        | r::DOLERITE
        | r::DIORITE
        | r::BLUESCHIST
        | r::ECLOGITE => Protolith::Mafic,
        r::PERIDOTITE | r::SERPENTINITE => Protolith::Ultramafic,
        r::GRANITE | r::GRANODIORITE | r::PEGMATITE => Protolith::Felsic,
        _ => Protolith::Inert,
    }
}

/// The rock a protolith becomes in a zone (ADR-0029 §2's table); `None`
/// where it stays as it is.
pub fn metamorphic_rock(protolith: BlockId, zone: Zone) -> Option<BlockId> {
    use Zone as Z;
    let rock = match (protolith_class(protolith), zone) {
        (_, Z::Unaltered) | (Protolith::Inert, _) => return None,
        (Protolith::Pelite | Protolith::Mafic, Z::Contact) => r::HORNFELS,
        (Protolith::Psammite, Z::Contact) => r::QUARTZITE,
        (Protolith::Carbonate, Z::Contact) => r::MARBLE,
        (Protolith::Ultramafic | Protolith::Felsic, Z::Contact) => return None,
        (Protolith::Pelite, Z::Slate) => r::SLATE,
        (Protolith::Pelite, Z::Phyllite) => r::PHYLLITE,
        (Protolith::Pelite, Z::Schist | Z::Blueschist | Z::Eclogite) => r::SCHIST,
        (Protolith::Pelite, Z::Gneiss) => r::GNEISS,
        (Protolith::Pelite, Z::Migmatite) => r::MIGMATITE,
        (Protolith::Psammite, Z::Slate) => return None,
        (Protolith::Psammite, _) => r::QUARTZITE,
        (Protolith::Carbonate, Z::Slate) => return None,
        (Protolith::Carbonate, _) => r::MARBLE,
        (Protolith::Mafic, Z::Slate | Z::Phyllite) => r::GREENSTONE,
        (Protolith::Mafic, Z::Schist | Z::Gneiss | Z::Migmatite) => r::AMPHIBOLITE,
        (Protolith::Mafic, Z::Blueschist) => r::BLUESCHIST,
        (Protolith::Mafic, Z::Eclogite) => r::ECLOGITE,
        (Protolith::Ultramafic, Z::Gneiss | Z::Migmatite) => return None,
        (Protolith::Ultramafic, _) => r::SERPENTINITE,
        (Protolith::Felsic, Z::Gneiss) => r::GNEISS,
        (Protolith::Felsic, Z::Migmatite) => r::MIGMATITE,
        (Protolith::Felsic, _) => return None,
    };
    // A rock already at or past this grade stays as it is: metamorphism
    // does not run backwards (gneiss is not made into slate).
    (zone.rank() > grade_of(protolith)).then_some(rock)
}

/// The grade a rock records, as a [`Zone::rank`]: 0 for rock never
/// metamorphosed.
pub fn grade_of(rock: BlockId) -> u8 {
    match rock {
        r::SLATE | r::GREENSTONE | r::SERPENTINITE => 1,
        r::PHYLLITE | r::QUARTZITE | r::MARBLE | r::HORNFELS => 2,
        r::SCHIST | r::AMPHIBOLITE | r::BLUESCHIST => 3,
        r::GNEISS | r::ECLOGITE => 4,
        r::MIGMATITE => 5,
        _ => 0,
    }
}

/// The most units a column holds, the floor included: M16's beds, split
/// at isograds and by intrusions (ADR-0029 §7).
pub const MAX_UNITS: usize = 48;
/// The most units the stack is built with before heat edits it: M16's
/// limit, so a column no heat reaches is as M16 laid it.
const BUILT_UNITS: usize = 28;

/// A column's units, youngest first: unit `i` fills the blocks above
/// `bottom[i]` up to `bottom[i - 1]` (the first has no top: it continues
/// up to whatever ground stands above the datum). The last is the floor's
/// plastic rock, down for ever.
#[derive(Clone, Debug, PartialEq)]
pub struct Units {
    pub province: Province,
    pub len: usize,
    pub bottom: [i64; MAX_UNITS],
    pub unit: [Unit; MAX_UNITS],
    /// The structural datum at this column, structure included.
    pub datum: i64,
}

impl Units {
    /// The index of the unit at height `wy`.
    pub fn index_at(&self, wy: i64) -> usize {
        self.bottom[..self.len]
            .iter()
            .position(|&b| wy > b)
            .unwrap_or(self.len - 1)
    }

    /// The unit at height `wy`.
    pub fn at(&self, wy: i64) -> Unit {
        self.unit[self.index_at(wy)]
    }

    pub fn iter(&self) -> impl Iterator<Item = (i64, Unit)> + '_ {
        self.bottom[..self.len]
            .iter()
            .copied()
            .zip(self.unit[..self.len].iter().copied())
    }
}

/// [`Units`] as the chunk generator keeps them: rock only, neighbours of
/// the same rock merged, heights in `i16` (the world's vertical fits:
/// `WORLD_Y_*_BLOCKS`). As long as its column needs: ~4 bytes a stratum,
/// a dozen or so on most columns.
#[derive(Clone, Debug, PartialEq)]
pub struct Strata {
    /// `(bottom, rock)`, top first: stratum `i` fills the blocks above its
    /// bottom up to the one above's. The last is the floor, down for ever.
    beds: Box<[(i16, BlockId)]>,
}

impl Strata {
    pub fn from_units(units: &Units) -> Self {
        let mut beds: Vec<(i16, BlockId)> = Vec::with_capacity(units.len);
        for (bottom, unit) in units.iter() {
            let b = bottom.clamp(i16::MIN as i64, i16::MAX as i64) as i16;
            match beds.last_mut() {
                Some(last) if last.1 == unit.rock => last.0 = b,
                _ => beds.push((b, unit.rock)),
            }
        }
        Self {
            beds: beds.into_boxed_slice(),
        }
    }

    /// How many strata, the floor included.
    pub fn len(&self) -> usize {
        self.beds.len()
    }

    pub fn is_empty(&self) -> bool {
        self.beds.is_empty()
    }

    /// The stratum at height `wy`.
    fn index(&self, wy: i64) -> usize {
        self.beds
            .iter()
            .position(|&(b, _)| wy > i64::from(b))
            .unwrap_or(self.beds.len() - 1)
    }

    /// The stratum holding height `wy`: its lowest and highest block. The
    /// top stratum runs up for ever (`i64::MAX`), the floor down
    /// (`i64::MIN`).
    pub fn bed(&self, wy: i64) -> (i64, i64) {
        let k = self.index(wy);
        let bottom = if k + 1 == self.beds.len() {
            i64::MIN
        } else {
            i64::from(self.beds[k].0) + 1
        };
        let top = if k == 0 {
            i64::MAX
        } else {
            i64::from(self.beds[k - 1].0)
        };
        (bottom, top)
    }

    /// The rock at height `wy`, without the flint in chalk
    /// ([`rock_at`] adds it).
    pub fn rock(&self, wy: i64) -> BlockId {
        self.beds[self.index(wy)].1
    }

    /// The rock at `lo..=hi` if it is one stratum all the way, chalk and
    /// pegmatite excepted (their flint and veins make them never uniform).
    /// One stratum, not one rock at both ends: a thin bed may lie between
    /// two of the same rock.
    pub fn uniform(&self, lo: i64, hi: i64) -> Option<BlockId> {
        let k = self.index(hi);
        let rock = self.beds[k].1;
        (k == self.index(lo) && !speckled(rock)).then_some(rock)
    }

    /// Runs of rock from `hi` down to `lo`, inclusive, each as
    /// `(lowest, highest, rock)`, highest run first.
    pub fn runs(&self, lo: i64, hi: i64, mut each: impl FnMut(i64, i64, BlockId)) {
        let mut top = hi;
        let n = self.beds.len();
        for (i, &(b, rock)) in self.beds.iter().enumerate() {
            let bottom = if i + 1 == n { i64::MIN } else { i64::from(b) };
            if top <= bottom {
                continue;
            }
            let low = (bottom + 1).max(lo);
            if low <= top {
                each(low, top, rock);
            }
            top = bottom;
            if top < lo {
                break;
            }
        }
    }
}

/// Rocks whose blocks [`rock_at`] varies within them: flint in chalk,
/// chert in limestone and dolostone,
/// veins in a pegmatite shell.
pub fn speckled(rock: BlockId) -> bool {
    matches!(
        rock,
        r::CHALK
            | r::FOSSIL_CHALK
            | r::PEGMATITE
            | r::LIMESTONE
            | r::FOSSIL_LIMESTONE
            | r::DOLOSTONE
    )
}

/// Whether a rock is clastic — made of grains washed or blown together:
/// conglomerate, sandstone, siltstone, shale. The beds whose internal
/// bedding shows as coloured bands on a dry cliff (badlands, mesas).
pub fn is_clastic(rock: BlockId) -> bool {
    matches!(
        rock,
        r::CONGLOMERATE
            | r::SANDSTONE
            | r::RED_SANDSTONE
            | r::SILTSTONE
            | r::SHALE
            | r::FOSSIL_SHALE
    )
}

/// The rock at a block of a column: its unit's, and in chalk the flint
/// nodules that lie in bands along its bedding (`docs/geology.md` §9),
/// sparse, one block each.
pub fn rock_at(strata: &Strata, x: i64, wy: i64, z: i64) -> BlockId {
    let rock = strata.rock(wy);
    if (rock == r::CHALK || rock == r::FOSSIL_CHALK) && flint(x, wy, z) {
        r::FLINT
    } else if matches!(rock, r::LIMESTONE | r::FOSSIL_LIMESTONE | r::DOLOSTONE) && chert(x, wy, z) {
        // Chert nodules, as flint in chalk but sparser: silica from
        // sponges and plankton gathered along the bedding of most
        // limestones (M20 task 6: the commonest tool stone there is).
        r::CHERT
    } else if rock == r::PEGMATITE && !vein(x, wy, z) {
        // A granite's shell is granite, with pegmatite in pods through it.
        r::GRANITE
    } else {
        rock
    }
}

/// Whether a block of a granite's outer shell is pegmatite: pods a few
/// blocks across, about a quarter of the shell.
fn vein(x: i64, wy: i64, z: i64) -> bool {
    let (x, z) = (tile(x), tile(z));
    let h = mix64(
        (x.div_euclid(3) as u64)
            ^ (z.div_euclid(3) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (wy.div_euclid(2) as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
            ^ 0x9E6A,
    );
    h.is_multiple_of(4)
}

/// Whether a block of chalk holds a flint nodule: every
/// [`FLINT_BAND`]th level, a few blocks in each 2×2 cell.
fn flint(x: i64, wy: i64, z: i64) -> bool {
    if wy.rem_euclid(FLINT_BAND) != 0 {
        return false;
    }
    let (x, z) = (tile(x), tile(z));
    let h = mix64(
        (x >> 1) as u64
            ^ ((z >> 1) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (wy as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F),
    );
    h.is_multiple_of(4)
}

const FLINT_BAND: i64 = 5;

/// Whether a block of limestone or dolostone holds a chert nodule: every
/// [`CHERT_BAND`]th level, one 2×2 cell in eight.
fn chert(x: i64, wy: i64, z: i64) -> bool {
    if wy.rem_euclid(CHERT_BAND) != 2 {
        return false;
    }
    let (x, z) = (tile(x), tile(z));
    let h = mix64(
        (x >> 1) as u64
            ^ ((z >> 1) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (wy as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
            ^ 0xC4E7,
    );
    h.is_multiple_of(8)
}

const CHERT_BAND: i64 = 6;

/// Whether a block of gravel or till is a cobble of chert or flint: the
/// hardest stone a river or a glacier carries survives the furthest, and
/// every gravel bar holds some (M20 task 6), one block in sixteen.
pub fn cobble(x: i64, wy: i64, z: i64) -> bool {
    let (x, z) = (tile(x), tile(z));
    let h = mix64(
        x as u64
            ^ (z as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (wy as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
            ^ 0xC0BB,
    );
    h.is_multiple_of(16)
}

/// A coordinate within the world-size quantum: every world's width is a
/// multiple of it, so a block-scale speckle hashed from it is the same on
/// every lap (ADR-0012), and repeats too far apart to be seen.
pub(crate) fn tile(a: i64) -> i64 {
    a.rem_euclid(vox_core::WORLD_SIZE_QUANTUM_BLOCKS)
}

/// The tunables (ADR-0028 §7): every world uses [`Params::default`] until
/// world options are saved with the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// Multiplies every sedimentary unit's thickness.
    pub cover_scale: f32,
    /// Depth of the floor (§5) under cratons, ordinary ground, and hot
    /// ground (rifts, arcs, ocean), blocks below the datum.
    pub floor_depth: (f32, f32, f32),
    /// Below this shield noise, a craton's cover is stripped (a shield).
    pub shield_below: f32,
    /// Above this sag noise, a platform sinks into a basin.
    pub basin_above: f32,
    /// Blocks of depth per metamorphic zone below the datum (ADR-0029
    /// §2): the geothermal gradient, ~100 °C a zone.
    pub grade_depth: f32,
    /// Scales how many plutons, and how many dikes and sills, a setting
    /// keeps (ADR-0029 §7): 1 is the design's.
    pub pluton_density: f32,
    pub dike_density: f32,
    /// Scales how many volcanoes a setting keeps (ADR-0029 §7).
    pub volcano_density: f32,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            cover_scale: 1.0,
            floor_depth: (1_400.0, 1_000.0, 600.0),
            shield_below: 0.3,
            basin_above: 0.38,
            grade_depth: 300.0,
            pluton_density: 1.0,
            dike_density: 1.0,
            volcano_density: 1.0,
        }
    }
}

/// Blocks between the datum lattice's nodes (ADR-0028 §3). A divisor of
/// the world quantum (8 192), so the lattice tiles every legal world.
pub const DATUM_SPACING: i64 = 1_024;
/// Samples either side of a node, and blocks between them: a node holds
/// the highest base surface within ±512 blocks.
const DATUM_SAMPLES: i64 = 2;
const DATUM_STEP: i64 = 256;

/// An orogen's core: cover is gone within this of its line, and grade
/// is highest, blocks (scaled by the boundary's strength).
const CORE_HALF_WIDTH: f32 = 1_200.0;
/// A suture's ophiolite strip, either side of the line.
const SUTURE_HALF_WIDTH: f32 = 260.0;
/// How far a foreland basin reaches beyond its fold belt.
const FORELAND_REACH: f32 = 3_200.0;
/// Fold trains (§8 step 3): crest to crest, and how high.
const FOLD_WAVELENGTH: f32 = 640.0;
const FOLD_AMPLITUDE: f32 = 80.0;
/// How far either side of its line a rift's rocks reach.
const RIFT_HALF_WIDTH: f32 = 1_300.0;
/// A passive margin's reach either side of the shore.
const MARGIN_REACH: f32 = 2_600.0;
/// Hotspots: the plume's own volcanoes, and the track behind it.
const PLUME_RADIUS: f32 = 2_200.0;
const TRACK_LENGTH: f32 = 16_000.0;
const TRACK_HALF_WIDTH: f32 = 1_600.0;
/// Regional grade (ADR-0029 §2), zone units at the datum: on a
/// collision's axis, at the edge of its core, on an old orogen's axis
/// and under an arc.
const AXIS_HEAT: f32 = 5.4;
const CORE_EDGE_HEAT: f32 = 2.4;
const OLD_AXIS_HEAT: f32 = 4.4;
const ARC_HEAT: f32 = 1.8;
/// A suture's ophiolite is greenschist at most: obducted cold.
const SUTURE_HEAT: f32 = 1.6;
/// How far from a suture's line its high-pressure belt reaches.
const HP_HALF_WIDTH: f32 = 600.0;
/// The grade from which the high-pressure belt is eclogite: deep in it,
/// so that eclogite is the rarer find, as on Earth.
const ECLOGITE_FROM: f32 = 4.5;
/// From this heat a column's grade rises with depth at the full rate.
const HEAT_FULL: f32 = 1.0;
/// Edges wander by this much, blocks, so provinces interfinger.
const EDGE_JITTER: f32 = 300.0;
/// An arc's lavas begin at this weight and are full at a half, where
/// the province begins: they reach only a little beyond it.
const ARC_ONSET: f32 = 0.25;

fn arc_ramp(v: f32) -> f32 {
    smoothstep(ARC_ONSET, 0.5, v)
}

/// A shield is named from this weight, where nine-tenths of the cover is
/// gone (`gone`), not at a half, where all of it is.
const SHIELD_FROM: f32 = 0.4;

/// A shield fades out this far short of a weld to younger ground.
const SHIELD_EDGE: f32 = 900.0;
/// Platform dip: blocks of rise and fall over its wavelength.
const DIP_AMPLITUDE: f32 = 45.0;
/// How far a basin's floor sags at its deepest, blocks, and how much
/// thicker its beds are there.
const BASIN_SAG: f32 = 220.0;
const BASIN_THICKENING: f32 = 1.2;

/// A bed of a continent's cover: its unit and nominal thickness.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Bed {
    unit: Unit,
    thick: f32,
}

/// What one continent's history laid on it: its cover, youngest first,
/// and whether its present climate in the Orean was humid (for the coal
/// in its molasse).
#[derive(Clone, Debug, PartialEq)]
struct ContinentHistory {
    cover: Vec<Bed>,
    orean_humid: bool,
}

/// The geology of one world. Built with its generator; cheap to share.
#[derive(Debug)]
pub struct Geology {
    seed: u64,
    shape: WorldShape,
    params: Params,
    continents: Vec<ContinentHistory>,
    nodes: (i64, i64),
    datum: Box<[OnceLock<(f32, f32)>]>,
    jitter: LandformNoise,
    dip: LandformNoise,
    shield: LandformNoise,
    sag: LandformNoise,
    thick: LandformNoise,
    granite: LandformNoise,
    greenstone: LandformNoise,
    banding: LandformNoise,
    fold_phase: LandformNoise,
    /// Plutons, dikes and sills, their lattices filled as columns ask.
    intrusions: OnceLock<Intrusions>,
    /// Salt domes (M18 task 5), their lattice built on first use.
    domes: OnceLock<domes::Domes>,
    /// Volcanoes, the same way (M17 task 3).
    volcanoes: OnceLock<Volcanoes>,
    /// Hot springs and fumaroles, the same way (M17 task 4).
    springs: OnceLock<Springs>,
    /// The direction noise a cone's gullies follow.
    gullies: LandformNoise,
}

/// The smooth weights a column's stack is built from (module docs, 1).
#[derive(Clone, Copy, Debug, Default)]
struct Weights {
    continental: bool,
    terrane: u32,
    core: f32,
    /// Grade within the core, `[0, 1]`, highest on the line.
    grade: f32,
    /// Distance across the strongest compressional boundary, for the
    /// core's banding.
    core_over: f32,
    suture: f32,
    /// The strip's suture is an old one (Thalassian): an old orogen's.
    suture_old: bool,
    suture_over: f32,
    fold: f32,
    fold_over: f32,
    foreland: f32,
    /// Toward the range, `[0, 1]`: a foreland thickens toward it.
    foreland_near: f32,
    arc: f32,
    island_arc: f32,
    old: f32,
    old_age: Option<Age>,
    rift: f32,
    rift_over: f32,
    ridge: f32,
    margin: f32,
    seaward: f32,
    shield: f32,
    /// How far from any weld to younger-than-Ferrian ground, as a fade
    /// in `[0, 1]`: a shield ends before its terrane does, so cover does
    /// not step at the line.
    old_ground: f32,
    basin: f32,
    plume: f32,
    track: f32,
    /// Regional metamorphism's grade at the datum, zone units (ADR-0029
    /// §2), and the age of the event that set it.
    heat: f32,
    event: Option<Age>,
    /// The high-pressure belt beside a suture, `[0, 1]`.
    hp: f32,
    /// Distance across the strongest arc, for its dikes' strike.
    arc_over: f32,
}

impl Geology {
    pub fn new(seed: u64, shape: WorldShape, tectonics: &Tectonics) -> Self {
        Self::with_params(seed, shape, tectonics, Params::default())
    }

    pub fn with_params(
        seed: u64,
        shape: WorldShape,
        tectonics: &Tectonics,
        params: Params,
    ) -> Self {
        let n = |w: i64, salt: u64| LandformNoise::new(shape, w, salt ^ 0x6E01_0000);
        let continents = tectonics
            .terranes()
            .iter()
            .filter_map(|t| t.continent)
            .max()
            .map_or(0, |m| m as usize + 1);
        let nodes = (
            shape.size_x() / DATUM_SPACING,
            shape.size_z() / DATUM_SPACING,
        );
        Self {
            seed,
            shape,
            params,
            continents: (0..continents as u32).map(|c| history(seed, c)).collect(),
            nodes,
            datum: (0..nodes.0 * nodes.1).map(|_| OnceLock::new()).collect(),
            jitter: n(700, 1),
            dip: n(14_000, 2),
            shield: n(9_000, 3),
            sag: n(15_000, 4),
            thick: n(5_000, 5),
            granite: n(1_800, 6),
            greenstone: n(2_600, 7),
            banding: n(420, 8),
            fold_phase: n(6_000, 9),
            intrusions: OnceLock::new(),
            domes: OnceLock::new(),
            volcanoes: OnceLock::new(),
            springs: OnceLock::new(),
            gullies: n(45, 10),
        }
    }

    pub fn params(&self) -> Params {
        self.params
    }

    /// The datum before structure: the envelope of the base terrain
    /// (ADR-0028 §3), blended between lattice nodes by a cubic B-spline. `x`, `z` on any lap.
    pub fn envelope(&self, elevation: &Elevation, x: i64, z: i64) -> f32 {
        self.blend(elevation, x, z).0
    }

    /// The envelope and its floor: the highest and lowest base surface
    /// near the column, blended the same way. The floor of the world
    /// (§5) hangs below the lowest, so no valley reaches it.
    fn blend(&self, elevation: &Elevation, x: i64, z: i64) -> (f32, f32) {
        let (x, z) = (self.shape.canonical_x(x), self.shape.canonical_z(z));
        let (i, j) = (x.div_euclid(DATUM_SPACING), z.div_euclid(DATUM_SPACING));
        let fx = (x - i * DATUM_SPACING) as f32 / DATUM_SPACING as f32;
        let fz = (z - j * DATUM_SPACING) as f32 / DATUM_SPACING as f32;
        // A uniform cubic B-spline over the 4×4 nodes round the column:
        // smooth to the second derivative, so beds bend without creases,
        // and a change from node to node is spread over two cells.
        let (wx, wz) = (bspline(fx), bspline(fz));
        let (mut top, mut low) = (0.0f32, 0.0f32);
        for (b, wb) in wz.iter().enumerate() {
            for (a, wa) in wx.iter().enumerate() {
                let n = self.node(elevation, i + a as i64 - 1, j + b as i64 - 1);
                top += wa * wb * n.0;
                low += wa * wb * n.1;
            }
        }
        (top, low)
    }

    /// One node of the datum lattice, worked out the first time it is
    /// asked for: the highest and lowest base surface within a kilometre
    /// of it.
    fn node(&self, elevation: &Elevation, i: i64, j: i64) -> (f32, f32) {
        let (i, j) = (i.rem_euclid(self.nodes.0), j.rem_euclid(self.nodes.1));
        *self.datum[(j * self.nodes.0 + i) as usize].get_or_init(|| {
            let (cx, cz) = (i * DATUM_SPACING, j * DATUM_SPACING);
            let (mut top, mut low) = (i64::MIN, i64::MAX);
            for dj in -DATUM_SAMPLES..=DATUM_SAMPLES {
                for di in -DATUM_SAMPLES..=DATUM_SAMPLES {
                    let h = elevation
                        .surface(cx + di * DATUM_STEP, cz + dj * DATUM_STEP)
                        .height;
                    top = top.max(h);
                    low = low.min(h);
                }
            }
            (top as f32, low as f32)
        })
    }

    /// The province a column is in.
    pub fn province(&self, elevation: &Elevation, x: i64, z: i64) -> Province {
        province_of(&self.weights(elevation, x, z))
    }

    /// Every unit of a column, youngest first, down to the floor.
    pub fn units(&self, elevation: &Elevation, x: i64, z: i64) -> Units {
        let w = self.weights(elevation, x, z);
        self.stack(elevation, x, z, &w)
    }

    /// [`Self::units`] as the chunk generator keeps them.
    pub fn strata(&self, elevation: &Elevation, x: i64, z: i64) -> Strata {
        Strata::from_units(&self.units(elevation, x, z))
    }

    fn noise(&self, elevation: &Elevation, x: i64, z: i64, n: &LandformNoise) -> f32 {
        elevation.noise(x, z, n)
    }

    fn weights(&self, elevation: &Elevation, x: i64, z: i64) -> Weights {
        let tectonics = elevation.tectonics();
        let jitter = self.noise(elevation, x, z, &self.jitter) * EDGE_JITTER;
        let wander = elevation.wander(x, z);
        let mut w = Weights {
            old_ground: 1.0,
            ..Weights::default()
        };
        let mut inland = 0.0f32;
        tectonics.column(x, z, |column| {
            inland = column.continentalness() as f32;
            w.terrane = column.terrane();
            column.boundaries(|boundary, over, fade| {
                let (over, fade) = (over as f32 + jitter, fade as f32);
                let far = over.abs();
                let bhw = BELT_HALF_WIDTH as f32;
                match boundary {
                    Boundary::Convergent {
                        kind: Convergence::Collision,
                        ..
                    } => compressional(&mut w, over, fade, 1.0, over < 0.0),
                    Boundary::Suture(age) if age >= Age::Rhexian => {
                        let s = boundary.belt_strength() as f32;
                        compressional(&mut w, over, fade, s, over < 0.0)
                    }
                    Boundary::Convergent {
                        kind: Convergence::ContinentalArc,
                        ..
                    } if over > 0.0 => {
                        let set = ARC_SETBACK as f32 * bhw;
                        let arc = fade * band(over, set * 0.6, bhw);
                        if arc > w.arc {
                            w.arc_over = over;
                        }
                        w.arc = w.arc.max(arc);
                        if ARC_HEAT * arc > w.heat {
                            w.heat = ARC_HEAT * arc;
                            w.event = Some(Age::Orean);
                        }
                        let fl = fade * band(over, bhw * 0.9, bhw + FORELAND_REACH);
                        if fl > w.foreland {
                            w.foreland = fl;
                            w.foreland_near = 1.0 - ((over - bhw) / FORELAND_REACH).clamp(0.0, 1.0);
                        }
                    }
                    Boundary::Convergent {
                        kind: Convergence::IslandArc,
                        ..
                    } if over > 0.0 => {
                        let set = ARC_SETBACK as f32 * bhw;
                        let arc = fade * band(over, set * 0.6, bhw);
                        if arc > w.island_arc {
                            w.arc_over = over;
                        }
                        w.island_arc = w.island_arc.max(arc);
                    }
                    Boundary::Suture(age) => {
                        let s = boundary.belt_strength() as f32;
                        let width = bhw * s;
                        let old = fade * (1.0 - smoothstep(width * 0.55, width, far));
                        if old > w.old {
                            w.old = old;
                            w.old_age = Some(age);
                        }
                        // Its grade, as a collision's, worn down to its
                        // roots: the axis's gneiss at the surface.
                        let heat = fade * OLD_AXIS_HEAT * (1.0 - far / width).max(0.0);
                        if heat > w.heat {
                            w.heat = heat;
                            w.event = Some(age);
                        }
                        if age > Age::Ferrian {
                            let near = 1.0 - smoothstep(0.0, SHIELD_EDGE, far);
                            w.old_ground = w.old_ground.min(1.0 - fade * near);
                        }
                        if age == Age::Thalassian {
                            let strip = fade
                                * (1.0
                                    - smoothstep(SUTURE_HALF_WIDTH * 0.7, SUTURE_HALF_WIDTH, far));
                            if strip > w.suture {
                                w.suture = strip;
                                w.suture_old = true;
                                w.suture_over = over;
                            }
                            if over < 0.0 {
                                let hp = fade * band(far, SUTURE_HALF_WIDTH * 0.8, HP_HALF_WIDTH);
                                w.hp = w.hp.max(hp);
                            }
                        }
                    }
                    Boundary::Rift => {
                        let u = over + wander * RIFT_WANDER;
                        let rift = fade
                            * (1.0 - smoothstep(RIFT_HALF_WIDTH * 0.75, RIFT_HALF_WIDTH, u.abs()));
                        if rift > w.rift {
                            w.rift = rift;
                            w.rift_over = u;
                        }
                    }
                    Boundary::Seam(age) if age > Age::Ferrian => {
                        let near = 1.0 - smoothstep(0.0, SHIELD_EDGE, far);
                        w.old_ground = w.old_ground.min(1.0 - fade * near);
                    }
                    Boundary::Ridge => {
                        w.ridge = w.ridge.max(fade * (1.0 - smoothstep(0.0, bhw, far)));
                    }
                    _ => {}
                }
            });
        });
        let terrane = tectonics.terranes()[w.terrane as usize];
        w.continental = terrane.crust == Crust::Continental;
        let active = w
            .arc
            .max(w.island_arc)
            .max(w.fold)
            .max(w.core)
            .max(w.foreland);
        // A passive margin: near a shore no active boundary claims.
        w.margin = (1.0 - smoothstep(MARGIN_REACH * 0.6, MARGIN_REACH, (inland - jitter).abs()))
            * (1.0 - active);
        w.seaward = smoothstep(
            COAST_REACH as f32 * 0.7,
            -(COAST_REACH as f32) * 0.7,
            inland,
        );
        if w.continental {
            let interior = 1.0 - active.max(w.rift).max(w.old);
            // Shields are the oldest ground: cratons, and the Ferrian belts
            // welded round them (the Canadian Shield's Proterozoic provinces).
            if terrane.craton || terrane.age.is_some_and(|a| a <= Age::Ferrian) {
                // A shield runs on across the worn belts round it (the
                // Canadian Shield is many welded cratons); only today's
                // boundaries and rifts end it.
                let s = self.noise(elevation, x, z, &self.shield);
                let cut = self.params.shield_below;
                w.shield = (1.0 - smoothstep(cut - 0.08, cut + 0.08, s))
                    * (1.0 - active.max(w.rift))
                    * w.old_ground;
            }
            let sag = self.noise(elevation, x, z, &self.sag);
            let cut = self.params.basin_above;
            w.basin = smoothstep(cut, cut + 0.25, sag) * interior * (1.0 - w.margin);
        }
        // Hotspots: the plume, and the track it has left on its plate.
        for spot in tectonics.hotspots() {
            let dx = self.shape.delta_x(spot.x, x) as f32;
            let dz = self.shape.delta_z(spot.z, z) as f32;
            let d = (dx * dx + dz * dz).sqrt();
            w.plume = w
                .plume
                .max(1.0 - smoothstep(PLUME_RADIUS * 0.6, PLUME_RADIUS, d));
            let (px, pz) = tectonics.plates()[spot.plate as usize].drift;
            let len = ((px * px + pz * pz) as f32).sqrt();
            if len > 1e-6 {
                let (ux, uz) = (px as f32 / len, pz as f32 / len);
                let along = dx * ux + dz * uz;
                let across = (dx * uz - dz * ux).abs();
                let t = (1.0 - smoothstep(TRACK_HALF_WIDTH * 0.6, TRACK_HALF_WIDTH, across))
                    * smoothstep(PLUME_RADIUS * 0.5, PLUME_RADIUS, along)
                    * (1.0 - smoothstep(TRACK_LENGTH * 0.8, TRACK_LENGTH, along));
                w.track = w.track.max(t);
            }
        }
        w
    }

    /// A column's stack (module docs, 3).
    fn stack(&self, elevation: &Elevation, x: i64, z: i64, w: &Weights) -> Units {
        self.stack_pierced(elevation, x, z, w, true)
    }

    /// [`Self::stack`], with or without its salt domes. A dome rises
    /// through the cover and its intrusions before today's volcanoes are
    /// laid on the ground, so it pierces before they erupt.
    fn stack_pierced(
        &self,
        elevation: &Elevation,
        x: i64,
        z: i64,
        w: &Weights,
        pierce: bool,
    ) -> Units {
        let tectonics = elevation.tectonics();
        let terrane = tectonics.terranes()[w.terrane as usize];
        let province = province_of(w);
        let (envelope, lowest) = self.blend(elevation, x, z);
        // Structure (§8 step 3).
        let dip = self.noise(elevation, x, z, &self.dip) * DIP_AMPLITUDE;
        let phase = self.noise(elevation, x, z, &self.fold_phase);
        let fold = w.fold * FOLD_AMPLITUDE * wave(w.fold_over / FOLD_WAVELENGTH + phase);
        // A rift's floor is a block dropped between faults, and its walls
        // a staircase of them (M18 task 5): the envelope stands at the
        // shoulders, so the beds go down with each block, as far as the
        // ground does, and break where it steps.
        let fault = if w.rift > 0.0 {
            elevation.rift_drop(x, z)
        } else {
            0.0
        };
        let sag = w.basin * BASIN_SAG;
        let datum = envelope + dip + fold + fault - sag;

        let thick_noise = 1.0 + 0.3 * self.noise(elevation, x, z, &self.thick);
        let scale = self.params.cover_scale * thick_noise;
        let mut b = Builder::new(datum);

        let humid_orean = w.continental
            && terrane
                .continent
                .is_some_and(|c| self.continents[c as usize].orean_humid);
        let fossil = |unit: Unit, salt: u64| -> Unit { fossilise(self.seed, unit, salt) };

        // --- Youngest first: each group is younger than or as old as the
        // --- next (`ages_never_increase_downward`).
        // A hotspot's own volcanoes, today's.
        if w.plume > 0.0 {
            b.put(unit(r::BASALT, Age::Nivean, Env::Volcanic), w.plume * 70.0);
        }
        // An island arc on its ocean floor.
        if w.island_arc > ARC_ONSET {
            let a = arc_ramp(w.island_arc);
            b.put(
                fossil(unit(r::LIMESTONE, Age::Nivean, Env::Shelf), 1),
                a * 12.0 * scale,
            );
            b.put(
                unit(r::SANDSTONE, Age::Orean, Env::Volcanic),
                a * 25.0 * scale,
            );
            b.put(unit(r::ANDESITE, Age::Orean, Env::Volcanic), a * 110.0);
        }
        if w.continental {
            // A continental arc's lavas.
            if w.arc > ARC_ONSET {
                b.put(
                    unit(r::ANDESITE, Age::Orean, Env::Volcanic),
                    arc_ramp(w.arc) * 140.0,
                );
            }
            // A rift's fill: lavas, lake shale, salt where dry, redbeds and
            // fans off its scarps.
            if w.rift > 0.0 {
                let a = w.rift * scale;
                b.put(unit(r::BASALT, Age::Orean, Env::Volcanic), a * 10.0);
                b.put(unit(r::SHALE, Age::Orean, Env::Lake), a * 30.0);
                if !humid_orean {
                    b.put(unit(r::GYPSUM, Age::Orean, Env::Evaporite), a * 5.0);
                    b.put(unit(r::ROCK_SALT, Age::Orean, Env::Evaporite), a * 10.0);
                }
                b.put(unit(r::RED_SANDSTONE, Age::Orean, Env::Desert), a * 35.0);
                b.put(unit(r::CONGLOMERATE, Age::Orean, Env::River), a * 25.0);
            }
            // A foreland: molasse over flysch, thickening toward the range.
            // Shed off the range into the basin beside it: none on the
            // core it came from (stripped as the core rises, as cover is).
            let fl = w.foreland.max(w.fold * 0.6) * (1.0 - smoothstep(ARC_ONSET, 0.5, w.core));
            if fl > 0.0 {
                let a = fl * (0.4 + 1.6 * w.foreland_near.max(w.fold)) * scale;
                b.put(unit(r::CONGLOMERATE, Age::Orean, Env::River), a * 15.0);
                b.put(unit(r::RED_SANDSTONE, Age::Orean, Env::River), a * 30.0);
                if humid_orean {
                    b.put(fossil(unit(r::COAL, Age::Orean, Env::Swamp), 2), fl * 3.0);
                    b.put(unit(r::SILTSTONE, Age::Orean, Env::River), a * 12.0);
                }
                b.put(unit(r::SHALE, Age::Orean, Env::DeepSea), a * 28.0);
                b.put(unit(r::SANDSTONE, Age::Orean, Env::DeepSea), a * 5.0);
                b.put(
                    fossil(unit(r::SHALE, Age::Orean, Env::DeepSea), 3),
                    a * 28.0,
                );
            }
        }
        if !w.continental {
            // The ocean's drape: clay, chalk above the depth it dissolves
            // at, chert; thin at the ridge.
            let drape = (1.0 - w.ridge)
                * (6.0 + 30.0 * (0.5 + 0.5 * self.noise(elevation, x, z, &self.thick)));
            b.put(unit(r::SHALE, Age::Orean, Env::DeepSea), drape * 0.4);
            b.put(
                fossil(unit(r::CHALK, Age::Orean, Env::DeepSea), 6),
                drape * 0.35,
            );
            b.put(unit(r::CHERT, Age::Orean, Env::DeepSea), drape * 0.25);
        }
        // A passive margin's wedge, thickening seaward; on the continent,
        // over the fill of the rift it began as.
        if w.margin > 0.0 {
            let a = w.margin * (1.0 + 3.0 * w.seaward) * scale;
            b.put(
                fossil(unit(r::LIMESTONE, Age::Orean, Env::Shelf), 4),
                a * 18.0,
            );
            b.put(fossil(unit(r::SHALE, Age::Orean, Env::Shelf), 5), a * 24.0);
            b.put(unit(r::SANDSTONE, Age::Orean, Env::Shelf), a * 14.0);
            if w.continental {
                let fill = w.margin * scale * risen(w);
                b.put(
                    unit(r::ROCK_SALT, Age::Rhexian, Env::Evaporite),
                    fill * 14.0,
                );
                b.put(unit(r::BASALT, Age::Rhexian, Env::Volcanic), fill * 8.0);
                b.put(
                    unit(r::RED_SANDSTONE, Age::Rhexian, Env::Desert),
                    fill * 22.0,
                );
            }
        }
        if w.continental {
            // Flood basalt along a plume's track, where the continent passed
            // over it in the Sundering.
            if w.track > 0.0 {
                for _ in 0..6 {
                    b.put(
                        unit(r::BASALT, Age::Rhexian, Env::Volcanic),
                        w.track * risen(w) * 16.0,
                    );
                }
            }
            // The continent's cover, younger than the rock under it. Gone
            // where a core, an arc's root or a suture's slices come up — by
            // the time their basement is chosen (weight 1/2), so no cover
            // lies on rock made after it.
            let cover = risen(w) * gone(w.shield) * (1.0 - 0.6 * w.old);
            if cover > 0.0
                && let Some(c) = terrane.continent
            {
                // A terrane squeezed today is dated Orean by the framework
                // whatever its history (`Terrane::age`); its rock is older
                // than the Sundering's cover on it.
                let mut since = if terrane.craton {
                    Age::Eoan
                } else {
                    terrane.age.unwrap_or(Age::Eoan).min(Age::Thalassian)
                };
                if w.old > 0.5 {
                    since = since.max(w.old_age.unwrap_or(Age::Eoan));
                }
                let thicken = 1.0 + BASIN_THICKENING * w.basin;
                // Beds of the weld's own age too: a belt welded early in
                // an age is flooded by that age's later seas.
                for bed in &self.continents[c as usize].cover {
                    if bed.unit.age > since || (since > Age::Eoan && bed.unit.age == since) {
                        b.put(bed.unit, bed.thick * cover * thicken * scale);
                    }
                }
            }
            b.put(
                self.basement(elevation, x, z, w, terrane.craton, terrane.age),
                f32::INFINITY,
            );
        } else {
            // The ocean's crust, under its drape.
            let crust = if w.ridge > 0.5 {
                Age::Orean
            } else {
                Age::Rhexian
            };
            b.put(unit(r::BASALT, crust, Env::OceanCrust), 150.0);
            b.put(unit(r::GABBRO, crust, Env::OceanCrust), 300.0);
            b.put(unit(r::PERIDOTITE, crust, Env::OceanCrust), f32::INFINITY);
        }
        // The floor (§5): hot ground shallowest, cratons deepest.
        let (cold, usual, hot) = self.params.floor_depth;
        let depth = match province {
            Province::Rift
            | Province::ContinentalArc
            | Province::IslandArc
            | Province::OceanFloor
            | Province::HotspotChain => hot,
            Province::Shield | Province::Platform | Province::IntracratonicBasin => cold,
            _ => usual,
        };
        b.floor(lowest - depth);
        let mut units = b.finish(province);
        metamorphose(&mut units, w, self.params.grade_depth);
        self.intrude(elevation, x, z, &mut units);
        if pierce {
            self.pierce(elevation, x, z, &mut units);
        }
        self.erupt(elevation, x, z, &mut units);
        units
    }

    /// A column's units before any salt dome pierced them: what a dome's
    /// site reads to find the bed it rises from.
    pub fn unpierced(&self, elevation: &Elevation, x: i64, z: i64) -> Units {
        let w = self.weights(elevation, x, z);
        self.stack_pierced(elevation, x, z, &w, false)
    }

    /// The crystalline rock under a continent's cover (§6): by province,
    /// grade and noise. Steep and laterally varied — basement has no
    /// bedding to lie flat.
    fn basement(
        &self,
        elevation: &Elevation,
        x: i64,
        z: i64,
        w: &Weights,
        craton: bool,
        age: Option<Age>,
    ) -> Unit {
        let granite = self.noise(elevation, x, z, &self.granite);
        let band = self.noise(elevation, x, z, &self.banding);
        if w.suture > 0.5 {
            // Ophiolite: slices of ocean floor, across the strip.
            let k =
                ((w.suture_over / 55.0).floor() as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let rock = match mix64(self.seed ^ 0x0F10 ^ k) % 5 {
                0 => r::SERPENTINITE,
                1 => r::GABBRO,
                2 => r::BASALT,
                3 => r::CHERT,
                _ => r::PERIDOTITE,
            };
            let age = if w.suture_old {
                Age::Thalassian
            } else {
                Age::Orean
            };
            return unit(rock, age, Env::OceanCrust);
        }
        if w.core > 0.5 {
            // The margin crushed in the collision, before its grade
            // (ADR-0029 §2): mud, with sand, lime and lava in bands along
            // strike — more lava beside the suture, where ocean floor
            // went down with it.
            let p = wave(w.core_over / 110.0 + band);
            let age = age
                .unwrap_or(Age::Eoan)
                .min(Age::Thalassian)
                .min(age_before(w.event.unwrap_or(Age::Orean)));
            return protolith_band(p, w.hp > 0.5, age);
        }
        // An arc's root is its continent's basement, and the batholith's
        // plutons cut it (ADR-0029 §3).
        if w.old > 0.5 {
            let event = w.old_age.unwrap_or(Age::Thalassian);
            // As a core's, laid down before the orogeny that buried it.
            let p = wave(w.suture_over.max(-w.suture_over) / 140.0 + band);
            return protolith_band(p, w.hp > 0.5, age_before(event));
        }
        let age = if craton {
            Age::Eoan
        } else {
            age.unwrap_or(Age::Eoan).min(Age::Thalassian)
        };
        if granite > 0.6 {
            return unit(r::GRANITE, age, Env::Crystalline);
        }
        if craton {
            // Greenstone belts, with banded iron down their middles.
            let g = self.noise(elevation, x, z, &self.greenstone).abs();
            if g < 0.018 {
                return unit(r::BANDED_IRON, Age::Eoan, Env::Shelf);
            }
            if g < 0.07 {
                return unit(r::GREENSTONE, Age::Eoan, Env::Crystalline);
            }
            return unit(r::GNEISS, Age::Eoan, Env::Crystalline);
        }
        let rock = match age {
            Age::Eoan | Age::Ferrian => r::GNEISS,
            Age::Thalassian => {
                if band > 0.3 {
                    r::GNEISS
                } else {
                    r::SCHIST
                }
            }
            _ => {
                if band > 0.2 {
                    r::SCHIST
                } else {
                    r::SLATE
                }
            }
        };
        unit(rock, age, Env::Crystalline)
    }
}

/// An orogen's protolith in a band along strike, by `p` in `[-1, 1]`
/// (ADR-0029 §2): carbonate, sand, lava (wider in a high-pressure belt),
/// mud the rest.
fn protolith_band(p: f32, hp: bool, age: Age) -> Unit {
    if p > 0.8 {
        unit(r::LIMESTONE, age, Env::Shelf)
    } else if p < -0.85 {
        unit(r::SANDSTONE, age, Env::Shelf)
    } else if (0.25..0.5).contains(&p) || (hp && p > -0.3) {
        unit(r::BASALT, age, Env::OceanCrust)
    } else {
        unit(r::SHALE, age, Env::Shelf)
    }
}

/// The age before `age`, the Eoan before itself.
fn age_before(age: Age) -> Age {
    match age {
        Age::Eoan | Age::Ferrian => Age::Eoan,
        Age::Thalassian => Age::Ferrian,
        Age::Rhexian => Age::Thalassian,
        Age::Orean => Age::Rhexian,
        Age::Nivean => Age::Orean,
    }
}

/// Regional metamorphism (ADR-0029 §2): every unit older than the event
/// (and the event's own flysch, and the basement) takes the zone its
/// grade puts it in, split where an isograd crosses it.
fn metamorphose(units: &mut Units, w: &Weights, grade_depth: f32) {
    // Ocean floor is younger than any event an orogen's heat records, and
    // lies outside the crust it heated.
    let Some(event) = w.event.filter(|_| w.continental) else {
        return;
    };
    let heat = if w.suture > 0.5 {
        w.heat.min(SUTURE_HEAT)
    } else {
        w.heat
    };
    let gain = smoothstep(0.0, HEAT_FULL, heat) / grade_depth;
    if gain <= 0.0 {
        return;
    }
    let datum = units.datum as f32;
    // Blueschist needs a cold slab: none from an event before the
    // Thalassian (Earth's are younger than ~800 Ma).
    let hp = w.hp > 0.5 && event >= Age::Thalassian;
    let grade = |y: f32| heat + (datum - y).max(0.0) * gain;
    let n = units.len;
    let mut unit_out = [units.unit[0]; MAX_UNITS];
    let mut bottom_out = [i64::MIN; MAX_UNITS];
    let mut len = 0usize;
    let mut push = |u: Unit, bottom: i64, len: &mut usize, piece: bool| {
        // Pieces of one bed that came out the same are one unit; beds
        // that were two stay two.
        if piece && *len > 0 && unit_out[*len - 1] == u {
            bottom_out[*len - 1] = bottom;
        } else {
            unit_out[*len] = u;
            bottom_out[*len] = bottom;
            *len += 1;
        }
    };
    for i in 0..n {
        let u = units.unit[i];
        let lo = units.bottom[i];
        let hi = if i == 0 {
            i64::MAX
        } else {
            units.bottom[i - 1]
        };
        // Older than the event; or of its own age, its flysch, or (in the
        // Dawn Age, which has nothing older) its laid-down rock.
        let eligible = i + 1 < n
            && (u.age < event
                || (u.age == event
                    && (u.env == Env::DeepSea
                        || (event == Age::Eoan && u.env != Env::Crystalline))));
        if !eligible {
            push(u, lo, &mut len, false);
            continue;
        }
        // Room for this unit's pieces, leaving one slot for each unit
        // still to come.
        let room = MAX_UNITS - len - (n - i - 1);
        let mut upper = hi;
        let mut pieces = 0;
        for k in 1..=6 {
            let bottom = if k == 6 {
                lo
            } else {
                let t = k as f32;
                if t <= heat {
                    continue;
                }
                let y = (datum - (t - heat) / gain).round() as i64;
                if y <= lo || y >= upper || pieces + 2 > room {
                    continue;
                }
                y
            };
            let sample = if upper == i64::MAX {
                (bottom as f32 + 0.5).max(datum)
            } else {
                upper as f32 - 0.5
            };
            let t = grade(sample);
            let mut zone = Zone::of(t);
            if hp && zone != Zone::Unaltered {
                zone = if t >= ECLOGITE_FROM {
                    Zone::Eclogite
                } else {
                    Zone::Blueschist
                };
            }
            // The zone is the grade the unit reached, whether or not its
            // rock shows it (sandstone in the slate zone is sandstone).
            let piece = match metamorphic_rock(u.protolith, zone) {
                Some(rock) => Unit { rock, zone, ..u },
                None => Unit { zone, ..u },
            };
            push(piece, bottom, &mut len, pieces > 0);
            pieces += 1;
            upper = bottom;
        }
    }
    units.unit = unit_out;
    units.bottom = bottom_out;
    units.len = len;
}

/// What survives of anything a weight's rise strips: all of it at 0,
/// none from a half — where that weight's province begins.
fn gone(v: f32) -> f32 {
    1.0 - smoothstep(0.0, 0.5, v)
}

/// What survives, of the Sundering's beds and older, where rock made in
/// the Orean comes up from below: an orogen's core, a suture's slices, an
/// arc's root. Stripped from the weight at which an arc's lavas begin
/// ([`ARC_ONSET`]) to none by the time that rock is the basement (1/2),
/// so nothing older lies on rock made after it — and a platform beside
/// an arc keeps its beds whole.
fn risen(w: &Weights) -> f32 {
    let strip = |v: f32| 1.0 - smoothstep(ARC_ONSET, 0.5, v);
    strip(w.core) * strip(w.suture) * strip(w.arc)
}

/// Weights from a compressional boundary (a collision, or a suture being
/// squeezed again today): core, suture strip, fold belt, foreland on
/// `lower`'s side.
fn compressional(w: &mut Weights, over: f32, fade: f32, strength: f32, lower: bool) {
    let far = over.abs();
    let bhw = BELT_HALF_WIDTH as f32 * strength.max(0.5);
    let core_hw = CORE_HALF_WIDTH * strength;
    // Barrovian grade (ADR-0029 §2): highest on the axis, the edge of
    // the core at the phyllite–schist boundary, falling to nothing across
    // the fold belt.
    let heat = if far < core_hw {
        CORE_EDGE_HEAT + (AXIS_HEAT - CORE_EDGE_HEAT) * (1.0 - far / core_hw)
    } else if far < bhw {
        // To the 1.5 power, as `u·√u`: `powf` is the platform's and may
        // differ in its last bit between machines; `sqrt` is exact.
        let u = (bhw - far) / (bhw - core_hw);
        CORE_EDGE_HEAT * u * u.sqrt()
    } else {
        0.0
    };
    let heat = fade * heat * strength.min(1.0);
    if heat > w.heat {
        w.heat = heat;
        w.event = Some(Age::Orean);
    }
    // The high-pressure belt: the slab's edge, beside the ophiolite on the
    // side that went down.
    if lower {
        let hp = fade * band(far, SUTURE_HALF_WIDTH * 0.8, HP_HALF_WIDTH);
        w.hp = w.hp.max(hp);
    }
    let core = fade * (1.0 - smoothstep(core_hw * 0.75, core_hw, far));
    if core > w.core {
        w.core = core;
        w.grade = 1.0 - (far / core_hw).clamp(0.0, 1.0);
        w.core_over = over;
    }
    let strip = fade * (1.0 - smoothstep(SUTURE_HALF_WIDTH * 0.7, SUTURE_HALF_WIDTH, far));
    if strip > w.suture {
        w.suture = strip;
        w.suture_old = false;
        w.suture_over = over;
    }
    let fold =
        fade * smoothstep(core_hw * 0.6, core_hw, far) * (1.0 - smoothstep(bhw * 0.85, bhw, far));
    if fold > w.fold {
        w.fold = fold;
        w.fold_over = over;
    }
    if lower {
        let fl = fade * band(far, bhw * 0.8, bhw + FORELAND_REACH);
        if fl > w.foreland {
            w.foreland = fl;
            w.foreland_near = 1.0 - ((far - bhw * 0.8) / FORELAND_REACH).clamp(0.0, 1.0);
        }
    }
}

/// The province a column's weights name: the first that holds, from the
/// strongest boundary to the quietest (ADR-0028 §1).
fn province_of(w: &Weights) -> Province {
    if w.suture > 0.5 {
        return Province::Suture;
    }
    if !w.continental {
        return if w.island_arc > 0.5 {
            Province::IslandArc
        } else if w.plume > 0.5 || w.track > 0.5 {
            Province::HotspotChain
        } else if w.margin > 0.5 {
            Province::PassiveMargin
        } else {
            Province::OceanFloor
        };
    }
    if w.core > 0.5 {
        Province::OrogenCore
    } else if w.arc > 0.5 {
        Province::ContinentalArc
    } else if w.fold > 0.5 {
        Province::FoldThrustBelt
    } else if w.foreland > 0.5 {
        Province::ForelandBasin
    } else if w.rift > 0.5 {
        Province::Rift
    } else if w.plume > 0.5 {
        Province::HotspotChain
    } else if w.track > 0.5 {
        Province::FloodBasalt
    } else if w.shield > SHIELD_FROM && w.margin.max(w.foreland).max(w.rift).max(w.track) < 0.2 {
        Province::Shield
    } else if w.old > 0.5 {
        Province::OldOrogen
    } else if w.margin > 0.5 {
        Province::PassiveMargin
    } else if w.basin > 0.5 {
        Province::IntracratonicBasin
    } else {
        Province::Platform
    }
}

/// Fills a column's units down from the datum.
struct Builder {
    units: Units,
    /// The depth reached so far, blocks below the datum, unrounded.
    at: f32,
}

impl Builder {
    fn new(datum: f32) -> Self {
        let placeholder = unit(r::PLASTIC_ROCK, Age::Eoan, Env::Deep);
        Self {
            units: Units {
                province: Province::Platform,
                len: 0,
                bottom: [i64::MIN; MAX_UNITS],
                unit: [placeholder; MAX_UNITS],
                datum: datum.round() as i64,
            },
            at: datum,
        }
    }

    /// The next unit down, `thick` blocks (infinite: to the floor). Under
    /// half a block it pinches out.
    fn put(&mut self, unit: Unit, thick: f32) {
        // Two slots are kept: the basement's and the floor's.
        let room = if thick.is_finite() { 2 } else { 1 };
        if thick.is_nan() || thick < 0.5 || self.units.len + room >= BUILT_UNITS {
            return;
        }
        let bottom = self.at - thick;
        let n = self.units.len;
        let b = if bottom.is_finite() {
            bottom.round() as i64
        } else {
            i64::MIN
        };
        if n > 0 && b >= self.units.bottom[n - 1] {
            return; // rounded away
        }
        self.units.unit[n] = unit;
        self.units.bottom[n] = b;
        self.units.len += 1;
        self.at = bottom;
    }

    /// The floor at height `floor`: every unit is cut off there, and
    /// plastic rock is below.
    fn floor(&mut self, floor: f32) {
        let floor = floor.round() as i64;
        // The first unit that reaches below the floor ends there; those
        // under it go. The basement reaches down for ever, so one does.
        let mut n = 0;
        while n < self.units.len {
            n += 1;
            if self.units.bottom[n - 1] < floor {
                self.units.bottom[n - 1] = floor;
                break;
            }
        }
        self.units.len = n;
        self.units.unit[n] = unit(r::PLASTIC_ROCK, Age::Nivean, Env::Deep);
        self.units.bottom[n] = i64::MIN;
        self.units.len += 1;
    }

    fn finish(mut self, province: Province) -> Units {
        self.units.province = province;
        self.units
    }
}

fn unit(rock: BlockId, age: Age, env: Env) -> Unit {
    Unit {
        rock,
        age,
        env,
        protolith: rock,
        zone: Zone::Unaltered,
    }
}

/// A unit as found: limestone, chalk, shale and coal of the Thalassian or
/// later, laid in the sea or a swamp, are fossil-bearing by a per-unit
/// hash, about half of them; a Ferrian dolostone can be stromatolitic
/// (`docs/geology.md` §7, *Fossils*).
fn fossilise(seed: u64, u: Unit, salt: u64) -> Unit {
    let roll =
        mix64(seed ^ 0xF055_1100 ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (u.age as u64) << 40)
            .is_multiple_of(2);
    let life = u.age >= Age::Thalassian
        && matches!(u.env, Env::Shelf | Env::DeepSea | Env::Swamp | Env::Lake);
    let rock = match u.rock {
        r::LIMESTONE if life && roll => r::FOSSIL_LIMESTONE,
        r::CHALK if life && roll => r::FOSSIL_CHALK,
        r::SHALE if life && roll => r::FOSSIL_SHALE,
        r::COAL if life && roll => r::FOSSIL_COAL,
        r::DOLOSTONE if u.age == Age::Ferrian && roll => r::STROMATOLITE,
        rock => rock,
    };
    Unit {
        rock,
        protolith: rock,
        ..u
    }
}

/// One continent's cover (§7, *Sequences*), youngest first, from a hash
/// of the seed and the continent: a Rhexian sequence, two to four
/// Thalassian ones, a Ferrian one. Each sequence is humid or arid: coal
/// in humid shale, gypsum and salt over arid limestone.
fn history(seed: u64, continent: u32) -> ContinentHistory {
    let mut h =
        mix64(seed ^ 0xC0E7_1000 ^ u64::from(continent).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let mut roll = |n: u64| {
        h = mix64(h.wrapping_add(0x9E37_79B9_7F4A_7C15));
        h % n
    };
    let mut cover = Vec::new();
    let mut salt = u64::from(continent) << 16;
    let mut bed = |cover: &mut Vec<Bed>, rock, age, env, thick: f32| {
        salt += 1;
        cover.push(Bed {
            unit: fossilise(seed, unit(rock, age, env), salt),
            thick,
        });
    };
    // Rhexian: redbeds, then a clear sea's chalk or limestone.
    if roll(10) < 6 {
        bed(
            &mut cover,
            r::CHALK,
            Age::Rhexian,
            Env::DeepSea,
            30.0 + roll(20) as f32,
        );
    } else {
        bed(
            &mut cover,
            r::LIMESTONE,
            Age::Rhexian,
            Env::Shelf,
            22.0 + roll(16) as f32,
        );
    }
    bed(
        &mut cover,
        r::RED_SANDSTONE,
        Age::Rhexian,
        Env::Desert,
        16.0 + roll(14) as f32,
    );
    // Thalassian cycles, youngest first; within one, Walther's order from
    // the bottom: shore sand, offshore mud, clear-water lime.
    let cycles = 2 + roll(3);
    for _ in 0..cycles {
        let humid = roll(10) < 6;
        if !humid {
            bed(
                &mut cover,
                r::ROCK_SALT,
                Age::Thalassian,
                Env::Evaporite,
                6.0 + roll(8) as f32,
            );
            bed(
                &mut cover,
                r::GYPSUM,
                Age::Thalassian,
                Env::Evaporite,
                3.0 + roll(4) as f32,
            );
        }
        bed(
            &mut cover,
            r::LIMESTONE,
            Age::Thalassian,
            Env::Shelf,
            14.0 + roll(20) as f32,
        );
        if humid {
            bed(
                &mut cover,
                r::SHALE,
                Age::Thalassian,
                Env::Shelf,
                8.0 + roll(10) as f32,
            );
            bed(
                &mut cover,
                r::COAL,
                Age::Thalassian,
                Env::Swamp,
                2.0 + roll(3) as f32,
            );
            bed(
                &mut cover,
                r::SILTSTONE,
                Age::Thalassian,
                Env::River,
                4.0 + roll(6) as f32,
            );
            bed(
                &mut cover,
                r::SHALE,
                Age::Thalassian,
                Env::Shelf,
                8.0 + roll(12) as f32,
            );
            bed(
                &mut cover,
                r::SANDSTONE,
                Age::Thalassian,
                Env::Shelf,
                10.0 + roll(12) as f32,
            );
        } else {
            bed(
                &mut cover,
                r::SHALE,
                Age::Thalassian,
                Env::Shelf,
                12.0 + roll(14) as f32,
            );
            bed(
                &mut cover,
                r::RED_SANDSTONE,
                Age::Thalassian,
                Env::Desert,
                10.0 + roll(12) as f32,
            );
        }
    }
    // Ferrian: the first platforms over the cratons.
    bed(
        &mut cover,
        r::DOLOSTONE,
        Age::Ferrian,
        Env::Shelf,
        14.0 + roll(16) as f32,
    );
    if roll(2) == 0 {
        bed(
            &mut cover,
            r::BANDED_IRON,
            Age::Ferrian,
            Env::Shelf,
            4.0 + roll(5) as f32,
        );
    }
    bed(
        &mut cover,
        r::QUARTZITE,
        Age::Ferrian,
        Env::Shelf,
        10.0 + roll(12) as f32,
    );
    let orean_humid = roll(10) < 6;
    ContinentHistory { cover, orean_humid }
}

/// A periodic wave in `[-1, 1]` with period 1, smooth enough for folds:
/// a smoothstepped triangle (bit-exact, unlike `sin`).
pub fn wave(t: f32) -> f32 {
    let f = t - t.floor();
    let tri = (2.0 * f - 1.0).abs();
    2.0 * smooth(tri) - 1.0
}

/// The four weights of a uniform cubic B-spline at `t` in `[0, 1)`, for
/// the nodes at offsets −1, 0, 1, 2. They sum to one.
fn bspline(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    let u = 1.0 - t;
    [
        u * u * u / 6.0,
        (3.0 * t3 - 6.0 * t2 + 4.0) / 6.0,
        (-3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0) / 6.0,
        t3 / 6.0,
    ]
}

/// A rise from `lo` to the start of a plateau, then a fall to nothing at
/// `hi`: 1 between `lo` and `hi`, ramped over a fifth of the span either
/// side, inside them.
fn band(v: f32, lo: f32, hi: f32) -> f32 {
    let ramp = (hi - lo) * 0.2;
    smoothstep(lo, lo + ramp, v) * (1.0 - smoothstep(hi - ramp, hi, v))
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn smoothstep(lo: f32, hi: f32, v: f32) -> f32 {
    smooth((v - lo) / (hi - lo))
}

/// What kind of rock a block is, for the outcrop shares (§6, *Shares*).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RockClass {
    Sedimentary,
    Metamorphic,
    Plutonic,
    Volcanic,
    /// Not rock: soil, sand, ice, water, air.
    Other,
}

pub fn rock_class(rock: BlockId) -> RockClass {
    match rock {
        r::SANDSTONE
        | r::RED_SANDSTONE
        | r::CONGLOMERATE
        | r::SILTSTONE
        | r::SHALE
        | r::FOSSIL_SHALE
        | r::LIMESTONE
        | r::FOSSIL_LIMESTONE
        | r::DOLOSTONE
        | r::STROMATOLITE
        | r::CHALK
        | r::FOSSIL_CHALK
        | r::FLINT
        | r::COAL
        | r::FOSSIL_COAL
        | r::ROCK_SALT
        | r::GYPSUM
        | r::BANDED_IRON
        | r::CHERT
        | r::BADLANDS_ORANGE
        | r::BADLANDS_RED
        | r::BADLANDS_TAN
        | r::TRAVERTINE
        | r::SINTER => RockClass::Sedimentary,
        r::GNEISS
        | r::SCHIST
        | r::SLATE
        | r::QUARTZITE
        | r::MARBLE
        | r::GREENSTONE
        | r::SERPENTINITE
        | r::PHYLLITE
        | r::MIGMATITE
        | r::AMPHIBOLITE
        | r::BLUESCHIST
        | r::ECLOGITE
        | r::HORNFELS => RockClass::Metamorphic,
        r::GRANITE
        | r::GABBRO
        | r::PERIDOTITE
        | r::GRANODIORITE
        | r::DIORITE
        | r::PEGMATITE
        | r::DOLERITE => RockClass::Plutonic,
        r::BASALT
        | r::ANDESITE
        | r::DACITE
        | r::RHYOLITE
        | r::OBSIDIAN
        | r::TUFF
        | r::PUMICE
        | r::SCORIA => RockClass::Volcanic,
        _ => RockClass::Other,
    }
}

/// How fast a rock is worn, relative to sandstone's 1 (M18, ADR-0030
/// §1); higher wears faster. `wet` is the column's rain over Köppen's
/// aridity threshold: carbonates and evaporites dissolve where it rains
/// and are among the hardest rocks where it does not.
pub fn erodibility(rock: BlockId, wet: f32) -> f32 {
    let dissolve = crate::climate::smoothstep(0.5, 1.5, wet);
    match rock {
        r::TILL
        | r::LOESS
        | r::SAND
        | r::RED_SAND
        | r::GRAVEL
        | r::RIVER_GRAVEL
        | r::BLACK_SAND
        | r::VOLCANIC_ASH
        | r::PUMICE
        | r::SCORIA
        | r::SILT
        | r::CLAY
        | r::MUD
        | r::PEAT => 4.0,
        r::SHALE
        | r::FOSSIL_SHALE
        | r::SILTSTONE
        | r::COAL
        | r::FOSSIL_COAL
        | r::CHALK
        | r::FOSSIL_CHALK
        | r::TUFF
        | r::SERPENTINITE
        | r::BADLANDS_ORANGE
        | r::BADLANDS_RED
        | r::BADLANDS_TAN => 2.0,
        r::ROCK_SALT | r::GYPSUM => 1.0 + 2.0 * dissolve,
        r::LIMESTONE
        | r::FOSSIL_LIMESTONE
        | r::DOLOSTONE
        | r::STROMATOLITE
        | r::MARBLE
        | r::TRAVERTINE => 0.5 + 1.1 * dissolve,
        r::BASALT
        | r::ANDESITE
        | r::DACITE
        | r::RHYOLITE
        | r::OBSIDIAN
        | r::SCHIST
        | r::GREENSTONE
        | r::SINTER => 0.6,
        r::GRANITE
        | r::GRANODIORITE
        | r::DIORITE
        | r::GABBRO
        | r::PERIDOTITE
        | r::PEGMATITE
        | r::DOLERITE
        | r::GNEISS
        | r::MIGMATITE
        | r::AMPHIBOLITE
        | r::BLUESCHIST
        | r::ECLOGITE
        | r::BANDED_IRON
        | r::CHERT
        | r::FLINT => 0.4,
        r::QUARTZITE | r::HORNFELS => 0.25,
        // Sandstone, conglomerate, phyllite, slate, and anything else.
        _ => 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Generator;
    use vox_core::WorldShape;

    const SEEDS: [u64; 3] = [0x7e22ac0de, 0x51DE_0001, 0x0BAD_5EED];

    fn worlds() -> Vec<Generator> {
        let mut out: Vec<Generator> = SEEDS
            .iter()
            .map(|&s| Generator::new(s, WorldShape::DEFAULT))
            .collect();
        let small = WorldShape::new(32_768, 32_768).unwrap();
        out.push(Generator::new(SEEDS[1], small));
        out
    }

    /// A grid of columns over the world, `n` a side.
    fn grid(g: &Generator, n: i64) -> impl Iterator<Item = (i64, i64)> {
        let step = g.shape().size_x() / n;
        (0..n).flat_map(move |j| (0..n).map(move |i| (i * step + 13, j * step + 29)))
    }

    /// Whether unit `k` is a piece of a bed an isograd split: a neighbour
    /// is the same bed (ADR-0029 §2).
    fn split(u: &Units, k: usize) -> bool {
        let same =
            |a: Unit, b: Unit| a.protolith == b.protolith && a.age == b.age && a.env == b.env;
        (k > 0 && same(u.unit[k - 1], u.unit[k]))
            || (k + 1 < u.len && same(u.unit[k + 1], u.unit[k]))
    }

    fn layered(u: &Unit) -> bool {
        !matches!(u.env, Env::Deep | Env::Intrusive)
    }

    /// Superposition (§2): down any column, each unit is as old as the
    /// Cross-cutting and baked contacts (ADR-0029 §§3–4, M17 criterion
    /// 4): against the same column with no intrusions, every block is
    /// unchanged, or a body over rock older than it, or that rock baked
    /// beside a pluton older rock than which it is. Younger beds lie on a
    /// body untouched.
    #[test]
    fn intrusions_cut_what_is_older() {
        let (mut bodies, mut baked, mut columns) = (0u32, 0u32, 0u32);
        let mut rocks = std::collections::BTreeMap::new();
        for g in worlds() {
            let geo = g.geology();
            let plain = Geology::with_params(
                g.seed(),
                g.shape(),
                g.tectonics(),
                Params {
                    pluton_density: 0.0,
                    dike_density: 0.0,
                    ..Params::default()
                },
            );
            for (x, z) in grid(&g, 70) {
                let (cut, was) = (g.units(x, z), plain.units(g.elevation(), x, z));
                if cut == was {
                    continue;
                }
                columns += 1;
                let mut heights: Vec<i64> = cut.bottom[..cut.len - 1]
                    .iter()
                    .chain(&was.bottom[..was.len - 1])
                    .map(|b| b + 1)
                    .collect();
                heights.sort_unstable();
                heights.dedup();
                for y in heights {
                    let (n, o) = (cut.at(y), was.at(y));
                    if n == o {
                        continue;
                    }
                    let near = || {
                        geo.plutons_near(g.elevation(), x, z).into_iter().any(|p| {
                            let dx = g.shape().delta_x(p.x, x) as f32;
                            let dz = g.shape().delta_z(p.z, z) as f32;
                            (dx * dx + dz * dz).sqrt() < p.extent() && older(&o, p.age)
                        })
                    };
                    if n.env == Env::Intrusive {
                        bodies += 1;
                        *rocks.entry(n.rock.0).or_insert(0u32) += 1;
                        assert!(
                            older(&o, n.age),
                            "({x}, {y}, {z}): {:?} of {:?} cuts {o:?}\n{cut:?}",
                            n.rock,
                            n.age
                        );
                    } else {
                        baked += 1;
                        assert_eq!(n.zone, Zone::Contact, "({x}, {y}, {z}): {o:?} became {n:?}");
                        assert_eq!((n.protolith, n.age, n.env), (o.protolith, o.age, o.env));
                        assert_eq!(Some(n.rock), metamorphic_rock(o.protolith, Zone::Contact));
                        assert!(near(), "({x}, {y}, {z}): baked with no pluton by");
                    }
                }
            }
        }
        eprintln!("{columns} columns cut: {bodies} bodies, {baked} baked; {rocks:?}");
        assert!(columns > 300 && bodies > 300 && baked > 50);
        for rock in [
            r::GRANITE,
            r::GRANODIORITE,
            r::DIORITE,
            r::GABBRO,
            r::DOLERITE,
            r::PEGMATITE,
        ] {
            assert!(rocks.contains_key(&rock.0), "no {rock:?} in any world");
        }
    }

    /// A rift's beds are broken where its wall is (M18 task 5): walking
    /// up a wall, wherever the ground climbs a scarp, the structural datum
    /// climbs with it, rather than the beds running smooth under steps.
    #[test]
    fn rift_beds_step_at_the_scarps() {
        let (mut up, mut datum_up, mut scarps) = (0.0f64, 0.0f64, 0);
        for g in worlds().into_iter().take(3) {
            let e = g.elevation();
            let geo = g.geology();
            let size = WorldShape::DEFAULT.size_x(); // the first worlds are
            let mut walls = 0;
            for k in 0..400_000i64 {
                let (x, z) = (k * 7_919 % size, k * 104_729 % size);
                let Some(t) = e.rift_across(x, z) else {
                    continue;
                };
                if (t - 590.0).abs() > 5.0 || e.surface(x, z).height <= 0 {
                    continue;
                }
                // Across the wall: the way the distance from the line grows.
                let a = e.rift_across(x + 8, z).unwrap_or(t);
                let b = e.rift_across(x, z + 8).unwrap_or(t);
                let (gx, gz) = ((a - t) / 8.0, (b - t) / 8.0);
                let len = (gx * gx + gz * gz).sqrt();
                if len < 0.5 {
                    continue;
                }
                let (gx, gz) = (gx / len, gz / len);
                let at = |d: f32| {
                    let (px, pz) = (x + (gx * d).round() as i64, z + (gz * d).round() as i64);
                    (
                        e.surface(px, pz).height as f64,
                        geo.units(e, px, pz).datum as f64,
                    )
                };
                let line: Vec<(f64, f64)> = (-50..=50).map(|i| at(i as f32 * 4.0)).collect();
                let rise = (line[100].0 - line[0].0) / 25.0; // per 16 blocks
                if rise <= 0.0 {
                    continue;
                }
                walls += 1;
                for i in 0..line.len() - 4 {
                    let ds = line[i + 4].0 - line[i].0;
                    if ds > 3.0 * rise && ds > 8.0 {
                        up += ds;
                        datum_up += line[i + 4].1 - line[i].1;
                        scarps += 1;
                    }
                }
                if walls == 8 {
                    break;
                }
            }
        }
        let share = datum_up / up;
        println!("{scarps} scarp windows: the datum climbs {share:.2} of the ground's climb");
        assert!(scarps > 20, "only {scarps} scarp windows");
        assert!(share > 0.6, "beds climb only {share:.2} of the scarps");
    }

    /// Salt domes (M18 criterion 7): every dome rises from a rock-salt
    /// bed at least [`DOME_DEPTH`] down at its site, is salt from that bed
    /// to its roof under a gypsum cap, pierces only what is as young as its
    /// salt or younger, and leaves what lies under its bed as it was. At
    /// the surface it stands as a hill only where the climate is dry and
    /// sinks as a hollow only where it is wet.
    #[test]
    fn salt_domes_rise_from_salt_and_pierce_only_younger() {
        let (mut domes, mut hills, mut hollows) = (0, 0, 0);
        for g in worlds() {
            let geo = g.geology();
            let e = g.elevation();
            for d in geo.all_domes(e) {
                domes += 1;
                let before = geo.unpierced(e, d.x, d.z);
                let after = geo.units(e, d.x, d.z);
                // Its bed: salt, deep enough, of its age.
                let bed = before.at(d.source);
                assert_eq!(bed.rock, r::ROCK_SALT, "{d:?}");
                assert_eq!(bed.age, d.age, "{d:?}");
                assert!(d.ground - d.source >= DOME_DEPTH, "{d:?}");
                let roof = d.roof(0.0);
                // Salt through, gypsum on top; nothing older than the salt
                // pierced.
                for y in (d.source + 1..roof - d.cap.round() as i64).step_by(7) {
                    let u = before.at(y);
                    if u.age < d.age || u.env == Env::Deep {
                        assert_eq!(after.at(y), u, "{d:?} pierced older rock at {y}");
                    } else {
                        assert_eq!(after.at(y).rock, r::ROCK_SALT, "{d:?} at {y}");
                    }
                }
                if before.at(roof).age >= d.age {
                    assert_eq!(after.at(roof).rock, r::GYPSUM, "{d:?}: no cap");
                }
                // Under its bed, nothing changed.
                for y in [d.source - 40, d.source - 200] {
                    assert_eq!(after.at(y), before.at(y), "{d:?} at {y}");
                }
                // At the surface, by climate.
                if d.shows() {
                    let base = e.surface(d.x, d.z);
                    let h = g.salt_dome(d.x, d.z, base);
                    let wet = g.wetness(d.x, d.z, d.ground);
                    if h > 0 {
                        hills += 1;
                        assert!(wet < crate::SALT_WET.1, "{d:?}: a hill at wetness {wet}");
                    } else if h < 0 {
                        hollows += 1;
                        assert!(wet > crate::SALT_WET.1, "{d:?}: a hollow at wetness {wet}");
                    }
                }
            }
        }
        eprintln!("{domes} salt domes; {hills} hills, {hollows} hollows");
        assert!(domes >= 20, "only {domes} salt domes");
        assert!(
            hills >= 1 && hollows >= 1,
            "{hills} hills, {hollows} hollows"
        );
    }

    /// Each setting its own plutons (ADR-0029 §3's table).
    #[test]
    fn plutons_fit_their_settings() {
        let mut n = 0;
        for g in worlds() {
            let geo = g.geology();
            for (x, z) in grid(&g, 24) {
                for p in geo.plutons_near(g.elevation(), x, z) {
                    n += 1;
                    let w = geo.weights(g.elevation(), p.x, p.z);
                    let arc = w.arc.max(w.island_arc) > 0.5;
                    match p.rock {
                        r::GRANODIORITE | r::DIORITE => assert!(arc, "{p:?} off an arc"),
                        r::GRANITE => assert!(
                            arc || w.core > 0.5 || w.old > 0.5 || w.shield > 0.5,
                            "{p:?}"
                        ),
                        r::GABBRO => {
                            assert!(w.rift.max(w.plume).max(w.track) > 0.5 && !arc, "{p:?}")
                        }
                        other => panic!("a pluton of {other:?}"),
                    }
                    assert!(p.radius >= 150.0 && p.radius <= 900.0);
                    assert!(p.aspect >= 1.0 && p.aspect <= 3.0);
                }
            }
        }
        assert!(n > 100, "{n} plutons");
    }

    /// Dikes are sheets 1–6 blocks thick, true size (ADR-0029 §4): across
    /// the strike a dike's rock runs no more than its width (8 on a
    /// diagonal) along x or along z.
    #[test]
    fn dikes_are_a_few_blocks_wide() {
        let mut dikes = 0;
        for g in worlds() {
            for (x, z) in grid(&g, 160) {
                let units = g.units(x, z);
                let k = units.len - 2;
                let u = units.unit[k];
                if u.env != Env::Intrusive || !matches!(u.rock, r::DOLERITE | r::ANDESITE) {
                    continue;
                }
                // A volcano's conduit is a pipe, not a sheet.
                let ground = g.elevation().surface(x, z).height;
                if g.geology().cone(g.elevation(), x, z, ground).is_some() {
                    continue;
                }
                // Halfway up the dike, the same height in every column.
                let y = units.bottom[k] + 1;
                let run = |dx: i64, dz: i64| {
                    let mut n = 1;
                    for sign in [-1, 1] {
                        for s in 1..=12 {
                            if g.units(x + sign * s * dx, z + sign * s * dz).at(y) != u {
                                break;
                            }
                            n += 1;
                        }
                    }
                    n
                };
                let width = run(1, 0).min(run(0, 1));
                dikes += 1;
                assert!(width <= 9, "({x}, {z}): a dike {width} wide");
            }
        }
        assert!(dikes > 20, "{dikes} dikes");
    }

    /// Volcanoes are where Earth puts them (M17 criterion 5): each kind
    /// only in its settings, with its setting's rock; every plume has one.
    #[test]
    fn vents_only_where_the_crust_is_hot() {
        let (mut kinds, mut deposits) = (
            std::collections::BTreeMap::new(),
            std::collections::BTreeMap::new(),
        );
        for g in worlds() {
            let geo = g.geology();
            let el = g.elevation();
            for v in geo.all_vents(el) {
                *kinds
                    .entry(format!("{:?} {:?}", v.kind, v.setting))
                    .or_insert(0u32) += 1;
                // Where it is hot: on a volcano, or on a continental rift.
                match v.setting {
                    VentSetting::Volcano => assert!(
                        geo.volcanoes_near(el, v.x, v.z).iter().any(|vol| {
                            let dx = g.shape().delta_x(vol.x, v.x) as f32;
                            let dz = g.shape().delta_z(vol.z, v.z) as f32;
                            vol.setting != VolcanoSetting::Track
                                && vol.kind != VolcanoKind::CinderCone
                                && dx * dx + dz * dz <= vol.radius * vol.radius
                        }),
                        "{v:?} on no volcano"
                    ),
                    VentSetting::Rift => {
                        let w = geo.weights(el, v.x, v.z);
                        assert!(w.rift > 0.5 && w.continental, "{v:?} off the rift");
                        assert_eq!(v.kind, VentKind::HotSpring);
                    }
                }
                // Its deposit fits its rock.
                match v.kind {
                    VentKind::Fumarole => assert_eq!(v.deposit, r::SULPHUR),
                    VentKind::HotSpring => {
                        let base = el.surface(v.x, v.z).height;
                        let top = base
                            + geo
                                .cone(el, v.x, v.z, base)
                                .map_or(0, |c| c.add.round() as i64);
                        let strata = geo.strata(el, v.x, v.z);
                        let carbonate = (top - 160..=top).any(|y| is_carbonate(strata.rock(y)));
                        let want = if carbonate { r::TRAVERTINE } else { r::SINTER };
                        assert_eq!(v.deposit, want, "{v:?}");
                        *deposits.entry(v.deposit.0).or_insert(0u32) += 1;
                    }
                }
            }
        }
        eprintln!("{kinds:?} deposits {deposits:?}");
        assert!(kinds.len() >= 3, "{kinds:?}");
        assert!(
            deposits.contains_key(&r::TRAVERTINE.0) && deposits.contains_key(&r::SINTER.0),
            "{deposits:?}"
        );
    }

    #[test]
    fn volcanoes_where_earth_puts_them() {
        use VolcanoKind as K;
        use VolcanoSetting as S;
        let mut kinds = std::collections::BTreeMap::new();
        for g in worlds() {
            let geo = g.geology();
            let all = geo.all_volcanoes(g.elevation());
            for v in &all {
                *kinds.entry(v.kind).or_insert(0u32) += 1;
                let w = geo.weights(g.elevation(), v.x, v.z);
                let arc = w.arc.max(w.island_arc) > 0.5;
                let ok = match (v.kind, v.setting) {
                    (K::Stratovolcano, S::ContinentalArc | S::IslandArc) => arc,
                    (K::Caldera, S::ContinentalArc | S::IslandArc) => arc,
                    (K::Caldera, S::Plume) => w.continental,
                    (K::Shield, S::Plume) => !w.continental || v.foot <= 0.0,
                    (K::Shield, S::Track) => w.track > 0.5 && !w.continental,
                    (K::CinderCone, S::Rift) => w.rift > 0.5,
                    (K::CinderCone, S::FloodBasalt) => w.track > 0.4,
                    (K::CinderCone, S::Plume) => w.plume > 0.3,
                    (K::LavaDome, S::ContinentalArc) => w.arc > 0.5 && w.continental,
                    (K::LavaDome, S::Plume) => w.plume > 0.4 && w.continental,
                    _ => false,
                };
                assert!(ok, "{v:?} out of its setting");
                let rocks: &[BlockId] = match v.kind {
                    K::Stratovolcano if v.setting == S::IslandArc => &[r::ANDESITE],
                    K::Stratovolcano => &[r::ANDESITE, r::DACITE],
                    K::Caldera => &[r::RHYOLITE],
                    K::Shield | K::CinderCone => &[r::BASALT],
                    K::LavaDome => &[r::DACITE, r::RHYOLITE],
                };
                assert!(rocks.contains(&v.flow), "{v:?}");
            }
            for h in g.tectonics().hotspots() {
                assert!(
                    all.iter().any(|v| v.setting == S::Plume
                        && matches!(v.kind, K::Shield | K::Caldera)
                        && (v.x, v.z) == (h.x, h.z)),
                    "no volcano over the plume at ({}, {})",
                    h.x,
                    h.z
                );
            }
        }
        eprintln!("{kinds:?}");
        for k in K::ALL {
            assert!(kinds.get(&k).copied().unwrap_or(0) >= 4, "too few {k:?}");
        }
    }

    /// Every arc has its volcanoes (M17 criterion 5): along the front a
    /// volcano is never far, a few kilometres apart as Earth's are at this
    /// scale.
    #[test]
    fn every_arc_has_volcanoes() {
        let (mut on, mut near) = (0u32, 0u32);
        for g in worlds() {
            let geo = g.geology();
            let arcs: Vec<Volcano> = geo
                .all_volcanoes(g.elevation())
                .into_iter()
                .filter(|v| {
                    matches!(
                        v.setting,
                        VolcanoSetting::ContinentalArc | VolcanoSetting::IslandArc
                    ) && v.kind != VolcanoKind::LavaDome
                })
                .collect();
            for (x, z) in grid(&g, 300) {
                let w = geo.weights(g.elevation(), x, z);
                if w.arc.max(w.island_arc) < 0.8 {
                    continue;
                }
                on += 1;
                let close = arcs.iter().any(|v| {
                    let dx = g.shape().delta_x(v.x, x) as f64;
                    let dz = g.shape().delta_z(v.z, z) as f64;
                    dx * dx + dz * dz < 8_000.0 * 8_000.0
                });
                near += u32::from(close);
            }
        }
        let share = f64::from(near) / f64::from(on);
        eprintln!("{near} of {on} arc columns within 8 km of a volcano");
        assert!(on > 500 && share > 0.9, "{share:.3}");
    }

    /// A volcano's pile (ADR-0029 §5): above the ground it stands on, its
    /// own young rock; its flows and ash parallel to its slopes, so going
    /// down the middle of a cone's flank meets them in turn.
    #[test]
    fn volcanoes_stand_on_their_pile() {
        let mut piles = 0;
        for g in worlds().into_iter().take(2) {
            let geo = g.geology();
            let plain = Geology::with_params(
                g.seed(),
                g.shape(),
                g.tectonics(),
                Params {
                    volcano_density: 0.0,
                    ..Params::default()
                },
            );
            for v in geo.all_volcanoes(g.elevation()) {
                if v.kind == VolcanoKind::Caldera {
                    continue;
                }
                // Half-way down its flank, east of the summit.
                let x = v.x + (v.crater + 0.5 * (v.radius - v.crater)) as i64;
                let ground = g.elevation().surface(x, v.z).height;
                let Some(cone) = geo.cone(g.elevation(), x, v.z, ground) else {
                    continue;
                };
                if cone.volcano != v || cone.add < 8.0 {
                    continue;
                }
                piles += 1;
                let units = g.units(x, v.z);
                let top = ground + cone.add.round() as i64;
                for y in ground + 1..=top {
                    let u = units.at(y);
                    assert!(
                        u.age == Age::Nivean && u.env == Env::Volcanic,
                        "{v:?} at {y}: {u:?}"
                    );
                }
                // Its rock: the flows' and the ash's, and the skin's.
                let rocks: Vec<BlockId> = (ground + 1..=top).map(|y| units.at(y).rock).collect();
                assert!(
                    rocks.contains(&v.flow) || rocks.contains(&v.ash),
                    "{v:?}: {rocks:?}"
                );
                // Below it, the ground it stands on, as it was.
                let was = plain.units(g.elevation(), x, v.z);
                for y in [ground, ground - 10, ground - 100] {
                    assert_eq!(units.at(y), was.at(y), "{v:?} at {y}");
                }
            }
        }
        assert!(piles > 100, "{piles}");
    }

    /// Metamorphism has a geography (ADR-0029 §2, M17 criterion 3): in
    /// every column grade never falls with depth; every metamorphic rock is
    /// its protolith at its zone; nothing younger than the event is
    /// altered; blueschist and eclogite only in a high-pressure belt; the
    /// zones lie in order toward an orogen's axis.
    #[test]
    fn metamorphism_has_a_geography() {
        let (mut altered, mut blue, mut eclogite) = (0u32, 0u32, 0u32);
        // Mean zone at the datum, by distance from a collision's line.
        let mut by_far = [(0.0f64, 0u32); 8];
        for g in worlds() {
            let geo = g.geology();
            for (x, z) in grid(&g, 60) {
                let units = g.units(x, z);
                let w = geo.weights(g.elevation(), x, z);
                let mut above = 0u8;
                for (_, u) in units.iter() {
                    if u.zone == Zone::Unaltered {
                        continue;
                    }
                    altered += 1;
                    if u.zone == Zone::Contact {
                        continue; // a pluton's overprint, not the regional field
                    }
                    let rank = u.zone.rank();
                    assert!(
                        rank >= above,
                        "({x}, {z}): {:?} under rank {above}\n{units:?}",
                        u.zone
                    );
                    above = rank;
                    if u.rock != u.protolith {
                        assert_eq!(
                            metamorphic_rock(u.protolith, u.zone),
                            Some(u.rock),
                            "({x}, {z}) {u:?}"
                        );
                    }
                    if u.zone == Zone::Contact {
                        continue; // baked by a pluton: `intrusions_cut_what_is_older`
                    }
                    let event = w.event.expect("an altered unit has an event");
                    assert!(u.age <= event, "({x}, {z}): {u:?} younger than {event:?}");
                    if matches!(u.zone, Zone::Blueschist | Zone::Eclogite) {
                        assert!(w.hp > 0.5, "({x}, {z}): {u:?} off the belt");
                        assert!(event >= Age::Thalassian, "({x}, {z}): {event:?} blueschist");
                    }
                    blue += u32::from(u.rock == r::BLUESCHIST);
                    eclogite += u32::from(u.rock == r::ECLOGITE);
                }
                if w.event == Some(Age::Orean) && w.continental && w.hp < 0.1 && w.suture < 0.1 {
                    let far = if w.core > 0.5 {
                        w.core_over.abs()
                    } else {
                        w.fold_over.abs()
                    };
                    if w.core > 0.5 || w.fold > 0.5 {
                        let bin = ((far / 500.0) as usize).min(7);
                        let ground = g.elevation().surface(x, z).height;
                        let zone = units.at(ground.min(units.datum)).zone;
                        by_far[bin].0 += f64::from(zone.rank());
                        by_far[bin].1 += 1;
                    }
                }
            }
        }
        println!("{altered} altered units, {blue} blueschist, {eclogite} eclogite");
        assert!(altered > 1_000 && blue > 0 && eclogite > 0);
        let means: Vec<f64> = by_far
            .iter()
            .filter(|(_, n)| *n >= 8)
            .map(|(s, n)| s / f64::from(*n))
            .collect();
        println!("zone rank at the datum, by 500 blocks from the line: {means:.2?}");
        assert!(means.len() >= 4, "{means:?}");
        assert!(
            means.windows(2).all(|p| p[1] <= p[0] + 0.15),
            "zones not in order toward the axis: {means:.2?}"
        );
        // Schist and gneiss exposed beside the axis (the line itself is the
        // suture's strip, left out above); nothing at the belt's edge.
        assert!(
            means[0] >= 2.7 && *means.last().unwrap() <= 0.5,
            "{means:.2?}"
        );
    }

    /// A chunk is one rock only if it is one stratum: shale over a thin
    /// sandstone over shale is three, though its top and bottom agree.
    #[test]
    fn a_thin_bed_between_two_of_one_rock_is_not_uniform() {
        let mut units = Builder::new(100.0);
        units.put(unit(r::SHALE, Age::Rhexian, Env::Shelf), 10.0);
        units.put(unit(r::SANDSTONE, Age::Rhexian, Env::Shelf), 3.0);
        units.put(unit(r::SHALE, Age::Thalassian, Env::Shelf), 40.0);
        units.put(unit(r::GNEISS, Age::Eoan, Env::Crystalline), f32::INFINITY);
        units.floor(-900.0);
        let strata = Strata::from_units(&units.finish(Province::Platform));
        // Shale at 95 and at 70; sandstone from 88 to 90.
        assert_eq!(strata.rock(95), r::SHALE);
        assert_eq!(strata.rock(89), r::SANDSTONE);
        assert_eq!(strata.uniform(70, 95), None);
        assert_eq!(strata.uniform(60, 85), Some(r::SHALE));
    }

    /// A column fits its units with room to spare; the strata the chunk
    /// generator caches are sized to their column, and reported.
    #[test]
    fn columns_fit_their_stores() {
        let (mut most, mut most_strata, mut beds) = (0usize, 0usize, 0usize);
        let mut columns = 0usize;
        for g in worlds() {
            for (x, z) in grid(&g, 60) {
                let units = g.units(x, z);
                most = most.max(units.len);
                let n = Strata::from_units(&units).len();
                most_strata = most_strata.max(n);
                beds += n;
                columns += 1;
            }
        }
        println!(
            "most units {most}, most strata {most_strata}, mean strata {:.1}",
            beds as f64 / columns as f64
        );
        assert!(most < MAX_UNITS - 2, "{most} units of {MAX_UNITS}");
    }

    /// one above it or older.
    #[test]
    fn ages_never_increase_downward() {
        for g in worlds() {
            for (x, z) in grid(&g, 40) {
                let units = g.units(x, z);
                let mut above = Age::Nivean;
                for (_, u) in units.iter().filter(|(_, u)| layered(u)) {
                    assert!(
                        u.age <= above,
                        "{:x} ({x}, {z}) {}: {:?} under {above:?}\n{units:?}",
                        g.seed(),
                        units.province.name(),
                        u.age
                    );
                    above = u.age;
                }
            }
        }
    }

    /// Every column ends in plastic rock, deep below its ground, and
    /// nothing else is plastic.
    #[test]
    fn every_column_ends_at_the_floor() {
        for g in worlds() {
            for (x, z) in grid(&g, 30) {
                let units = g.units(x, z);
                let n = units.len;
                assert_eq!(units.unit[n - 1].rock, r::PLASTIC_ROCK);
                assert_eq!(units.bottom[n - 1], i64::MIN);
                assert!(
                    units.unit[..n - 1]
                        .iter()
                        .all(|u| u.rock != r::PLASTIC_ROCK)
                );
                let floor = units.bottom[n - 2];
                let ground = g.elevation().surface(x, z).height;
                assert!(
                    floor <= ground - 450,
                    "({x}, {z}) {}: floor {floor} under ground {ground}",
                    units.province.name()
                );
            }
        }
    }

    /// Flint in chalk and pegmatite in a granite's shell are the same on
    /// every lap of every world size (ADR-0012): found by M20's next-lap
    /// check, where a greisen's chunk differed in its pegmatite.
    #[test]
    fn speckles_repeat_with_the_world() {
        for size in [32_768i64, 65_536, 8_192 * 23] {
            for i in 0..2_000i64 {
                let (x, y, z) = (i * 37 - 9_000, i % 40 - 20, i * 91 - 4_000);
                assert_eq!(
                    vein(x, y, z),
                    vein(x + size, y, z),
                    "({x}, {y}, {z}) +{size}"
                );
                assert_eq!(
                    vein(x, y, z),
                    vein(x, y, z - size),
                    "({x}, {y}, {z}) -{size}"
                );
                assert_eq!(
                    flint(x, y, z),
                    flint(x + size, y, z),
                    "({x}, {y}, {z}) +{size}"
                );
                assert_eq!(
                    flint(x, y, z),
                    flint(x, y, z - size),
                    "({x}, {y}, {z}) -{size}"
                );
            }
        }
    }

    /// Rocks belong to settings (§2, criterion 6).
    #[test]
    fn rocks_are_in_their_settings() {
        for g in worlds() {
            for (x, z) in grid(&g, 40) {
                let units = g.units(x, z);
                let p = units.province;
                for (_, u) in units.iter() {
                    match u.rock {
                        r::BANDED_IRON | r::STROMATOLITE => assert!(u.age <= Age::Ferrian),
                        r::FOSSIL_LIMESTONE
                        | r::FOSSIL_CHALK
                        | r::FOSSIL_SHALE
                        | r::FOSSIL_COAL => {
                            assert!(u.age >= Age::Thalassian, "{u:?}")
                        }
                        r::COAL => assert_eq!(u.env, Env::Swamp),
                        r::ROCK_SALT | r::GYPSUM => assert_eq!(u.env, Env::Evaporite),
                        r::SERPENTINITE => assert_eq!(p, Province::Suture, "({x}, {z})"),
                        r::ANDESITE => {
                            // Only above a subducting plate: on the
                            // overriding side of an arc's boundary.
                            let mut over_arc = false;
                            g.tectonics().column(x, z, |c| {
                                c.boundaries(|b, over, _| {
                                    over_arc |= over > 0.0
                                        && matches!(
                                            b,
                                            Boundary::Convergent {
                                                kind: Convergence::ContinentalArc
                                                    | Convergence::IslandArc,
                                                ..
                                            }
                                        );
                                })
                            });
                            assert!(
                                over_arc,
                                "andesite at ({x}, {z}), {}, off any arc",
                                p.name()
                            );
                        }
                        _ => {}
                    }
                    if u.age == Age::Eoan {
                        assert!(
                            !matches!(
                                u.rock,
                                r::FOSSIL_LIMESTONE
                                    | r::FOSSIL_CHALK
                                    | r::FOSSIL_SHALE
                                    | r::FOSSIL_COAL
                            ),
                            "no life in the Dawn Age"
                        );
                    }
                }
                // Peridotite comes up on land only as ophiolite.
                let on_land = g.tectonics().terranes()[g.tectonics().site(x, z).terrane as usize]
                    .crust
                    == Crust::Continental;
                if on_land && units.iter().any(|(_, u)| u.rock == r::PERIDOTITE) {
                    assert_eq!(p, Province::Suture, "({x}, {z})");
                }
            }
        }
    }

    /// Lateral continuity (§2): across a platform, shield or basin each
    /// bed is a sheet — the same bed a few blocks over is nearly as
    /// thick — and the datum it is measured from is smooth.
    #[test]
    fn beds_are_continuous() {
        let mut compared = 0;
        for g in worlds() {
            for (x, z) in grid(&g, 40) {
                let a = g.units(x, z);
                if !matches!(
                    a.province,
                    Province::Platform | Province::Shield | Province::IntracratonicBasin
                ) {
                    continue;
                }
                let b = g.units(x + 16, z);
                // Interiors only: where an arc, a core or a suture strips
                // the cover from beneath it, beds end — as they should.
                let interior = |x: i64| {
                    let w = g.geology().weights(g.elevation(), x, z);
                    w.arc.max(w.core).max(w.suture) < ARC_ONSET
                };
                if b.province != a.province || !interior(x) || !interior(x + 16) {
                    continue;
                }
                // A range front's beds can rise steeply (the hogbacks of
                // the Front Range), but smoothly: the datum's slope over
                // one 16-block step is the next one's, give or take.
                let c = g.units(x + 32, z);
                let (d1, d2) = (b.datum - a.datum, c.datum - b.datum);
                assert!(
                    (d1 - d2).abs() <= 3,
                    "({x}, {z}): datum {} {} {} — a step",
                    a.datum,
                    b.datum,
                    c.datum
                );
                // Bed by bed while the two stacks agree (cycles repeat a
                // bed's rock, age and setting, so match by place).
                let thickness = |u: &Units, k: usize| u.bottom[k - 1] - u.bottom[k];
                for k in 0..a.len.min(b.len) {
                    let (u, v) = (a.unit[k], b.unit[k]);
                    if u != v {
                        break;
                    }
                    if k == 0 {
                        continue; // the top bed runs up to the ground
                    }
                    // Beds as laid down: an isograd cuts across them
                    // (ADR-0029 §2), so a metamorphosed piece is not a sheet.
                    let sheet = !matches!(
                        u.env,
                        Env::Crystalline | Env::Volcanic | Env::Deep | Env::Intrusive
                    ) && u.zone == Zone::Unaltered
                        && !split(&a, k)
                        && !split(&b, k);
                    if !sheet || a.bottom[k] == i64::MIN || b.bottom[k] == i64::MIN {
                        continue;
                    }
                    compared += 1;
                    let (ta, tb) = (thickness(&a, k), thickness(&b, k));
                    assert!(
                        (ta - tb).abs() <= 4,
                        "({x}, {z}) {:?}: {ta} thick, then {tb} 16 blocks on",
                        u.rock
                    );
                }
            }
        }
        assert!(compared > 500, "compared {compared}");
    }

    /// Structure matches stress (§2): fold belts fold, platforms lie flat,
    /// rifts are broken into blocks.
    #[test]
    fn folds_in_fold_belts_flat_beds_elsewhere() {
        let bend = |g: &Generator, x: i64, z: i64| {
            let d = FOLD_WAVELENGTH as i64 / 4;
            let mid = g.units(x, z).datum;
            let avg = (g.units(x - d, z).datum
                + g.units(x + d, z).datum
                + g.units(x, z - d).datum
                + g.units(x, z + d).datum)
                / 4;
            (mid - avg).abs() as f64
        };
        let (mut fold, mut nf, mut flat, mut nflat) = (0.0, 0, 0.0, 0);
        let mut faulted = 0;
        for g in worlds() {
            for (x, z) in grid(&g, 60) {
                match g.province(x, z) {
                    Province::FoldThrustBelt => {
                        fold += bend(&g, x, z);
                        nf += 1;
                    }
                    Province::Platform | Province::Shield => {
                        flat += bend(&g, x, z);
                        nflat += 1;
                    }
                    Province::Rift => {
                        let mut last = g.units(x - 600, z).datum;
                        for k in 1..150 {
                            let d = g.units(x - 600 + k * 8, z).datum;
                            if (d - last).abs() > 20 {
                                faulted += 1;
                            }
                            last = d;
                        }
                    }
                    _ => {}
                }
            }
        }
        let (fold, flat) = (fold / nf.max(1) as f64, flat / nflat.max(1) as f64);
        assert!(nf > 20 && nflat > 100, "{nf} fold, {nflat} flat columns");
        assert!(
            fold > 3.0 * flat && fold > 15.0,
            "fold {fold:.1}, flat {flat:.1}"
        );
        assert!(faulted > 0, "no fault scarps in any rift");
    }

    /// A shield is bare old rock; a platform's basement is under cover,
    /// across an unconformity (the Great Unconformity, §2): sediment on
    /// crystalline rock, with ages missing between.
    #[test]
    fn platforms_lie_on_their_basement_across_a_gap() {
        let mut platforms = 0;
        for g in worlds() {
            for (x, z) in grid(&g, 40) {
                let units = g.units(x, z);
                let mut layers: Vec<Unit> = units.iter().map(|(_, u)| u).filter(layered).collect();
                // One rock split by isograds is one unit (ADR-0029 §2).
                layers.dedup_by(|b, a| {
                    a.protolith == b.protolith && a.age == b.age && a.env == b.env
                });
                // The basement is the last unit above the floor, whatever
                // it is (a greenstone belt's banded iron was laid in a sea).
                let basement = layers.len().checked_sub(1);
                match units.province {
                    Province::Platform | Province::IntracratonicBasin => {
                        platforms += 1;
                        let k = basement.expect("a platform has basement");
                        assert!(k > 0, "({x}, {z}): a platform has cover");
                        let (over, under) = (layers[k - 1], layers[k]);
                        // Laid down, on rock that crystallised: a nonconformity.
                        assert_ne!(over.env, Env::Crystalline, "({x}, {z})");
                        // Or the basement was cut away entirely, and the cover
                        // lies on the pluton that replaced it.
                        let on_pluton = units.unit[units.len - 2].env == Env::Intrusive;
                        assert!(
                            under.env == Env::Crystalline
                                || under.rock == r::BANDED_IRON
                                || on_pluton,
                            "({x}, {z})"
                        );
                        assert!(under.age <= over.age, "({x}, {z})");
                    }
                    Province::Shield => {
                        // The basement is the deepest laid unit above the
                        // floor, with the pieces isograds split from it and
                        // the plutons and dikes that cut it (ADR-0029 §3).
                        let laid = |u: &Unit| !matches!(u.env, Env::Deep | Env::Intrusive);
                        // A pluton may have replaced all of it: bare granite.
                        let Some(base) = (0..units.len).rev().map(|k| units.unit[k]).find(laid)
                        else {
                            continue;
                        };
                        let mut cover = units.len - 1;
                        while cover > 0 && {
                            let u = units.unit[cover - 1];
                            !laid(&u) || (u.protolith == base.protolith && u.age == base.age)
                        } {
                            cover -= 1;
                        }
                        let thick = if cover == 0 {
                            0
                        } else {
                            units.datum - units.bottom[cover - 1]
                        };
                        assert!(
                            thick < 60,
                            "({x}, {z}): a shield under {thick} blocks of cover"
                        );
                    }
                    _ => {}
                }
            }
        }
        assert!(platforms > 200);
    }

    /// The chunk generator's form of a column is the column.
    #[test]
    fn strata_are_the_units() {
        let g = Generator::new(SEEDS[0], WorldShape::DEFAULT);
        for (x, z) in grid(&g, 12) {
            let units = g.units(x, z);
            let strata = Strata::from_units(&units);
            let (lo, hi) = (units.datum - 1_600, units.datum + 40);
            for wy in lo..hi {
                assert_eq!(strata.rock(wy), units.at(wy).rock, "({x}, {wy}, {z})");
            }
            for (a, b) in [(lo, hi), (units.datum - 40, units.datum - 9), (-900, -869)] {
                let mut next = b;
                strata.runs(a, b, |low, high, rock| {
                    assert_eq!(high, next);
                    assert!(low <= high);
                    for wy in low..=high {
                        assert_eq!(strata.rock(wy), rock);
                    }
                    next = low - 1;
                });
                assert_eq!(next, a - 1, "runs cover {a}..={b}");
                let one = (a..=b).all(|wy| strata.rock(wy) == strata.rock(b));
                assert_eq!(
                    strata.uniform(a, b).is_some(),
                    one && !speckled(strata.rock(b))
                );
            }
        }
    }

    /// Same seed, same rock, on any lap of the world.
    /// The same bed on both walls of a valley (criterion 5, §2): the datum
    /// is the base terrain's envelope, which knows nothing of the valleys
    /// cut later, so a bed exposed on one wall is the same bed on the other
    /// at the same depth below the datum — where the dip puts it, not where
    /// the valley does. Pairs of columns 64 apart with ground at least 16
    /// above the lowest ground between them; the bed 8 above that floor on
    /// one wall, looked for on the other near its structural depth: within
    /// 4 blocks, and an eighth of its depth more, since every bed above it
    /// thickens or thins a little across the gap. Crystalline basement is
    /// not bedded and is left out. A bed is its protolith and age, not its
    /// rock, which grade may change across the gap (M17). Valleys with a
    /// contact between their walls are left out too — a change of facies
    /// (other beds at the datum) or a pluton's edge: since M18 rivers cut
    /// fastest in soft rock and the stripping lowers it, they find such
    /// contacts (strike valleys), whose walls differ by nature.
    #[test]
    fn the_same_bed_on_both_walls_of_a_valley() {
        let g = Generator::new(0x0007_E22A_C0DE, WorldShape::DEFAULT);
        let geology = g.geology();
        let (mut valleys, mut same) = (0u32, 0u32);
        let mut offsets = [0u32; 4];
        let mut differ = Vec::new();
        for (x, z) in grid(&g, 320) {
            for (dx, dz) in [(64i64, 0i64), (0, 64)] {
                let wall = |t: i64| g.surface(x + dx * t / 64, z + dz * t / 64).height;
                let floor = (8..=56).step_by(4).map(wall).min().expect("samples");
                let (a, b) = (wall(0), wall(64));
                if floor < vox_core::SEA_LEVEL_BLOCKS || a < floor + 16 || b < floor + 16 {
                    continue;
                }
                let y = floor + 8;
                let ua = geology.units(g.elevation(), x, z);
                let bed = ua.at(y);
                if matches!(bed.env, Env::Crystalline | Env::Deep | Env::OceanCrust) {
                    continue;
                }
                let ub = geology.units(g.elevation(), x + dx, z + dz);
                let yb = y + ub.datum - ua.datum;
                // A contact between the walls: a change of facies (other
                // beds at the datum) or a pluton's edge.
                let (ta, tb) = (ua.at(ua.datum), ub.at(ub.datum));
                if (ta.protolith, ta.age) != (tb.protolith, tb.age)
                    || bed.env == Env::Intrusive
                    || ub.at(yb).env == Env::Intrusive
                {
                    continue;
                }
                let reach = 4 + (ua.datum - y).max(0) / 8;
                let off = (0..=reach).find(|&d| {
                    [yb + d, yb - d].iter().any(|&h| {
                        let u = ub.at(h);
                        (u.protolith, u.age) == (bed.protolith, bed.age)
                    })
                });
                valleys += 1;
                offsets[off.map_or(3, |d| (d as usize).min(4) / 2)] += 1;
                if off.is_some() {
                    same += 1;
                } else if differ.len() < 6 {
                    differ.push((x, z, dx, dz, y, ua.province));
                }
            }
        }
        eprintln!(
            "{same} of {valleys} valleys show one bed on both walls; offset 0-1, 2-3, 4+, none: {offsets:?}"
        );
        assert!(valleys >= 100, "only {valleys} valleys");
        assert!(
            // 97 until M18; since, valleys also follow fold-thrust belts'
            // thrusts and steep folds, whose beds the reach cannot match
            // (277 of 302 at version 33; the units are M17's).
            same * 100 >= valleys * 90,
            "{same} of {valleys} valleys show one bed on both walls; e.g. {differ:?}"
        );
    }

    #[test]
    fn the_same_rock_every_time_and_every_lap() {
        let shape = WorldShape::DEFAULT;
        let (a, b) = (
            Generator::new(SEEDS[2], shape),
            Generator::new(SEEDS[2], shape),
        );
        for (x, z) in grid(&a, 16) {
            let u = a.units(x, z);
            assert_eq!(u, b.units(x, z));
            assert_eq!(u, a.units(x + shape.size_x(), z - 2 * shape.size_z()));
        }
    }

    #[test]
    fn a_columns_terrane_is_its_site() {
        let g = Generator::new(SEEDS[1], WorldShape::DEFAULT);
        let t = g.tectonics();
        for (x, z) in grid(&g, 60) {
            assert_eq!(
                t.column(x, z, |c| c.terrane()),
                t.site(x, z).terrane,
                "({x}, {z})"
            );
        }
    }

    /// Every province in the default world; the smallest has a stated
    /// minimum (criterion 7): a craton's ground, a passive margin, ocean
    /// floor and an active margin.
    #[test]
    fn provinces_in_every_world() {
        let found = |g: &Generator| {
            let mut seen = std::collections::BTreeSet::new();
            for (x, z) in grid(g, 300) {
                seen.insert(g.province(x, z));
            }
            seen
        };
        let g = Generator::new(SEEDS[0], WorldShape::DEFAULT);
        let seen = found(&g);
        let missing: Vec<_> = Province::ALL.iter().filter(|p| !seen.contains(p)).collect();
        assert!(missing.is_empty(), "missing {missing:?}");
        let small = WorldShape::new(32_768, 32_768).unwrap();
        for seed in SEEDS {
            let seen = found(&Generator::new(seed, small));
            assert!(seen.contains(&Province::Shield) || seen.contains(&Province::Platform));
            assert!(
                seen.contains(&Province::PassiveMargin),
                "{seed:x}: {seen:?}"
            );
            assert!(seen.contains(&Province::OceanFloor), "{seed:x}: {seen:?}");
            assert!(
                [
                    Province::ContinentalArc,
                    Province::IslandArc,
                    Province::FoldThrustBelt,
                    Province::OrogenCore
                ]
                .iter()
                .any(|p| seen.contains(p)),
                "{seed:x}: no active margin: {seen:?}"
            );
        }
    }

    #[test]
    fn folds_are_a_bit_exact_wave() {
        assert_eq!(wave(0.0), 1.0);
        assert_eq!(wave(0.5), -1.0);
        assert_eq!(wave(1.25), wave(0.25));
        assert!((wave(0.25)).abs() < 1e-6);
    }
}
