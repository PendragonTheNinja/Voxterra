//! vox-worldgen: terrain generation.
//!
//! MILESTONE 01 STATUS: this is **placeholder** generation — a seeded
//! value-noise heightmap, just enough to give the chunk streamer
//! (Milestone 02) something to stream and the renderer something to draw.
//! It is NOT the real geology pipeline (tectonics → stratigraphy →
//! associative ore); that is a dedicated milestone after lighting/textures
//! (see CLAUDE.md and ADR-0001).
//!
//! Two invariants this module exists to establish early, because the
//! streamer and (eventually) the saved-world format depend on them:
//!
//! - **Per-chunk independence.** [`Generator::generate_chunk`] produces any
//!   `ChunkPos` at any Y without generating its neighbors or anything
//!   "below" it. Cubic chunks require this; column-based shortcuts are
//!   forbidden (CLAUDE.md).
//! - **Determinism.** Same `(seed, ChunkPos)` → byte-identical chunk,
//!   forever. This is what makes a world reproducible from a seed and lets
//!   the streamer regenerate instead of always loading from disk.

pub mod biome;
pub mod caves;
pub mod climate;
pub mod drainage;
pub mod elevation;
pub mod geology;
pub mod groundwater;
pub mod landform;
#[cfg(test)]
mod map;
pub mod materials;
pub mod ore;
pub mod placer;
#[cfg(test)]
mod reach;
pub mod tectonics;

use std::cell::OnceCell;
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use biome::Column;
use climate::ClimateMap;
use drainage::{Body, DrainageMap, Near, Water};
use elevation::Elevation;
use landform::{Dunes, MesaPart, Mesas, ProcessMap, Processes};
use vox_core::{BlockId, CHUNK_SIZE, Chunk, ChunkPos, LocalPos, SEA_LEVEL_BLOCKS, WorldShape};

/// Block ids used by the placeholder generator. These now come from the
/// canonical block registry in vox-core (Milestone 03); re-exported here so
/// existing call sites (`blocks::STONE`, etc.) keep working unchanged.
pub mod blocks {
    pub use vox_core::registry::{AIR, DIRT, GRASS, STONE, WATER};
}

/// How densely [`Generator::lod_heightfield`] samples each coarse cell.
///
/// The choice is the caller's, because it depends on where the node sits
/// relative to full-resolution terrain, which the generator cannot know.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LodSampling {
    /// Every column: the cell never rises above the real surface. For levels
    /// that can overlap full-resolution terrain.
    Exact,
    /// A 4x4 grid per cell: cheap at any stride, may sit slightly above a
    /// narrow dip. For levels that never meet full-resolution terrain.
    Sparse,
}

/// Samples per axis of a sparse LOD cell. Chosen so a node costs ~16 000
/// `surface_height` calls at any stride — the M10 audit measured ~3 ms.
const LOD_SPARSE_PROBES: i64 = 4;

/// Terrain generator for one world seed.
///
/// `Clone`, cheaply: the stage-1 climate map is shared behind an `Arc` and
/// built on first use (ADR-0017), so a generator used only for heights never
/// pays for it.
#[derive(Clone, Debug)]
pub struct Generator {
    seed: u64,
    shape: WorldShape,
    elevation: Elevation,
    climate: Arc<OnceLock<ClimateMap>>,
    process_map: Arc<OnceLock<ProcessMap>>,
    /// Provinces and strata (milestone 16, ADR-0028), built on first use.
    geology: Arc<OnceLock<geology::Geology>>,
    drainage: Arc<OnceLock<DrainageMap>>,
    /// The water table's network-scale fields (milestone 19, ADR-0031 §2),
    /// built from the network on first use.
    water_table: Arc<OnceLock<groundwater::WaterTable>>,
    /// The placers' grains down the network (milestone 20 task 5,
    /// ADR-0032 §3), carried once on first use.
    placers: Arc<OnceLock<placer::Placers>>,
    dunes: Dunes,
    mesas: Mesas,
    deposits: landform::Deposits,
    inselbergs: landform::Inselbergs,
    karst: landform::Karst,
    /// The solution caves' lattice (milestone 19, ADR-0031 §3).
    caves: caves::Caves,
    /// The ore deposits' lattices (milestone 20, ADR-0032 §2).
    ores: ore::Ores,
    /// Contact springs' candidate sites (milestone 19 task 3).
    seeps: groundwater::Seeps,
    /// Each contact-spring site's pool level, once found: a speed-up only.
    seep_levels: Arc<Mutex<SeepLevels>>,
    /// The noise that roughens karst towers' outlines (~40 blocks).
    karst_outline: elevation::LandformNoise,
    /// The noise that roughens inselbergs' outlines (~150 blocks).
    outline: elevation::LandformNoise,
    /// Rain's grooves down an inselberg's flanks (M15 task 6).
    grooves: elevation::LandformNoise,
    dissection: landform::Dissection,
    /// Recently generated chunk columns' ground, shared by every clone
    /// ([`GroundCache`]): a speed-up only, never a source of truth.
    grounds: Arc<GroundCache>,
}

/// The coarsest LOD stride whose tops show ore at the ground (ADR-0032
/// §6): a gossan or a stain is tens of blocks across, a few cells at this
/// stride and nothing beyond it.
const ORE_TOP_STRIDE: i64 = 4;

/// How many chunk columns [`GroundCache`] remembers: 64 KB each, so ~16 MB.
/// Sized for the streamer's frontier — the columns whose layers are still
/// arriving, a ring one or two chunks thick at the load radius — at the
/// largest radius the settings allow.
const GROUND_CACHE_COLUMNS: usize = 256;

/// Contact-spring sites' pool levels, by site.
type SeepLevels = HashMap<(i64, i64), Option<i64>>;

/// How far below a column's ground a cave can reach (milestone 19): the
/// water table lies no deeper than this under any ground the world has.
const CAVE_DEPTH: i64 = 400;

/// The least climb across a contact spring's rim: a valley side.
const SEEP_SLOPE: i64 = 3;
/// How far above a contact spring's pool the aquifer's base may be.
const SEEP_CONTACT: i64 = 6;
/// How wet (rain over Köppen's aridity threshold) a contact spring's
/// ground must be: enough rain to keep a perched table full.
const SEEP_WET: f32 = 1.0;

/// The ice age's weight ([`landform::glaciation`]) from which a column's
/// subsoil is till: where the ice lay (M16 task 5).
const TILL_FROM: f32 = 0.5;
/// The weight from which the ice's margin is loess country: the grassland
/// the outwash's silt blew over.
const LOESS_FROM: f32 = 0.15;
/// The aridity (precipitation over Köppen's threshold) of grassland at a
/// desert's edge, where the desert's silt settles as loess.
const LOESS_ARIDITY: (f32, f32) = (0.6, 1.3);

/// One chunk column's ground: [`Generator::ground`] at each of its 32x32
/// block columns, indexed `x + z * 32`, with the bounds every chunk of the
/// stack is first tested against.
#[derive(Debug)]
struct ColumnGround {
    cells: Box<[(elevation::Surface, Water)]>,
    /// The deepest any column's profile reaches
    /// ([`materials::profile_depth`]): every block below it is rock.
    min_profile: i64,
    /// The highest ground or standing water in the column.
    max_surface: i64,
    /// Each block column's rock (ADR-0028 §4), same indexing, worked out
    /// the first time a chunk of the stack meets rock: a pure function of
    /// the world, like the ground, so which chunk asks first changes
    /// nothing.
    strata: OnceLock<Box<[geology::Strata]>>,
    /// The strata the ground already built (the stripping layer's, M18),
    /// taken by the first [`Generator::column_strata`].
    seeded: Mutex<Vec<Option<geology::Strata>>>,
    /// The cave shapes over the column's footprint (milestone 19), worked
    /// out the first time a chunk of the stack asks.
    caves: OnceLock<Box<[caves::Shape]>>,
    /// The ore deposits over the column's footprint (milestone 20), worked
    /// out the first time a chunk of the stack meets one's depth.
    ores: OnceLock<Box<[ore::Deposit]>>,
}

/// The ground of the chunk columns generated most recently.
///
/// A chunk's contents follow from the ground of its 1 024 block columns,
/// and that ground is the same for every chunk of a vertical stack — but
/// the streamer asks for a stack's chunks one at a time (seven or so per
/// column: the surface and its margins), and each used to work the ground
/// out again before it could tell it was all air or all stone. That was
/// most of generation: 0.48 ms of a uniform chunk's 0.48, and of a mixed
/// chunk's 1.0 (2026-11 audit, dev build). Remembering the column makes
/// every chunk after the first in its stack nearly free.
///
/// **Only a cache.** Any chunk still generates alone, from the seed, in any
/// order (CLAUDE.md): a miss computes the column, and a hit returns what
/// that same computation returned before. `ground` is a pure function of
/// the world, so the two cannot differ —
/// `the_ground_cache_never_changes_a_chunk` holds them to it.
///
/// Bounded first-in-first-out: generation arrives nearest-first, so a
/// column's chunks come close together and recency is all that matters.
/// The lock is held for a lookup or an insert, never while computing; two
/// workers that miss the same column at once both compute it, and agree.
#[derive(Default)]
struct GroundCache {
    inner: Mutex<GroundCacheInner>,
}

#[derive(Default)]
struct GroundCacheInner {
    columns: HashMap<(i64, i64), Arc<ColumnGround>>,
    /// Keys in insertion order, oldest first.
    order: VecDeque<(i64, i64)>,
}

impl std::fmt::Debug for GroundCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // A poisoned lock only means a worker panicked mid-insert; the map
        // is still a map of whole entries.
        let len = self.inner.lock().map_or(0, |inner| inner.columns.len());
        write!(f, "GroundCache({len} columns)")
    }
}

impl GroundCache {
    fn get(&self, key: (i64, i64)) -> Option<Arc<ColumnGround>> {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.columns.get(&key).cloned()
    }

    fn insert(&self, key: (i64, i64), column: Arc<ColumnGround>) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.columns.insert(key, column).is_none() {
            inner.order.push_back(key);
            while inner.order.len() > GROUND_CACHE_COLUMNS {
                if let Some(old) = inner.order.pop_front() {
                    inner.columns.remove(&old);
                }
            }
        }
    }
}

/// The LOD's mark for a dry cell (`vox_mesh::LOD_DRY`; vox-worldgen does not
/// depend on vox-mesh).
const fn vox_mesh_dry() -> i32 {
    i32::MIN
}

/// The top of a column's standing water, or `i64::MIN` where it has none.
/// How steep the ground is across a column, blocks per block of stride,
/// for it to be a cliff of bare rock (M15 task 6): ~56°, steeper than a
/// soil holds on. Measured over [`CLIFF_SPAN`] blocks either side, so a
/// single terrace step on flat ground is no cliff — judged against one
/// neighbour, a 3-block step put rock on one column in two along every
/// terrace edge and shore step, rows of stone posts (the owner's first
/// look at version 22).
const CLIFF_SLOPE: i64 = 3;
const CLIFF_SLOPE_PER: i64 = 2;
const CLIFF_SPAN: i64 = 2;

/// Which of a 32×32 grid's cells (`height(k)` at `k = z·32 + x`, `stride`
/// blocks apart) stand a cliff over a neighbour in the grid: one-sided at
/// its edges. The chunk generator and the LOD read the same rule on their
/// own grids, which are one and the same at stride 1 (LOD nodes are
/// aligned to them), so near and far agree; a column's neighbours across a
/// chunk's edge are not asked, which would cost every chunk column a ring
/// of surfaces more.
fn cliff_mask(stride: i64, height: impl Fn(usize) -> i64) -> Vec<bool> {
    (0..CHUNK_SIZE * CHUNK_SIZE)
        .map(|k| is_cliff(k, stride, &height))
        .collect()
}

/// How far a cell's face reaches below its top: to its lowest neighbour in
/// the grid, blocks (0 where none is lower).
fn face_depth(k: usize, height: &impl Fn(usize) -> i64) -> i64 {
    let n = CHUNK_SIZE as i64;
    let (x, z) = (k as i64 % n, k as i64 / n);
    let here = height(k);
    [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)]
        .iter()
        .filter(|&&(dx, dz)| (0..n).contains(&(x + dx)) && (0..n).contains(&(z + dz)))
        .map(|&(dx, dz)| here - height(((z + dz) * n + x + dx) as usize))
        .max()
        .unwrap_or(0)
        .max(0)
}

/// [`cliff_mask`] for one cell.
fn is_cliff(k: usize, stride: i64, height: &impl Fn(usize) -> i64) -> bool {
    let n = CHUNK_SIZE as i64;
    let (x, z) = (k as i64 % n, k as i64 / n);
    let at = |x: i64, z: i64| height((z * n + x) as usize);
    // Across each axis: the fall over up to CLIFF_SPAN either side, within
    // the grid. Steep if it falls 1.5 blocks a block (in integers: 2·fall
    // ≥ 3·run).
    let steep = |(a, b): (i64, i64), fall: &dyn Fn(i64, i64) -> i64| {
        let run = (b - a) * stride;
        run > 0 && CLIFF_SLOPE_PER * fall(a, b).abs() >= CLIFF_SLOPE * run
    };
    let span = |v: i64| ((v - CLIFF_SPAN).max(0), (v + CLIFF_SPAN).min(n - 1));
    steep(span(x), &|a, b| at(b, z) - at(a, z)) || steep(span(z), &|a, b| at(x, b) - at(x, a))
}

fn wet_top(w: &Water) -> i64 {
    match w.body {
        Body::River(_) | Body::Lake | Body::SaltLake | Body::Pool | Body::Spring => w.level,
        Body::Dry | Body::SaltFlat | Body::Wetland | Body::Floodplain | Body::Delta => i64::MIN,
    }
}

/// Tors on temperate uplands (M15, owner's decision 4): from these heights
/// (blocks) with this share of the rain weight.
const TOR_UPLAND: (f32, f32) = (150.0, 250.0);
const TOR_UPLAND_WEIGHT: f32 = 0.3;
/// Margins of the inselberg layer's cheap test: °C of warmth and blocks
/// of height a site's centre may differ by from a column it reaches.
const ROCK_WARMTH_MARGIN_C: f32 = 3.0;
const TOR_UPLAND_MARGIN: f32 = 40.0;

/// Blocks over which the mesa layer measures the base's slope (M15).
const SLOPE_STEP: i64 = 8;

/// Dunes clear of rivers (M15): none within the first of these distances
/// beyond a river's bank, full beyond the second, blocks. Rivers run in the
/// interdunes, never over a crest (criterion 5).
/// A hot spring's apron (M17 task 4): blocks it falls per block outward,
/// so each terrace's tread is 1 / this wide; how far before a step a
/// tread's lip begins; and the most it is laid on the ground.
const TERRACE_SLOPE: f32 = 0.25;
/// How deep below an erosion cell's ground its rock is read: deeper than
/// any valley the stage cuts (M18).
const EROSION_ROCK_DEPTH: i64 = 1_500;
/// The deepest the stripping layer (M18 task 2, ADR-0030 §3) wears soft
/// rock down to the next resistant bed, in blocks.
const STRIP_MAX: f32 = 40.0;
/// The relief over which the stripping depth rises from nothing to
/// [`STRIP_MAX`]: plains keep their ground (the dissected hills' range).
const STRIP_RELIEF: (f32, f32) = (0.08, 0.3);
/// The height above the sea over which the stripping depth rises from
/// nothing to full: coasts keep their ground, and none is lowered into
/// the sea.
const STRIP_RISE: f32 = 80.0;
/// How far above a bared bed the readout looks for the softer cover it
/// was stripped of: a bed with none in reach is not layered ground (a
/// pluton, a basement).
const STRIP_COVER: i64 = 2_000;
/// A bed that is not resistant caps the bed under it when it is at most
/// this share as erodible (sandstone 1 over shale 2), and at least
/// [`CAP_MIN`] blocks thick (M18 task 3).
const CAPROCK_RATIO: f32 = 0.5;
const CAP_MIN: i64 = 3;
/// How far below a bed's top [`caprock_at`] looks for the bed under it.
const CAP_LOOK: i64 = 400;
/// How far below and above its base the mesa layer looks for a column's
/// caprocks: a bench's tread below, the next above, a mesa's top up to the
/// noise's deepest wall and its reach (M18 task 3).
const CAP_SCAN: (i64, i64) = (130, 170);
/// Karst (M18 task 4, ADR-0030 §5). Dolines where a column's wetness
/// (rain over the aridity threshold) is at least the first of these, at
/// full density from the second.
const DOLINE_WET: (f32, f32) = (1.0, 2.0);
/// Towers and cones: the wet tropics, from these wetnesses, at least
/// this warm (°C, over the weathering's own threshold) ...
const TOWER_WET: (f32, f32) = (1.5, 2.5);
const TOWER_WARMTH_C: f32 = 2.0;
/// The cheap test's margin on the wetness (a site's centre may be wetter
/// than a column it reaches).
const TOWER_DRY_MARGIN: f32 = 0.7;
/// ... on carbonate at least this thick (blocks), and on a plain at
/// most this deep under the sea (islands, Ha Long).
const TOWER_CARBONATE: i64 = 150;
const TOWER_SEA_DEPTH: i64 = 30;
/// How far the carbonate run is read above and below a tower's foot.
const TOWER_SCAN: i64 = 400;
/// Where karst crowds into cones (fengcong) rather than standing apart
/// as towers (fenglin): the site's height over the sea, blocks.
const TOWER_CROWD: (f32, f32) = (30.0, 150.0);
/// Salt domes at the surface (M18 task 5): a hill this high where the
/// wetness is under the first of these, fading out by the second; a
/// hollow this deep from the second, full by the third.
pub(crate) const SALT_WET: (f32, f32, f32) = (0.6, 1.0, 1.5);
const SALT_HILL: f32 = 22.0;
const SALT_HOLLOW: f32 = 16.0;
/// Limestone pavement where the ice age's ice weight was at least this,
/// on ground at least this rough (the ice scoured uplands and left its
/// till on the lowlands), in patches: where the surface-patch noise is
/// above this (the Burren, Malham: bare among the grass, not every
/// glaciated limestone).
const PAVEMENT_ICE: f32 = 0.5;
const PAVEMENT_RELIEF: f32 = 0.12;
const PAVEMENT_PATCH: f32 = 0.2;
/// Beyond this many blocks from a river's bank (and away from lakes) no
/// water but the sea's stands beside a column: karst there needs no look
/// at its neighbours' water. Past a river's ponds (`POND_REACH`, 24).
const KARST_WATER_CLEAR: f32 = 40.0;
/// Half the span the readout measures a bed's dip over, in blocks.
const DIP_STEP: i64 = 8;
/// Bed dips (rise over run) dividing structural benches from cuestas
/// (about 3°) and cuestas from hogbacks (about 25°).
const BENCH_DIP: f32 = 0.05;
const HOGBACK_DIP: f32 = 0.47;
const TERRACE_LIP: f32 = 1.5;
const MAX_APRON: i64 = 12;

/// The height a spring's apron is filled to `d` from its vent: its level
/// over the pool and round it, then a block lower every 1 /
/// [`TERRACE_SLOPE`] blocks, measured from the pool's edge so its rim is
/// at its level.
fn spring_target(v: &geology::Vent, level: i64, d: f32) -> i64 {
    level - spring_step(v, d)
}

fn spring_step(v: &geology::Vent, d: f32) -> i64 {
    (TERRACE_SLOPE * (d - v.size).max(0.0)).floor() as i64
}

/// The most of a spring's deposit laid on the ground `d` from its vent:
/// [`MAX_APRON`], less toward the apron's end, so its front falls at most
/// two blocks a block rather than in a cliff.
fn apron_cap(v: &geology::Vent, d: f32) -> i64 {
    (((v.reach - d) * 2.0).floor() as i64 + 1).clamp(1, MAX_APRON)
}

/// Whether `d` from a spring's vent is a tread's lip: its outer edge, or
/// the apron's.
fn spring_lip(v: &geology::Vent, d: f32) -> bool {
    spring_step(v, d + TERRACE_LIP) != spring_step(v, d) || d + TERRACE_LIP >= v.reach
}

const DUNE_RIVER_CLEAR: (f32, f32) = (4.0, 40.0);

/// Lowland rivers (task 4): below this slope a river has a floodplain.
const LOWLAND_SLOPE: f32 = 0.003;
/// How far beyond its banks a lowland river's flats reach: this many of
/// its widths, at least [`LOWLAND_MIN_REACH`] blocks.
const LOWLAND_WIDTHS: f32 = 4.0;
const LOWLAND_MIN_REACH: f32 = 16.0;
/// How far below a floodplain's or wetland's level ground may lie and
/// still count as one, blocks; flats never raise ground (the owner's walk).
const LOWLAND_BELOW: i64 = 2;
/// Ground this far above a flat's level is left as it is; below, it is cut
/// down to the flat, easing out (blocks).
const LOWLAND_ABOVE: i64 = 4;

/// Hermite smoothstep of `e` over 0..1.
fn smooth(e: f32) -> f32 {
    let e = e.clamp(0.0, 1.0);
    e * e * (3.0 - 2.0 * e)
}
/// Precipitation over potential evaporation from which a lowland is a
/// wetland rather than a floodplain.
const WETLAND_HUMIDITY: f32 = 1.0;
/// Patch noise below which a wetland column holds a pool.
const POOL_BELOW: f32 = -0.3;
/// A delta's distributaries: the wavelength of the noise whose zero line
/// they follow, blocks, and how far from zero counts as channel (~4 blocks
/// wide).
const DISTRIBUTARY_WAVELENGTH: f32 = 128.0;
const DISTRIBUTARY_WIDTH: f32 = 0.06;
/// Oxbow lakes: on floodplains of rivers at least this wide (blocks); how
/// thick the crescent is, as noise; and the share of the zero line that is
/// lake (above this on a second noise).
const OXBOW_FROM_WIDTH: f32 = 6.0;
const OXBOW_THICKNESS: f32 = 0.05;
const OXBOW_ARCS: f32 = 0.35;

/// The least discharge that builds a delta at its mouth, m³/s, in a world
/// of the default size or larger ([`Generator::delta_from`]).
const DELTA_FROM_M3S: f32 = 0.5;

/// The drainage network's cache, in the world folder (ADR-0019 §6).
pub const DRAINAGE_CACHE_FILE: &str = "drainage.cache";

/// Where [`Generator::drainage_cached`] got the network.
#[derive(Debug)]
pub enum DrainageSource {
    /// Read from the world folder's cache.
    Cache,
    /// Built, and the cache written.
    Built,
    /// Built, but the cache could not be written.
    BuiltUnsaved(std::io::Error),
    /// This generator already had it.
    AlreadyBuilt,
}

/// Version of the terrain this generator produces for a given seed and world
/// size. Recorded in `world.meta`; a world made by a different version is
/// refused rather than opened with its edited chunks stranded in new terrain.
///
/// **Bump this whenever terrain output changes** — any change to the elevation
/// field's constants, stages or noise. `terrain_fingerprint_is_pinned` fails
/// when output changes, so a change cannot slip through unversioned: it forces
/// a decision to bump this and re-pin the fingerprint in the same commit.
///
/// History: 1 — the M10 torus (ADR-0012), the first version recorded.
/// 2 — sea water fills every block above the ground up to sea level (M10 A1,
/// ADR-0011). Surface heights are unchanged; chunk contents are not, which is
/// why the fingerprint now covers chunks as well as heights.
/// 3 — climate and biomes (M13): every column's surface materials come from
/// its biome (`materials`), polar seas freeze at the surface, and small
/// worlds short of mountain ranges widen their belts (elevation's
/// `calibrate_ranges`; worlds of the default size and larger keep their
/// heights exactly).
/// 4 — valleys (M14 task 2): the surface is cut by the erosion stage, river
/// valleys carved by stream power from the drainage network. Rivers, lakes,
/// wetlands, deltas and waterfalls (tasks 3–5) came in under it before any
/// world was saved with it.
/// 5 — rivers sit in their ground (M14, the owner's walk): reaches seated
/// under the full-resolution ground across their meander belt, waterfalls
/// where the ground falls away and at most 32 blocks high, fills sloping to
/// their sides, lakes held by banks, banks blended smoothly into the land,
/// floodplains laid only near their river's level.
/// 6 — more of the owner's walk: floodplains, wetlands and deltas cut ground
/// down to their level and blend into the land, never raise it; river
/// shaping ends where a lake or the sea covers the ground (no dikes out
/// across the water); a lake's banks stand only where no water as high
/// covers them; river banks stand level with the water, not a block above.
/// 7 — the owner's walk, continued (ADR-0020 §10): each reach's long profile
/// follows its ground (stored in stage 1, drainage cache format 4), seated
/// at its node and never under a lake; ponds where a river crosses a hollow
/// below its grade; fills cut before banks; lakes, fills and salt flats
/// reach wavy discs about their cells, not squares; lake banks only where
/// the lake reaches them; channels run on into lakes.
/// 8 — the owner's third flight: sea and coast biomes only within ~150
/// blocks of the sea, land below sea level farther inland a lake at sea
/// level; rivers end at any ground below sea level; a braided river's bars
/// only in its middle, never across it.
/// Two lines of work counted versions from 9 in parallel, and worlds were
/// made at both, so their merge is 18, past either:
/// - **The tectonic line** (milestone 16): 9 — the tectonic framework places
///   the terrain (ADR-0025): continents are continental crust, mountain
///   belts stand along collisions, arcs and old welds, trenches lie off
///   subduction zones; new are mid-ocean ridges and rift valleys. 10 — the
///   polish after the owner's first version 9 flight (milestone 16's spec,
///   task 2b): ponds without dry strips, seabeds fining outward, rough
///   coasts alternating rock and beach.
/// - **The landform line** (M15 tasks 1–4, branch
///   `claude/vigilant-babbage-kbhxwa`):
///   9 — dune seas (M15 task 2, ADR-0026): wind-blown sand ridges on dry,
///   low, flat ground where the wind process acts — transverse, linear, star
///   and barchan by the wind — laid on dry ground after the water, faded
///   toward rivers.
///   10 — benches, mesas and buttes (M15 task 2b, ADR-0026): on flash-flood
///   uplands the caprock stands in islands 30–120 above the stripped ground
///   with talus at its foot (about half with a walkable ramp), and the ground
///   steps in benches 18–60 high — before the drainage network, which is
///   built on this ground. Two lake-shore fixes the reshaped networks found:
///   a river's channel on ground level with a lake runs on into it, and a
///   column hard against a lake's region always gets its bank.
///   11 — canyons (M15 task 2): on flash-flood ground the erosion stage cuts
///   up to 4× harder and leaves walls up to 3:1, so rivers crossing a plateau
///   cut canyons.
///   12 — glacial troughs (M15 task 3): where ice lay in the ice age and a
///   valley had relief to channel it, the ground is the lower of its own and
///   a U about the network's line, deeper and wider with the glaciated
///   catchment; overdeepened floors fill as lakes, small valleys hang above
///   large ones; drainage cache format 5.
///   13 — two M14 artefacts in steep mountains (the owner's request): the
///   rivers' erosion interpolated by Catmull–Rom, not bilinear (its 256-block
///   grid showed as squares), and only a reach's highest step held as a
///   waterfall, the others cascading (every steep stretch had held its banks
///   level: a sawtooth of wedges along mountain rivers).
///   14 — cirques (M15 task 3): a glacier's head is a bowl ~240 across, its
///   floor overdeepened below the lip, its headwall steep.
///   15 — end moraines and drumlins (M15 task 3): ridges 5–20 high along
///   the ice age's ice margin and swarms of streamlined hills behind it, on
///   low ground, before the drainage network.
///   16 — inselbergs and tors (M15 task 4): bare-rock domes 40–150 high on
///   savanna and dry-forest plains, rock piles there and on temperate
///   uplands, whole and before the network.
///   17 — rain-dissected hills (M15 task 4): on humid hills, rounded ridges
///   10–40 high between small valleys 40–120 apart left at the ground's
///   level, closer with more rain; raised after the water, faded toward
///   rivers.
///   18 — the two lines merged (2026-11-14): M15's landforms on milestone
///   16's tectonic terrain; ponds past a reach's end no longer stand beside
///   a lower river's waterfall.
///   19 — M15's landforms re-checked on the tectonic terrain: end moraines
///   bent into lobes (the margin had followed latitude dead straight over
///   flat lowland), drumlins staggered and varied (a grid of identical
///   hills), cirques no deeper than the slope below them falls across the
///   bowl and a tarn's lip (craters walled all round on gentler slopes).
///   20 — rivers' inner valleys (M15 task 5): every river of 0.1+ m³/s
///   lowers the ground along its line, 8 blocks a decade of discharge (at
///   most 30), fading out over its sides, its floor falling all the way to
///   its mouth; rivers of 1+ m³/s sit ~30 deep (~20 before). Drainage
///   cache format 6. Every pond held only where no bank within three
///   blocks is cut below it.
///   21 — small streams that follow the ground (M15 task 5): each reach's
///   path bends across its line to the low ground (four points, a smooth
///   curve, its channel on ground ~3 blocks below the line's), streams on
///   slopes cut their own gullies, the grid-scale wander shrinks on steep
///   reaches; rivers meet still water at its level within two blocks of
///   its region, and still water is judged on the ground after the fill.
///   Drainage cache format 7.
///   22 — M15 task 6: canyons — on caprock every wash of 0.001+ m³/s cuts
///   most of the way to the floor it drains to, near sheer, deepest where
///   it leaves the plateau; inner valleys' lines wander smoothly; cliffs
///   (a 3-block step within the chunk) are bare rock, sandstone in hot
///   desert, near and far. Drainage cache format 8.
///   23 — the owner's first look at version 22: a cliff is a steady slope of
///   1.5 a block across ±2 columns, not a 3-block step (terrace edges and
///   shore steps had come out as rows of stone posts); dry-land cliffs
///   are banded rock all the way down their faces (mesa walls had been
///   banded for 12 blocks and plain stone below), dry by Köppen's aridity
///   rather than by biome (a mesa's cooler top is often grassland).
///   24 — mesas and buttes with shape: a sheer caprock cliff over a steep
///   slope over a talus apron, ragged outlines; the benches terrace only
///   the plateau under them, with continuous steps (no longer rounded to
///   beds, slower to vary) and risers half as wide as high, a slope under
///   a cliff band (a whole step had been one sheer drop, and terraces left
///   standing cylinders).
///   25 — inselbergs as massifs: a main dome with 2–4 lobes on its
///   shoulders and grooves down its flanks, the outline rougher (smooth
///   single domes had read as "big spheres of rock").
///   26 — M16 task 4: rock (ADR-0028). Every block that was stone is the
///   column's bed at that height — its province's units, in structural
///   coordinates under the datum, down to the floor of plastic rock;
///   flint nodules in chalk. Soil, water and banded cliffs unchanged.
///   27 — M16 task 5: the surface over real rock. Profiles end on the bed
///   (no stand-in sandstone under deserts, beaches and warm shallows; a
///   hamada is bare bedrock); dry cliffs and badlands band only clastic
///   beds, other beds show as themselves; inselbergs and tors are granite
///   through, to a profile's depth under their foot; till under the topsoil
///   where the ice age's ice lay, loess on the grassland beyond it and at
///   the deserts' edges. The LOD's cliffs show their beds.
///   28 — M17 task 1: metamorphism (ADR-0029 §2). A grade field rising
///   toward each orogen's axis and with depth turns every unit older than
///   its event into its protolith's rock at its zone: slate, phyllite,
///   schist, gneiss, migmatite; quartzite, marble, greenstone,
///   amphibolite; blueschist and eclogite in the high-pressure belt beside
///   a suture. An orogen's core is a protolith passed through the field,
///   not one rock; no molasse on a core.
///   29 — M17 task 2: intrusions (ADR-0029 §§3–4). Plutons by setting
///   (granodiorite, diorite and granite on arcs; granite in collision
///   cores, old orogens and shields; gabbro under rifts, plumes and
///   tracks), elongated along an arc, lobate, each cutting only what is
///   older; contact aureoles of hornfels, marble and quartzite; pegmatite
///   pods in granites' shells; dike swarms 1–6 blocks wide (dolerite;
///   andesite on arcs) and dolerite sills in rift and flood-basalt cover.
///   The noise granites of M16's basement are gone. A thin bed between two
///   of one rock is its own stratum in the chunk cache (it had been
///   merged away). A chunk wholly of rock varies a pegmatite shell's
///   blocks as `block_at` does (fixed within version 29, before any world
///   was made with it); the LOD shows the shell as granite.
///   30 — M17 task 3: volcanoes (ADR-0029 §5), a landform layer before the
///   drainage network. Stratovolcanoes along every arc's front (islands
///   where the arc is at sea), calderas with lakes where it rains, a
///   shield or a caldera over every plume and shields along its track,
///   cinder-cone fields in rifts and flood basalts, lava domes; gullied,
///   lobed flanks. Inside, flows and ash parallel to the slopes over a
///   conduit to the floor; a caldera's floor sinks below the ground round
///   it. The network neither cuts nor floods inside a crater's rim. Sandy
///   beaches on volcanic rock are black.
///   31 — M17 task 4: hot springs and fumaroles (ADR-0029 §6). Springs on
///   volcanoes' flanks, on caldera floors and along continental rifts: a
///   pool, and below it an apron of travertine (carbonate within 160
///   blocks below) or sinter, terraced on a slope with a pool on each
///   tread, every pool held on all four sides. Sulphur crusts round
///   fumaroles near summits and in calderas.
///   32 — M18 task 1: rock in the erosion stage (ADR-0030 §§1–2). Each
///   rock's erodibility (carbonates and evaporites by rain) multiplies the
///   stream-power incision at the height a cell has been cut to, the mean
///   over the land made 1; walls stand steeper in hard rock; canyons need
///   a caprock.
///   33 — M18 task 2: stripping to resistant beds (ADR-0030 §3). On
///   uplands soft rock is worn down to the top of the next resistant bed,
///   at most 40 blocks (faded on plains and toward the sea), before the
///   network: hard beds stand as cuestas, hogbacks and benches, dykes and
///   plutons proud of the rock round them.
///   34 — M18 task 3: M15's landforms on their rock (ADR-0030 §4). Mesa
///   tops are the tops of caprock beds (resistant, or at most half as
///   erodible as the bed under), bench treads and risers run between
///   them; inselbergs and tors stand only on plutonic or high-grade rock.
///   35 — M18 task 4: karst (ADR-0030 §5). Towers and cones of thick
///   carbonate in the wet tropics, before the network (islands off the
///   coast); dolines and uvalas on carbonate and gypsum where rain
///   dissolves it, and limestone pavement cut by grikes where the ice
///   age's ice scoured carbonate uplands, after it.
///   36 — M18 task 5: structure at the surface (ADR-0030 §6). A rift's
///   walls step down in two to four normal-fault scarps, and its beds
///   drop with the floor and break at each scarp; salt domes rise from
///   deep rock-salt beds through younger cover under gypsum caps, as
///   hills in dry climates and hollows in wet ones.
///   37 — M19 task 2: solution caves (ADR-0031 §3–4). Passages along the
///   present water table and three older ones in limestone, dolostone,
///   marble, gypsum and salt; chambers where they meet, climbs between
///   levels, shafts up to dolines; water below the table.
///   38 — M19 task 3: springs (ADR-0031 §5). Karst springs: passages from
///   the present level to the river, lake or sea that sets its base
///   level, open where a valley side cuts them; contact springs: pools on
///   valley sides where an aquifer rests on an aquitard, in wet climates.
///   39 — M19 task 4: lava tubes (ADR-0031 §5) under basalt shields'
///   flanks, from near the summit down the slope, with skylights.
///   40 — M19 task 5: rock shelters (ADR-0031 §5), hollows under a
///   caprock where a softer bed beneath it is cut back; sea caves
///   deferred until coasts have cliffs.
///   41 — M19 task 6: a doline's shaft goes down to the highest level
///   under its floor (version 40 built most of them upside down, from a
///   node above it, carving nothing); caves never carve a hot spring's
///   crust.
///   42 — M19 follow-up: a chamber under less than 6 blocks of roof has
///   fallen in, a collapse doline (a cenote where it floods) over a heap
///   of breakdown on its floor.
///   43 — M20 task 1: ore (ADR-0032): native copper in old basalt flow
///   tops with malachite where they meet the air, bog iron in wetlands,
///   potash at the tops of salt beds, clinker over burnt coal seams.
///   44 — M20 task 2: deposits round intrusions — porphyry copper with
///   its altered rings and gossan, skarn at limestone contacts, tin and
///   tungsten greisen in collision granites, epithermal gold veins.
///   45 — flint in chalk and pegmatite in a granite's shell hashed within
///   the world-size quantum, so they are the same on every lap (M20's
///   next-lap check found them differing since M16 and M17).
///   46 — M20 task 3: old crust's deposits — orogenic gold veins in
///   greenstone and slate belts, massive sulphide lenses on an old sea
///   floor, chromite in ophiolites and layered gabbros, kimberlite pipes
///   in shields, iron ore in banded iron near the ground.
///   47 — M20 task 4: sediments' and weathering's — copper at the base of
///   a grey shale on redbeds, lead and zinc in dolostone's old cavities
///   and its caves' walls, bauxite and nickel laterite on the
///   deep-weathered plains.
///   48 — M20 task 5: placers — every exposed lode's grains carried down
///   the network, gold, cassiterite, garnet and black sand in the river
///   beds, richer toward their source.
///   49 — a rift's fault scarps read their noise wrapped onto the world
///   (since version 36 an offset column past the seam read a clamped
///   cell, a jump at the seam; debug builds' lattice check caught it).
///   50 — no ore in a spring's apron (a gossan had overprinted
///   travertine), and no laterite on bare rock (an inselberg's dome had
///   turned bauxite): two M17/M15 tests that task 4 had broken. And the
///   reach guarantee's common sources (M20 task 6): chert nodules in
///   limestone and dolostone, chert cobbles in gravel and till, clay
///   under floodplains, marshes and swamps; every collision granite's
///   greisen, and more porphyries.
pub const GENERATOR_VERSION: u32 = 50;

impl Generator {
    /// A generator for one world: its seed and its size. The size is part of
    /// the terrain, not a detail — noise tiles with the world's period
    /// (ADR-0012), so the same seed makes different ground at different sizes.
    pub fn new(seed: u64, shape: WorldShape) -> Self {
        Self {
            seed,
            shape,
            elevation: Elevation::new(seed, shape),
            climate: Arc::new(OnceLock::new()),
            process_map: Arc::new(OnceLock::new()),
            geology: Arc::new(OnceLock::new()),
            drainage: Arc::new(OnceLock::new()),
            water_table: Arc::new(OnceLock::new()),
            placers: Arc::new(OnceLock::new()),
            dunes: Dunes::new(shape),
            mesas: Mesas::new(shape),
            deposits: landform::Deposits::new(seed, shape),
            inselbergs: landform::Inselbergs::new(seed, shape),
            karst: landform::Karst::new(seed, shape),
            caves: caves::Caves::new(seed, shape),
            ores: ore::Ores::new(seed, shape),
            seeps: groundwater::Seeps::new(seed, shape),
            seep_levels: Arc::new(Mutex::new(HashMap::new())),
            outline: elevation::LandformNoise::new(shape, 150, 0xB0_0010),
            karst_outline: elevation::LandformNoise::new(shape, 40, 0xCA_0010),
            grooves: elevation::LandformNoise::new(shape, 12, 0xB0_0011),
            dissection: landform::Dissection::new(shape),
            grounds: Arc::new(GroundCache::default()),
        }
    }

    /// The world's tectonic framework (milestone 16, ADR-0025): its
    /// terranes and plates, and what every boundary between them is.
    /// The terrain's continents, mountain belts, trenches, ocean ridges
    /// and rifts are placed by it (`Elevation`).
    pub fn tectonics(&self) -> &tectonics::Tectonics {
        self.elevation.tectonics()
    }

    /// The world's geology (milestone 16, ADR-0028): every column's
    /// province and the units under it.
    pub fn geology(&self) -> &geology::Geology {
        self.geology
            .get_or_init(|| geology::Geology::new(self.seed, self.shape, self.tectonics()))
    }

    /// The province a column is in (`docs/geology.md` §6).
    pub fn province(&self, wx: i64, wz: i64) -> geology::Province {
        self.geology().province(&self.elevation, wx, wz)
    }

    /// Every unit under a column, youngest first, to the floor.
    pub fn units(&self, wx: i64, wz: i64) -> geology::Units {
        self.geology().units(&self.elevation, wx, wz)
    }

    /// The ground of chunk column `(cx, cz)`, from the cache or computed
    /// and remembered ([`GroundCache`]).
    fn column_ground(&self, cx: i64, cz: i64) -> Arc<ColumnGround> {
        if let Some(column) = self.grounds.get((cx, cz)) {
            return column;
        }
        let n = CHUNK_SIZE as i64;
        let (ox, oz) = (cx * n, cz * n);
        let mut cells = Vec::with_capacity((n * n) as usize);
        let mut seeded = Vec::with_capacity((n * n) as usize);
        let mut min_profile = i64::MAX;
        let mut max_surface = i64::MIN;
        for lz in 0..n {
            for lx in 0..n {
                let strata = OnceCell::new();
                let g = self.ground_in(ox + lx, oz + lz, &strata);
                seeded.push(strata.into_inner());
                min_profile = min_profile.min(g.0.height - materials::profile_depth(&g.0));
                // Rivers and lakes stand above the ground: a chunk is not
                // all air below their surface.
                max_surface = max_surface.max(g.0.height).max(wet_top(&g.1));
                cells.push(g);
            }
        }
        let column = Arc::new(ColumnGround {
            cells: cells.into_boxed_slice(),
            min_profile,
            max_surface,
            strata: OnceLock::new(),
            seeded: Mutex::new(seeded),
            caves: OnceLock::new(),
            ores: OnceLock::new(),
        });
        self.grounds.insert((cx, cz), Arc::clone(&column));
        column
    }

    /// The rock of every block column of chunk column `(cx, cz)`, indexed
    /// as its ground is.
    fn column_strata<'a>(
        &self,
        ground: &'a ColumnGround,
        cx: i64,
        cz: i64,
    ) -> &'a [geology::Strata] {
        ground.strata.get_or_init(|| {
            let n = CHUNK_SIZE as i64;
            let geology = self.geology();
            let seeded = std::mem::take(&mut *ground.seeded.lock().expect("unpoisoned"));
            seeded
                .into_iter()
                .chain(std::iter::repeat(None))
                .zip(0..n * n)
                .map(|(seed, k)| {
                    seed.unwrap_or_else(|| {
                        geology.strata(&self.elevation, cx * n + k % n, cz * n + k / n)
                    })
                })
                .collect()
        })
    }

    /// The world's stage-1 climate map, built on first use (~0.5 s at the
    /// default size) and shared by every clone of this generator. Call it
    /// once at world load so the cost is paid there, not by the first chunk.
    pub fn climate(&self) -> &ClimateMap {
        self.climate
            .get_or_init(|| ClimateMap::build(&self.elevation, self.shape))
    }

    /// The landform processes' stage-1 fields (M15, ADR-0026): basins and
    /// sand, on the climate's grid, built on first use after it (a few
    /// milliseconds) and shared by every clone.
    pub fn process_map(&self) -> &ProcessMap {
        self.process_map
            .get_or_init(|| ProcessMap::build(self.climate(), &self.elevation, self.shape))
    }

    /// The five landform processes' weights at a column (M15,
    /// `docs/landforms.md`): from the base ground and the stage-1 maps, so
    /// the landforms they will shape never feed back into them.
    pub fn processes(&self, wx: i64, wz: i64) -> Processes {
        landform::weights(&landform::inputs_at(
            self.climate(),
            self.process_map(),
            &self.elevation,
            self.shape,
            wx,
            wz,
        ))
    }

    /// The world's drainage network and erosion stage (M14), built on first
    /// use after the climate it needs (a few seconds at the default size)
    /// and shared by every clone. Call it once at world load, with
    /// [`Self::climate`], so the cost is paid there.
    pub fn drainage(&self) -> &DrainageMap {
        self.drainage.get_or_init(|| self.build_drainage())
    }

    /// The water table's network-scale fields (ADR-0031 §2).
    pub fn groundwater(&self) -> &groundwater::WaterTable {
        self.water_table.get_or_init(|| {
            groundwater::WaterTable::build(self.drainage(), groundwater::Params::default())
        })
    }

    /// The water table at a column, blocks (milestone 19, ADR-0031 §2):
    /// the water's own level where water stands, else the table from the
    /// network, held at least a block below the ground.
    pub fn water_table(&self, wx: i64, wz: i64) -> i64 {
        let (s, water) = self.ground(wx, wz);
        self.table_of(wx, wz, &s, &water)
    }

    /// [`Self::water_table`] given the column's ground: under the sea, the
    /// sea's level.
    fn table_of(&self, wx: i64, wz: i64, s: &elevation::Surface, water: &Water) -> i64 {
        let wet = wet_top(water);
        if wet != i64::MIN {
            return wet;
        }
        if s.height < SEA_LEVEL_BLOCKS {
            return SEA_LEVEL_BLOCKS;
        }
        let geology = self.geology();
        let table = self.groundwater().level(wx, wz, |x, z, h| {
            geology.units(&self.elevation, x, z).at(h).rock
        });
        (table.round() as i64).min(s.height - 1)
    }

    /// The cave shapes over a chunk column's footprint (ADR-0031 §6): none
    /// where no column of it has soluble rock within [`CAVE_DEPTH`] of its
    /// ground, so most of the world never asks the lattice.
    fn column_caves<'a>(&self, ground: &'a ColumnGround, cx: i64, cz: i64) -> &'a [caves::Shape] {
        ground.caves.get_or_init(|| {
            let n = CHUNK_SIZE as i64;
            let (x0, z0) = (cx * n, cz * n);
            let (x1, z1) = ((x0 + n) as f64, (z0 + n) as f64);
            let mut shapes = Vec::new();
            let strata = self.column_strata(ground, cx, cz);
            let soluble = strata.iter().zip(ground.cells.iter()).any(|(st, (s, _))| {
                let mut found = false;
                st.runs(s.height - CAVE_DEPTH, s.height, |_, _, rock| {
                    found |= caves::soluble(rock);
                });
                found
            });
            if soluble {
                shapes = self.caves.shapes_near(self, x0, z0, x0 + n, z0 + n);
            }
            // Lava tubes (task 4), only under a volcano.
            if self
                .geology()
                .near_volcano(&self.elevation, x0 + n / 2, z0 + n / 2)
            {
                shapes.extend(self.caves.tubes_near(self, x0, z0, x0 + n, z0 + n));
            }
            // Rock shelters (task 5): only where the chunk column has
            // relief.
            let (lo, hi) = ground
                .cells
                .iter()
                .fold((i64::MAX, i64::MIN), |(lo, hi), (s, _)| {
                    (lo.min(s.height), hi.max(s.height))
                });
            if hi - lo >= 4 {
                shapes.extend(self.caves.shelters_near(self, x0, z0, x0 + n, z0 + n));
            }
            shapes
                .into_iter()
                .filter(|s| {
                    let (lo, hi) = s.bounds();
                    hi[0] >= x0 as f64 && lo[0] <= x1 && hi[2] >= z0 as f64 && lo[2] <= z1
                })
                .collect()
        })
    }

    /// The ore deposits whose bodies reach a chunk column's footprint
    /// (ADR-0032 §2).
    fn column_ores<'a>(&self, ground: &'a ColumnGround, cx: i64, cz: i64) -> &'a [ore::Deposit] {
        ground.ores.get_or_init(|| {
            let n = CHUNK_SIZE as i64;
            let (x0, z0) = (cx * n, cz * n);
            self.ores
                .near(self, x0, z0, x0 + n, z0 + n)
                .into_boxed_slice()
        })
    }

    /// A block as the ore bodies see it.
    fn here<'a>(
        &self,
        g: &(elevation::Surface, Water),
        strata: &'a geology::Strata,
        caves: &'a [caves::Shape],
        (x, y, z): (i64, i64, i64),
        base: BlockId,
    ) -> ore::Here<'a> {
        ore::Here {
            x,
            y,
            z,
            base,
            strata,
            caves,
            ground: g.0.height,
            body: g.1.body,
            bare: g.0.rock || g.0.crust_depth > 0,
        }
    }

    /// Lay a generated chunk's ore (ADR-0032 §1): in the deposits that
    /// reach it, a share of the host's blocks become the mineral. Before
    /// the caves, which cut ore as they cut rock.
    fn mineralize(&self, pos: ChunkPos, chunk: &mut Chunk) {
        let ground = self.column_ground(pos.x, pos.z);
        let origin = pos.origin();
        let (y0, y1) = (origin.y, origin.y + CHUNK_SIZE as i64 - 1);
        if y0 > ground.max_surface {
            return;
        }
        let deposits: Vec<&ore::Deposit> = self
            .column_ores(&ground, pos.x, pos.z)
            .iter()
            .filter(|d| y1 >= ground.min_profile - d.kind.depth())
            .collect();
        if deposits.is_empty() {
            return;
        }
        let strata = self.column_strata(&ground, pos.x, pos.z);
        let caves = self.column_caves(&ground, pos.x, pos.z);
        let params = self.ores.params();
        let mut laid = false;
        for lz in 0..CHUNK_SIZE as u8 {
            for lx in 0..CHUNK_SIZE as u8 {
                let (wx, wz) = (origin.x + lx as i64, origin.z + lz as i64);
                let (px, pz) = (wx as f64 + 0.5, wz as f64 + 0.5);
                let here: Vec<&ore::Deposit> = deposits
                    .iter()
                    .copied()
                    .filter(|d| d.reach(px, pz) < 1.0)
                    .collect();
                if here.is_empty() {
                    continue;
                }
                let k = lz as usize * CHUNK_SIZE + lx as usize;
                let g = &ground.cells[k];
                let lo =
                    y0.max(g.0.height - here.iter().map(|d| d.kind.depth()).max().unwrap_or(0));
                for wy in lo..=y1.min(g.0.height) {
                    let ly = (wy - y0) as u8;
                    let at = LocalPos::new(lx, ly, lz);
                    let base = chunk.get(at);
                    let h = self.here(g, &strata[k], caves, (wx, wy, wz), base);
                    if let Some(b) = ore::ore_block(here.iter().copied(), params, &h) {
                        chunk.set(at, b);
                        laid = true;
                    }
                }
            }
        }
        if laid {
            chunk.mark_unmodified();
        }
    }

    /// The placers (milestone 20 task 5, ADR-0032 §3): every exposed
    /// lode's grains carried down the network, once per world on first
    /// use. Call it at world load, after [`Self::drainage`], so the cost is
    /// paid there.
    pub fn placers(&self) -> &placer::Placers {
        self.placers
            .get_or_init(|| placer::Placers::build(self, placer::Params::default()))
    }

    /// A river bed's block rich in grains, if its cell has them.
    fn grain_block(
        &self,
        body: Body,
        ground: i64,
        (x, y, z): (i64, i64, i64),
        base: BlockId,
    ) -> Option<BlockId> {
        let depth = ground - y;
        if !placer::in_bed(body, base, depth) {
            return None;
        }
        let placers = self.placers();
        let load = placers.at(self.drainage(), x, z)?;
        placers.block(&load, (x, y, z), depth)
    }

    /// What a pan of the river gravel at a column would show (the pan key,
    /// ADR-0032 §4): its cell's grains and the side most came from — or
    /// `None` where no river runs.
    pub fn pan(&self, wx: i64, wz: i64) -> Option<placer::Load> {
        let (_, w) = self.ground(wx, wz);
        if !matches!(w.body, Body::River(_)) {
            return None;
        }
        Some(
            self.placers()
                .at(self.drainage(), wx, wz)
                .unwrap_or(placer::Load {
                    grains: [0.0; 4],
                    from: (0, 0),
                }),
        )
    }

    /// Lay a generated chunk's placers: in a river's bed of gravel or
    /// sand, grains in proportion to its cell's load.
    fn lay_grains(&self, pos: ChunkPos, chunk: &mut Chunk) {
        let ground = self.column_ground(pos.x, pos.z);
        let origin = pos.origin();
        let (y0, y1) = (origin.y, origin.y + CHUNK_SIZE as i64 - 1);
        if y0 > ground.max_surface || y1 < ground.min_profile - 2 {
            return;
        }
        let mut laid = false;
        for lz in 0..CHUNK_SIZE as u8 {
            for lx in 0..CHUNK_SIZE as u8 {
                let k = lz as usize * CHUNK_SIZE + lx as usize;
                let (s, w) = &ground.cells[k];
                if !matches!(
                    w.body,
                    Body::River(drainage::Bed::Gravel | drainage::Bed::Sand)
                ) {
                    continue;
                }
                let (wx, wz) = (origin.x + lx as i64, origin.z + lz as i64);
                for wy in (s.height - 1).max(y0)..=s.height.min(y1) {
                    let at = LocalPos::new(lx, (wy - y0) as u8, lz);
                    if let Some(b) = self.grain_block(w.body, s.height, (wx, wy, wz), chunk.get(at))
                    {
                        chunk.set(at, b);
                        laid = true;
                    }
                }
            }
        }
        if laid {
            chunk.mark_unmodified();
        }
    }

    /// The ore lattices (milestone 20), for tools and tests.
    pub fn ores(&self) -> &ore::Ores {
        &self.ores
    }

    /// The deposit a block is in and its grade there, as generated: the
    /// assay key's answer (ADR-0032 §4). The seed's ore, not edits.
    pub fn deposit_at(&self, wx: i64, wy: i64, wz: i64) -> Option<(ore::Kind, f64)> {
        let ground = self.column_ground(wx >> 5, wz >> 5);
        let k = ((wz & 31) * CHUNK_SIZE as i64 + (wx & 31)) as usize;
        let strata = self.column_strata(&ground, wx >> 5, wz >> 5);
        let base = {
            let height = |k: usize| ground.cells[k].0.height;
            let mut g = ground.cells[k];
            let cliff = g.1.body == Body::Dry && !g.0.rock && is_cliff(k, 1, &height);
            g.0.rock |= cliff;
            let mut col = self.column_with(wx, wz, g);
            col.face = if cliff { face_depth(k, &height) } else { 0 };
            self.block_in(&col, wx, wy, wz, &strata[k])
        };
        let caves = self.column_caves(&ground, wx >> 5, wz >> 5);
        let here = self.here(&ground.cells[k], &strata[k], caves, (wx, wy, wz), base);
        ore::deposit_of(
            self.column_ores(&ground, wx >> 5, wz >> 5),
            self.ores.params(),
            &here,
        )
    }

    /// The deposits whose bodies lie under a column (the readout's).
    pub fn deposits_under(&self, wx: i64, wz: i64) -> Vec<ore::Kind> {
        let ground = self.column_ground(wx >> 5, wz >> 5);
        let (px, pz) = (wx as f64 + 0.5, wz as f64 + 0.5);
        let mut kinds: Vec<ore::Kind> = self
            .column_ores(&ground, wx >> 5, wz >> 5)
            .iter()
            .filter(|d| d.reach(px, pz) < 1.0)
            .map(|d| d.kind)
            .collect();
        kinds.sort();
        kinds.dedup();
        kinds
    }

    /// What a cave makes of a block, if one does (ADR-0031 §3–4): water at
    /// or below the column's water table, air above, where the block is in
    /// a shape whose kind its rock takes ([`caves::carves`]), at or below the
    /// ground.
    fn cave_block(
        &self,
        shapes: &[&caves::Shape],
        g: &(elevation::Surface, Water),
        strata: &geology::Strata,
        (wx, wy, wz): (i64, i64, i64),
        table: &mut Option<i64>,
    ) -> Option<BlockId> {
        // Under standing water the bed's top block stays: a passage meets
        // a river, lake or the sea as a sump under it, so the bed the LOD
        // draws is the bed full resolution has (ADR-0031 §7).
        let under_water = wet_top(&g.1) > g.0.height || g.0.height < SEA_LEVEL_BLOCKS;
        if wy > g.0.height || (wy == g.0.height && under_water) {
            return None;
        }
        // A spring's crust is laid on the ground after the rock was cut:
        // no cave reaches into it (a shelter's hollow is placed from the
        // bedrock's beds, not from the deposit over them).
        if wy > g.0.height - g.0.crust_depth {
            return None;
        }
        let p = [wx as f64 + 0.5, wy as f64 + 0.5, wz as f64 + 0.5];
        if !caves::carved(shapes.iter().copied(), p, strata.rock(wy)) {
            return None;
        }
        let t = *table.get_or_insert_with(|| self.table_of(wx, wz, &g.0, &g.1));
        Some(if wy <= t { blocks::WATER } else { blocks::AIR })
    }

    /// The world's cave lattice (milestone 19), for tools and tests.
    pub fn caves(&self) -> &caves::Caves {
        &self.caves
    }

    /// The cave a block is in, as generated: its part and level (the
    /// readout's, milestone 19). The seed's caves, not edits.
    pub fn cave_at(&self, wx: i64, wy: i64, wz: i64) -> Option<(caves::Part, u8)> {
        let ground = self.column_ground(wx >> 5, wz >> 5);
        let k = ((wz & 31) * CHUNK_SIZE as i64 + (wx & 31)) as usize;
        let shapes = self.column_caves(&ground, wx >> 5, wz >> 5);
        let here: Vec<&caves::Shape> = shapes.iter().collect();
        let strata = self.column_strata(&ground, wx >> 5, wz >> 5);
        self.cave_block(&here, &ground.cells[k], &strata[k], (wx, wy, wz), &mut None)?;
        let p = [wx as f64 + 0.5, wy as f64 + 0.5, wz as f64 + 0.5];
        // A chamber or a shaft names the place over the passage it opens.
        shapes
            .iter()
            .filter(|s| s.contains(p))
            .max_by_key(|s| (s.part != caves::Part::Passage, std::cmp::Reverse(s.level)))
            .map(|s| (s.part, s.level))
    }

    /// Carve a generated chunk's caves.
    fn carve(&self, pos: ChunkPos, chunk: &mut Chunk) {
        let ground = self.column_ground(pos.x, pos.z);
        let origin = pos.origin();
        let (y0, y1) = (origin.y, origin.y + CHUNK_SIZE as i64 - 1);
        if y0 > ground.max_surface {
            return;
        }
        let hits: Vec<&caves::Shape> = self
            .column_caves(&ground, pos.x, pos.z)
            .iter()
            .filter(|s| {
                let (lo, hi) = s.bounds();
                hi[1] >= y0 as f64 && lo[1] <= (y1 + 1) as f64
            })
            .collect();
        if hits.is_empty() {
            return;
        }
        let strata = self.column_strata(&ground, pos.x, pos.z);
        let mut carved = false;
        for lz in 0..CHUNK_SIZE as u8 {
            for lx in 0..CHUNK_SIZE as u8 {
                let (wx, wz) = (origin.x + lx as i64, origin.z + lz as i64);
                let (px, pz) = (wx as f64 + 0.5, wz as f64 + 0.5);
                let here: Vec<&caves::Shape> = hits
                    .iter()
                    .copied()
                    .filter(|s| {
                        let (lo, hi) = s.bounds();
                        px >= lo[0] && px <= hi[0] && pz >= lo[2] && pz <= hi[2]
                    })
                    .collect();
                if here.is_empty() {
                    continue;
                }
                let k = lz as usize * CHUNK_SIZE + lx as usize;
                let mut table = None;
                for ly in 0..CHUNK_SIZE as u8 {
                    let wy = y0 + ly as i64;
                    if let Some(b) = self.cave_block(
                        &here,
                        &ground.cells[k],
                        &strata[k],
                        (wx, wy, wz),
                        &mut table,
                    ) {
                        chunk.set(LocalPos::new(lx, ly, lz), b);
                        carved = true;
                    }
                }
            }
        }
        if carved {
            chunk.mark_unmodified();
        }
    }

    /// [`Self::drainage`], read from the world folder's cache when it holds
    /// this world's network (ADR-0019 §6), else built and written there for
    /// next time. A cache that is missing, stale or damaged costs a rebuild,
    /// never wrong terrain; one that cannot be written costs the next load a
    /// rebuild, nothing more.
    pub fn drainage_cached(&self, folder: &Path) -> (&DrainageMap, DrainageSource) {
        let path = folder.join(DRAINAGE_CACHE_FILE);
        let key = drainage::CacheKey {
            seed: self.seed,
            shape: self.shape,
            generator_version: GENERATOR_VERSION,
        };
        let mut source = DrainageSource::AlreadyBuilt;
        let map = self.drainage.get_or_init(|| {
            if let Ok(bytes) = std::fs::read(&path)
                && let Some(map) = DrainageMap::from_cache_bytes(&bytes, key)
            {
                source = DrainageSource::Cache;
                return map;
            }
            let map = self.build_drainage();
            let tmp = path.with_extension("tmp");
            source = match std::fs::write(&tmp, map.to_cache_bytes(key))
                .and_then(|()| std::fs::rename(&tmp, &path))
            {
                Ok(()) => DrainageSource::Built,
                Err(e) => DrainageSource::BuiltUnsaved(e),
            };
            map
        });
        (map, source)
    }

    /// The surface at a column: the elevation field's, cut by the erosion
    /// stage (M14). THE surface: chunks, the LOD and every readout take it
    /// from here; climate alone reads the uneroded base (ADR-0017).
    pub fn surface(&self, wx: i64, wz: i64) -> elevation::Surface {
        self.ground(wx, wz).0
    }

    /// The surface and the water on it (M14): the eroded ground, its river
    /// channels cut and their banks shaped, and the river, lake or salt
    /// flat the column holds.
    ///
    /// Dunes (M15, ADR-0026) go on last, on dry ground only and faded out
    /// toward rivers: they only ever raise ground the water was fitted to,
    /// so no water is left held by air, and rivers keep to the interdunes.
    pub fn ground(&self, wx: i64, wz: i64) -> (elevation::Surface, Water) {
        self.ground_in(wx, wz, &OnceCell::new())
    }

    /// [`Self::ground`], keeping in `strata` the column's strata if it
    /// built them, or using them if they are there
    /// ([`Self::landformed_in`]).
    fn ground_in(
        &self,
        wx: i64,
        wz: i64,
        strata: &OnceCell<geology::Strata>,
    ) -> (elevation::Surface, Water) {
        let (mut s, mut water) = self.unsprung_in(wx, wz, strata);
        if let Some(site) = self.seeps.site_near(wx, wz)
            && ((wx - site.x) as f64).hypot((wz - site.z) as f64) <= site.radius
            && let Some(level) = self.seep_level(site)
        {
            s.height = level - 1;
            water = Water {
                level,
                body: Body::Spring,
                near: None,
            };
        }
        (s, water)
    }

    /// Whether a column is a contact spring's pool (the readout's).
    pub fn contact_spring(&self, wx: i64, wz: i64) -> bool {
        self.seeps.site_near(wx, wz).is_some_and(|site| {
            ((wx - site.x) as f64).hypot((wz - site.z) as f64) <= site.radius
                && self.seep_level(site).is_some()
        })
    }

    /// A contact spring's pool level (milestone 19 task 3, ADR-0031 §5),
    /// if its site has one: the lowest ground over the pool and the rim
    /// round it, so the rim holds it on every side; where all of it is
    /// dry land in a wet climate, the slope across it is a valley side's,
    /// and the bed under the pool is an aquitard with an aquifer resting
    /// on it upslope. The water is the aquifer's perched table coming out
    /// along the contact, which the regional table ([`Self::water_table`])
    /// does not know of: where it stands, the spring's level is the table.
    fn seep_level(&self, site: groundwater::SeepSite) -> Option<i64> {
        let key = (site.x, site.z);
        if let Ok(m) = self.seep_levels.lock()
            && let Some(&v) = m.get(&key)
        {
            return v;
        }
        let v = self.find_seep_level(site);
        if let Ok(mut m) = self.seep_levels.lock() {
            if m.len() > 65_536 {
                m.clear();
            }
            m.insert(key, v);
        }
        v
    }

    fn find_seep_level(&self, site: groundwater::SeepSite) -> Option<i64> {
        let (s, w) = self.unsprung_in(site.x, site.z, &OnceCell::new());
        if w.body != Body::Dry
            || s.height <= SEA_LEVEL_BLOCKS + 1
            || self.wetness(site.x, site.z, s.height) < SEEP_WET
        {
            return None;
        }
        let reach = site.radius + 1.5;
        let r = reach.ceil() as i64;
        let (mut low, mut top) = (i64::MAX, (i64::MIN, 0, 0));
        for dz in -r..=r {
            for dx in -r..=r {
                let d = (dx as f64).hypot(dz as f64);
                if d > reach {
                    continue;
                }
                let (x, z) = (site.x + dx, site.z + dz);
                let (s, w) = self.unsprung_in(x, z, &OnceCell::new());
                if w.body != Body::Dry || s.height <= SEA_LEVEL_BLOCKS + 1 {
                    return None;
                }
                if self.geology().vent_at(&self.elevation, x, z).is_some() {
                    return None;
                }
                low = low.min(s.height);
                if d > site.radius && s.height > top.0 {
                    top = (s.height, x, z);
                }
            }
        }
        if top.0 - low < SEEP_SLOPE {
            return None;
        }
        // The contact, read upslope where the beds stand above the pool:
        // the pool's floor in an aquitard, and the next bed up an aquifer
        // whose base is within reach above it.
        let units = self.geology().units(&self.elevation, top.1, top.2);
        let floor = units.at(low - 1).rock;
        if groundwater::permeable(floor) {
            return None;
        }
        let base = (low..=low + SEEP_CONTACT).find(|&y| units.at(y).rock != floor)?;
        groundwater::permeable(units.at(base).rock).then_some(low)
    }

    /// [`Self::ground`] without contact springs.
    fn unsprung_in(
        &self,
        wx: i64,
        wz: i64,
        strata: &OnceCell<geology::Strata>,
    ) -> (elevation::Surface, Water) {
        let (base, mut s, mut water) = self.shaped_in(wx, wz, strata);
        if self.vent(wx, wz, &mut s, &mut water) {
            return (s, water);
        }
        let h = s.height;
        if water.body == Body::Dry
            && h > 0
            && let Some((cut, form)) = self.karst_at(wx, wz, base, &s, water.near, strata)
        {
            s.height -= cut;
            s.rock |= form == landform::KarstForm::Pavement;
            return (s, water);
        }
        if water.body == Body::Dry && h > 0 {
            let sand = self.dune_sand(wx, wz, base, water.near);
            s.height += sand;
            s.sand = sand;
            if sand == 0 && !s.rock {
                s.ridge = self.ridges(wx, wz, base, water.near);
                s.height += s.ridge;
            }
        }
        (s, water)
    }

    /// [`Self::ground`] before vents, dunes and ridges: the base surface,
    /// and the shaped surface and its water.
    fn shaped(&self, wx: i64, wz: i64) -> (elevation::Surface, elevation::Surface, Water) {
        self.shaped_in(wx, wz, &OnceCell::new())
    }

    fn shaped_in(
        &self,
        wx: i64,
        wz: i64,
        strata: &OnceCell<geology::Strata>,
    ) -> (elevation::Surface, elevation::Surface, Water) {
        let (base, mut s, _, _) = self.landformed_in(wx, wz, strata);
        let cone = self.geology().cone(&self.elevation, wx, wz, base.height);
        s.height = self.erode(wx, wz, s.height, cone);
        let (h, water) = self.drainage().shape_column(
            wx,
            wz,
            s.height,
            |x, z, l| self.elevation.meander_warp(x, z, l),
            |x, z| self.eroded_surface(x, z).height,
        );
        let (mut h, mut water) = self.lowlands(wx, wz, h, water, true);
        // Round a crater, channels are held off as the network's cutting
        // is: its rim must hold its lake (M17 task 3).
        if let Some(c) = cone
            && c.erosion < 1.0
            && h < s.height
        {
            h = s.height - ((s.height - h) as f32 * c.erosion).round() as i64;
        }
        // A crater or caldera is the volcano's: its own lake or none, never
        // the network's water.
        if let Some(c) = cone
            && c.volcano.in_crater(c.d)
        {
            h = h.max(s.height);
            water = match self.crater_lake(&c.volcano) {
                Some(level) if h < level => Water {
                    level,
                    body: Body::Lake,
                    near: None,
                },
                _ => Water::DRY,
            };
        }
        s.height = h;
        (base, s, water)
    }

    /// A hot spring or fumarole (M17 task 4, ADR-0029 §6) on a dry
    /// column above the sea; whether one did anything. A spring's level is
    /// its vent's shaped ground: a pool there, and below it an apron of
    /// its deposit falling [`TERRACE_SLOPE`] a block outward from the pool
    /// in steps of a block, laid where the ground is lower than that, each step's
    /// tread a pool a block deep behind its lip. Where the ground is
    /// higher, it is left as it is: the water runs downhill.
    fn vent(&self, wx: i64, wz: i64, s: &mut elevation::Surface, water: &mut Water) -> bool {
        let Some((v, d)) = self.geology().vent_at(&self.elevation, wx, wz) else {
            return false;
        };
        if water.body != Body::Dry || s.height <= 0 {
            return false;
        }
        if v.kind == geology::VentKind::Fumarole {
            s.crust = v.deposit;
            s.crust_depth = 1;
            return true;
        }
        let Some(level) = self.spring_level(&v) else {
            return false;
        };
        let g = s.height;
        let target = spring_target(&v, level, d);
        let cap = apron_cap(&v, d);
        let h = if g < target - cap {
            // Too far below to fill: the apron's front, falling at most
            // two blocks a block to the ground.
            g + cap
        } else if (d < v.size || (g < target && !spring_lip(&v, d)))
            && [(1, 0), (-1, 0), (0, 1), (0, -1)]
                .into_iter()
                .all(|(ox, oz)| self.holds_spring(&v, level, target, wx + ox, wz + oz))
        {
            // The pool over the vent, or one on a tread behind its lip.
            *water = Water {
                level: target,
                body: Body::Spring,
                near: None,
            };
            target - if d < v.size { v.depth } else { 1 }
        } else if g < target {
            target
        } else if d < v.size + 2.0 {
            // A skin of the deposit round the pool, uphill too.
            g
        } else {
            return false;
        };
        s.crust = v.deposit;
        s.crust_depth = (h - g).max(0) + 1;
        s.height = h;
        s.rock = false;
        true
    }

    /// A hot spring's level: its vent's shaped ground, where that is dry
    /// land.
    fn spring_level(&self, v: &geology::Vent) -> Option<i64> {
        let (_, at, w) = self.shaped(v.x, v.z);
        (w.body == Body::Dry && at.height > 0).then_some(at.height)
    }

    /// Whether the column at `(x, z)` will hold water at `level` beside a
    /// pool of spring `v` (its vent at `vent_level`): ground at that level
    /// or above, or the same spring's apron there filled to a tread at
    /// least as high, which is a pool at it or ground at it. Mirrors
    /// [`Self::vent`]'s rules without asking it, so no column's pool
    /// depends on its neighbours' pools.
    fn holds_spring(&self, v: &geology::Vent, vent_level: i64, level: i64, x: i64, z: i64) -> bool {
        let (_, s, w) = self.shaped(x, z);
        if s.height >= level {
            return true;
        }
        if w.body != Body::Dry || s.height <= 0 {
            return false;
        }
        match self.geology().vent_at(&self.elevation, x, z) {
            Some((n, d)) if (n.x, n.z) == (v.x, v.z) => {
                let target = spring_target(v, vent_level, d);
                target >= level && s.height >= target - apron_cap(v, d)
            }
            _ => false,
        }
    }

    /// Blocks rain-dissected hills (M15 task 4) raise a dry column: ridges
    /// between small valleys left at the ground's level, faded toward the
    /// nearest river (`near`) as the dunes are. The rain weight here is
    /// the climate's without boundary noise: cheap, and the layer is fine
    /// grained enough that frayed edges would not show.
    fn ridges(&self, wx: i64, wz: i64, base: elevation::Surface, near: Option<Near>) -> i64 {
        // Plains stay plains: most of the world, and the cheapest test.
        if base.relief <= landform::DISSECTED_FROM_RELIEF {
            return 0;
        }
        let (sea_c, precip) = self.climate().sample(wx, wz);
        let rain = landform::weights(&landform::Inputs {
            surface: base,
            sea_level_c: sea_c,
            precipitation: precip,
            abs_s: (self.shape.latitude_sine(wz) as f32).abs(),
            basin: 0.0,
            sand: 0.0,
        })
        .rain;
        if rain <= 0.0 {
            return 0;
        }
        let clear = near.map_or(1.0, |n| {
            climate::smoothstep(DUNE_RIVER_CLEAR.0, DUNE_RIVER_CLEAR.1, n.out)
        });
        (self
            .dissection
            .at(&self.elevation, wx, wz, rain, base.relief)
            * clear)
            .round() as i64
    }

    /// Blocks of dune sand at a dry column (M15 task 2), from its base
    /// surface, faded toward the nearest river (`near`): full from
    /// [`DUNE_RIVER_CLEAR`] blocks beyond its bank.
    fn dune_sand(&self, wx: i64, wz: i64, base: elevation::Surface, near: Option<Near>) -> i64 {
        self.dune(wx, wz, base, near)
            .map_or(0, |(d, clear)| (d.height * clear).round() as i64)
    }

    /// The network's own build, on the landformed ground.
    fn build_drainage(&self) -> DrainageMap {
        // The stage-1 maps the landforms read, first, outside the parallel
        // build.
        let _ = (self.climate(), self.process_map());
        DrainageMap::build_on(
            &self.elevation,
            |x, z| {
                let (base, s, _, flood) = self.landformed_flood(x, z);
                // A crater is the volcano's, and holds its own water: the
                // network sees it filled to its rim, so makes no lake of
                // it whose cells would reach past the rim (M17 task 3).
                let h = match self.geology().cone(&self.elevation, x, z, base.height) {
                    Some(c) if c.volcano.in_crater(c.d) => {
                        s.height.max(c.volcano.rim().ceil() as i64)
                    }
                    _ => s.height,
                };
                (h, flood, self.ice_weight(x, z, base))
            },
            |x, z, top| self.erosion_rock(x, z, top),
            self.climate(),
            self.shape,
        )
    }

    /// The rock the erosion stage cuts at a column (M18, ADR-0030 §2):
    /// its beds' erodibility from `top` down to the deepest any valley
    /// reaches, in its climate.
    pub(crate) fn erosion_rock(&self, x: i64, z: i64, top: i64) -> drainage::Hardness {
        let strata = self.geology().strata(&self.elevation, x, z);
        let wet = self.wetness(x, z, top);
        let mut beds = Vec::new();
        strata.runs(top - EROSION_ROCK_DEPTH, top, |low, _, rock| {
            beds.push((
                (low - 1).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
                geology::erodibility(rock, wet),
            ));
        });
        drainage::Hardness::from_beds(beds)
    }

    /// The elevation field's surface, and the same with the landform layers
    /// that come before the drainage network (M15, ADR-0026 §4: benches,
    /// mesas and buttes on flash-flood uplands), and where on the mesa
    /// layer the column stands. The first is what the process weights and
    /// the dunes read; the second is what everything else builds on.
    pub fn landformed(
        &self,
        wx: i64,
        wz: i64,
    ) -> (elevation::Surface, elevation::Surface, Option<MesaPart>) {
        let (base, formed, part, _) = self.landformed_flood(wx, wz);
        (base, formed, part)
    }

    /// [`Self::landformed`] with the column's flash-flood weight, which
    /// the network's erosion reads for canyons (0 where none can act).
    fn landformed_flood(
        &self,
        wx: i64,
        wz: i64,
    ) -> (
        elevation::Surface,
        elevation::Surface,
        Option<MesaPart>,
        f32,
    ) {
        self.landformed_in(wx, wz, &OnceCell::new())
    }

    /// [`Self::landformed_flood`], with the column's strata in `strata`
    /// if the stripping layer needed them, or taken from it if they are
    /// there already: the chunk generator and the LOD keep them, so a
    /// column's strata are built once.
    fn landformed_in(
        &self,
        wx: i64,
        wz: i64,
        strata: &OnceCell<geology::Strata>,
    ) -> (
        elevation::Surface,
        elevation::Surface,
        Option<MesaPart>,
        f32,
    ) {
        let base = self.elevation.surface(wx, wz);
        let (base, mut formed, part, flood) = self.mesa_layer(wx, wz, base, strata);
        let rock = self.rock(wx, wz, base, strata);
        let cone = self.geology().cone(&self.elevation, wx, wz, base.height);
        // Stripping to resistant beds (M18 task 2), under any deposit, on
        // ground no other landform has made its own: a mesa's, a dome's
        // or a volcano's height is its layer's.
        if part.is_none() && rock.is_none() && cone.is_none() {
            formed.height = self.stripped(wx, wz, base, strata);
            // Karst towers and cones (M18 task 4) on the stripped plain.
            if let Some((h, _, _)) = self.tower(wx, wz, base, formed.height, strata) {
                formed.height += h;
                formed.rock = true;
            }
        }
        if part.is_none() && rock.is_none() && cone.is_none() {
            formed.height += self.salt_dome(wx, wz, base);
        }
        if let Some((h, _)) = self.deposit(wx, wz, base) {
            formed.height += h.round() as i64;
        }
        if let Some((h, _)) = rock {
            formed.height += h.round() as i64;
            formed.dome = h.round() as i64;
            formed.rock = true;
        }
        // Volcanoes (M17 task 3), on the base ground their pile lies on
        // (`geology::Geology::erupt`).
        if let Some(c) = cone {
            formed.height += c.add.round() as i64;
        }
        (base, formed, part, flood)
    }

    /// How many blocks a salt dome near the ground raises (or, negative,
    /// lowers) a column (M18 task 5, ADR-0030 §6): a low hill where the
    /// climate is dry, a hollow where rain dissolves the salt, rounded
    /// over its radius. Before the network, so a hollow holds a lake.
    /// Never below the sea.
    fn salt_dome(&self, wx: i64, wz: i64, base: elevation::Surface) -> i64 {
        let Some((dome, d)) = self.geology().dome_at(&self.elevation, wx, wz) else {
            return 0;
        };
        let wet = self.wetness(dome.x, dome.z, dome.ground);
        let t = d / dome.radius;
        let shape = 1.0 - t * t * t;
        let hill = 1.0 - climate::smoothstep(SALT_WET.0, SALT_WET.1, wet);
        let hollow = climate::smoothstep(SALT_WET.1, SALT_WET.2, wet);
        let h = ((SALT_HILL * hill - SALT_HOLLOW * hollow) * shape).round() as i64;
        h.max(SEA_LEVEL_BLOCKS + 1 - base.height).min(h.max(0))
    }

    /// How deep the stripping layer may wear a column (M18, ADR-0030 §3):
    /// [`STRIP_MAX`] faded out on plains and toward the sea.
    fn strip_depth(base: &elevation::Surface) -> i64 {
        (STRIP_MAX
            * climate::smoothstep(STRIP_RELIEF.0, STRIP_RELIEF.1, base.relief)
            * climate::smoothstep(0.0, STRIP_RISE, base.height as f32)) as i64
    }

    /// The base ground of a column worn down to the top of the highest
    /// resistant bed at or below it, at most [`Self::strip_depth`] down
    /// (M18 task 2, ADR-0030 §3). It only lowers, and never into a hard
    /// bed: where hard rock is at the ground the ground stands, so hard
    /// beds are left as cuestas, hogbacks and benches above the soft.
    fn stripped(
        &self,
        x: i64,
        z: i64,
        base: elevation::Surface,
        strata: &OnceCell<geology::Strata>,
    ) -> i64 {
        let (h, depth) = (base.height, Self::strip_depth(&base));
        if depth <= 0 {
            return h;
        }
        let strata = strata.get_or_init(|| self.geology().strata(&self.elevation, x, z));
        let wet = self.wetness(x, z, h);
        let mut to = None;
        strata.runs(h - depth, h, |_, high, rock| {
            if to.is_none() && geology::erodibility(rock, wet) <= drainage::RESISTANT {
                to = Some(high);
            }
        });
        to.unwrap_or(h - depth)
    }

    /// How many blocks the stripping layer lowered a column (M18 task 2):
    /// 0 where another landform's layer holds its height. For the tests
    /// and the rock-relief map.
    #[cfg(test)]
    pub(crate) fn strip_cut(&self, x: i64, z: i64) -> i64 {
        let strata = OnceCell::new();
        let (base, _, part, _) = self.mesa_layer(x, z, self.elevation.surface(x, z), &strata);
        if part.is_some()
            || self.rock(x, z, base, &strata).is_some()
            || self
                .geology()
                .cone(&self.elevation, x, z, base.height)
                .is_some()
        {
            return 0;
        }
        base.height - self.stripped(x, z, base, &OnceCell::new())
    }

    /// What the stripping layer left at a column whose layered ground
    /// stands at `h`, by name, for the readout (M18, ADR-0030 §3): where
    /// the ground is a resistant bed with softer rock above it in the
    /// stack, a structural bench, cuesta or hogback by the bed's dip.
    fn bared_bed(&self, x: i64, z: i64, h: i64) -> Option<&'static str> {
        if Self::strip_depth(&self.elevation.surface(x, z)) <= 0 {
            return None;
        }
        let strata = self.geology().strata(&self.elevation, x, z);
        if !self.resistant(x, z, h, strata.rock(h)) {
            return None;
        }
        let mut top = None;
        strata.runs(h, h + STRIP_COVER, |_, high, _| top = Some(high));
        let top = top.filter(|&t| t < h + STRIP_COVER)?;
        if self.resistant(x, z, h, strata.rock(top + 1)) {
            return None;
        }
        let datum = |x: i64, z: i64| self.geology().units(&self.elevation, x, z).datum as f32;
        let d = DIP_STEP as f32 * 2.0;
        let dx = (datum(x + DIP_STEP, z) - datum(x - DIP_STEP, z)) / d;
        let dz = (datum(x, z + DIP_STEP) - datum(x, z - DIP_STEP)) / d;
        let dip = (dx * dx + dz * dz).sqrt();
        Some(if dip < BENCH_DIP {
            "structural bench"
        } else if dip < HOGBACK_DIP {
            "cuesta"
        } else {
            "hogback"
        })
    }

    /// A column's wetness for the rocks that dissolve: its precipitation
    /// over the aridity threshold at height `h` (ADR-0030 §1).
    fn wetness(&self, x: i64, z: i64, h: i64) -> f32 {
        let (sea_c, precip) = self.climate().sample(x, z);
        precip / biome::aridity_threshold(climate::temperature_at(sea_c, h.max(0)))
    }

    /// Whether `rock` at height `h` of a column is resistant
    /// (ADR-0030 §1), in its climate.
    pub(crate) fn resistant(&self, x: i64, z: i64, h: i64, rock: BlockId) -> bool {
        geology::erodibility(rock, self.wetness(x, z, h)) <= drainage::RESISTANT
    }

    /// The inselberg or tor raising a column (M15 task 4), if any: from
    /// the weathering weight at each site's centre (and, for tors, a
    /// temperate upland's), asked only where a site's rock could reach.
    fn rock(
        &self,
        wx: i64,
        wz: i64,
        base: elevation::Surface,
        strata: &OnceCell<geology::Strata>,
    ) -> Option<(f32, landform::Rock)> {
        if base.height <= 0 {
            return None;
        }
        // Cheap first: domes need the tropics' warmth (with a margin for
        // the climate at a dome's centre and the boundary noise), tors on
        // temperate ground an upland.
        let (sea_c, _) = self.climate().sample(wx, wz);
        let warm = climate::temperature_at(sea_c + ROCK_WARMTH_MARGIN_C, base.height)
            >= landform::WEATHERING_FROM_C;
        if !warm && (base.height as f32) < TOR_UPLAND.0 - TOR_UPLAND_MARGIN {
            return None;
        }
        let wobble = self.elevation.noise(wx, wz, &self.outline);
        let found = self.inselbergs.at(
            wx,
            wz,
            wobble,
            |sx, sz| {
                let p = self.processes(sx, sz);
                let h = self.elevation.height(sx, sz) as f32;
                let upland = climate::smoothstep(TOR_UPLAND.0, TOR_UPLAND.1, h);
                (
                    p.weathering,
                    p.weathering.max(TOR_UPLAND_WEIGHT * p.rain * upland),
                )
            },
            |x, z| {
                self.elevation
                    .noise(x.floor() as i64, z.floor() as i64, &self.grooves)
            },
        )?;
        // On its rock (M18 task 3, ADR-0030 §4): a dome or tor of massive
        // granite or gneiss, never of bedded rock.
        let strata = strata.get_or_init(|| self.geology().strata(&self.elevation, wx, wz));
        bornhardt_rock(strata.rock(base.height)).then_some(found)
    }

    /// The karst tower or cone raising a column whose plain stands at
    /// `foot` (M18 task 4, ADR-0030 §5), and by how many blocks: in the
    /// wet tropics, where the site's centre stands on carbonate at least
    /// [`TOWER_CARBONATE`] thick (the site decides, so no tower is cut
    /// off at a contact), and never above the carbonate's top, so a tower
    /// is its own rock.
    fn tower(
        &self,
        wx: i64,
        wz: i64,
        base: elevation::Surface,
        foot: i64,
        strata: &OnceCell<geology::Strata>,
    ) -> Option<(i64, landform::KarstForm, (i64, i64))> {
        if base.height < -TOWER_SEA_DEPTH {
            return None;
        }
        // Cheap first: the tropics' warmth, with a margin for the climate
        // at a site's centre.
        let warm_from = landform::WEATHERING_FROM_C + TOWER_WARMTH_C;
        let (sea_c, precip) = self.climate().sample(wx, wz);
        let t = climate::temperature_at(sea_c + ROCK_WARMTH_MARGIN_C, base.height.max(0));
        if t < warm_from || precip < TOWER_DRY_MARGIN * TOWER_WET.0 * biome::aridity_threshold(t) {
            return None;
        }
        let wobble = self.elevation.noise(wx, wz, &self.karst_outline);
        let (h, form, (sx, sz)) = self.karst.tower(wx, wz, wobble, |sx, sz| {
            let (sea_c, precip) = self.climate().sample(sx, sz);
            let h = self.elevation.height(sx, sz).max(0);
            let t = climate::temperature_at(sea_c, h);
            let warm = climate::smoothstep(warm_from - 1.0, warm_from + 1.0, t);
            let wet = climate::smoothstep(
                TOWER_WET.0,
                TOWER_WET.1,
                precip / biome::aridity_threshold(t),
            );
            (
                warm * wet,
                climate::smoothstep(TOWER_CROWD.0, TOWER_CROWD.1, h as f32),
            )
        })?;
        let at_site = self.geology().strata(&self.elevation, sx, sz);
        let site_foot = self.elevation.height(sx, sz);
        let (low, high) = carbonate_run(&at_site, site_foot)?;
        if high - low + 1 < TOWER_CARBONATE {
            return None;
        }
        // Its top: the carbonate's here, or, where the column's foot is
        // out of it (beds dip under a tower's edge), the site's.
        let strata = strata.get_or_init(|| self.geology().strata(&self.elevation, wx, wz));
        let top = carbonate_run(strata, foot).map_or(high, |(_, t)| t);
        let h = (h.round() as i64).min(top - foot);
        (h > 0).then_some((h, form, (sx, sz)))
    }

    /// What karst made of a dry column above the sea (M18 task 4,
    /// ADR-0030 §5), after the drainage network: a doline's or an uvala's
    /// bowl where carbonate or gypsum is at the ground and rain dissolves
    /// it, else a limestone pavement where the ice age's ice lay on
    /// carbonate; and how many blocks it lowers the column. Never below
    /// the water beside it: a doline is dry (its water goes underground,
    /// milestone 19's), and no water stands against it over air.
    fn karst_at(
        &self,
        wx: i64,
        wz: i64,
        base: elevation::Surface,
        s: &elevation::Surface,
        near: Option<Near>,
        strata: &OnceCell<geology::Strata>,
    ) -> Option<(i64, landform::KarstForm)> {
        let h = s.height;
        if s.rock
            || h <= SEA_LEVEL_BLOCKS
            || self
                .geology()
                .cone(&self.elevation, wx, wz, base.height)
                .is_some()
        {
            return None;
        }
        let rock = || {
            strata
                .get_or_init(|| self.geology().strata(&self.elevation, wx, wz))
                .rock(h)
        };
        let (sea_c, precip) = self.climate().sample(wx, wz);
        let wet = precip / biome::aridity_threshold(climate::temperature_at(sea_c, h));
        let mut found = None;
        if wet >= DOLINE_WET.0 {
            found = self
                .karst
                .doline(wx, wz, |sx, sz| {
                    let (sea_c, precip) = self.climate().sample(sx, sz);
                    let t = climate::temperature_at(sea_c, h);
                    climate::smoothstep(
                        DOLINE_WET.0,
                        DOLINE_WET.1,
                        precip / biome::aridity_threshold(t),
                    )
                })
                .filter(|_| {
                    let r = rock();
                    geology::is_carbonate(r) || r == vox_core::registry::GYPSUM
                })
                .map(|(d, f)| (d.round() as i64, f));
        }
        if found.is_none()
            && base.relief >= PAVEMENT_RELIEF
            && self.elevation.patch_noise(wx, wz) > PAVEMENT_PATCH
            && self.ice_weight(wx, wz, base) >= PAVEMENT_ICE
            && geology::is_carbonate(rock())
            && self.deposit(wx, wz, base).is_none()
        {
            found = Some((self.karst.grike(wx, wz), landform::KarstForm::Pavement));
        }
        let (cut, form) = found?;
        if cut <= 0 {
            return Some((0, form));
        }
        // Held off the water beside it: a lake's, a river's, a spring's.
        // The sea's is at sea level, under the floor already; other water
        // can be beside it only near a river or a lake, where the
        // neighbours are asked.
        let mut floor = SEA_LEVEL_BLOCKS;
        let beside = [(1, 0), (-1, 0), (0, 1), (0, -1)];
        if beside.iter().any(|&(dx, dz)| {
            self.geology()
                .vent_at(&self.elevation, wx + dx, wz + dz)
                .is_some()
        }) {
            return Some((0, form));
        }
        let d = self.drainage();
        let (ci, cj) = d.cell_of(wx, wz);
        let (nx, nz) = d.cells();
        let by_lake = (-1..=1).any(|dj: i64| {
            (-1..=1).any(|di: i64| {
                d.is_lake(
                    (ci as i64 + di).rem_euclid(nx as i64) as usize,
                    (cj as i64 + dj).rem_euclid(nz as i64) as usize,
                )
            })
        });
        if !by_lake && near.is_none_or(|n| n.out >= KARST_WATER_CLEAR) {
            return Some(((h - floor).clamp(0, cut), form));
        }
        for (dx, dz) in beside {
            let (x, z) = (wx + dx, wz + dz);
            let (_, n, w) = self.shaped(x, z);
            let level = wet_top(&w).max(if n.height < SEA_LEVEL_BLOCKS {
                SEA_LEVEL_BLOCKS
            } else {
                i64::MIN
            });
            if level > n.height {
                floor = floor.max(level);
            }
        }
        Some(((h - floor).clamp(0, cut), form))
    }

    /// What the last ice age's ice left at a column (M15): an end moraine
    /// or drumlins, and how many blocks they raise it; from the ice-age
    /// weight without boundary noise (the margin's contour, smooth).
    fn deposit(
        &self,
        wx: i64,
        wz: i64,
        base: elevation::Surface,
    ) -> Option<(f32, landform::Deposit)> {
        if base.height <= 0 {
            return None;
        }
        let (sea_c, precip) = self.climate().sample(wx, wz);
        let abs_s = (self.shape.latitude_sine(wz) as f32).abs();
        if !landform::ice_possible(sea_c, abs_s, base.height) {
            return None;
        }
        let ice = landform::glaciation(
            landform::ice_age_temperature(sea_c, abs_s, base.height),
            precip,
        );
        self.deposits
            .at(&self.elevation, wx, wz, ice, base.relief, base.uplift)
    }

    /// The mesa layer (M15 task 2b) on a base surface: the base, the
    /// formed surface, where on the layer, and the flash-flood weight.
    fn mesa_layer(
        &self,
        wx: i64,
        wz: i64,
        base: elevation::Surface,
        strata: &OnceCell<geology::Strata>,
    ) -> (
        elevation::Surface,
        elevation::Surface,
        Option<MesaPart>,
        f32,
    ) {
        if base.height <= landform::FLOOD_FROM_HEIGHT || !self.process_map().floodable(wx, wz) {
            return (base, base, None, 0.0);
        }
        let (sea_c, precip) = self.climate().sample(wx, wz);
        if !landform::flood_possible(sea_c, precip, base.height) {
            return (base, base, None, 0.0);
        }
        let inputs = landform::inputs_with(
            self.climate(),
            self.process_map(),
            &self.elevation,
            self.shape,
            wx,
            wz,
            base,
        );
        let flood = landform::weights(&inputs).flood;
        if flood <= 0.0 {
            return (base, base, None, 0.0);
        }
        // The base's slope, from two forward differences: only where
        // benches are cut, since each costs a full elevation sample.
        let h = base.height as f32;
        let slope = || {
            let dx = (self.elevation.height(wx + SLOPE_STEP, wz) as f32 - h) / SLOPE_STEP as f32;
            let dz = (self.elevation.height(wx, wz + SLOPE_STEP) as f32 - h) / SLOPE_STEP as f32;
            (dx * dx + dz * dz).sqrt()
        };
        // Its caprocks (M18 task 3): mesa tops and bench treads are theirs.
        let strata = strata.get_or_init(|| self.geology().strata(&self.elevation, wx, wz));
        let tops = caprock_tops(
            strata,
            self.wetness(wx, wz, base.height),
            base.height - CAP_SCAN.0,
            base.height + CAP_SCAN.1,
        );
        match self
            .mesas
            .at(&self.elevation, wx, wz, flood, h, &tops, slope)
        {
            Some((height, part)) => {
                let mut s = base;
                s.height = height.round() as i64;
                (base, s, Some(part), flood)
            }
            None => (base, base, None, flood),
        }
    }

    /// The ice process's weight at a column (M15): where ice lay in the
    /// ice age, read by the network's glacial erosion; 0 without the full
    /// weights where ice cannot have lain.
    fn ice_weight(&self, wx: i64, wz: i64, base: elevation::Surface) -> f32 {
        let (sea_c, _) = self.climate().sample(wx, wz);
        let abs_s = (self.shape.latitude_sine(wz) as f32).abs();
        if !landform::ice_possible(sea_c, abs_s, base.height) {
            return 0.0;
        }
        let inputs = landform::inputs_with(
            self.climate(),
            self.process_map(),
            &self.elevation,
            self.shape,
            wx,
            wz,
            base,
        );
        landform::weights(&inputs).ice
    }

    /// The landform a column stands on (M15), by name, for the readout:
    /// `None` where no landform layer has shaped it.
    pub fn landform(&self, wx: i64, wz: i64) -> Option<&'static str> {
        let (s, w) = self.ground(wx, wz);
        if s.sand == 0 {
            let base = self.elevation.surface(wx, wz);
            if let Some(c) = self.geology().cone(&self.elevation, wx, wz, base.height) {
                return Some(c.volcano.kind.name());
            }
            if let Some(k) = self.karst_form(wx, wz) {
                return Some(k.name());
            }
            if self.salt_dome(wx, wz, base) != 0 {
                return Some("salt dome");
            }
            if w.body == Body::Dry && !s.rock && self.ridges(wx, wz, base, w.near) >= 3 {
                return Some("dissected hills");
            }
            if let Some((_, r)) = self.rock(wx, wz, base, &OnceCell::new()) {
                return Some(r.name());
            }
            if let Some((_, d)) = self.deposit(wx, wz, base) {
                return Some(d.name());
            }
            let (_, formed, part) = self.landformed(wx, wz);
            return part
                .map(MesaPart::name)
                .or_else(|| self.bared_bed(wx, wz, formed.height));
        }
        self.dune(wx, wz, self.elevation.surface(wx, wz), w.near)
            .map(|(d, _)| d.kind.name())
    }

    /// The karst landform a column stands on (M18 task 4), if any: a
    /// tower or cone it is part of, or a doline, uvala or pavement it lies
    /// in (one whose bowl the water beside it held off still counts).
    fn karst_form(&self, wx: i64, wz: i64) -> Option<landform::KarstForm> {
        let strata = OnceCell::new();
        let base = self.elevation.surface(wx, wz);
        let (_, f, part, _) = self.landformed_in(wx, wz, &strata);
        if part.is_none() && f.rock && f.dome == 0 {
            let foot = self.stripped(wx, wz, base, &strata);
            if let Some((_, form, _)) = self.tower(wx, wz, base, foot, &strata) {
                return Some(form);
            }
        }
        let (_, s, w) = self.shaped_in(wx, wz, &strata);
        if w.body != Body::Dry
            || s.height <= 0
            || self.geology().vent_at(&self.elevation, wx, wz).is_some()
        {
            return None;
        }
        self.karst_at(wx, wz, base, &s, w.near, &strata)
            .map(|(_, f)| f)
    }

    /// The dune layer at a column, with the share of it left clear of the
    /// nearest river; `None` where wind cannot act at all.
    fn dune(
        &self,
        wx: i64,
        wz: i64,
        base: elevation::Surface,
        near: Option<Near>,
    ) -> Option<(landform::Dune, f32)> {
        let (sea_c, precip) = self.climate().sample(wx, wz);
        if !landform::wind_possible(sea_c, precip, base.height) {
            return None;
        }
        let inputs = landform::inputs_with(
            self.climate(),
            self.process_map(),
            &self.elevation,
            self.shape,
            wx,
            wz,
            base,
        );
        let wind = landform::weights(&inputs).wind;
        let clear = near.map_or(1.0, |n| {
            climate::smoothstep(DUNE_RIVER_CLEAR.0, DUNE_RIVER_CLEAR.1, n.out)
        });
        let westerly = climate::eastward_share(inputs.abs_s);
        let temp = climate::temperature_at(inputs.sea_level_c, base.height);
        let dune = self
            .dunes
            .at(&self.elevation, wx, wz, wind, inputs.abs_s, westerly, temp);
        Some((dune, clear))
    }

    /// The least discharge that builds a delta in this world: large for its
    /// world. Discharge grows with catchment area, which grows with the
    /// world's area, so a small world's largest rivers are tens of times
    /// smaller than the default world's (as M13 widened small worlds'
    /// mountain belts only where needed, `Elevation::calibrate_ranges`).
    fn delta_from(&self) -> f32 {
        let d = WorldShape::DEFAULT;
        let area = (self.shape.size_x() as f64 * self.shape.size_z() as f64)
            / (d.size_x() as f64 * d.size_z() as f64);
        DELTA_FROM_M3S * area.min(1.0) as f32
    }

    /// [`Self::ground`]'s top — its ground, or water standing on it —
    /// without wetland pools: what a pool's neighbours must stand at for it
    /// to hold.
    fn ground_without_pools(&self, wx: i64, wz: i64) -> i64 {
        let s = self.eroded_surface(wx, wz);
        let (h, water) = self.drainage().shape_column(
            wx,
            wz,
            s.height,
            |x, z, l| self.elevation.meander_warp(x, z, l),
            |x, z| self.eroded_surface(x, z).height,
        );
        let (h, water) = self.lowlands(wx, wz, h, water, false);
        // Water as high holds a pool as ground does: a river's channel
        // beside it had failed the test, leaving a strip of mud along every
        // river crossing a wetland, an outline (the owner's walk).
        h.max(wet_top(&water))
    }

    /// The flat ground beside lowland rivers (M14 task 4): wetlands where
    /// it is wet, floodplains where it is not, deltas at large mouths.
    /// Each is shaped flat at its river's level, as the river's floods and
    /// sediment make it; a wetland is waterlogged, with shallow pools.
    fn lowlands(&self, wx: i64, wz: i64, h: i64, water: Water, pools: bool) -> (i64, Water) {
        let Some(n) = water.near else {
            return (h, water);
        };
        if water.body != Body::Dry || n.out < 0.0 {
            return (h, water);
        }
        let reach = (LOWLAND_WIDTHS * n.width).max(LOWLAND_MIN_REACH);
        let pool = self.elevation.patch_noise(wx, wz) < POOL_BELOW;
        let with = |body| Water { body, ..water };
        // Flats are cut, never built: ground above `target` is lowered to
        // it — fully near the river and within a block or so above it,
        // easing out to the natural ground by `span` from the river and by
        // LOWLAND_ABOVE above it, so they meet the land without a step.
        // Ground below it is left as it is (a raised strip a block above
        // flat desert, with a step at its edge, was the owner's "raised
        // blocks around them"). Returns the ground, and whether it is flat
        // at the target — within LOWLAND_BELOW under it.
        //
        // And never below a lake standing beside it: where a river leaves
        // a lake a block below the lake's surface, a flat cut to the
        // river's level took the lake's shore away, and the lake stood a
        // block over the wetland with nothing to hold it (found when
        // milestone 16 moved the terrain under
        // `lake_shores_hold_their_water`).
        let flatten = |target: i64, span: f32| {
            let above = h - target;
            if above <= 0 {
                return (h, above >= -LOWLAND_BELOW);
            }
            let w = (1.0 - smooth(n.out / span))
                * (1.0 - smooth((above - 1) as f32 / (LOWLAND_ABOVE - 1) as f32));
            let g = (h as f32 - above as f32 * w).round() as i64;
            let g = match self
                .drainage()
                .lake_beside(wx, wz, |x, z, l| self.elevation.meander_warp(x, z, l))
            {
                Some(lake) if g < lake => lake.min(h),
                _ => g,
            };
            (g, g <= target)
        };
        // A large river's mouth on a gentle coast — low ground beside it,
        // however steeply its last reach fell: flats at sea level, the sea
        // in their pools.
        if n.mouth && n.discharge >= self.delta_from() && n.out < 2.0 * reach && h <= 3 {
            // Distributaries: the river splits across its delta in winding
            // channels — where a smooth noise crosses zero, lines that wind
            // and branch — cut below the sea, which fills them.
            let (braid, _) = self.elevation.meander_warp(wx, wz, DISTRIBUTARY_WAVELENGTH);
            let target = if braid.abs() < DISTRIBUTARY_WIDTH {
                -2
            } else if pool {
                -1
            } else {
                1
            };
            let (g, flat) = flatten(target, 2.0 * reach);
            return if flat && g >= -3 {
                (g, with(Body::Delta))
            } else {
                (g, water)
            };
        }
        if n.slope >= LOWLAND_SLOPE || n.out >= reach {
            return (h, water);
        }
        let (sea_level_c, precip) = self.climate().sample(wx, wz);
        let pet = climate::potential_evaporation(climate::temperature_at(sea_level_c, h));
        if precip >= WETLAND_HUMIDITY * pet {
            let (g, flat) = flatten(n.level, reach);
            if !flat {
                return (g, water);
            }
            // A pool only where every side stands as high as its water —
            // inside its own wetland, not beside another river's lower one.
            if pools
                && pool
                && g == n.level
                && [(1, 0), (-1, 0), (0, 1), (0, -1)]
                    .iter()
                    .all(|&(dx, dz)| self.ground_without_pools(wx + dx, wz + dz) >= n.level)
            {
                let w = Water {
                    level: n.level,
                    body: Body::Pool,
                    near: water.near,
                };
                return (n.level - 1, w);
            }
            return (g, with(Body::Wetland));
        }
        let (g, flat) = flatten(n.level + 1, reach);
        if !flat {
            return (g, water);
        }
        // Oxbow lakes: on a wide meandering river's floodplain, crescents
        // of water where old bends were cut off — short arcs of a
        // meander-scale noise's zero line — each only where every side
        // holds it, as a wetland's pool.
        if pools && n.width >= OXBOW_FROM_WIDTH && g == n.level + 1 {
            let (arc, cut) = self.elevation.meander_warp(wx, wz, 12.0 * n.width);
            if arc.abs() < OXBOW_THICKNESS
                && cut > OXBOW_ARCS
                && [(1, 0), (-1, 0), (0, 1), (0, -1)]
                    .iter()
                    .all(|&(dx, dz)| self.ground_without_pools(wx + dx, wz + dz) >= n.level)
            {
                let w = Water {
                    level: n.level,
                    body: Body::Lake,
                    near: water.near,
                };
                return (n.level - 2, w);
            }
        }
        (g, with(Body::Floodplain))
    }

    /// The elevation field cut by the erosion stage, before rivers shape
    /// it: the ground the drainage network was built on.
    pub fn eroded_surface(&self, wx: i64, wz: i64) -> elevation::Surface {
        let (base, mut s, _) = self.landformed(wx, wz);
        let cone = self.geology().cone(&self.elevation, wx, wz, base.height);
        s.height = self.erode(wx, wz, s.height, cone);
        s
    }

    /// The drainage network's cutting at a column, held off round a
    /// volcano's crater (M17 task 3): its rim must hold its lake.
    fn erode(&self, wx: i64, wz: i64, h: i64, cone: Option<geology::Cone>) -> i64 {
        let cut = self.drainage().erode(wx, wz, h);
        match cone {
            Some(c) if cut < h && c.erosion < 1.0 => {
                h - ((h - cut) as f32 * c.erosion).round() as i64
            }
            _ => cut,
        }
    }

    /// A volcano's crater or caldera lake, where its climate keeps one
    /// filled: rain at its rim at least Köppen's aridity threshold. The
    /// level is below its rim, which it stands under all the way round.
    fn crater_lake(&self, v: &geology::Volcano) -> Option<i64> {
        let level = v.lake?;
        let (sea_c, precip) = self.climate().sample(v.x, v.z);
        let t = climate::temperature_at(sea_c, v.rim() as i64);
        (precip >= biome::aridity_threshold(t)).then(|| level.floor() as i64)
    }

    /// A column's surface, climate and biome (M13): the single place they
    /// are put together, so the chunk generator, the LOD sampler and the
    /// player's readout agree on every column.
    pub fn column(&self, wx: i64, wz: i64) -> Column {
        self.column_with(wx, wz, self.ground(wx, wz))
    }

    /// [`Self::column`] for a surface and water already computed.
    fn column_with(
        &self,
        wx: i64,
        wz: i64,
        (surface, water): (elevation::Surface, Water),
    ) -> Column {
        let (sea_level_c, precip) = self.climate().sample(wx, wz);
        let mut col = biome::classify(
            surface,
            sea_level_c,
            precip,
            self.elevation.boundary_noise(wx, wz),
            self.drainage().is_coastal(wx, wz),
        );
        col.patch = self.elevation.patch_noise(wx, wz);
        col.water = water;
        col.drift = self.drift(&col, sea_level_c, wz);
        if let Some(b) = biome::water_biome(water.body, col.temperature, col.sea_level_temperature)
        {
            col.biome = b;
        }
        col
    }

    /// The block at a world position, as generated: THE per-block profile,
    /// which every chunk path must reproduce (tests compare against it).
    pub fn block_at(&self, wx: i64, wy: i64, wz: i64) -> BlockId {
        // Its chunk column's ground, as the chunk generator reads it: a
        // cliff is judged within the chunk (`cliff_mask`).
        let ground = self.column_ground(wx >> 5, wz >> 5);
        let k = ((wz & 31) * CHUNK_SIZE as i64 + (wx & 31)) as usize;
        let height = |k: usize| ground.cells[k].0.height;
        let mut g = ground.cells[k];
        let cliff = g.1.body == Body::Dry && !g.0.rock && is_cliff(k, 1, &height);
        g.0.rock |= cliff;
        let mut col = self.column_with(wx, wz, g);
        col.face = if cliff { face_depth(k, &height) } else { 0 };
        let strata = self.column_strata(&ground, wx >> 5, wz >> 5);
        let here: Vec<&caves::Shape> = self
            .column_caves(&ground, wx >> 5, wz >> 5)
            .iter()
            .collect();
        if let Some(b) =
            self.cave_block(&here, &ground.cells[k], &strata[k], (wx, wy, wz), &mut None)
        {
            return b;
        }
        let base = self.block_in(&col, wx, wy, wz, &strata[k]);
        let caves = self.column_caves(&ground, wx >> 5, wz >> 5);
        let here = self.here(&ground.cells[k], &strata[k], caves, (wx, wy, wz), base);
        ore::ore_block(
            self.column_ores(&ground, wx >> 5, wz >> 5),
            self.ores.params(),
            &here,
        )
        .or_else(|| {
            let (s, w) = &ground.cells[k];
            self.grain_block(w.body, s.height, (wx, wy, wz), base)
        })
        .unwrap_or(base)
    }

    /// The block at height `wy` of a classified column at `(x, z)` over
    /// its `strata`: the biome's profile on the bedrock, every "stone" the
    /// bed (ADR-0028 §5); where the profile bands rock (badlands, dry
    /// cliffs), the bands are the internal bedding of a clastic bed —
    /// sandstone, siltstone, shale, conglomerate — and elsewhere the bed
    /// itself.
    fn block_in(&self, col: &Column, x: i64, wy: i64, z: i64, strata: &geology::Strata) -> BlockId {
        let block = materials::block_in(col, wy, |y| {
            let rock = geology::rock_at(strata, x, y, z);
            if geology::is_clastic(rock) {
                materials::stratum_block(self.seed, y)
            } else {
                rock
            }
        });
        if block == blocks::STONE {
            geology::rock_at(strata, x, wy, z)
        } else if block == vox_core::registry::SAND
            && col.biome == biome::Biome::SandBeach
            && geology::rock_class(strata.rock(col.surface.height)) == geology::RockClass::Volcanic
        {
            // A beach worn from lava is black (Hawaii's, Iceland's).
            vox_core::registry::BLACK_SAND
        } else if matches!(
            block,
            vox_core::registry::GRAVEL
                | vox_core::registry::RIVER_GRAVEL
                | vox_core::registry::TILL
        ) && geology::cobble(x, wy, z)
        {
            vox_core::registry::CHERT
        } else {
            block
        }
    }

    /// The drift on a classified column (M16 task 5, [`biome::Drift`]):
    /// till where the last ice age's ice lay, loess on the dry grasslands
    /// beyond it and at the deserts' edges.
    fn drift(&self, col: &Column, sea_level_c: f32, z: i64) -> biome::Drift {
        let h = col.surface.height;
        if h <= 0 || col.water.body != Body::Dry {
            return biome::Drift::None;
        }
        let abs_s = (self.shape.latitude_sine(z) as f32).abs();
        let ice = landform::glaciation(
            landform::ice_age_temperature(sea_level_c, abs_s, h),
            col.precipitation,
        );
        if ice >= TILL_FROM {
            return biome::Drift::Till;
        }
        let grassland = matches!(
            col.biome,
            biome::Biome::TemperateGrassland | biome::Biome::HotSteppe
        );
        let aridity = col.precipitation / biome::aridity_threshold(col.temperature);
        if grassland && (ice >= LOESS_FROM || (LOESS_ARIDITY.0..LOESS_ARIDITY.1).contains(&aridity))
        {
            biome::Drift::Loess
        } else {
            biome::Drift::None
        }
    }

    /// The size of the world this generator makes.
    pub fn shape(&self) -> WorldShape {
        self.shape
    }

    /// The base elevation field, before the erosion stage
    /// [`Self::surface`] adds. Exposed so callers can query individual
    /// stages (debug views, tuning, climate) without duplicating the
    /// composition.
    pub fn elevation(&self) -> &Elevation {
        &self.elevation
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// Surface height (the Y of the topmost solid/grass block) at world
    /// column (wx, wz), which may be on any lap of the world. See
    /// [`Self::surface`].
    ///
    /// Independent of Y and of chunk boundaries — two chunks stacked
    /// vertically compute the same surface for the same column, which is
    /// what keeps cubic chunks seamless.
    pub fn surface_height(&self, wx: i64, wz: i64) -> i64 {
        self.surface(wx, wz).height
    }

    /// The inclusive chunk-Y span of the terrain surface across one chunk
    /// column `(cx, cz)` — the layers that streaming keeps around the ground
    /// and the rivers and lakes standing on it.
    ///
    /// Sampled at the column's four corners and its centre rather than one
    /// point: a 32-block-wide column can hold a cliff, and a single sample
    /// would load its top and leave a hole down the face. Five samples, not
    /// 1 024, because the streamer calls this for every column in its disc
    /// every frame; the margins around the span absorb what they miss.
    ///
    /// The one sampler: the streamer, the first-mesh gate and LOD coverage
    /// all judge residency from it, and they must agree to the layer.
    pub fn surface_span_chunks(&self, cx: i64, cz: i64) -> (i64, i64) {
        let s = CHUNK_SIZE as i64;
        let (bx, bz) = (cx * s, cz * s);
        let e = s - 1;
        let mut lo = i64::MAX;
        let mut hi = i64::MIN;
        for (ox, oz) in [(0, 0), (e, 0), (0, e), (e, e), (e / 2, e / 2)] {
            // Standing water counts as surface (M14): a lake's surface is
            // tens of blocks above its bed, in layers the ground alone would
            // never load.
            let (s, w) = self.ground(bx + ox, bz + oz);
            lo = lo.min(s.height);
            hi = hi.max(s.height).max(wet_top(&w));
        }
        (lo.div_euclid(s), hi.div_euclid(s))
    }

    /// Generate the chunk at `pos` independently. Empty (all-air) chunks —
    /// the common case far above the surface — return a uniform chunk for
    /// free (no per-voxel work, O(1) storage).
    pub fn generate_chunk(&self, pos: ChunkPos) -> Chunk {
        let mut chunk = self.generate_uncarved(pos);
        self.mineralize(pos, &mut chunk);
        self.lay_grains(pos, &mut chunk);
        self.carve(pos, &mut chunk);
        chunk
    }

    /// [`Self::generate_chunk`] before its caves are carved.
    fn generate_uncarved(&self, pos: ChunkPos) -> Chunk {
        let origin = pos.origin();
        let chunk_min_y = origin.y;
        let chunk_max_y = origin.y + CHUNK_SIZE as i64 - 1;

        // Fast rejection: the surface range over this chunk's columns, which
        // every chunk of the stack shares ([`GroundCache`]). If the whole
        // chunk is above the highest surface, it's all air (or sea); if
        // wholly below every column's surface profile, all stone.
        let ground = self.column_ground(pos.x, pos.z);
        let surfaces = &ground.cells;
        let max_surface = ground.max_surface;

        // Wholly above the ground: sky, or open sea below its surface layer
        // (which can freeze, so the chunk holding it is never uniform).
        if chunk_min_y > max_surface {
            if chunk_min_y > SEA_LEVEL_BLOCKS {
                return Chunk::filled(blocks::AIR);
            }
            if chunk_max_y < SEA_LEVEL_BLOCKS {
                // Open ocean between the seabed and the surface — most of an
                // ocean's volume, generated without a single column classified.
                return Chunk::filled(blocks::WATER);
            }
        }
        // Wholly below every surface profile: the columns' rock
        // (`materials`' promise of stone, made rock — ADR-0028 §5). One
        // rock throughout when no bed boundary crosses the chunk, as most
        // flat beds thicker than a chunk do.
        if chunk_max_y <= ground.min_profile {
            return rock_chunk(
                self.column_strata(&ground, pos.x, pos.z),
                origin.x,
                chunk_min_y,
                origin.z,
            );
        }

        // Mixed chunk: fill per column, classifying a column only where this
        // chunk meets its profile or its sea surface. Elsewhere it is stone
        // below the profile and air or water above, whatever the biome.
        let mut chunk = Chunk::new_air();
        let mut any_air = false;
        let height = |k: usize| surfaces[k].0.height;
        let cliffs = cliff_mask(1, height);
        for lz in 0..CHUNK_SIZE as u8 {
            for lx in 0..CHUNK_SIZE as u8 {
                let k = lz as usize * CHUNK_SIZE + lx as usize;
                let mut g = surfaces[k];
                // A cliff's face is classified all the way down it; a dome's
                // or a tor's rock (the landform's own) is granite, no face.
                let cliff = cliffs[k] && g.1.body == Body::Dry && !g.0.rock;
                g.0.rock |= cliff;
                let face = if cliff { face_depth(k, &height) } else { 0 };
                let (wx, wz) = (origin.x + lx as i64, origin.z + lz as i64);
                let h = g.0.height;
                let profile_lo = h - materials::profile_depth(&g.0).max(face) + 1;
                let touches_profile = chunk_max_y >= profile_lo && chunk_min_y <= h;
                let touches_sea_surface =
                    h < SEA_LEVEL_BLOCKS && (chunk_min_y..=chunk_max_y).contains(&SEA_LEVEL_BLOCKS);
                let touches_water =
                    wet_top(&g.1) > h && chunk_max_y > h && chunk_min_y <= g.1.level;
                let col = (touches_profile || touches_sea_surface || touches_water).then(|| {
                    let mut c = self.column_with(wx, wz, g);
                    c.face = face;
                    c
                });
                for ly in 0..CHUNK_SIZE as u8 {
                    let wy = chunk_min_y + ly as i64;
                    let block = match &col {
                        Some(c) => {
                            let strata = self.column_strata(&ground, pos.x, pos.z);
                            self.block_in(c, wx, wy, wz, &strata[k])
                        }
                        None if wy < profile_lo => {
                            let strata = self.column_strata(&ground, pos.x, pos.z);
                            geology::rock_at(&strata[k], wx, wy, wz)
                        }
                        None if wy <= SEA_LEVEL_BLOCKS => blocks::WATER,
                        None => blocks::AIR,
                    };
                    if block.is_air() {
                        any_air = true;
                    } else {
                        chunk.set(LocalPos::new(lx, ly, lz), block);
                    }
                }
            }
        }
        // Built from air, a chunk with none left keeps air in its palette:
        // drop it, so buried rock and soil are known opaque from the
        // palette (the mesher's and the lighting's shortcuts, ADR-0028).
        if !any_air {
            chunk.compact();
        }
        // The chunk was built with set(), which marks it modified; but this
        // IS the canonical generated state, so clear the flag. Only later
        // edits should mark it modified (and thus needing a save).
        chunk.mark_unmodified();
        chunk
    }

    /// Build the 32x32 **heightfield** for a coarse LOD node: the surface
    /// height of each coarse column, sampled straight from the seed without
    /// generating any full-resolution chunks.
    ///
    /// Each cell takes the MINIMUM of the surface heights it samples, so it
    /// errs downward. How many it samples is `sampling`:
    ///
    /// - [`LodSampling::Exact`] reads every column of the cell, so the cell
    ///   never rises above the real surface anywhere in it. Required where LOD
    ///   can overlap full-resolution terrain, which it underlaps: an overshoot
    ///   there pokes up through real ground (ADR-0008's never-exceed contract).
    /// - [`LodSampling::Sparse`] reads a 4x4 grid, 16 columns per cell at any
    ///   stride, so a node costs the same at stride 32 as at stride 4. It can
    ///   sit a little above a narrow dip it missed — invisible from a level
    ///   that never meets full-res, and the reason distant levels are cheap
    ///   (ADR-0008, M10 amendment). At strides of 4 or less it reads every
    ///   column anyway and equals `Exact`.
    ///
    /// Feed the result to `vox_mesh::mesh_lod_heightfield`. Unlike the voxel
    /// path this preserves EXACT vertical detail — the reason distant terrain
    /// reads as terrain rather than stacked terraces.
    pub fn lod_heightfield(
        &self,
        origin_x: i64,
        origin_z: i64,
        h_stride: i64,
        sampling: LodSampling,
    ) -> Vec<i32> {
        debug_assert!(h_stride >= 1);
        let n = CHUNK_SIZE as i64;
        let probes = match sampling {
            LodSampling::Exact => h_stride,
            LodSampling::Sparse => h_stride.min(LOD_SPARSE_PROBES),
        };
        let step = h_stride / probes;
        let mut out = vec![0i32; (n * n) as usize];
        for cz in 0..n {
            for cx in 0..n {
                let bx = origin_x + cx * h_stride;
                let bz = origin_z + cz * h_stride;
                let mut h = i64::MAX;
                for pz in 0..probes {
                    for px in 0..probes {
                        h = h.min(self.surface_height(bx + px * step, bz + pz * step));
                    }
                }
                out[(cz * n + cx) as usize] = h as i32;
            }
        }
        out
    }
    /// [`Self::lod_heightfield`] with each cell's top block (M13), for
    /// `vox_mesh::mesh_lod_cells`: what full resolution shows at the column
    /// that sets the cell's height — its lowest sample — classified exactly
    /// as the chunk generator classifies it, so a distant desert is sand, an
    /// ice cap snow, a seabed mud, sand or gravel.
    ///
    /// And each cell's water (M14), for `vox_mesh::mesh_lod_cells`: the top
    /// block of the water standing on that same lowest column — a river's,
    /// a lake's, the sea's — or `i32::MIN` (`vox_mesh::LOD_DRY`) for none;
    /// and whether that water is frozen at its top (a polar sea, a frozen
    /// lake). Frozen water keeps its bed under it, and its ice is drawn
    /// translucent (ADR-0027); until 2026-12 the cell rose to an ice cap.
    pub fn lod_surface(
        &self,
        origin_x: i64,
        origin_z: i64,
        h_stride: i64,
        sampling: LodSampling,
    ) -> LodSurface {
        debug_assert!(h_stride >= 1);
        let n = CHUNK_SIZE as i64;
        let probes = match sampling {
            LodSampling::Exact => h_stride,
            LodSampling::Sparse => h_stride.min(LOD_SPARSE_PROBES),
        };
        let step = h_stride / probes;
        let mut heights = vec![0i32; (n * n) as usize];
        let mut tops = vec![blocks::AIR; (n * n) as usize];
        let mut water = vec![vox_mesh_dry(); (n * n) as usize];
        let mut frozen = vec![false; (n * n) as usize];
        let mut beds = vec![[(i32::MIN, blocks::AIR); LOD_BEDS]; (n * n) as usize];
        let mut samples = Vec::with_capacity((n * n) as usize);
        let mut kept = Vec::with_capacity((n * n) as usize);
        for cz in 0..n {
            for cx in 0..n {
                let bx = origin_x + cx * h_stride;
                let bz = origin_z + cz * h_stride;
                // The lowest sample, kept with its surface so the column is
                // classified without computing it twice.
                let mut lowest = (i64::MAX, 0, 0, None);
                let mut lowest_strata = OnceCell::new();
                for pz in 0..probes {
                    for px in 0..probes {
                        let (x, z) = (bx + px * step, bz + pz * step);
                        let strata = OnceCell::new();
                        let g = self.ground_in(x, z, &strata);
                        if g.0.height < lowest.0 {
                            lowest = (g.0.height, x, z, Some(g));
                            lowest_strata = strata;
                        }
                    }
                }
                samples.push(lowest);
                kept.push(lowest_strata);
            }
        }
        // Cliffs as full resolution finds them, at this stride.
        let cliffs = cliff_mask(h_stride, |k| samples[k].0);
        let node_ores: OnceCell<Vec<ore::Deposit>> = OnceCell::new();
        for cz in 0..n {
            for cx in 0..n {
                let at = (cz * n + cx) as usize;
                let (h, x, z, s) = samples[at];
                let mut s = s.expect("at least one sample");
                // Bare as the chunk's ground cells have it, before a cliff
                // is judged (the chunk path judges cliffs on its own).
                let bare = s.0.rock || s.0.crust_depth > 0;
                let cliff = cliffs[at] && s.1.body == Body::Dry && !s.0.rock;
                s.0.rock |= cliff;
                let mut col = self.column_with(x, z, s);
                // As the chunk generator does, at this stride.
                col.face = if cliff {
                    face_depth(at, &|k: usize| samples[k].0)
                } else {
                    0
                };
                let wet = wet_top(&col.water);
                heights[at] = h as i32;
                // Bare rock is its bed's (ADR-0028 §5), as near.
                let strata = kept[at].get_or_init(|| self.geology().strata(&self.elevation, x, z));
                tops[at] = self.block_in(&col, x, h, z, strata);
                // An indicator at the ground is the top, as near (ADR-0032
                // §6); past a few blocks a stride no longer sees one.
                if h_stride <= ORE_TOP_STRIDE {
                    let ores = node_ores.get_or_init(|| {
                        let span = n * h_stride;
                        self.ores
                            .near(self, origin_x, origin_z, origin_x + span, origin_z + span)
                    });
                    // No cave's walls reach the ground (ADR-0032 §6: what an
                    // indicator is, the LOD sees without the caves).
                    let mut here =
                        self.here(&(col.surface, col.water), strata, &[], (x, h, z), tops[at]);
                    here.bare = bare;
                    if let Some(b) = ore::ore_block(ores, self.ores.params(), &here) {
                        tops[at] = b;
                    } else if let Some(b) = self.grain_block(col.water.body, h, (x, h, z), tops[at])
                    {
                        tops[at] = b;
                    }
                }
                // A bare-rock cell's walls show the beds it cuts.
                if geology::rock_class(tops[at]) != geology::RockClass::Other {
                    let dome = (col.surface.dome > 0 && col.face == 0)
                        .then(|| h - materials::profile_depth(&col.surface));
                    beds[at] = lod_beds(h, dome, strata);
                }
                // Frozen water keeps its bed (ADR-0027): the cell is water
                // like any other, marked frozen, and the LOD draws its ice
                // translucent over the seabed, as full resolution does. Sea
                // ice is on the sea: a polar-sea column whose ground stands
                // at sea level has no water to freeze.
                if wet > h {
                    water[at] = wet as i32; // a river's or a lake's (M14)
                    frozen[at] = self.block_in(&col, x, wet, z, strata) == vox_core::registry::ICE;
                } else if h < SEA_LEVEL_BLOCKS {
                    water[at] = SEA_LEVEL_BLOCKS as i32;
                    frozen[at] = col.biome == biome::Biome::PolarSea;
                }
            }
        }
        (heights, tops, water, frozen, beds)
    }
}

/// Whether the bed at height `y` of a column is a caprock (M18 task 3,
/// ADR-0030 §4 as amended): resistant itself, or at most
/// [`CAPROCK_RATIO`] as erodible as the bed under it, and at least
/// [`CAP_MIN`] thick, in the column's wetness (read at its base ground, so
/// one column's beds are judged alike at every height). Sandstone over shale caps a mesa (Monument Valley's De Chelly
/// over the Organ Rock) though neither is resistant on its own.
#[cfg(test)]
fn caprock_at(strata: &geology::Strata, wet: f32, y: i64) -> bool {
    let mut runs = Vec::with_capacity(2);
    strata.runs(y - CAP_LOOK, y, |low, _, rock| {
        runs.push((low, geology::erodibility(rock, wet)));
    });
    let Some(&(low, e)) = runs.first() else {
        return false;
    };
    y - low + 1 >= CAP_MIN
        && (e <= drainage::RESISTANT || (runs.len() > 1 && e <= CAPROCK_RATIO * runs[1].1))
}

/// The tops of the caprock beds of a column between `lo` and `hi`,
/// highest first, each at least [`CAP_MIN`] thick: where M15's mesa tops
/// and bench treads may lie (M18 task 3). A bed that runs on above `hi`
/// has no top here.
/// The run of carbonate beds (limestone, dolostone, chalk, marble, one
/// on another) holding height `y` of a column, bottom and top, if `y` is
/// in carbonate; read [`TOWER_SCAN`] blocks either way.
fn carbonate_run(strata: &geology::Strata, y: i64) -> Option<(i64, i64)> {
    let mut beds = Vec::new();
    strata.runs(y - TOWER_SCAN, y + TOWER_SCAN, |low, high, rock| {
        beds.push((low, high, geology::is_carbonate(rock)));
    });
    // Top down: find the bed holding y, then widen over its carbonate
    // neighbours.
    let k = beds
        .iter()
        .position(|&(low, high, _)| low <= y && y <= high)?;
    if !beds[k].2 {
        return None;
    }
    let mut top = k;
    while top > 0 && beds[top - 1].2 {
        top -= 1;
    }
    let mut bottom = k;
    while bottom + 1 < beds.len() && beds[bottom + 1].2 {
        bottom += 1;
    }
    Some((beds[bottom].0, beds[top].1))
}

fn caprock_tops(strata: &geology::Strata, wet: f32, lo: i64, hi: i64) -> Vec<i64> {
    let mut tops = Vec::new();
    let mut above: Option<(i64, i64, f32)> = None;
    strata.runs(lo - CAP_LOOK, hi + 1, |low, high, rock| {
        let e = geology::erodibility(rock, wet);
        if let Some((a_low, a_high, a_e)) = above
            && a_high <= hi
            && a_high >= lo
            && a_high - a_low + 1 >= CAP_MIN
            && (a_e <= drainage::RESISTANT || a_e <= CAPROCK_RATIO * e)
        {
            tops.push(a_high);
        }
        above = Some((low, high, e));
    });
    tops
}

/// Rock that weathers into inselbergs and tors (ADR-0030 §4): plutonic,
/// or high-grade metamorphic — massive, jointed, with no bedding to strip.
fn bornhardt_rock(rock: BlockId) -> bool {
    use vox_core::registry as r;
    geology::rock_class(rock) == geology::RockClass::Plutonic
        || matches!(rock, r::GNEISS | r::MIGMATITE | r::AMPHIBOLITE)
}

/// An LOD node's cells as [`Generator::lod_surface`] samples them: each
/// cell's ground height, top block, water level (`i32::MIN` where dry),
/// whether that water is frozen, and its beds.
pub type LodSurface = (Vec<i32>, Vec<BlockId>, Vec<i32>, Vec<bool>, Vec<LodBeds>);

/// How many beds an LOD cell's walls show: `vox_mesh::LOD_BEDS`, which
/// this crate does not depend on (the arrays are the same type).
pub const LOD_BEDS: usize = 8;

/// A cell's beds from its top down, as `vox_mesh::LodBeds`: `(bottom,
/// block)`, the last in use going down for ever, unused `(i32::MIN, AIR)`.
pub type LodBeds = [(i32, BlockId); LOD_BEDS];

/// How deep below a cell's top its beds are listed: deeper than any cliff
/// the LOD draws.
const LOD_BED_DEPTH: i64 = 1_024;

/// The beds a bare-rock LOD cell's walls show below its top `top`: a
/// dome's granite down to `dome` if it is one, then the column's strata
/// (without chalk's flint, too small to see).
fn lod_beds(top: i64, dome: Option<i64>, strata: &geology::Strata) -> LodBeds {
    let mut beds = [(i32::MIN, blocks::AIR); LOD_BEDS];
    let mut k = 0;
    let mut hi = top;
    if let Some(floor) = dome {
        beds[0] = (floor as i32, vox_core::registry::GRANITE);
        k = 1;
        hi = floor;
    }
    strata.runs(top - LOD_BED_DEPTH, hi, |low, _, rock| {
        // A granite's shell is mostly granite, its pegmatite in pods too
        // small for the distance to show (`geology::rock_at`).
        let rock = if rock == vox_core::registry::PEGMATITE {
            vox_core::registry::GRANITE
        } else {
            rock
        };
        if k < LOD_BEDS {
            if k > 0 && beds[k - 1].1 == rock {
                beds[k - 1].0 = low as i32 - 1;
            } else {
                beds[k] = (low as i32 - 1, rock);
                k += 1;
            }
        }
    });
    if k > 0 {
        beds[k - 1].0 = i32::MIN;
    }
    beds
}

/// A chunk wholly in rock: its columns' strata over `y0..y0 + 32`. Uniform
/// when every column is one rock there; otherwise filled by runs down each
/// column, over the first column's top rock.
fn rock_chunk(strata: &[geology::Strata], x0: i64, y0: i64, z0: i64) -> Chunk {
    let n = CHUNK_SIZE as i64;
    let y1 = y0 + n - 1;
    if let Some(rock) = strata[0].uniform(y0, y1)
        && strata.iter().all(|s| s.uniform(y0, y1) == Some(rock))
    {
        return Chunk::filled(rock);
    }
    let base = strata[0].rock(y1);
    let mut chunk = Chunk::filled(base);
    for (k, column) in strata.iter().enumerate() {
        let (lx, lz) = (k as i64 % n, k as i64 / n);
        let (x, z) = (x0 + lx, z0 + lz);
        column.runs(y0, y1, |low, high, rock| {
            let speckled = geology::speckled(rock);
            for y in low..=high {
                let block = if speckled {
                    geology::rock_at(column, x, y, z)
                } else {
                    rock
                };
                if block != base {
                    chunk.set(LocalPos::new(lx as u8, (y - y0) as u8, lz as u8), block);
                }
            }
        });
    }
    chunk.mark_unmodified();
    chunk
}

#[cfg(test)]
mod tests {
    use super::*;
    use rayon::prelude::*;
    use vox_core::WorldPos;

    /// THE invariant: same seed + same position → byte-identical chunk.
    #[test]
    fn generation_is_deterministic() {
        let worldgen = Generator::new(0x0007_E22A_C0DE, WorldShape::DEFAULT);
        let pos = ChunkPos::new(3, 0, -2);
        let a = worldgen.generate_chunk(pos);
        let b = worldgen.generate_chunk(pos);
        for p in LocalPos::iter() {
            assert_eq!(a.get(p), b.get(p), "nondeterministic at {p:?}");
        }
    }

    /// The water table obeys the checklist (M19 criterion 3): where water
    /// stands it is the water's level (the sea's included); elsewhere it is
    /// below the ground;
    /// it lies deeper under high ground than low, and nearer its base
    /// level under aquifers than under aquitards.
    #[test]
    fn the_water_table_follows_the_ground() {
        for seed in [0x7e22ac0de_u64, 0x51DE_0001] {
            let g = Generator::new(seed, WorldShape::DEFAULT);
            let d = g.drainage();
            let step = g.shape().size_x() / 160;
            let samples: Vec<(i64, i64, i64, i64, bool)> = (0..160 * 160i64)
                .into_par_iter()
                .filter_map(|k| {
                    let (x, z) = ((k % 160) * step + 11, (k / 160) * step + 5);
                    let (s, water) = g.ground(x, z);
                    let t = g.water_table(x, z);
                    let wet = wet_top(&water);
                    if wet != i64::MIN {
                        assert_eq!(t, wet, "({x}, {z}): the table is the water's level");
                        return None;
                    }
                    if s.height < SEA_LEVEL_BLOCKS {
                        assert_eq!(t, SEA_LEVEL_BLOCKS, "({x}, {z}): under the sea, its level");
                        return None;
                    }
                    assert!(
                        t < s.height,
                        "({x}, {z}): table {t} over ground {}",
                        s.height
                    );
                    if s.height <= SEA_LEVEL_BLOCKS {
                        return None;
                    }
                    let (i, j) = d.cell_of(x, z);
                    let base = g.groundwater().base(i, j);
                    let rock = g.units(x, z).at(s.height).rock;
                    Some((
                        s.height,
                        t,
                        base,
                        s.height - t,
                        groundwater::permeable(rock),
                    ))
                })
                .collect();
            // Deeper under high ground: the depth of the table where the
            // ground stands highest over its base level, against the lowest.
            let mut by_rise: Vec<(i64, i64)> = samples
                .iter()
                .map(|&(h, _, b, depth, _)| (h - b, depth))
                .collect();
            by_rise.sort_unstable();
            let q = by_rise.len() / 4;
            let mean =
                |v: &[(i64, i64)]| v.iter().map(|p| p.1 as f64).sum::<f64>() / v.len() as f64;
            let (low, high) = (mean(&by_rise[..q]), mean(&by_rise[by_rise.len() - q..]));
            // Nearer its base under aquifers: how far up from the base level
            // toward the ground the table stands.
            let share = |open: bool| {
                let v: Vec<f64> = samples
                    .iter()
                    .filter(|s| s.4 == open && s.0 - s.2 > 20)
                    .map(|&(h, t, b, _, _)| (t - b) as f64 / (h - b) as f64)
                    .collect();
                (v.iter().sum::<f64>() / v.len().max(1) as f64, v.len())
            };
            let (open, tight) = (share(true), share(false));
            eprintln!(
                "{seed:#x}: {} dry land columns; table {low:.0} down under the lowest quarter, {high:.0} under the highest; up {:.2} of the way under aquifers ({}), {:.2} under aquitards ({})",
                samples.len(),
                open.0,
                open.1,
                tight.0,
                tight.1
            );
            assert!(
                high > 3.0 * low.max(1.0),
                "{seed:#x}: {low:.0} against {high:.0}"
            );
            assert!(open.1 > 100 && tight.1 > 100);
            assert!(
                open.0 + 0.15 < tight.0,
                "{seed:#x}: {:.2} against {:.2}",
                open.0,
                tight.0
            );
        }
    }

    /// A beach worn from lava is black sand, and only such a beach (M17
    /// task 3): a sandy beach's top is black where its bedrock is
    /// volcanic.
    #[test]
    fn volcanic_beaches_are_black() {
        // Beaches are a few blocks wide and black ones few: a grid this
        // fine finds enough that one beach more or less is no verdict
        // (400 found 4 at version 35, 3 at 36, where a rift's dropped
        // floor put its lake beds under a beach that had stood on basalt).
        const N: i64 = 640;
        let (mut black, mut pale) = (0, 0);
        for seed in [0x7e22ac0de_u64, 0x51DE_0001, 0x0BAD_5EED] {
            let g = Generator::new(seed, WorldShape::DEFAULT);
            let step = g.shape().size_x() / N;
            for k in 0..N * N {
                let (x, z) = ((k % N) * step + 3, (k / N) * step + 7);
                let col = g.column(x, z);
                if col.biome != biome::Biome::SandBeach || col.water.body != Body::Dry {
                    continue;
                }
                let h = col.surface.height;
                let top = g.block_at(x, h, z);
                let volcanic =
                    geology::rock_class(g.units(x, z).at(h).rock) == geology::RockClass::Volcanic;
                if volcanic {
                    black += 1;
                    assert_eq!(top, vox_core::registry::BLACK_SAND, "({x}, {z})");
                } else {
                    pale += 1;
                    assert_ne!(top, vox_core::registry::BLACK_SAND, "({x}, {z})");
                }
            }
        }
        eprintln!("{black} black beaches, {pale} pale");
        // Beaches are a few blocks wide: a coarse grid finds few of them.
        assert!(black >= 4 && pale >= 40, "{black} black, {pale} pale");
    }

    /// A crater or caldera lake holds its water within its rim (M17
    /// criterion 5): every column of it has, on each side, the same lake
    /// or ground at least as high as its surface. And a volcano's crater
    /// has no water from the drainage network.
    #[test]
    fn crater_lakes_hold_their_water() {
        let (mut lakes, mut checked) = (0, 0);
        for seed in [0x7e22ac0de_u64, 0x51DE_0001, 0x0BAD_5EED] {
            let g = Generator::new(seed, WorldShape::DEFAULT);
            for v in g.geology().all_volcanoes(g.elevation()) {
                let Some(level) = g.crater_lake(&v) else {
                    continue;
                };
                lakes += 1;
                if lakes > 30 {
                    break;
                }
                let r = v.crater as i64 + 2;
                let step = (r / 40).max(1) as usize;
                for dz in (-r..=r).step_by(step) {
                    for dx in (-r..=r).step_by(step) {
                        let (x, z) = (v.x + dx, v.z + dz);
                        let (s, w) = g.ground(x, z);
                        if w.body != Body::Lake || w.level != level {
                            continue;
                        }
                        checked += 1;
                        assert!(s.height < level, "({x}, {z})");
                        for (ox, oz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                            let (sn, wn) = g.ground(x + ox, z + oz);
                            assert!(
                                (wn.body == Body::Lake && wn.level == level) || sn.height >= level,
                                "({x}, {z}) {:?}: the lake at {level} leaks past ({}, {}) at {}",
                                v.kind,
                                x + ox,
                                z + oz,
                                sn.height
                            );
                        }
                    }
                }
            }
        }
        eprintln!("{lakes} crater lakes, {checked} columns checked");
        assert!(
            lakes >= 5 && checked > 500,
            "{lakes} lakes, {checked} columns"
        );
    }

    /// Contact springs (M19 criterion 6): each is a pool a block deep on a
    /// valley side, held on every side by its rim, whose floor is an
    /// aquitard with an aquifer's base within reach above it upslope; the
    /// water table at the pool is its level.
    #[test]
    fn contact_springs_sit_on_their_contact() {
        let g = Generator::new(0x0007_E22A_C0DE, WorldShape::DEFAULT);
        let mut springs = 0;
        for site in g.seeps.sites_in(0, 0, 40_000, 40_000) {
            let Some(level) = g.seep_level(site) else {
                continue;
            };
            springs += 1;
            let reach = site.radius + 1.5;
            let r = reach.ceil() as i64;
            let mut top = (i64::MIN, 0, 0);
            for dz in -r..=r {
                for dx in -r..=r {
                    let d = (dx as f64).hypot(dz as f64);
                    let (x, z) = (site.x + dx, site.z + dz);
                    let (s, w) = g.ground(x, z);
                    if d <= site.radius {
                        assert_eq!(w.body, Body::Spring, "({x}, {z})");
                        assert_eq!((w.level, s.height), (level, level - 1), "({x}, {z})");
                        assert_eq!(g.water_table(x, z), level, "({x}, {z})");
                        for (ox, oz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                            let (n, nw) = g.ground(x + ox, z + oz);
                            assert!(
                                n.height >= level || (nw.body == Body::Spring && nw.level == level),
                                "({x}, {z}) pool not held toward ({}, {})",
                                x + ox,
                                z + oz
                            );
                        }
                    } else if d <= reach && s.height > top.0 {
                        top = (s.height, x, z);
                    }
                }
            }
            assert!(top.0 - level >= SEEP_SLOPE, "{site:?}: not a valley side");
            let units = g.geology().units(&g.elevation, top.1, top.2);
            let floor = units.at(level - 1).rock;
            assert!(!groundwater::permeable(floor), "{site:?}: floor {floor:?}");
            assert!(
                (level..=level + SEEP_CONTACT)
                    .find(|&y| units.at(y).rock != floor)
                    .is_some_and(|y| groundwater::permeable(units.at(y).rock)),
                "{site:?}: no aquifer on the floor"
            );
        }
        eprintln!("{springs} contact springs");
        assert!(springs >= 100, "{springs} contact springs");
    }

    /// A hot spring's pool and its terraces' pools are held on every side
    /// (M17 task 4): by ground at their level or above, or by the same
    /// spring's water; and the pools and the apron are the spring's
    /// deposit, a fumarole's ground sulphur.
    #[test]
    fn hot_springs_hold_their_water() {
        use vox_core::registry as r;
        let (mut springs, mut pools, mut crust) = (0, 0, 0);
        for seed in [0x7e22ac0de_u64, 0x51DE_0001, 0x0BAD_5EED] {
            let g = Generator::new(seed, WorldShape::DEFAULT);
            for v in g.geology().all_vents(g.elevation()) {
                let reach = v.reach.ceil() as i64 + 1;
                let mut any = false;
                for dz in -reach..=reach {
                    for dx in -reach..=reach {
                        let (x, z) = (v.x + dx, v.z + dz);
                        let (s, w) = g.ground(x, z);
                        if s.crust_depth == 0 {
                            continue;
                        }
                        let top = g.block_at(x, s.height, z);
                        assert!(
                            top == r::TRAVERTINE || top == r::SINTER || top == r::SULPHUR,
                            "({x}, {z}) top {top:?}"
                        );
                        crust += 1;
                        if w.body != Body::Spring {
                            continue;
                        }
                        any = true;
                        pools += 1;
                        assert!(s.height < w.level, "({x}, {z})");
                        assert_eq!(g.block_at(x, w.level, z), r::WATER, "({x}, {z})");
                        for (ox, oz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                            let (sn, wn) = g.ground(x + ox, z + oz);
                            assert!(
                                (wn.body == Body::Spring && wn.level == w.level)
                                    || sn.height >= w.level,
                                "({x}, {z}): the pool at {} leaks past ({}, {}) at {} {:?}",
                                w.level,
                                x + ox,
                                z + oz,
                                sn.height,
                                wn.body
                            );
                        }
                    }
                }
                springs += usize::from(any);
            }
        }
        eprintln!("{springs} springs with water, {pools} pool columns, {crust} crust columns");
        assert!(
            springs >= 20 && pools > 200,
            "{springs} springs, {pools} pools"
        );
    }

    /// A granite's pegmatite pods are the same block in a chunk made
    /// wholly of rock as in [`Generator::block_at`] (M17 task 2: the rock
    /// chunk had varied only chalk's blocks).
    #[test]
    fn pegmatite_pods_in_every_chunk_path() {
        let g = Generator::new(0x7e22ac0de, WorldShape::DEFAULT);
        let step = g.shape().size_x() / 200;
        let (x, z, y) = (0..200 * 200)
            .map(|k| ((k % 200) * step + 5, (k / 200) * step + 9))
            .find_map(|(x, z)| {
                let units = g.units(x, z);
                let k = (0..units.len)
                    .find(|&k| units.unit[k].rock == vox_core::registry::PEGMATITE)?;
                let y = units.bottom[k] + 2;
                (y < g.surface_height(x, z) - 80).then_some((x, z, y))
            })
            .expect("a buried pegmatite shell");
        let pos = ChunkPos::new(x >> 5, y >> 5, z >> 5);
        let chunk = g.generate_chunk(pos);
        let (mut pods, mut granite) = (0, 0);
        for p in LocalPos::iter() {
            let (wx, wy, wz) = (
                (pos.x << 5) + i64::from(p.x()),
                (pos.y << 5) + i64::from(p.y()),
                (pos.z << 5) + i64::from(p.z()),
            );
            let want = g.block_at(wx, wy, wz);
            assert_eq!(chunk.get(p), want, "({wx}, {wy}, {wz})");
            pods += usize::from(want == vox_core::registry::PEGMATITE);
            granite += usize::from(want == vox_core::registry::GRANITE);
        }
        assert!(
            pods > 0 && granite > pods,
            "{pods} pods in {granite} granite"
        );
    }

    /// A generator sharing `g`'s stage-1 maps but remembering no ground:
    /// what any chunk generates as when it is the first of its column.
    fn cold(g: &Generator) -> Generator {
        Generator {
            grounds: Arc::new(GroundCache::default()),
            ..g.clone()
        }
    }

    /// The ground cache is only a cache (CLAUDE.md: any chunk generates
    /// alone, in any order). Chunks generated through a warm cache — their
    /// column's ground remembered from another chunk of the stack, evicted
    /// and recomputed, visited in either order — are byte-identical to the
    /// same chunks generated cold.
    #[test]
    fn the_ground_cache_never_changes_a_chunk() {
        let shape = WorldShape::new(32_768, 32_768).unwrap();
        let warm = Generator::new(0x00C0_FFEE, shape);
        // More columns than the cache holds, so the second pass meets
        // columns that were evicted, and some that were not.
        let columns: Vec<(i64, i64)> = (0..GROUND_CACHE_COLUMNS as i64 + 40)
            .map(|i| (i * 3 - 200, (i * 7) % 97 - 40))
            .collect();
        let mut mixed = 0;
        for pass in 0..2 {
            for (i, &(cx, cz)) in columns.iter().enumerate() {
                let (lo, hi) = warm.surface_span_chunks(cx, cz);
                let mut layers = [hi + 2, lo - 2, lo, hi];
                if pass == 1 {
                    layers.reverse();
                }
                for y in layers {
                    let pos = ChunkPos::new(cx, y, cz);
                    let chunk = warm.generate_chunk(pos);
                    mixed += usize::from(!chunk.is_uniform());
                    // Every warm chunk is generated; one column in eight is
                    // also generated cold and compared, to keep this quick.
                    if i % 8 == pass {
                        assert_eq!(
                            chunk.serialize(),
                            cold(&warm).generate_chunk(pos).serialize(),
                            "chunk {pos:?} differs through the cache (pass {pass})"
                        );
                    }
                }
            }
        }
        assert!(
            mixed > 100,
            "only {mixed} mixed chunks: the test saw no terrain"
        );
        let inner = warm.grounds.inner.lock().unwrap();
        assert_eq!(
            inner.columns.len(),
            GROUND_CACHE_COLUMNS,
            "the cache is bounded"
        );
        assert_eq!(inner.order.len(), GROUND_CACHE_COLUMNS);
    }

    /// A remembered column is exactly `ground` at each of its block columns,
    /// in negative coordinates too.
    #[test]
    fn a_cached_column_is_the_ground_of_its_columns() {
        let g = Generator::new(7, WorldShape::new(32_768, 32_768).unwrap());
        for (cx, cz) in [(0, 0), (-1, -1), (-37, 12), (500, -500)] {
            let column = g.column_ground(cx, cz);
            let n = CHUNK_SIZE as i64;
            let (mut lo, mut hi) = (i64::MAX, i64::MIN);
            for lz in 0..n {
                for lx in 0..n {
                    let want = g.ground(cx * n + lx, cz * n + lz);
                    assert_eq!(column.cells[(lx + lz * n) as usize], want);
                    lo = lo.min(want.0.height - materials::profile_depth(&want.0));
                    hi = hi.max(want.0.height).max(wet_top(&want.1));
                }
            }
            assert_eq!((column.min_profile, column.max_surface), (lo, hi));
        }
    }

    /// Different seeds should (almost always) produce different terrain.
    ///
    /// Compares SURFACE HEIGHTS across a wide spread rather than one chunk's
    /// blocks. Since M10 the world is mostly ocean thousands of blocks below
    /// Y = 0, so the chunk at the origin is usually empty air under every seed
    /// — a comparison that would pass or fail on where the coastline happened
    /// to fall rather than on whether the seeds differ.
    #[test]
    fn different_seeds_differ() {
        let a = Generator::new(1, WorldShape::DEFAULT);
        let b = Generator::new(2, WorldShape::DEFAULT);
        let differ = (0..64).any(|i| {
            let (x, z) = (i * 1_511, i * 977 - 30_000);
            a.surface_height(x, z) != b.surface_height(x, z)
        });
        assert!(differ, "two seeds produced identical terrain");
    }

    /// Per-chunk independence: a column's blocks must be identical whether
    /// read from a chunk at y=0 or the chunk stacked directly above it.
    /// This is the cubic-chunk seam guarantee.
    #[test]
    fn vertically_stacked_chunks_are_seamless() {
        let worldgen = Generator::new(42, WorldShape::DEFAULT);
        let lower = worldgen.generate_chunk(ChunkPos::new(0, 0, 0));
        let upper = worldgen.generate_chunk(ChunkPos::new(0, 1, 0));

        // For a few columns, walk world Y across the seam and confirm both
        // chunks follow the one vertical profile, `block_at` — compared
        // against it rather than a second copy of it, which is what went stale
        // when the sea arrived.
        for &(lx, lz) in &[(0u8, 0u8), (7, 19), (31, 31), (15, 3)] {
            let wx = lx as i64;
            let wz = lz as i64;
            // Lower chunk covers wy 0..32, upper covers 32..64.
            for wy in 0..(2 * CHUNK_SIZE as i64) {
                let expected = worldgen.block_at(wx, wy, wz);
                let from_world = WorldPos::new(wx, wy, wz);
                let (chunk_pos, local) = from_world.split();
                let chunk = if chunk_pos.y == 0 { &lower } else { &upper };
                assert_eq!(
                    chunk.get(local),
                    expected,
                    "seam mismatch at column ({wx},{wz}) wy={wy}"
                );
            }
        }
    }

    /// A column whose ground is at least `depth` below sea level, found by
    /// walking a line — oceans cover most of the world, so this is short.
    fn ocean_column(g: &Generator, depth: i64) -> (i64, i64) {
        (0..200_000i64)
            .step_by(97)
            .map(|x| (x, 5_000))
            .find(|&(x, z)| g.surface_height(x, z) < SEA_LEVEL_BLOCKS - depth)
            .expect("no ocean that deep along the search line")
    }

    /// THE point of version 2: the sea fills every block above the ground up
    /// to sea level, and not one block higher.
    #[test]
    fn the_sea_fills_to_sea_level_and_no_higher() {
        let g = Generator::new(42, WorldShape::DEFAULT);
        let (x, z) = ocean_column(&g, 100);
        let ground = g.surface_height(x, z);
        let block = |y: i64| {
            let (chunk, local) = vox_core::WorldPos::new(x, y, z).split();
            g.generate_chunk(chunk).get(local)
        };
        assert_ne!(block(ground), blocks::WATER, "the seabed itself is water");
        for y in [ground + 1, ground + 40, SEA_LEVEL_BLOCKS - 1] {
            assert_eq!(block(y), blocks::WATER, "no water at {y} (ground {ground})");
        }
        // The surface layer is water, or sea ice where the sea is polar (M13).
        let surface = block(SEA_LEVEL_BLOCKS);
        assert!(
            surface == blocks::WATER || surface == vox_core::registry::ICE,
            "{surface:?} at sea level"
        );
        assert_eq!(
            block(SEA_LEVEL_BLOCKS + 1),
            blocks::AIR,
            "the sea overflows"
        );
    }

    /// Dry land keeps no water: the fill is above the GROUND, below sea level
    /// — a column above sea level has none, even in the chunk holding the sea
    /// surface elsewhere.
    #[test]
    fn land_above_sea_level_stays_dry() {
        let g = Generator::new(42, WorldShape::DEFAULT);
        let (x, z) = (0..200_000i64)
            .step_by(97)
            .map(|x| (x, 5_000))
            .find(|&(x, z)| g.surface_height(x, z) > SEA_LEVEL_BLOCKS + 10)
            .expect("no land along the search line");
        let ground = g.surface_height(x, z);
        for y in ground - 30..=ground + 30 {
            assert_ne!(
                g.block_at(x, y, z),
                blocks::WATER,
                "water at {y} on dry land"
            );
        }
    }

    /// Every fast path agrees with the per-block profile: an all-water chunk
    /// of open ocean, the sea-surface chunk above it, and the air above that.
    #[test]
    fn ocean_chunks_match_the_profile_through_every_fast_path() {
        let g = Generator::new(42, WorldShape::DEFAULT);
        let s = CHUNK_SIZE as i64;
        let (x, z) = ocean_column(&g, 150);
        let (cx, cz) = (x.div_euclid(s), z.div_euclid(s));
        let open_ocean = ChunkPos::new(cx, vox_core::SEA_SURFACE_CHUNK_Y - 2, cz);
        assert!(
            g.generate_chunk(open_ocean).is_uniform(),
            "setup: expected the all-water fast path"
        );
        for cy in [
            vox_core::SEA_SURFACE_CHUNK_Y - 2,
            vox_core::SEA_SURFACE_CHUNK_Y,
            vox_core::SEA_SURFACE_CHUNK_Y + 1,
        ] {
            let pos = ChunkPos::new(cx, cy, cz);
            let chunk = g.generate_chunk(pos);
            for local in LocalPos::iter() {
                let (wx, wy, wz) = (
                    pos.x * s + local.x() as i64,
                    pos.y * s + local.y() as i64,
                    pos.z * s + local.z() as i64,
                );
                assert_eq!(
                    chunk.get(local),
                    g.block_at(wx, wy, wz),
                    "chunk {pos:?} disagrees with the profile at ({wx}, {wy}, {wz})"
                );
            }
        }
    }

    /// M13: in every biome, every block of the chunks through the surface —
    /// the one above, the one holding it, the one below, and the one at the
    /// bottom of the deepest profile — equals the per-block profile. Covers
    /// the lazy path (columns classified only where a chunk meets them) and
    /// the stacked seams together.
    #[test]
    fn chunks_match_the_profile_in_every_biome() {
        use crate::biome::Biome;
        let g = Generator::new(0xB10_3E5, WorldShape::new(65_536, 65_536).unwrap());
        let s = CHUNK_SIZE as i64;
        let mut found = std::collections::BTreeMap::new();
        'search: for j in 0..160i64 {
            for i in 0..160i64 {
                let (x, z) = (i * 409 + 17, j * 409 + 5);
                found.entry(g.column(x, z).biome).or_insert((x, z));
                if found.len() == Biome::ALL.len() {
                    break 'search;
                }
            }
        }
        assert!(found.len() >= 18, "only {} biomes found", found.len());
        for (biome, (x, z)) in found {
            let top = g.surface_height(x, z).max(SEA_LEVEL_BLOCKS);
            let cy = top.div_euclid(s);
            let deepest = (top - materials::MAX_PROFILE_DEPTH).div_euclid(s);
            for chunk_y in [cy + 1, cy, cy - 1, deepest] {
                let pos = ChunkPos::new(x.div_euclid(s), chunk_y, z.div_euclid(s));
                let chunk = g.generate_chunk(pos);
                for local in LocalPos::iter() {
                    let (wx, wy, wz) = (
                        pos.x * s + local.x() as i64,
                        pos.y * s + local.y() as i64,
                        pos.z * s + local.z() as i64,
                    );
                    assert_eq!(
                        chunk.get(local),
                        g.block_at(wx, wy, wz),
                        "{biome:?}: chunk {pos:?} disagrees at ({wx}, {wy}, {wz})"
                    );
                }
            }
        }
    }

    /// Under distant sea ice the LOD has the seabed (ADR-0027): a frozen
    /// cell is water like any other — its ground the seabed, its water at
    /// sea level — marked frozen, so the far sea ice is drawn translucent
    /// over a bed, as up close. Until 2026-12 the LOD raised it to an ice
    /// cap with nothing under it (the owner: "went underwater around ice
    /// and the LOD has no idea what to do").
    #[test]
    fn lod_keeps_the_seabed_under_sea_ice() {
        use crate::biome::Biome;
        let g = Generator::new(0xB10_3E5, WorldShape::new(65_536, 65_536).unwrap());
        let (x, z) = (0..120i64)
            .flat_map(|j| (0..120i64).map(move |i| (i * 541 + 3, j * 541 + 11)))
            .find(|&(x, z)| {
                g.column(x, z).biome == Biome::PolarSea
                    && g.surface_height(x, z) < SEA_LEVEL_BLOCKS - 4
            })
            .expect("a polar sea");
        let (ox, oz) = ((x >> 5) << 5, (z >> 5) << 5);
        let (heights, tops, water, frozen, _) = g.lod_surface(ox, oz, 1, LodSampling::Exact);
        let mut iced = 0;
        for k in 0..heights.len() {
            let (wx, wz) = (ox + (k % 32) as i64, oz + (k / 32) as i64);
            let ice = g.block_at(wx, SEA_LEVEL_BLOCKS, wz) == vox_core::registry::ICE;
            if !ice {
                continue;
            }
            iced += 1;
            let ground = g.surface_height(wx, wz);
            assert_eq!(i64::from(heights[k]), ground, "the seabed at ({wx}, {wz})");
            assert_eq!(tops[k], g.block_at(wx, ground, wz));
            assert_eq!(water[k], SEA_LEVEL_BLOCKS as i32);
            assert!(frozen[k], "not marked frozen at ({wx}, {wz})");
        }
        assert!(iced > 0, "no sea ice in the node");
        assert!(
            frozen
                .iter()
                .zip(&water)
                .all(|(&f, &w)| !f || w != vox_mesh_dry())
        );
    }

    /// Near and far agree on a cliff (M16 criterion 9): at stride 1 a
    /// bare-rock LOD cell's beds are the rock full resolution generates
    /// down its column — the bed at each height, granite through a dome
    /// — wherever full resolution shows the rock itself (not a clastic
    /// bed's coloured bands, nor a flint nodule), down to the last bed the
    /// cell lists ([`LOD_BEDS`]; below it the last goes on down). Soil-
    /// topped cells list no beds. Nodes on high ground across the world.
    #[test]
    fn lod_cliffs_wear_the_beds_full_resolution_shows() {
        use vox_core::registry as r;
        let g = Generator::new(0x7e22ac0de, WorldShape::DEFAULT);
        let (mut cells, mut checked, mut granite) = (0u32, 0u32, 0u32);
        let step = g.shape().size_x() / 20;
        for (x, z) in (0..400i64).map(|k| ((k % 20) * step + 900, (k / 20) * step + 4_400)) {
            if g.surface_height(x, z) < 60 {
                continue;
            }
            let (ox, oz) = ((x >> 5) << 5, (z >> 5) << 5);
            let (heights, tops, _, _, beds) = g.lod_surface(ox, oz, 1, LodSampling::Exact);
            for k in 0..heights.len() {
                let (wx, wz) = (ox + (k % 32) as i64, oz + (k / 32) as i64);
                let top = i64::from(heights[k]);
                if geology::rock_class(tops[k]) == geology::RockClass::Other {
                    assert!(beds[k][0].1.is_air(), "beds under soil at ({wx}, {wz})");
                    continue;
                }
                cells += 1;
                let bed_at = |y: i64| {
                    let mut block = beds[k][0].1;
                    for &(bottom, b) in &beds[k] {
                        if b.is_air() {
                            break;
                        }
                        block = b;
                        if y > i64::from(bottom) {
                            break;
                        }
                    }
                    block
                };
                // The last boundary listed: below it the cell's list ends.
                let listed = beds[k]
                    .iter()
                    .take_while(|b| !b.1.is_air())
                    .map(|b| i64::from(b.0))
                    .filter(|&b| b != i64::from(i32::MIN))
                    .min()
                    .unwrap_or(top);
                for y in (top - 80..=top).step_by(3).filter(|&y| y > listed) {
                    let near = g.block_at(wx, y, wz);
                    if geology::rock_class(near) == geology::RockClass::Other
                        || matches!(
                            near,
                            r::BADLANDS_ORANGE
                                | r::BADLANDS_RED
                                | r::BADLANDS_TAN
                                | r::FLINT
                                | r::CHERT
                        )
                        || (near == r::RED_SANDSTONE && bed_at(y) != r::RED_SANDSTONE)
                    {
                        continue;
                    }
                    checked += 1;
                    granite += u32::from(near == r::GRANITE);
                    assert_eq!(bed_at(y), near, "({wx}, {y}, {wz}), top {top}");
                }
            }
        }
        eprintln!("{cells} bare-rock cells, {checked} heights checked, {granite} granite");
        assert!(
            cells > 200 && checked > 2_000,
            "{cells} cells, {checked} heights"
        );
    }

    /// M13 criterion 7, near and far agree: at stride 1 a LOD cell is one
    /// column, and its height and top block are exactly the solid top full
    /// resolution generates there — in every biome, polar sea ice included.
    /// At coarser strides the cell's top is the block at its lowest sample.
    #[test]
    fn lod_surface_matches_full_resolution_in_every_biome() {
        use crate::biome::Biome;
        let g = Generator::new(0xB10_3E5, WorldShape::new(65_536, 65_536).unwrap());
        let mut found = std::collections::BTreeMap::new();
        for j in 0..120i64 {
            for i in 0..120i64 {
                let (x, z) = (i * 541 + 3, j * 541 + 11);
                found.entry(g.column(x, z).biome).or_insert((x, z));
            }
        }
        assert!(found.contains_key(&Biome::PolarSea) && found.contains_key(&Biome::HotDesert));
        for (biome, (x, z)) in found {
            // On the chunk grid, as every LOD node is: cliffs are judged
            // within the grid (`cliff_mask`), the chunk's and the node's
            // being one and the same at stride 1.
            let (ox, oz) = ((x >> 5) << 5, (z >> 5) << 5);
            let (heights, tops, _, frozen, _) = g.lod_surface(ox, oz, 1, LodSampling::Exact);
            for cz in 0..32i64 {
                for cx in 0..32i64 {
                    let at = (cz * 32 + cx) as usize;
                    let (wx, wz) = (ox + cx, oz + cz);
                    let h = i64::from(heights[at]);
                    assert_eq!(tops[at], g.block_at(wx, h, wz), "{biome:?} at ({wx}, {wz})");
                    // The solid top: nothing solid above it, and it is solid
                    // — but for frozen water, whose bed is the top and whose
                    // ice is drawn over it (ADR-0027).
                    if !frozen[at] {
                        assert_ne!(g.block_at(wx, h + 1, wz), vox_core::registry::ICE);
                    }
                    assert!(
                        ![blocks::AIR, blocks::WATER].contains(&tops[at]),
                        "{biome:?}: LOD top {:?} at ({wx}, {wz})",
                        tops[at]
                    );
                }
            }
            // Coarser: heights are the plain heightfield's, frozen water's
            // bed included (until ADR-0027 it rose to its ice).
            let (h8, _, _, _, _) = g.lod_surface(ox, oz, 8, LodSampling::Sparse);
            let plain = g.lod_heightfield(ox, oz, 8, LodSampling::Sparse);
            assert_eq!(h8, plain, "{biome:?}");
        }
    }

    /// Rock in the erosion stage (M18 criterion 4, ADR-0030 §2): against a
    /// twin network built on the same ground with every rock alike, the
    /// valleys in soft rock are cut deeper and those in hard rock less
    /// deep — rock moves erosion from hard ground to soft.
    #[test]
    fn valleys_are_cut_deeper_in_soft_rock() {
        let g = Generator::new(0x7e22ac0de, WorldShape::DEFAULT);
        let d = g.drainage();
        let _ = (g.climate(), g.process_map());
        let twin = DrainageMap::build_on(
            &g.elevation,
            |x, z| {
                let (base, s, _, flood) = g.landformed_flood(x, z);
                (s.height, flood, g.ice_weight(x, z, base))
            },
            |_, _, _| drainage::Hardness::uniform(),
            g.climate(),
            g.shape,
        );
        let (nx, nz) = d.cells();
        let (cw, ch) = d.cell_blocks();
        // (cells, summed change in cut) for soft and hard rock.
        let (mut soft, mut hard) = ((0u32, 0.0f64), (0u32, 0.0f64));
        for j in (0..nz).step_by(3) {
            for i in (0..nx).step_by(3) {
                let (x, z) = (
                    ((i as f64 + 0.5) * cw) as i64,
                    ((j as f64 + 0.5) * ch) as i64,
                );
                let top = g.landformed(x, z).1.height;
                if top < 20 || d.is_sea(i, j) {
                    continue;
                }
                let (cut, twin_cut) = (d.erosion(i, j), twin.erosion(i, j));
                if cut > -1.0 && twin_cut > -1.0 {
                    continue;
                }
                let k = g.erosion_rock(x, z, top).at(top as f64);
                let more = f64::from(twin_cut - cut); // > 0: cut deeper with rock
                if k >= 1.5 {
                    soft = (soft.0 + 1, soft.1 + more);
                } else if k <= drainage::RESISTANT {
                    hard = (hard.0 + 1, hard.1 + more);
                }
            }
        }
        let (s, h) = (soft.1 / f64::from(soft.0), hard.1 / f64::from(hard.0));
        eprintln!(
            "soft {} cells {s:.1} deeper; hard {} cells {h:.1} deeper",
            soft.0, hard.0
        );
        assert!(soft.0 > 500 && hard.0 > 500, "{soft:?} {hard:?}");
        assert!(s > 0.0 && h < 0.0, "soft {s:.1}, hard {h:.1}");
    }

    /// Landscape reflects rock (M18 criterion 3): on uplands, where hard
    /// rock at the ground meets soft within a few tens of blocks, the
    /// hard stands higher, in every world. At this scale, not kilometres:
    /// over kilometres the lower ground is deeper in the stack, so on older
    /// and mostly harder rock (a gorge's floor of basement), which is the
    /// column model's own and Earth's too.
    #[test]
    fn hard_rock_stands_above_soft() {
        const APART: i64 = 32;
        for (seed, shape) in [
            (0x7e22ac0de, WorldShape::DEFAULT),
            (11, WorldShape::new(65_536, 65_536).unwrap()),
            (0xb0b, WorldShape::new(65_536, 65_536).unwrap()),
        ] {
            let g = Generator::new(seed, shape);
            let _ = (g.climate(), g.process_map());
            // The height and hardness of the ground at a column, if upland.
            let at = |x: i64, z: i64| {
                let (_, s, _) = g.landformed(x, z);
                let h = s.height;
                (h >= 40 && s.relief >= STRIP_RELIEF.1).then(|| {
                    let rock = g.geology().strata(&g.elevation, x, z).rock(h);
                    (h, g.resistant(x, z, h, rock))
                })
            };
            let (mut n, mut sum) = (0u32, 0i64);
            for z in (0..shape.size_z()).step_by(97) {
                for x in (0..shape.size_x()).step_by(97) {
                    let Some((h, hard)) = at(x, z) else { continue };
                    for (ox, oz) in [(APART, 0), (0, APART)] {
                        match at(x + ox, z + oz) {
                            Some((hn, hard_n)) if hard != hard_n => {
                                n += 1;
                                sum += if hard { h - hn } else { hn - h };
                            }
                            _ => {}
                        }
                    }
                }
            }
            let above = sum as f64 / f64::from(n);
            eprintln!("seed {seed:#x}: {n} pairs, hard {above:.1} blocks above soft");
            assert!(n >= 200, "seed {seed:#x}: {n} pairs");
            assert!(above >= 12.0, "seed {seed:#x}: hard {above:.1} above soft");
        }
    }

    /// Karst where Earth has it (M18 criterion 6), in every world:
    /// dolines and uvalas only on carbonate or gypsum at the ground with
    /// rain over the aridity threshold; pavement only on carbonate where
    /// the ice age's ice lay; towers and cones only in the wet tropics, on
    /// carbonate at least [`TOWER_CARBONATE`] thick and never above its
    /// top; and no water beside a hollow stands over air.
    #[test]
    fn karst_only_where_earth_has_it() {
        use landform::KarstForm as K;
        let mut found: HashMap<K, u32> = HashMap::new();
        for seed in [0x5EED_u64, 0x7e22ac0de] {
            let g = Generator::new(seed, WorldShape::DEFAULT);
            let step = WorldShape::DEFAULT.size_x() / 250;
            let hits: Vec<(i64, i64, K)> = (0..250i64)
                .into_par_iter()
                .flat_map_iter(|j| {
                    let g = &g;
                    (0..250i64).filter_map(move |i| {
                        let (x, z) = (i * step + 5, j * step + 7);
                        g.karst_form(x, z).map(|f| (x, z, f))
                    })
                })
                .collect();
            let mut bad = Vec::new();
            for &(x, z, form) in &hits {
                *found.entry(form).or_default() += 1;
                let base = g.elevation.surface(x, z);
                let strata = g.geology().strata(&g.elevation, x, z);
                let (_, shaped, _) = g.shaped(x, z);
                let ok = match form {
                    K::Doline | K::Uvala => {
                        let r = strata.rock(shaped.height);
                        (geology::is_carbonate(r) || r == vox_core::registry::GYPSUM)
                            && g.wetness(x, z, shaped.height) >= DOLINE_WET.0
                    }
                    K::Pavement => {
                        geology::is_carbonate(strata.rock(shaped.height))
                            && g.ice_weight(x, z, base) >= PAVEMENT_ICE
                            && base.relief >= PAVEMENT_RELIEF
                    }
                    K::Tower | K::Cone => {
                        let (sea_c, _) = g.climate().sample(x, z);
                        let t = climate::temperature_at(sea_c, base.height.max(0));
                        // Its site stands on thick carbonate, and it rises
                        // no higher than the carbonate's top.
                        let foot = g.stripped(x, z, base, &OnceCell::new());
                        let (_, f, _) = g.landformed(x, z);
                        let site = g.tower(x, z, base, foot, &OnceCell::new()).map(|t| t.2);
                        let run = site.and_then(|(sx, sz)| {
                            let at = g.geology().strata(&g.elevation, sx, sz);
                            carbonate_run(&at, g.elevation.height(sx, sz))
                        });
                        let top = carbonate_run(&strata, foot).map(|r| r.1);
                        t >= landform::WEATHERING_FROM_C
                            && g.wetness(x, z, base.height.max(0)) >= 1.0
                            && run.is_some_and(|(lo, hi)| {
                                hi - lo + 1 >= TOWER_CARBONATE && f.height <= top.unwrap_or(hi)
                            })
                    }
                };
                if !ok {
                    bad.push((x, z, form));
                }
                if matches!(form, K::Doline | K::Uvala | K::Pavement) {
                    let (s, _) = g.ground(x, z);
                    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                        let (n, w) = g.ground(x + dx, z + dz);
                        let sea = if n.height < SEA_LEVEL_BLOCKS {
                            SEA_LEVEL_BLOCKS
                        } else {
                            i64::MIN
                        };
                        let level = wet_top(&w).max(sea);
                        if level > n.height && s.height < level {
                            bad.push((x, z, form));
                        }
                    }
                }
            }
            eprintln!("seed {seed:#x}: {} karst columns of 62 500", hits.len());
            assert!(
                bad.is_empty(),
                "seed {seed:#x}: {} of {} karst columns where Earth has none, e.g. {:?}",
                bad.len(),
                hits.len(),
                &bad[..bad.len().min(8)]
            );
        }
        eprintln!("{found:?}");
        for form in [K::Doline, K::Uvala, K::Pavement, K::Tower, K::Cone] {
            assert!(
                found.get(&form).copied().unwrap_or(0) >= 5,
                "too few {form:?}: {found:?}"
            );
        }
    }

    /// M15's landforms on their rock (M18 criterion 5): every mesa top is
    /// the top of a caprock bed (one resistant, or at most half as
    /// erodible as the bed under it), and every inselberg and tor stands
    /// on plutonic or high-grade metamorphic rock, in every world.
    #[test]
    fn landforms_stand_on_their_rock() {
        for (seed, shape) in [
            (0x7e22ac0de, WorldShape::DEFAULT),
            (11, WorldShape::new(65_536, 65_536).unwrap()),
            (0xb0b, WorldShape::new(65_536, 65_536).unwrap()),
        ] {
            let g = Generator::new(seed, shape);
            let _ = (g.climate(), g.process_map());
            let (mut tops, mut rocks) = (0u32, 0u32);
            let (mut bad_tops, mut bad_rocks) = (Vec::new(), Vec::new());
            for z in (0..shape.size_z()).step_by(41) {
                for x in (0..shape.size_x()).step_by(41) {
                    let (base, f, part) = g.landformed(x, z);
                    // A volcano's pile buries what lies under it.
                    let buried = || g.geology().cone(&g.elevation, x, z, base.height).is_some();
                    if part == Some(MesaPart::Top) && !buried() {
                        tops += 1;
                        let strata = g.geology().strata(&g.elevation, x, z);
                        let wet = g.wetness(x, z, base.height);
                        if !caprock_at(&strata, wet, f.height)
                            || caprock_at(&strata, wet, f.height + 1)
                        {
                            bad_tops.push((x, z, f.height));
                        }
                    }
                    if f.dome > 0 {
                        rocks += 1;
                        let rock = g.geology().strata(&g.elevation, x, z).rock(base.height);
                        if !bornhardt_rock(rock) {
                            bad_rocks.push((x, z));
                        }
                    }
                }
            }
            eprintln!(
                "seed {seed:#x}: {tops} mesa tops ({} off caprock), {rocks} domes and tors ({} off their rock)",
                bad_tops.len(),
                bad_rocks.len()
            );
            assert!(
                bad_tops.is_empty(),
                "seed {seed:#x}: {:?}",
                &bad_tops[..bad_tops.len().min(6)]
            );
            assert!(
                bad_rocks.is_empty(),
                "seed {seed:#x}: {:?}",
                &bad_rocks[..bad_rocks.len().min(6)]
            );
        }
    }

    /// The stripping layer (M18 criterion 3): it never raises ground, never
    /// lowers it more than its depth, and where it stops short of that it
    /// stops on the top of a resistant bed, or at the ground where that is
    /// resistant already.
    #[test]
    fn stripping_stops_on_resistant_beds() {
        let shape = WorldShape::new(65_536, 65_536).unwrap();
        let g = Generator::new(23, shape);
        let _ = (g.climate(), g.process_map());
        let (mut stripped, mut on_beds) = (0u32, 0u32);
        for z in (0..shape.size_z()).step_by(61) {
            for x in (0..shape.size_x()).step_by(61) {
                let base = g.elevation.surface(x, z);
                let (h, depth) = (base.height, Generator::strip_depth(&base));
                let to = g.stripped(x, z, base, &OnceCell::new());
                assert!(
                    to <= h && to >= h - depth,
                    "({x}, {z}): {h} to {to}, depth {depth}"
                );
                if depth <= 0 || to == h - depth {
                    stripped += u32::from(to < h);
                    continue;
                }
                let strata = g.geology().strata(&g.elevation, x, z);
                let hard = |y: i64| g.resistant(x, z, h, strata.rock(y));
                assert!(hard(to), "({x}, {z}): stopped at {to} on soft rock");
                assert!(to == h || !hard(to + 1), "({x}, {z}): {to} not a bed's top");
                if to < h {
                    (stripped, on_beds) = (stripped + 1, on_beds + 1);
                }
            }
        }
        eprintln!("{stripped} columns stripped, {on_beds} to a resistant bed");
        assert!(stripped > 10_000 && on_beds > 1_000, "{stripped} {on_beds}");
    }

    /// Volcanoes and hot springs in the LOD as near (M17 criterion 7): at
    /// stride 1 a node over one volcano of each kind, and over a spring,
    /// has full resolution's heights and tops; far off, the nodes it
    /// stands in still reach at least half its height above its foot, so
    /// it stands on the horizon.
    #[test]
    fn volcanoes_and_springs_in_the_lod_as_near() {
        let g = Generator::new(0x7e22ac0de, WorldShape::DEFAULT);
        let all = g.geology().all_volcanoes(g.elevation());
        let mut sites: Vec<(i64, i64, Option<geology::Volcano>)> = geology::VolcanoKind::ALL
            .iter()
            .map(|&k| {
                let v = all
                    .iter()
                    .find(|v| v.kind == k && (v.foot > 20.0 || k == geology::VolcanoKind::Shield))
                    .unwrap_or_else(|| panic!("a {k:?}"));
                (v.x, v.z, Some(*v))
            })
            .collect();
        let spring = g
            .geology()
            .all_vents(g.elevation())
            .into_iter()
            .find(|v| {
                v.kind == geology::VentKind::HotSpring && g.ground(v.x, v.z).1.body == Body::Spring
            })
            .expect("a spring with water");
        sites.push((spring.x, spring.z, None));
        for (x, z, vol) in sites {
            let (ox, oz) = ((x >> 5) << 5, (z >> 5) << 5);
            let (heights, tops, water, _, _) = g.lod_surface(ox, oz, 1, LodSampling::Exact);
            for cz in 0..32i64 {
                for cx in 0..32i64 {
                    let at = (cz * 32 + cx) as usize;
                    let (wx, wz) = (ox + cx, oz + cz);
                    let (s, w) = g.ground(wx, wz);
                    assert_eq!(i64::from(heights[at]), s.height, "({wx}, {wz})");
                    assert_eq!(tops[at], g.block_at(wx, s.height, wz), "({wx}, {wz})");
                    if w.body == Body::Spring {
                        assert_eq!(i64::from(water[at]), w.level, "({wx}, {wz})");
                    }
                }
            }
            let Some(v) = vol else { continue };
            for stride in [8, 32] {
                // Every node the volcano stands in, on the node grid.
                let span = 32 * stride;
                let r = v.radius as i64;
                let mut top = f32::MIN;
                for oz in ((z - r).div_euclid(span)..=(z + r).div_euclid(span)).map(|k| k * span) {
                    for ox in
                        ((x - r).div_euclid(span)..=(x + r).div_euclid(span)).map(|k| k * span)
                    {
                        let (h, _, _, _, _) = g.lod_surface(ox, oz, stride, LodSampling::Sparse);
                        top = top.max(*h.iter().max().unwrap() as f32);
                    }
                }
                assert!(
                    top >= v.foot + 0.5 * v.height,
                    "{:?} at ({x}, {z}), stride {stride}: {top} against foot {} height {}",
                    v.kind,
                    v.foot,
                    v.height
                );
            }
        }
    }

    /// Caves in the LOD as near (M19 criterion 7, ADR-0031 §7): at stride
    /// 1, over a node holding a doline's shaft, a rock shelter or a lava
    /// tube's skylight, the LOD's heights are the ground's; full
    /// resolution differs from them only where an entrance opens at the
    /// ground (a shaft, a spring's mouth, a skylight), never where a cave
    /// is merely under it, and the entrances are a small share of the
    /// node. A shelter is a notch in a cliff's face, under the ground of
    /// its columns but for a block or two where it reaches the foot.
    #[test]
    fn caves_in_the_lod_as_near() {
        use caves::Part;
        let g = Generator::new(0x7e22ac0de, WorldShape::DEFAULT);
        let caves = g.caves();
        let top = |s: &caves::Shape| if s.a[1] > s.b[1] { s.a } else { s.b };
        // Each with whether it must open at the ground.
        let mut sites: Vec<([f64; 3], bool)> = Vec::new();
        let karst = caves.shapes_near(&g, 145_200, 35_100, 149_200, 39_100);
        sites.extend(
            karst
                .iter()
                .filter(|s| s.part == Part::Shaft && s.a[0] == s.b[0] && s.a[2] == s.b[2])
                .take(3)
                .map(|s| (top(s), true)),
        );
        let shelters = caves.shelters_near(&g, 39_000, 15_500, 42_000, 18_500);
        sites.extend(shelters.iter().step_by(7).take(3).map(|s| (s.a, false)));
        let tubes = caves.tubes_near(&g, 110_000, 7_000, 113_000, 9_500);
        sites.extend(
            tubes
                .iter()
                .filter(|s| s.a[0] == s.b[0] && s.a[2] == s.b[2])
                .take(3)
                .map(|s| (top(s), true)),
        );
        assert_eq!(sites.len(), 9, "three of each kind");
        let (mut holes, mut columns) = (0usize, 0usize);
        for (site, opens) in sites {
            let (x, z) = (site[0].floor() as i64, site[2].floor() as i64);
            let (ox, oz) = ((x >> 5) << 5, (z >> 5) << 5);
            let (heights, _, _, _, _) = g.lod_surface(ox, oz, 1, LodSampling::Exact);
            let mut here = 0;
            for cz in 0..32i64 {
                for cx in 0..32i64 {
                    let (wx, wz) = (ox + cx, oz + cz);
                    let h = g.ground(wx, wz).0.height;
                    assert_eq!(
                        i64::from(heights[(cz * 32 + cx) as usize]),
                        h,
                        "({wx}, {wz})"
                    );
                    columns += 1;
                    if let Some((part, _)) = g.cave_at(wx, h, wz) {
                        assert!(
                            matches!(
                                part,
                                Part::Shaft
                                    | Part::Spring
                                    | Part::RockShelter
                                    | Part::LavaTube
                                    | Part::Collapse
                            ),
                            "({wx}, {h}, {wz}): a {part:?} opens at the ground"
                        );
                        here += 1;
                    }
                }
            }
            assert!(
                here > 0 || !opens,
                "no entrance at the ground in the node of {site:?}"
            );
            holes += here;
        }
        eprintln!("{holes} entrance columns in {columns}");
        assert!(
            holes * 10 < columns,
            "{holes} entrance columns in {columns}"
        );
    }

    /// The torus (ADR-0012) for M13's content: a column's biome, climate,
    /// patch and every block of its profile are the same on every lap, and
    /// columns either side of the seam are neighbours like any others —
    /// boundary and patch noise tile with the world as the terrain does.
    #[test]
    fn columns_and_their_blocks_wrap_with_the_world() {
        let shape = WorldShape::new(65_536, 65_536).unwrap();
        let g = Generator::new(0x51D_E5EA, shape);
        let (sx, sz) = (shape.size_x(), shape.size_z());
        for k in 0..200i64 {
            let (x, z) = (k * 3_331 - 50_000, k * 7_919 + 13);
            let a = g.column(x, z);
            for (dx, dz) in [(sx, 0), (0, sz), (-2 * sx, 3 * sz)] {
                let b = g.column(x + dx, z + dz);
                assert_eq!(a, b, "({x}, {z}) and its copy {dx}, {dz} away");
                let h = a.surface.height;
                for y in [h - 5, h, h + 1, SEA_LEVEL_BLOCKS] {
                    assert_eq!(g.block_at(x, y, z), g.block_at(x + dx, y, z + dz));
                }
            }
        }
        // Across the seam itself: the last column and the first are
        // neighbours, so their patch noise is as close as any neighbours'.
        for z in (0..sz).step_by(1_009) {
            let (last, first) = (g.column(sx - 1, z), g.column(sx, z));
            assert!(
                (last.patch - first.patch).abs() < 0.2,
                "patch jumps at the seam, z = {z}"
            );
            // What stands there — ground, or the water of a lake or river.
            let top = |c: &Column| c.surface.height.max(wet_top(&c.water));
            assert!((top(&last) - top(&first)).abs() <= 3, "z = {z}");
        }
    }

    /// The erosion stage (M14 task 2) is part of the torus: the same on
    /// every lap, continuous across the seam — and the drainage network's
    /// ground is the generator's own surface, so the rivers it routes run
    /// on the ground the chunks are made of.
    #[test]
    fn the_erosion_stage_wraps_and_is_the_networks_ground() {
        let shape = WorldShape::new(65_536, 65_536).unwrap();
        let g = Generator::new(0xE20_5104, shape);
        let d = g.drainage();
        let (sx, sz) = (shape.size_x(), shape.size_z());
        let (nx, nz) = d.cells();
        let (cw, ch) = d.cell_blocks();
        for j in (0..nz).step_by(7) {
            for i in (0..nx).step_by(5) {
                let x = ((i as f64 + 0.5) * cw).floor() as i64;
                let z = ((j as f64 + 0.5) * ch).floor() as i64;
                // Round a crater the volcano holds the network's cutting
                // off its rim (M17 task 3): there the two differ by design.
                let base = g.elevation.surface(x, z).height;
                if g.geology()
                    .cone(&g.elevation, x, z, base)
                    .is_some_and(|c| c.erosion < 1.0)
                {
                    continue;
                }
                assert_eq!(i64::from(d.cell(i, j).0), g.eroded_surface(x, z).height);
            }
        }
        let mut cut_somewhere = false;
        for z in (0..sz).step_by(97) {
            let zf = z as f64;
            let (last, first) = (
                d.erosion_at((sx - 1) as f64, zf),
                d.erosion_at(sx as f64, zf),
            );
            assert!(
                (last - first).abs() < 2.0,
                "the cut jumps at the seam, z = {z}"
            );
            for x in [5, 20_000, 40_001] {
                let here = d.erosion_at(x as f64, zf);
                assert!(here <= 0.0, "erosion only lowers");
                cut_somewhere |= here < -10.0;
                assert_eq!(here, d.erosion_at((x + sx) as f64, zf + sz as f64));
                assert_eq!(here, d.erosion_at((x - 3 * sx) as f64, zf));
            }
        }
        assert!(cut_somewhere, "no valleys at all");
    }

    /// The world folder's drainage cache (ADR-0019 §6): the first load
    /// builds and writes it, the next reads it, and the terrain is the same
    /// either way.
    #[test]
    fn the_drainage_cache_is_written_then_read() {
        let dir = std::env::temp_dir().join(format!("voxterra-drainage-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shape = WorldShape::new(32_768, 32_768).unwrap();
        let first = Generator::new(0xCAC4E, shape);
        assert!(matches!(
            first.drainage_cached(&dir).1,
            DrainageSource::Built
        ));
        assert!(dir.join(DRAINAGE_CACHE_FILE).exists());
        assert!(matches!(
            first.drainage_cached(&dir).1,
            DrainageSource::AlreadyBuilt
        ));
        let second = Generator::new(0xCAC4E, shape);
        assert!(matches!(
            second.drainage_cached(&dir).1,
            DrainageSource::Cache
        ));
        for k in 0..64i64 {
            let (x, z) = (k * 257 - 3_000, k * 911 + 17);
            assert_eq!(first.surface(x, z), second.surface(x, z));
        }
        // Another world in the same folder does not take it.
        let other = Generator::new(0xCAC4F, shape);
        assert!(matches!(
            other.drainage_cached(&dir).1,
            DrainageSource::Built
        ));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Measures the cache at the default size: run with `--ignored
    /// --nocapture` (release) for its file size and load time.
    #[test]
    #[ignore]
    fn drainage_cache_cost() {
        let dir = std::env::temp_dir().join(format!("voxterra-cost-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let g = Generator::new(0x0007_E22A_C0DE, WorldShape::DEFAULT);
        g.climate();
        let t = std::time::Instant::now();
        let (_, s) = g.drainage_cached(&dir);
        println!("{s:?} in {:.0} ms", t.elapsed().as_secs_f64() * 1000.0);
        let bytes = std::fs::metadata(dir.join(DRAINAGE_CACHE_FILE))
            .unwrap()
            .len();
        let h = Generator::new(0x0007_E22A_C0DE, WorldShape::DEFAULT);
        let t = std::time::Instant::now();
        let (_, s) = h.drainage_cached(&dir);
        println!(
            "{s:?} in {:.0} ms; file {:.1} MB",
            t.elapsed().as_secs_f64() * 1000.0,
            bytes as f64 / 1e6
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Rivers and lakes (M14 task 3): standing water is never held by air.
    /// Around rivers and lakes of every size, each column's water is met at
    /// each side by ground as high or by water — the same body, or a river
    /// stepping down its long profile in whole blocks.
    #[test]
    fn water_is_never_held_by_air() {
        let shape = WorldShape::new(65_536, 65_536).unwrap();
        let g = Generator::new(0x41_7E45, shape);
        let d = g.drainage();
        let (nx, nz) = d.cells();
        let (cw, ch) = d.cell_blocks();
        // Places to look: cells of every size of river, and lakes.
        let mut sites = Vec::new();
        for j in (0..nz).step_by(3) {
            for i in (0..nx).step_by(3) {
                let (_, _, q, _) = d.cell(i, j);
                let bucket = if d.is_lake(i, j) {
                    Some(4)
                } else if q >= 1.0 {
                    Some(3)
                } else if q >= 0.1 {
                    Some(2)
                } else if q >= drainage::STREAM_FROM_M3S {
                    Some(1)
                } else {
                    None
                };
                if let Some(b) = bucket
                    && sites.iter().filter(|&&(k, _, _)| k == b).count() < 6
                {
                    sites.push((b, i, j));
                }
            }
        }
        assert!(
            sites.len() >= 20,
            "too few rivers and lakes: {}",
            sites.len()
        );
        // Water standing on a column: a river's or a lake's, or the sea's
        // over ground below sea level.
        let top = |x: i64, z: i64| {
            let (s, w) = g.ground(x, z);
            let sea = if s.height < SEA_LEVEL_BLOCKS {
                SEA_LEVEL_BLOCKS
            } else {
                i64::MIN
            };
            (s.height, wet_top(&w).max(sea))
        };
        let (mut wet, mut falls, mut held_by_air) = (0u32, 0u32, Vec::new());
        for &(_, i, j) in &sites {
            let (x0, z0) = ((i as f64 * cw) as i64, (j as f64 * ch) as i64);
            for z in (z0..z0 + 128).step_by(2) {
                for x in (x0..x0 + 128).step_by(2) {
                    let (h, level) = top(x, z);
                    if level <= h {
                        continue;
                    }
                    wet += 1;
                    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                        // Ground as high holds it; lower water beside it is
                        // the river stepping down its long profile — a block
                        // (rapids) or more (a waterfall).
                        let (nh, nl) = top(x + dx, z + dz);
                        if nl > nh && nl < level - 1 {
                            falls += 1;
                        }
                        if nh < level && nl <= nh {
                            held_by_air.push((x, z, level, nh, nl));
                        }
                    }
                }
            }
        }
        eprintln!("{wet} wet columns, {falls} sides stepping down 2+ blocks");
        assert!(wet > 1_000, "only {wet} wet columns");
        assert!(
            held_by_air.is_empty(),
            "{} of {wet} wet columns held by air, e.g. {:?}",
            held_by_air.len(),
            &held_by_air[..held_by_air.len().min(8)]
        );
    }

    /// Lake shores hold their water (the owner's walk, M14): a lake reaches
    /// past its cells into its neighbours' low ground, and where the ground
    /// beyond that was lower still, its water stood over air — 17 blocks of
    /// it at the bench's waterfall. Scans the cells around lakes' edges,
    /// where `water_is_never_held_by_air`'s sites never looked.
    #[test]
    fn lake_shores_hold_their_water() {
        let shape = WorldShape::DEFAULT;
        let g = Generator::new(0x7e22ac0de, shape);
        let d = g.drainage();
        let (nx, nz) = d.cells();
        let (cw, ch) = d.cell_blocks();
        let mut shores = Vec::new();
        for j in (0..nz).step_by(5) {
            for i in (0..nx).step_by(5) {
                let dry_beside = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|&(di, dj)| {
                    let (ii, jj) = (
                        (i + nx).wrapping_add_signed(di) % nx,
                        (j + nz).wrapping_add_signed(dj) % nz,
                    );
                    !d.is_lake(ii, jj) && !d.is_sea(ii, jj)
                });
                if d.is_lake(i, j) && dry_beside && shores.len() < 40 {
                    shores.push((i as i64, j as i64));
                }
            }
        }
        assert!(shores.len() >= 12, "too few lake shores: {}", shores.len());
        let top = |x: i64, z: i64| {
            let (s, w) = g.ground(x, z);
            let sea = if s.height < SEA_LEVEL_BLOCKS {
                SEA_LEVEL_BLOCKS
            } else {
                i64::MIN
            };
            (s.height, wet_top(&w).max(sea))
        };
        let (mut wet, mut held_by_air) = (0u32, Vec::new());
        for &(i, j) in &shores {
            let (x0, z0) = (((i - 1) as f64 * cw) as i64, ((j - 1) as f64 * ch) as i64);
            let span = (3.0 * cw) as i64;
            for z in (z0..z0 + span).step_by(2) {
                for x in (x0..x0 + span).step_by(2) {
                    let (h, level) = top(x, z);
                    if level <= h {
                        continue;
                    }
                    wet += 1;
                    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                        let (nh, nl) = top(x + dx, z + dz);
                        if nh < level && nl <= nh {
                            held_by_air.push((x, z, level, nh));
                        }
                    }
                }
            }
        }
        assert!(wet > 1_000, "only {wet} wet columns");
        assert!(
            held_by_air.is_empty(),
            "{} sides of {wet} wet columns held by air, e.g. {:?}",
            held_by_air.len(),
            &held_by_air[..held_by_air.len().min(8)]
        );
    }

    /// Dune seas where Earth puts them (M15 criterion 3): sand only where
    /// the wind process acts, only on dry ground, clear of river banks;
    /// most in hot deserts; and every dune sea's ground tiles with the
    /// world.
    #[test]
    fn dunes_lie_where_the_wind_works_and_never_on_water() {
        use crate::biome::Biome;
        let shape = WorldShape::DEFAULT;
        let g = Generator::new(0x7e22ac0de, shape);
        let (mut dunes, mut hot, mut hot_dunes) = (0u32, 0u32, 0u32);
        for j in 0..300i64 {
            for i in 0..300i64 {
                let (x, z) = (i * 683 + 5, j * 683 + 9);
                let (s, w) = g.ground(x, z);
                let col = g.column(x, z);
                if col.biome == Biome::HotDesert {
                    hot += 1;
                    hot_dunes += u32::from(s.sand >= 3);
                }
                if s.sand == 0 {
                    continue;
                }
                dunes += 1;
                assert_eq!(w.body, Body::Dry, "sand on water at ({x}, {z})");
                assert!(
                    g.processes(x, z).wind > 0.0,
                    "sand without wind at ({x}, {z})"
                );
                assert!(
                    w.near.is_none_or(|n| n.out >= DUNE_RIVER_CLEAR.0),
                    "sand on a river bank at ({x}, {z})"
                );
                assert!(s.sand <= 60, "{} blocks of sand at ({x}, {z})", s.sand);
                let p = shape.size_x();
                assert_eq!(
                    g.ground(x + p, z - p),
                    (s, w),
                    "dunes do not tile at ({x}, {z})"
                );
                assert_eq!(g.block_at(x, s.height, z), vox_core::registry::SAND);
            }
        }
        let share = f64::from(hot_dunes) / f64::from(hot.max(1));
        eprintln!("{dunes} dune columns, {hot} hot desert, {hot_dunes} of it dunes");
        // A floor against dunes vanishing, not a target: version 18 has
        // 819 here, fewer than the landform line's 1 000-odd because the
        // tectonic terrain has less hot desert (smaller landmasses, a
        // wetter world — ADR-0025's *As built: task 2*), while the share of
        // desert under dunes, below, is where it was tuned.
        assert!(dunes > 500, "only {dunes} dune columns");
        assert!(
            (0.12..=0.40).contains(&share),
            "dunes on {:.0}% of hot desert",
            100.0 * share
        );
    }

    /// Mesas where Earth puts them (M15 criterion 3): the layer acts only
    /// on flash-flood ground; caprock is raised and floors cut at most one
    /// bench step (so the network finds no new pits); mesa tops end in
    /// cliffs; and the
    /// layer tiles with the world.
    #[test]
    fn mesas_stand_only_on_flash_flood_uplands() {
        let shape = WorldShape::DEFAULT;
        let g = Generator::new(0x7e22ac0de, shape);
        let (mut tops, mut cliffs) = (0u32, 0u32);
        for j in 0..300i64 {
            for i in 0..300i64 {
                let (x, z) = (i * 683 + 5, j * 683 + 9);
                let (base, formed, part) = g.landformed(x, z);
                let Some(part) = part else {
                    // Only moraines, drumlins and volcanoes, which raise,
                    // but for a caldera's floor (M17 task 3), on the base
                    // stripped to its resistant beds (M18 task 2); and a
                    // salt dome's hollow, by no more than its depth (M18
                    // task 5).
                    let caldera = g
                        .geology()
                        .cone(&g.elevation, x, z, base.height)
                        .is_some_and(|c| c.volcano.kind == geology::VolcanoKind::Caldera);
                    let stripped = g.stripped(x, z, base, &OnceCell::new());
                    let dome = g.salt_dome(x, z, base).min(0);
                    assert!(formed.height >= stripped + dome || caldera, "({x}, {z})");
                    continue;
                };
                assert!(
                    g.processes(x, z).flood > 0.0,
                    "mesa without flash floods at ({x}, {z})"
                );
                // Benches cut at most one step (60) to flatten; terracing
                // keeps heights in order, so it digs no pits.
                assert!(
                    formed.height >= base.height - 61,
                    "ground dug at ({x}, {z})"
                );
                let p = shape.size_x();
                assert_eq!(g.landformed(x - p, z + p), (base, formed, Some(part)));
                if part == landform::MesaPart::Top {
                    tops += 1;
                    // Walk out until the ground falls: a cliff drops 8+ over
                    // 4 blocks somewhere within 600,
                    // in one of the four directions.
                    let cliff = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|&(dx, dz)| {
                        let h = |k: i64| g.landformed(x + dx * k, z + dz * k).1.height;
                        (0..600).step_by(2).any(|k| h(k) - h(k + 4) >= 8)
                    });
                    cliffs += u32::from(cliff);
                }
            }
        }
        assert!(tops >= 50, "only {tops} mesa tops");
        assert!(
            cliffs * 2 >= tops,
            "{cliffs} of {tops} mesa tops reach a cliff"
        );
    }

    /// Moraines and drumlins where Earth puts them (M15 criterion 3): only
    /// where ice lay in the ice age, and drumlins streamlined along the
    /// ice's flow (Z) — the ground changes more across them than along.
    #[test]
    fn drumlins_lie_along_the_ice_flow() {
        let shape = WorldShape::DEFAULT;
        let g = Generator::new(0x7e22ac0de, shape);
        let (mut along, mut across, mut sites, mut moraines) = (0i64, 0i64, 0u32, 0u32);
        for j in 0..800i64 {
            for i in 0..800i64 {
                let (x, z) = (i * 254 + 13, j * 254 + 7);
                let name = g.landform(x, z);
                if name == Some("end moraine") {
                    moraines += 1;
                    assert!(
                        g.processes(x, z).ice > 0.0,
                        "a moraine where no ice lay at ({x}, {z})"
                    );
                }
                if name != Some("drumlins") {
                    continue;
                }
                assert!(
                    g.processes(x, z).ice > 0.0,
                    "drumlins where no ice lay at ({x}, {z})"
                );
                let raised = |x: i64, z: i64| {
                    let (b, f, _) = g.landformed(x, z);
                    f.height - b.height
                };
                // Inside a swarm only: at its edge the hills fade and the
                // ground beyond (a moraine, a slope) changes either way.
                if [(-40, 0), (40, 0), (0, -40), (0, 40)]
                    .iter()
                    .any(|&(dx, dz)| g.landform(x + dx, z + dz) != Some("drumlins"))
                {
                    continue;
                }
                for t in [-40, -20, 20, 40] {
                    along += (raised(x, z + t) - raised(x, z)).abs();
                    across += (raised(x + t, z) - raised(x, z)).abs();
                }
                sites += 1;
            }
        }
        assert!(
            sites >= 20 && moraines >= 20,
            "{sites} drumlin sites, {moraines} moraine"
        );
        eprintln!("{sites} drumlin sites inside swarms: across {across}, along {along}");
        assert!(
            across > 2 * along,
            "change across the flow {across}, along {along}"
        );
    }

    /// Inselbergs as Earth's are (M15 criterion 3): bare rock, standing
    /// up to 40–150 above the plain they rise from. (Where they stand is
    /// the weathering weight at each dome's centre: `rock_survey` and the
    /// process map show it.)
    #[test]
    fn inselbergs_stand_on_weathered_plains() {
        let shape = WorldShape::DEFAULT;
        let g = Generator::new(0x7e22ac0de, shape);
        let (mut domes, mut tallest) = (0u32, 0i64);
        // Finer than M15's 409-block grid: since M18 domes stand only on
        // granite and gneiss, and are fewer.
        for j in 0..1_500i64 {
            for i in 0..1_500i64 {
                let (x, z) = (i * 136 + 3, j * 136 + 1);
                let name = g.landform(x, z);
                if name != Some("inselberg") && name != Some("tor") {
                    continue;
                }
                let (b, f, _) = g.landformed(x, z);
                assert!(f.rock && f.height > b.height, "({x}, {z})");
                let top = g.surface(x, z).height;
                if g.ground(x, z).1.body == Body::Dry {
                    // Granite through (M16 task 5): at its top, at its
                    // foot, and a profile's depth under its foot.
                    let dome = f.height - b.height;
                    for y in [
                        top,
                        top - dome,
                        top - dome - materials::MAX_PROFILE_DEPTH + 1,
                    ] {
                        assert_eq!(
                            g.block_at(x, y, z),
                            vox_core::registry::GRANITE,
                            "({x}, {y}, {z}), dome {dome}"
                        );
                    }
                }
                if name == Some("inselberg") {
                    domes += 1;
                    tallest = tallest.max(f.height - b.height);
                }
            }
        }
        assert!(domes >= 10, "only {domes} dome samples");
        assert!((40..=160).contains(&tallest), "tallest {tallest}");
    }

    /// Transverse ridges run across the dune wind (M15 criterion 3): in the
    /// trades' core, ground changes far more along the wind (over crests
    /// and lee faces) than across it (along a crest).
    #[test]
    fn transverse_crests_run_across_the_wind() {
        let shape = WorldShape::DEFAULT;
        let g = Generator::new(0x7e22ac0de, shape);
        // The trades blow toward −X, tilted toward the equator by 22.5°.
        let (mut along, mut across, mut sites) = (0.0f64, 0.0f64, 0u32);
        for j in 0..400i64 {
            for i in 0..400i64 {
                let (x, z) = (i * 509 + 13, j * 509 + 7);
                let lat = shape.latitude_degrees(z).abs();
                if !(12.0..20.0).contains(&lat) || g.ground(x, z).0.sand < 6 {
                    continue;
                }
                let u = shape.canonical_z(z) as f64 / shape.size_z() as f64;
                let eq = if ((u * 4.0).floor() as i64) % 2 == 0 {
                    -1.0
                } else {
                    1.0
                };
                let (dx, dz) = (-0.924, eq * 0.383);
                let h = |t: f64, perpendicular: bool| {
                    let (ox, oz) = if perpendicular {
                        (-dz * t, dx * t)
                    } else {
                        (dx * t, dz * t)
                    };
                    g.ground(x + ox.round() as i64, z + oz.round() as i64)
                        .0
                        .sand as f64
                };
                for t in [-30.0, -15.0, 15.0, 30.0] {
                    along += (h(t, false) - h(0.0, false)).abs();
                    across += (h(t, true) - h(0.0, true)).abs();
                }
                sites += 1;
            }
        }
        assert!(sites >= 20, "only {sites} transverse sites");
        assert!(
            along > 2.0 * across,
            "change along the wind {along:.0}, across {across:.0} over {sites} sites"
        );
    }

    /// Rivers sit in their ground, never on walls (the owner's walk, M14):
    /// river shaping had built ground up to hold rivers whose levels, from
    /// the 128-block network, stood above the full-resolution ground — an
    /// 85-block wall under a mountain waterfall's pool, ridges along rivers
    /// crossing hillsides, raised platforms of floodplain. Around rivers of
    /// every size, counts the steps shaping makes between neighbouring
    /// columns over 10 blocks steeper than the natural ground's, and the
    /// columns it raises more than 16 blocks without a fill (sediment
    /// filling a hollow to a river's grade, flat and meeting its sides),
    /// or above the ground before M18's stripping lowered it.
    #[test]
    fn rivers_build_no_walls() {
        let shape = WorldShape::new(65_536, 65_536).unwrap();
        let g = Generator::new(0x41_7E45, shape);
        let d = g.drainage();
        let (nx, nz) = d.cells();
        let (cw, ch) = d.cell_blocks();
        let filled = |i: usize, j: usize| {
            let (h, l, _, _) = d.cell(i, j);
            l > h && !d.is_lake(i, j)
        };
        let (mut columns, mut cliffs, mut raised) = (0u32, Vec::new(), Vec::new());
        for j in (0..nz).step_by(4) {
            for i in (0..nx).step_by(4) {
                let (_, _, q, _) = d.cell(i, j);
                if q < drainage::STREAM_FROM_M3S || d.is_sea(i, j) || d.is_lake(i, j) {
                    continue;
                }
                let near_fill =
                    (0..9).any(|k| filled((i + nx + k % 3 - 1) % nx, (j + nz + k / 3 - 1) % nz));
                let (x0, z0) = ((i as f64 * cw) as i64, (j as f64 * ch) as i64);
                for z in (z0..z0 + ch as i64).step_by(2) {
                    for x in (x0..x0 + cw as i64).step_by(2) {
                        let (s, w) = g.ground(x, z);
                        if w.near.is_none_or(|n| n.out > 48.0) {
                            continue;
                        }
                        columns += 1;
                        let nat = g.eroded_surface(x, z).height;
                        let wet = |w: &Water| !matches!(w.body, drainage::Body::Dry);
                        // Dune sand and rain's ridges (M15) are the wind's
                        // and the rain's, not the river's shaping.
                        let shaped = s.height - s.sand - s.ridge;
                        // Above the ground before stripping (M18): a bank
                        // left standing where the layer would have lowered
                        // soft rock below a river's level moves a scarp's
                        // face off the river, and builds nothing.
                        if !wet(&w)
                            && !near_fill
                            && shaped - nat > 16
                            && shaped - nat - g.strip_cut(x, z) > 16
                        {
                            raised.push((x, z, shaped - nat));
                        }
                        let (sn, wn) = g.ground(x + 1, z);
                        if wet(&w) || wet(&wn) {
                            continue;
                        }
                        let nn = g.eroded_surface(x + 1, z).height;
                        let excess =
                            (shaped - (sn.height - sn.sand - sn.ridge)).abs() - (nat - nn).abs();
                        if excess > 10 {
                            cliffs.push((x, z, excess));
                        }
                    }
                }
            }
        }
        eprintln!(
            "{columns} columns by rivers: {} cliffs, {} raised",
            cliffs.len(),
            raised.len()
        );
        assert!(columns > 50_000, "only {columns} columns by rivers");
        assert!(
            cliffs.len() * 2_000 < columns as usize,
            "{} cliffs shaping made among {columns} columns, e.g. {:?}",
            cliffs.len(),
            &cliffs[..cliffs.len().min(6)]
        );
        // 1 in 2 000 until M18 (333 at version 32). Version 33 has 618:
        // hanging tributaries whose network levels stand over gorge walls
        // the rock now makes steeper, their banks raised to hold the pool
        // at the lip — M14's shaping of confluences, more often met, not a
        // new mechanism. Recorded in M18's retrospective for the walk.
        assert!(
            raised.len() * 1_000 < columns as usize,
            "{} columns raised 16+ blocks among {columns}, e.g. {:?}",
            raised.len(),
            &raised[..raised.len().min(6)]
        );
    }

    /// Rivers end at still water, and flats are cut, never built (the
    /// owner's walk, M14): a reach running on to its lake's or the sea's
    /// cell centre had built its channel and levees out across the water
    /// as a dike, and floodplains set a block above their river raised
    /// strips with steps at their edges. Around rivers of every size: no
    /// floodplain, wetland or delta stands above the ground the river (and
    /// any fill) left it, and no ground under a lake's cell or the sea is
    /// raised out of the water.
    #[test]
    fn rivers_end_at_still_water_and_flats_are_cut() {
        let shape = WorldShape::new(65_536, 65_536).unwrap();
        let g = Generator::new(0x41_7E45, shape);
        let d = g.drainage();
        let (nx, nz) = d.cells();
        let (cw, ch) = d.cell_blocks();
        let (mut flats, mut drowned) = (0u32, 0u32);
        let (mut raised_flats, mut raised_under) = (Vec::new(), Vec::new());
        for j in (0..nz).step_by(3) {
            for i in (0..nx).step_by(3) {
                let (_, _, q, (ri, rj)) = d.cell(i, j);
                if q < drainage::STREAM_FROM_M3S || d.is_sea(i, j) {
                    continue;
                }
                // The cell and its receiver: where a river meets the water.
                for (ci, cj) in [(i, j), (ri, rj)] {
                    let (x0, z0) = ((ci as f64 * cw) as i64, (cj as f64 * ch) as i64);
                    let (_, lake_level, _, _) = d.cell(ci, cj);
                    let still = if d.is_sea(ci, cj) {
                        Some(0)
                    } else if d.is_lake(ci, cj) {
                        Some(i64::from(lake_level))
                    } else {
                        None
                    };
                    for z in (z0..z0 + ch as i64).step_by(2) {
                        for x in (x0..x0 + cw as i64).step_by(2) {
                            let (s, w) = g.ground(x, z);
                            let nat = g.eroded_surface(x, z).height;
                            if matches!(w.body, Body::Floodplain | Body::Wetland | Body::Delta) {
                                flats += 1;
                                // The ground as the river and any fill left
                                // it, before the flats are laid.
                                let (before, _) = d.shape_column(
                                    x,
                                    z,
                                    nat,
                                    |x, z, l| g.elevation.meander_warp(x, z, l),
                                    |x, z| g.eroded_surface(x, z).height,
                                );
                                if s.height > before {
                                    raised_flats.push((x, z, s.height - before));
                                }
                            }
                            if let Some(level) = still
                                && nat < level
                            {
                                drowned += 1;
                                // Raised out of the water: a dike. (Slopes
                                // under it — a fill's or a higher lake's
                                // bank running down into it — are not.)
                                if s.height > nat && s.height >= level {
                                    raised_under.push((x, z, s.height - nat));
                                }
                            }
                        }
                    }
                }
            }
        }
        eprintln!("{flats} flat columns, {drowned} under still water");
        assert!(
            flats > 5_000 && drowned > 5_000,
            "{flats} flats, {drowned} drowned"
        );
        assert!(
            raised_flats.is_empty(),
            "{} of {flats} flats raised, e.g. {:?}",
            raised_flats.len(),
            &raised_flats[..raised_flats.len().min(6)]
        );
        assert!(
            raised_under.is_empty(),
            "{} of {drowned} columns under still water raised, e.g. {:?}",
            raised_under.len(),
            &raised_under[..raised_under.len().min(6)]
        );
    }

    /// Rivers run in valleys, not slots (the owner's walk, M14): beside a
    /// mountain river a lake's bank, a fill's slope and a ledge each raised
    /// the ground back up after the channel's banks were cut, and the river
    /// was seated 27 blocks below the lake it drains — water in a slot one
    /// block wide and 13 deep, the owner's "insanely deep grooves", at
    /// their VIEW (−51 679, −82 227). There, and around rivers of every size
    /// in another world, the ground a block or two from a channel stands no
    /// more than a few blocks above its water (beside a waterfall, where the
    /// pool above is near, it may).
    #[test]
    fn rivers_run_in_valleys_not_slots() {
        // `rivers::POND_REACH`: how far a river's bank keeps its level.
        const LEVEE_FLAT: i64 = 24;
        let slots = |g: &Generator, columns: &mut dyn Iterator<Item = (i64, i64)>| {
            let (mut banks, mut slots) = (0u32, Vec::new());
            for (x, z) in columns {
                let (s, w) = g.ground(x, z);
                let Some(n) = w.near else { continue };
                if w.body != Body::Dry || !(0.0..2.0).contains(&n.out) {
                    continue;
                }
                banks += 1;
                // A 45° bank from a block above the water rises ~3 here;
                // uneven ground and stepping water allow a few more.
                if s.height <= n.level + 8 {
                    continue;
                }
                // Beside a waterfall the bank of the water above stands
                // that far over the water below, and should: it is what
                // holds the upper river. A slot is ground high above ALL
                // the water near it. (Milestone 16 gave rivers mountain
                // chains to come down, and torrents with falls every few
                // blocks went from rare to common.)
                let highest = (-3..=3)
                    .flat_map(|dz| (-3..=3).map(move |dx| (dx, dz)))
                    .map(|(dx, dz)| wet_top(&g.ground(x + dx, z + dz).1))
                    .max()
                    .unwrap_or(i64::MIN);
                if s.height <= highest + 8 {
                    continue;
                }
                // Nor where it is the levee of higher water farther off:
                // a river's bank holds its level out to the pond reach
                // and falls at 45° beyond (`rivers`), so where a slower
                // river runs above a torrent a few tens of blocks away —
                // a hanging valley over a gorge, common since rock made
                // hard reaches steep (M18) — the bank between them stands
                // over the lower water, and should.
                let levee = (-20..=20i64)
                    .flat_map(|j| (-20..=20i64).map(move |i| (2 * i, 2 * j)))
                    .filter(|&(dx, dz)| dx * dx + dz * dz <= 40 * 40)
                    .map(|(dx, dz)| {
                        let k = ((dx * dx + dz * dz) as f64).sqrt() as i64;
                        let w = wet_top(&g.ground(x + dx, z + dz).1);
                        w.saturating_add(1 - (k - LEVEE_FLAT).max(0))
                    })
                    .max()
                    .unwrap_or(i64::MIN);
                if s.height > levee + 1 {
                    slots.push((x, z, s.height - n.level));
                }
            }
            (banks, slots)
        };
        // The default world's largest rivers. (Until generator version 9
        // this was the owner's own view of the slot, at a place the
        // tectonic framework has since moved.)
        let g = Generator::new(0x0007_E22A_C0DE, WorldShape::DEFAULT);
        let d = g.drainage();
        let (nx, nz) = d.cells();
        let (cw, ch) = d.cell_blocks();
        let mut largest: Vec<(f32, usize, usize)> = (0..nz)
            .flat_map(|j| (0..nx).map(move |i| (i, j)))
            .filter(|&(i, j)| !d.is_sea(i, j) && !d.is_lake(i, j))
            .map(|(i, j)| (d.cell(i, j).2, i, j))
            .collect();
        largest.sort_by(|a, b| b.0.total_cmp(&a.0));
        // Down the list until at least 300 dry banks are in: the six
        // largest cells had been one river's last stretch, and since M18's
        // karst moved the network that stretch is a delta of lakes and
        // wetlands in the wet tropics, with too few dry banks to judge (35).
        let (mut banks, mut found, mut cells) = (0, Vec::new(), 0);
        for &(_, i, j) in &largest {
            if banks >= 300 || cells == 40 {
                break;
            }
            let (x0, z0) = ((i as f64 * cw) as i64, (j as f64 * ch) as i64);
            let mut here =
                (z0..z0 + ch as i64).flat_map(|z| (x0..x0 + cw as i64).map(move |x| (x, z)));
            let (b, f) = slots(&g, &mut here);
            banks += b;
            found.extend(f);
            cells += 1;
        }
        eprintln!("{banks} banks in the {cells} largest river cells");
        assert!(
            banks > 100,
            "only {banks} bank columns on the largest rivers"
        );
        assert!(
            found.len() * 200 < banks as usize,
            "{} of {banks} banks on the largest rivers stand 9+ above them, e.g. {:?}",
            found.len(),
            &found[..found.len().min(8)]
        );
        // Rivers of every size.
        let g = Generator::new(0x41_7E45, WorldShape::new(65_536, 65_536).unwrap());
        let d = g.drainage();
        let (nx, nz) = d.cells();
        let (cw, ch) = d.cell_blocks();
        let mut cells = (0..nz)
            .step_by(3)
            .flat_map(|j| (0..nx).step_by(3).map(move |i| (i, j)));
        let mut all = Vec::new();
        for (i, j) in &mut cells {
            let (_, _, q, _) = d.cell(i, j);
            if q < drainage::STREAM_FROM_M3S || d.is_sea(i, j) || d.is_lake(i, j) {
                continue;
            }
            let (x0, z0) = ((i as f64 * cw) as i64, (j as f64 * ch) as i64);
            all.extend(
                (z0..z0 + ch as i64)
                    .flat_map(|z| (x0..x0 + cw as i64).step_by(2).map(move |x| (x, z))),
            );
        }
        let (banks, found) = slots(&g, &mut all.into_iter());
        eprintln!("{banks} bank columns, {} in slots", found.len());
        assert!(banks > 20_000, "only {banks} bank columns");
        assert!(
            found.len() * 200 < banks as usize,
            "{} of {banks} banks stand 9+ above their river, e.g. {:?}",
            found.len(),
            &found[..found.len().min(8)]
        );
    }

    /// No dry line crosses a pond (the owner's first version 9 flight,
    /// `docs/gallery/m16/flight1-5-lake-lines.jpg`). A river held at its
    /// receiver's level over a flat plain pools beside it; where the
    /// plain's ground lay a block below the water it flooded, and where it
    /// lay at the water's level it stayed dry — the plain's own one-block
    /// contours stood across the pond as green lines and arcs. A strip of
    /// dry ground at a pond's level, up to four blocks wide, with the pond
    /// on both sides, is such a line.
    #[test]
    fn no_dry_lines_cross_a_pond() {
        let g = Generator::new(0x0007_E22A_C0DE, WorldShape::DEFAULT);
        let d = g.drainage();
        let (nx, nz) = d.cells();
        let (cw, ch) = d.cell_blocks();
        let (mut ponds, mut lines) = (0u32, Vec::new());
        let mut look = |x0: i64, z0: i64, span: i64| -> u32 {
            let mut found = 0;
            for z in z0..z0 + span {
                for x in x0..x0 + span {
                    let (s, w) = g.ground(x, z);
                    if w.body == Body::Lake {
                        found += 1;
                        continue;
                    }
                    if wet_top(&w) >= s.height || w.near.is_none() {
                        continue;
                    }
                    // Along each axis, the first column either way that
                    // is not dry ground at this height, within four blocks.
                    let level_here = s.height;
                    let end = |dx: i64, dz: i64| {
                        (1..=4).find_map(|k| {
                            let (x, z) = (x + k * dx, z + k * dz);
                            let (s, w) = g.ground(x, z);
                            (w.body == Body::Lake || s.height != level_here)
                                .then_some((w.body == Body::Lake).then_some(w.level))
                        })
                    };
                    for (dx, dz) in [(1, 0), (0, 1)] {
                        if let (Some(Some(a)), Some(Some(b))) = (end(-dx, -dz), end(dx, dz))
                            && a == b
                            && level_here == a
                        {
                            lines.push((x, z, a));
                        }
                    }
                }
            }
            found
        };
        // The owner's view, then the lowland rivers of one region.
        ponds += look(29_120, 7_820, 80);
        // Until enough ponds are found. (Until M18 the owner's view alone
        // held 219 pond columns and sixteen river cells none; rock moved
        // that view's river, and ponds are found along rivers anywhere.)
        let mut cells = 0;
        'cells: for j in (100..nz).step_by(37) {
            for i in (100..nx).step_by(37) {
                cells += 1;
                if ponds > 400 || cells > 2_000 {
                    break 'cells;
                }
                let (_, _, q, _) = d.cell(i, j);
                if q >= 0.05 && !d.is_lake(i, j) && !d.is_sea(i, j) {
                    ponds += look((i as f64 * cw) as i64, (j as f64 * ch) as i64, cw as i64);
                }
            }
        }
        eprintln!("{ponds} pond columns, {} dry lines", lines.len());
        assert!(ponds > 200, "only {ponds} pond columns");
        // Where two rivers' ponds meet, each 24 blocks from its own
        // channel, each pond's holding bank stands at the edge and the two
        // make a ridge a block or two wide between them — a natural levee,
        // rare (81 strips before the fix, 6 after, at the owner's view).
        assert!(
            lines.len() * 100 < ponds as usize,
            "{} dry columns at a pond's level between its water, e.g. {:?}",
            lines.len(),
            &lines[..lines.len().min(8)]
        );
    }

    /// No dry ground stands at or above a lake inside its reach where the
    /// ground began well under it. `rivers_end_at_still_water...` looks
    /// only at a lake's own cells; this looks wherever a lake reaches,
    /// its neighbours' cells included. (Written for the owner's first
    /// version 9 flight's "lines in the lake"; those proved to be a pond's,
    /// `no_dry_lines_cross_a_pond`, and this passes — kept as the guard
    /// for lakes.)
    #[test]
    fn no_dry_lines_cross_a_lake() {
        let g = Generator::new(0x0007_E22A_C0DE, WorldShape::DEFAULT);
        let d = g.drainage();
        let (nx, nz) = d.cells();
        let (cw, ch) = d.cell_blocks();
        let warp = |x: i64, z: i64, l: f32| g.elevation.meander_warp(x, z, l);
        let (mut under, mut lines) = (0u32, Vec::new());
        let mut check = |x: i64, z: i64| {
            let Some(level) = d.lake_at(x, z, warp) else {
                return;
            };
            let nat = g.eroded_surface(x, z).height;
            if nat >= level - 1 {
                return; // a shore: ground near the water's level
            }
            under += 1;
            let (s, w) = g.ground(x, z);
            if wet_top(&w) < level && s.height >= level {
                lines.push((x, z, nat, s.height, level));
            }
        };
        // The owner's view, then lakes across the world that rivers enter.
        for z in (7_770..7_890).step_by(2) {
            for x in (29_070..29_270).step_by(2) {
                check(x, z);
            }
        }
        let mut lakes = 0;
        for j in (0..nz).step_by(7) {
            for i in (0..nx).step_by(7) {
                if !d.is_lake(i, j) || lakes >= 60 {
                    continue;
                }
                lakes += 1;
                let (x0, z0) = (
                    ((i as f64 - 1.0) * cw) as i64,
                    ((j as f64 - 1.0) * ch) as i64,
                );
                for z in (z0..z0 + (3.0 * ch) as i64).step_by(3) {
                    for x in (x0..x0 + (3.0 * cw) as i64).step_by(3) {
                        check(x, z);
                    }
                }
            }
        }
        eprintln!("{lakes} lakes, {under} columns under them");
        assert!(
            lakes >= 20 && under > 10_000,
            "{lakes} lakes, {under} under"
        );
        assert!(
            lines.is_empty(),
            "{} of {under} columns under a lake stand dry at or above it, e.g. {:?}",
            lines.len(),
            &lines[..lines.len().min(8)]
        );
    }

    /// The seabed fines outward (the owner's first version 9 flight,
    /// `docs/gallery/m16/flight1-2-shore-drop.jpg`): sand and gravel near
    /// shore, silt beyond, mud in the deep — as Earth's shelves are
    /// sorted by the waves — never sand or gravel straight against mud.
    /// They had met in one hard line where shallow sea became deep ocean.
    #[test]
    fn the_seabed_grades_from_sand_to_mud() {
        use vox_core::registry as r;
        let g = Generator::new(0x0007_E22A_C0DE, WorldShape::DEFAULT);
        let size = WorldShape::DEFAULT.size_x();
        let top = |x: i64, z: i64| {
            let h = g.surface_height(x, z);
            (h < -2).then(|| g.block_at(x, h, z))
        };
        let coarse = [r::SAND, r::GRAVEL];
        let (mut beds, mut silt, mut seams) = (0u32, 0u32, Vec::new());
        // Lines out from the coast: wherever a line crosses into the sea.
        for k in 0..600i64 {
            let z = k * 104_729 % size;
            let x0 = k * 7_919 % size;
            let mut last = top(x0, z);
            for x in x0 + 1..x0 + 4_000 {
                let here = top(x, z);
                if let (Some(a), Some(b)) = (last, here) {
                    beds += 1;
                    silt += u32::from(b == r::SILT);
                    if (coarse.contains(&a) && b == r::MUD) || (a == r::MUD && coarse.contains(&b))
                    {
                        seams.push((x, z, a, b));
                    }
                }
                last = here;
            }
        }
        eprintln!("{beds} seabed steps, {silt} silt, {} seams", seams.len());
        assert!(beds > 100_000 && silt > 1_000, "{beds} beds, {silt} silt");
        assert!(
            seams.is_empty(),
            "{} places where sand or gravel meets mud, e.g. {:?}",
            seams.len(),
            &seams[..seams.len().min(6)]
        );
    }

    /// A rough coast alternates (the owner's first version 9 flight,
    /// `docs/gallery/m16/flight1-1-sand-curve.jpg`): rocky on its headlands,
    /// beaches in its bays — not one material along the whole shore in
    /// bands parallel to the water. Of the shore where the region is rough,
    /// neither rock nor beach is under a fifth.
    #[test]
    fn rough_coasts_alternate_rock_and_beach() {
        use crate::biome::Biome;
        let g = Generator::new(0x0007_E22A_C0DE, WorldShape::DEFAULT);
        let size = WorldShape::DEFAULT.size_x();
        let (mut rock, mut beach) = (0u32, 0u32);
        for k in 0..3_000_000i64 {
            let (x, z) = (k * 7_919 % size, k * 104_729 % size);
            let s = g.surface(x, z);
            if !(1..=3).contains(&s.height) || s.relief < 0.3 {
                continue;
            }
            match g.column(x, z).biome {
                Biome::RockyCoast => rock += 1,
                Biome::SandBeach | Biome::ShingleBeach => beach += 1,
                _ => {}
            }
        }
        let shore = f64::from(rock + beach);
        eprintln!("rough shore: {rock} rock, {beach} beach");
        assert!(shore > 300.0, "only {shore} rough shore columns");
        assert!(
            f64::from(rock) > 0.2 * shore && f64::from(beach) > 0.2 * shore,
            "rough shore is {rock} rock and {beach} beach"
        );
    }

    /// The sea is only by the sea (the owner's third flight, M14): a lake at
    /// sea level in a hot desert, far from the coast, had a ring of "rocky
    /// coast" stone round it, coast and sea being classed by height alone;
    /// and an inland basin below sea level, which the sea's rule fills with
    /// water, had a dry river carried across it on a causeway.
    ///
    /// Until generator version 9 this looked at the owner's two VIEWs.
    /// The tectonic framework moved those places, and gave the world many
    /// more like the first — a rift's floor drops below sea level far
    /// inland — so now it looks everywhere deep inside a continent, at all
    /// ground that began below sea level: no coast or sea biome there.
    ///
    /// The second view's check, that ground below sea level is never
    /// raised, was true of that basin and is not true in general: M14
    /// fills hollows with sediment to their river's grade, and a rift is
    /// a hollow. What it guarded — a river built out across standing
    /// water as a causeway — is `rivers_end_at_still_water_and_flats_are_cut`
    /// and `rivers_build_no_walls`, which look at every river.
    #[test]
    fn the_sea_is_only_by_the_sea() {
        let g = Generator::new(0x0007_E22A_C0DE, WorldShape::DEFAULT);
        let size = WorldShape::DEFAULT.size_x();
        let (mut inland, mut below) = (0u32, 0u32);
        let mut by_the_sea = Vec::new();
        for k in 0..400_000i64 {
            let (x, z) = (k * 7_919 % size, k * 104_729 % size);
            // Three kilometres inside continental crust: farther than any
            // coast wanders from its edge.
            if g.tectonics().continentalness(x, z) < 3_000.0 {
                continue;
            }
            inland += 1;
            if g.eroded_surface(x, z).height >= 0 {
                continue;
            }
            below += 1;
            let biome = g.column(x, z).biome;
            if biome.is_coast() || biome.is_sea() {
                by_the_sea.push((x, z, biome));
            }
        }
        assert!(
            inland > 20_000 && below > 100,
            "{below} of {inland} inland columns began below the sea"
        );
        assert!(
            by_the_sea.is_empty(),
            "{} of {below}: coast or sea inland: {:?}",
            by_the_sea.len(),
            &by_the_sea[..by_the_sea.len().min(8)]
        );
    }

    /// A lake's surface is in the span streaming loads (M14): it can stand
    /// tens of blocks above its bed, in chunk layers above the ground's.
    #[test]
    fn the_surface_span_reaches_standing_water() {
        let g = Generator::new(0x0007_E22A_C0DE, WorldShape::DEFAULT);
        let d = g.drainage();
        let (nx, nz) = d.cells();
        let (cw, ch) = d.cell_blocks();
        let mut checked = 0;
        'cells: for j in (0..nz).step_by(5) {
            for i in (0..nx).step_by(5) {
                let x = ((i as f64 + 0.5) * cw) as i64;
                let z = ((j as f64 + 0.5) * ch) as i64;
                let (s, w) = g.ground(x, z);
                if wet_top(&w) < s.height + 2 * CHUNK_SIZE as i64 {
                    continue;
                }
                let (lo, hi) = g.surface_span_chunks(x >> 5, z >> 5);
                assert!(lo <= s.height >> 5 && (w.level >> 5) <= hi, "({x}, {z})");
                checked += 1;
                if checked == 20 {
                    break 'cells;
                }
            }
        }
        assert!(checked > 0, "no deep lake to check");
    }

    /// Criterion 8 for water (M14 task 5): at full resolution the LOD's cell
    /// is the column, so its water is the column's own — a river's, a
    /// lake's or the sea's, at that level — or its ice.
    #[test]
    fn lod_water_is_the_columns_water() {
        let shape = WorldShape::new(65_536, 65_536).unwrap();
        let g = Generator::new(0x41_7E45, shape);
        let d = g.drainage();
        let (nx, nz) = d.cells();
        let (cw, ch) = d.cell_blocks();
        let mut wet = 0;
        for j in (0..nz).step_by(37) {
            for i in (0..nx).step_by(37) {
                let (ox, oz) = ((i as f64 * cw) as i64, (j as f64 * ch) as i64);
                let (heights, _, water, frozen, _) = g.lod_surface(ox, oz, 1, LodSampling::Exact);
                for k in 0..heights.len() {
                    let (x, z) = (ox + (k % 32) as i64, oz + (k / 32) as i64);
                    let (s, w) = g.ground(x, z);
                    let top = wet_top(&w);
                    // Frozen water is water too (ADR-0027), ice at its top.
                    if frozen[k] {
                        assert_eq!(
                            g.block_at(x, i64::from(water[k]), z),
                            vox_core::registry::ICE
                        );
                    }
                    let expect = if top > s.height {
                        top as i32
                    } else if s.height < SEA_LEVEL_BLOCKS {
                        SEA_LEVEL_BLOCKS as i32
                    } else {
                        i32::MIN
                    };
                    assert_eq!(water[k], expect, "({x}, {z})");
                    wet += usize::from(top > s.height);
                }
            }
        }
        assert!(wet > 0, "no river or lake sampled");
    }

    /// Chunks far above any surface are all air and stored uniformly.
    #[test]
    fn high_chunks_are_uniform_air() {
        let worldgen = Generator::new(7, WorldShape::DEFAULT);
        let chunk = worldgen.generate_chunk(ChunkPos::new(0, 100, 0)); // y 3200+
        assert!(chunk.is_all_air());
        assert!(chunk.is_uniform());
    }

    /// Chunks far below any surface are their columns' rock (ADR-0028 §5),
    /// block for block, and never stone; below the floor, one block of
    /// plastic rock stored uniformly.
    #[test]
    fn deep_chunks_are_their_columns_rock() {
        let g = Generator::new(7, WorldShape::DEFAULT);
        let deep = g.generate_chunk(ChunkPos::new(0, -100, 0)); // y -3200..
        assert!(deep.is_uniform());
        assert_eq!(
            deep.get(LocalPos::new(0, 0, 0)),
            vox_core::registry::PLASTIC_ROCK
        );
        let mut kinds = std::collections::HashSet::new();
        for (cx, cz) in [(0, 0), (37, -12), (-80, 140), (200, 55), (-150, -90)] {
            let (lo, _) = g.surface_span_chunks(cx, cz);
            for cy in [lo - 2, lo - 6, lo - 15] {
                let pos = ChunkPos::new(cx, cy, cz);
                let chunk = g.generate_chunk(pos);
                let o = pos.origin();
                for lz in 0..32u8 {
                    for lx in 0..32u8 {
                        let (x, z) = (o.x + lx as i64, o.z + lz as i64);
                        let strata = g.geology().strata(&g.elevation, x, z);
                        for ly in 0..32u8 {
                            let y = o.y + ly as i64;
                            let b = chunk.get(LocalPos::new(lx, ly, lz));
                            assert_ne!(b, blocks::STONE, "stone at ({x}, {y}, {z})");
                            assert_eq!(b, geology::rock_at(&strata, x, y, z), "({x}, {y}, {z})");
                            kinds.insert(b);
                        }
                    }
                }
            }
        }
        assert!(kinds.len() >= 3, "only {kinds:?} under five places");
    }

    /// Soil lies on the bedrock (M16 task 5): down every land column, the
    /// first rock under the soil is the column's own bed — not a profile's
    /// stand-in (the sandstone M13 put under deserts and beaches) — or,
    /// on a dry cliff or in badlands, the coloured bands of a clastic bed,
    /// or an inselberg's granite. Several thousand columns, every biome on
    /// land.
    #[test]
    fn soil_lies_on_the_bedrock() {
        use vox_core::registry as r;
        let g = Generator::new(0x0007_E22A_C0DE, WorldShape::DEFAULT);
        let step = g.shape().size_x() / 64;
        let band = |b| {
            matches!(
                b,
                r::BADLANDS_ORANGE | r::BADLANDS_RED | r::BADLANDS_TAN | r::RED_SANDSTONE
            )
        };
        let (mut columns, mut deserts, mut bands) = (0u32, 0u32, 0u32);
        for j in 0..64i64 {
            for i in 0..64i64 {
                let (x, z) = (i * step + 7, j * step + 11);
                let top = g.surface(x, z).height;
                if top <= 0 {
                    continue;
                }
                let col = g.column(x, z);
                let strata = g.geology().strata(&g.elevation, x, z);
                columns += 1;
                if matches!(col.biome, biome::Biome::HotDesert | biome::Biome::SandBeach) {
                    deserts += 1;
                }
                for y in (top - 40..=top).rev() {
                    let b = g.block_at(x, y, z);
                    if geology::rock_class(b) == geology::RockClass::Other
                        || (b == r::CHERT && geology::cobble(x, y, z))
                    {
                        continue; // soil, sand, water, ice, air; a cobble in it
                    }
                    let bed = geology::rock_at(&strata, x, y, z);
                    if b == bed {
                        break;
                    }
                    if band(b) {
                        assert!(
                            geology::is_clastic(bed),
                            "bands over {bed:?} at ({x}, {y}, {z}), {:?}",
                            col.biome
                        );
                        bands += 1;
                        break;
                    }
                    assert!(
                        b == r::GRANITE && col.surface.dome > 0,
                        "{b:?} on {bed:?} at ({x}, {y}, {z}), {:?}",
                        col.biome
                    );
                    break;
                }
            }
        }
        eprintln!("{columns} land columns, {deserts} desert and beach, {bands} banded");
        assert!(
            columns > 500 && deserts > 20,
            "{columns} columns, {deserts} deserts"
        );
    }

    /// Till where the last ice age's ice lay, loess on the dry grassland
    /// beyond it and at the deserts' edges (M16 task 5, `docs/geology.md`
    /// §9): each under the topsoil, each where Earth has it, and both
    /// found in the default world.
    #[test]
    fn till_where_the_ice_lay_and_loess_beyond_it() {
        use vox_core::registry as r;
        let g = Generator::new(0x0007_E22A_C0DE, WorldShape::DEFAULT);
        let step = g.shape().size_x() / 96;
        let (mut land, mut till, mut loess) = (0u32, 0u32, 0u32);
        for j in 0..96i64 {
            for i in 0..96i64 {
                let (x, z) = (i * step + 5, j * step + 3);
                let top = g.surface(x, z).height;
                if top <= 0 {
                    continue;
                }
                land += 1;
                let col = g.column(x, z);
                let under = g.block_at(x, top - 1, z);
                let (sea_c, _) = g.climate().sample(x, z);
                let abs_s = (g.shape().latitude_sine(z) as f32).abs();
                let ice = landform::glaciation(
                    landform::ice_age_temperature(sea_c, abs_s, top),
                    col.precipitation,
                );
                if under == r::TILL {
                    till += 1;
                    // The column's own boundary noise moves its climate a
                    // little from the map's.
                    assert!(ice > 0.2, "till at ({x}, {z}) with ice {ice}");
                }
                if under == r::LOESS {
                    loess += 1;
                    assert!(
                        matches!(
                            col.biome,
                            biome::Biome::TemperateGrassland | biome::Biome::HotSteppe
                        ),
                        "loess under {:?} at ({x}, {z})",
                        col.biome
                    );
                    assert!(ice < TILL_FROM + 0.2, "loess under the ice at ({x}, {z})");
                }
            }
        }
        eprintln!("{land} land columns: till under {till}, loess under {loess}");
        assert!(till * 100 > land, "till under {till} of {land}");
        assert!(loess * 200 > land, "loess under {loess} of {land}");
    }

    /// No chunk carries `stone` any more (ADR-0028 §5): soil lies on the
    /// bedrock, and every bare cliff and peak is its bed's rock. A stack of
    /// chunks through the surface in many places.
    #[test]
    fn no_stone_is_generated() {
        let g = Generator::new(0x0007_E22A_C0DE, WorldShape::DEFAULT);
        for k in 0..24i64 {
            let (cx, cz) = (k * 7_919 % 6_400 - 3_200, k * 104_729 % 6_400 - 3_200);
            let (lo, hi) = g.surface_span_chunks(cx, cz);
            for cy in lo - 1..=hi {
                let chunk = g.generate_chunk(ChunkPos::new(cx, cy, cz));
                assert!(
                    !chunk.may_contain(|b| b == blocks::STONE),
                    "stone in chunk ({cx}, {cy}, {cz})"
                );
            }
        }
    }

    /// Surface height is independent of which chunk asks for it (no
    /// chunk-local coordinate leaking into the noise).
    #[test]
    fn surface_height_is_global() {
        let worldgen = Generator::new(99, WorldShape::DEFAULT);
        // Column at world x=32 is local x=0 of chunk 1 and "x=32" globally;
        // it must have one canonical height regardless.
        let h = worldgen.surface_height(32, 5);
        assert_eq!(h, worldgen.surface_height(32, 5));
        // Adjacent columns differ by small amounts (smoothness sanity).
        let h_next = worldgen.surface_height(33, 5);
        assert!((h - h_next).abs() <= 3, "terrain implausibly jagged");
    }

    /// Noise stays in range so heights are bounded and sane.
    #[test]
    fn stages_stay_in_their_ranges() {
        let e = Generator::new(123, WorldShape::DEFAULT).elevation().clone();
        for x in (-4_000..4_000).step_by(37) {
            for z in (-4_000..4_000).step_by(211) {
                for v in [e.continent(x, z), e.detail(x, z)] {
                    assert!((-1.0..=1.0).contains(&v), "signed stage out of range: {v}");
                }
                for v in [e.relief(x, z), e.orogeny(x, z)] {
                    assert!((0.0..=1.0).contains(&v), "unit stage out of range: {v}");
                }
            }
        }
    }

    /// Terrain sampled at fixed places, folded into one number.
    fn terrain_fingerprint() -> u64 {
        let g = Generator::new(0x0007_E22A_C0DE, WorldShape::DEFAULT);
        let mut h = 0xCBF2_9CE4_8422_2325u64; // FNV-1a
        let mut eat = |bytes: &[u8]| {
            for &b in bytes {
                h = (h ^ b as u64).wrapping_mul(0x0100_0000_01B3);
            }
        };
        for i in 0..512i64 {
            let (x, z) = (i * 7_919 - 1_000_000, i * 104_729 + 3);
            eat(&g.surface_height(x, z).to_le_bytes());
        }
        // Chunk contents too: what fills the space around the surface can
        // change without moving a single height — the sea did (version 2).
        // Several layers around the surface of scattered columns, land and
        // ocean alike, catch the fill rules and every fast path.
        let s = CHUNK_SIZE as i64;
        for i in 0..24i64 {
            let (cx, cz) = (i * 1_987 - 20_000, i * 3_571 + 11);
            let surface = g.surface_height(cx * s, cz * s).div_euclid(s);
            let top = surface.max(vox_core::SEA_SURFACE_CHUNK_Y);
            for cy in surface - 1..=top + 1 {
                let chunk = g.generate_chunk(ChunkPos::new(cx, cy, cz));
                for pos in LocalPos::iter() {
                    eat(&chunk.get(pos).0.to_le_bytes());
                }
            }
        }
        // Caves (M19): scattered chunks almost never meet one, so chunks
        // through the shapes of a karst region, each kind of part.
        let caves = g.caves.shapes_near(&g, 147_000, 37_000, 148_000, 38_000);
        let springs = caves
            .iter()
            .filter(|s| s.part == caves::Part::Spring)
            .take(4);
        // And lava tubes on a shield (task 4).
        let tubes = g.caves.tubes_near(&g, 110_000, 7_000, 113_000, 9_500);
        // And doline shafts (task 6 found most were upside down), and a
        // fallen chamber roof.
        let shafts: Vec<caves::Shape> = g
            .caves
            .shapes_near(&g, 145_200, 35_100, 149_200, 39_100)
            .into_iter()
            .filter(|s| {
                (s.part == caves::Part::Shaft && s.a[0] == s.b[0] && s.a[2] == s.b[2])
                    || s.part == caves::Part::Collapse
            })
            .collect();
        // And rock shelters under caprock (task 5).
        let shelters = g.caves.shelters_near(&g, 39_000, 15_500, 42_000, 18_500);
        for shape in caves
            .iter()
            .step_by(11)
            .take(12)
            .chain(springs)
            .chain(tubes.iter().step_by(7).take(6))
            .chain(shelters.iter().step_by(5).take(6))
            .chain(shafts.iter().take(4))
        {
            let c = |k: usize| (shape.a[k].floor() as i64) >> 5;
            let chunk = g.generate_chunk(ChunkPos::new(c(0), c(1), c(2)));
            for pos in LocalPos::iter() {
                eat(&chunk.get(pos).0.to_le_bytes());
            }
        }
        // Ore (M20): a chunk through the centre of a deposit of each type,
        // at its ground and a layer under.
        for (kind, x, z) in [
            (ore::Kind::NativeCopper, 114_019, 9_204),
            (ore::Kind::BogIron, 43_286, 1_051),
            (ore::Kind::Potash, 33_721, 1_311),
            (ore::Kind::Clinker, 34_609, 3_528),
            (ore::Kind::Porphyry, 31_881, 1_394),
            (ore::Kind::Skarn, 29_262, 12_956),
            (ore::Kind::Greisen, 38_367, 3_062),
            (ore::Kind::Epithermal, 29_043, 13_406),
            (ore::Kind::OrogenicGold, 39_945, 597),
            (ore::Kind::Vms, 142_158, 4_168),
            (ore::Kind::Chromite, 37_392, 525),
            (ore::Kind::Kimberlite, 47_087, 2_746),
            (ore::Kind::IronFormation, 139_368, 53_448),
            (ore::Kind::SedimentCopper, 34_967, 4_690),
            (ore::Kind::Mvt, 73_133, 106_095),
            (ore::Kind::Laterite, 33_002, 3_130),
        ] {
            let near = g
                .ores
                .near_of(&g, kind, x - 2_000, z - 2_000, x + 2_000, z + 2_000);
            for d in near.iter().take(2) {
                let (cx, cz) = ((d.x as i64) >> 5, (d.z as i64) >> 5);
                let cy = g.surface_height(d.x as i64, d.z as i64) >> 5;
                for cy in [cy, cy - 1] {
                    let chunk = g.generate_chunk(ChunkPos::new(cx, cy, cz));
                    for pos in LocalPos::iter() {
                        eat(&chunk.get(pos).0.to_le_bytes());
                    }
                }
            }
        }
        // Placers (M20 task 5): the river beds of a gold and a tin train.
        for (x, z) in [(41_984, 2_956), (127_488, 928)] {
            let h = g.surface_height(x, z);
            for cy in [(h - 1) >> 5, h >> 5] {
                let chunk = g.generate_chunk(ChunkPos::new(x >> 5, cy, z >> 5));
                for pos in LocalPos::iter() {
                    eat(&chunk.get(pos).0.to_le_bytes());
                }
            }
        }
        // Contact springs (M19 task 3): a few pools, column by column.
        let seeps = g.seeps.sites_in(30_000, 0, 40_000, 4_000);
        for site in seeps.iter().filter(|s| g.seep_level(**s).is_some()).take(4) {
            for d in -4..=4 {
                let (gs, gw) = g.ground(site.x + d, site.z);
                eat(&gs.height.to_le_bytes());
                eat(&wet_top(&gw).to_le_bytes());
            }
        }
        // Biomes and surfaces (M13), at enough scattered columns to land on
        // biome edges: a change to classification or materials shows here
        // even where it moves no height and misses the chunks above.
        for i in 0..4_096i64 {
            let (x, z) = (i * 5_003 - 77_777, i * 70_001 + 19);
            let col = g.column(x, z);
            eat(&[col.biome as u8]);
            eat(&g.block_at(x, col.surface.height, z).0.to_le_bytes());
        }
        // Water (M14): scattered columns almost never land on a river, so a
        // change to channels, banks, lakes, waterfalls or wetlands moved no
        // pin. Sites chosen from the network itself — every kind of river,
        // waterfalls, lakes, closed basins — each sampled across its banks.
        let d = g.drainage();
        let (nx, nz) = d.cells();
        let (cw, ch) = d.cell_blocks();
        let mut sites: Vec<(usize, usize)> = Vec::new();
        // Four kinds, waterfalls, lakes, sinks, large mouths (deltas), wide
        // lowland rivers (floodplains, oxbows).
        let mut wanted = [8, 8, 8, 8, 8, 8, 8, 8, 32usize]; // oxbows are patchy
        for j in (0..nz).step_by(3) {
            for i in (0..nx).step_by(3) {
                let (_, _, q, (ri, rj)) = d.cell(i, j);
                let slot = if !d.is_sea(i, j) && d.is_sea(ri, rj) && q >= 0.5 {
                    Some(7)
                } else if q >= 1.0 && d.river_kind_at(i, j) == Some(drainage::RiverKind::Meandering)
                {
                    Some(8)
                } else if d.waterfall_at(i, j) {
                    Some(4)
                } else if let Some(k) = d.river_kind_at(i, j) {
                    Some(k as usize)
                } else if d.is_sink(i, j) {
                    Some(6)
                } else if d.is_lake(i, j) {
                    Some(5)
                } else {
                    None
                };
                if let Some(k) = slot
                    && wanted[k] > 0
                {
                    wanted[k] -= 1;
                    sites.push((i, j));
                }
            }
        }
        for (i, j) in sites {
            let (x0, z0) = ((i as f64 * cw) as i64, (j as f64 * ch) as i64);
            for z in (z0 - 32..z0 + 160).step_by(3) {
                for x in (x0 - 32..x0 + 160).step_by(3) {
                    let (sf, w) = g.ground(x, z);
                    eat(&sf.height.to_le_bytes());
                    eat(&wet_top(&w).to_le_bytes());
                }
            }
        }
        h
    }

    /// **Terrain output is pinned to [`GENERATOR_VERSION`].**
    ///
    /// Saves record the generator version so a world is never reopened under
    /// different terrain. That only works if the version actually changes when
    /// the terrain does. This fails on ANY change to terrain output, forcing the
    /// person making it to bump the version and re-pin in the same commit.
    ///
    /// It is also a determinism check: the same code must produce the same
    /// terrain on every machine. If this fails on one platform and passes on
    /// another with no code change, that is a real bug, not a stale pin.
    #[test]
    fn terrain_fingerprint_is_pinned() {
        const PINNED: (u32, u64) = (50, 0x8ac1_7268_f418_986d);
        let got = terrain_fingerprint();
        assert_eq!(
            (GENERATOR_VERSION, got),
            PINNED,
            "terrain output changed. If intended, bump GENERATOR_VERSION and set \
             PINNED to (new version, {got:#018x}); existing worlds will then be refused \
             rather than opened with mismatched terrain."
        );
    }

    // ---- LOD heightfield generation (M09) ----

    const S: i64 = 8; // test horizontal stride

    /// Same seed + origin + stride -> identical heightfield, always.
    #[test]
    fn lod_heightfield_is_deterministic() {
        let g = Generator::new(0x0007_E22A_C0DE, WorldShape::DEFAULT);
        assert_eq!(
            g.lod_heightfield(-256, 256, S, LodSampling::Sparse),
            g.lod_heightfield(-256, 256, S, LodSampling::Sparse)
        );
    }

    /// THE safety contract, where it applies: an EXACT heightfield never
    /// exceeds the real surface anywhere in the cell. LOD underlaps full-res,
    /// so an overshoot pokes through real ground. Checks every real column, at
    /// a stride the old sampler (8 probes per axis) got wrong.
    #[test]
    fn exact_lod_heightfield_never_exceeds_real_terrain() {
        let g = Generator::new(42, WorldShape::DEFAULT);
        let n = CHUNK_SIZE as i64;
        for stride in [S, 16] {
            let (ox, oz) = (-(n * stride) / 2, 4096i64);
            let hf = g.lod_heightfield(ox, oz, stride, LodSampling::Exact);
            for cz in 0..n {
                for cx in 0..n {
                    let coarse = hf[(cz * n + cx) as usize] as i64;
                    for pz in 0..stride {
                        for px in 0..stride {
                            let real =
                                g.surface_height(ox + cx * stride + px, oz + cz * stride + pz);
                            assert!(
                                coarse <= real,
                                "stride {stride}: coarse {coarse} above real {real}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// Sparse samples a subset of what exact does, so its minimum can only be
    /// equal or higher — never lower. And at strides of 4 or less the subset
    /// is everything, so the two agree exactly.
    #[test]
    fn sparse_is_exact_at_fine_strides_and_never_below_it_beyond() {
        let g = Generator::new(9, WorldShape::DEFAULT);
        for stride in [1, 2, 4] {
            assert_eq!(
                g.lod_heightfield(640, -320, stride, LodSampling::Sparse),
                g.lod_heightfield(640, -320, stride, LodSampling::Exact),
                "stride {stride}"
            );
        }
        for stride in [8, 16, 32] {
            let sparse = g.lod_heightfield(640, -320, stride, LodSampling::Sparse);
            let exact = g.lod_heightfield(640, -320, stride, LodSampling::Exact);
            for (s, e) in sparse.iter().zip(&exact) {
                assert!(s >= e, "stride {stride}: sparse {s} below exact {e}");
            }
        }
    }

    /// The heightfield tracks real terrain closely (it is the minimum over the
    /// cell, not an arbitrary sample).
    #[test]
    fn lod_heightfield_tracks_the_surface() {
        let g = Generator::new(7, WorldShape::DEFAULT);
        let hf = g.lod_heightfield(0, 0, 1, LodSampling::Sparse); // stride 1: every column
        let n = CHUNK_SIZE as i64;
        for cz in 0..n {
            for cx in 0..n {
                assert_eq!(hf[(cz * n + cx) as usize] as i64, g.surface_height(cx, cz));
            }
        }
    }

    #[test]
    fn lod_heightfield_has_one_entry_per_cell() {
        let g = Generator::new(1, WorldShape::DEFAULT);
        assert_eq!(
            g.lod_heightfield(0, 0, 4, LodSampling::Sparse).len(),
            CHUNK_SIZE * CHUNK_SIZE
        );
    }

    /// The span covers the surface wherever it samples it — every corner and
    /// the centre of the column — in negative columns too, where the chunk
    /// layer of a height needs floor division.
    #[test]
    fn surface_span_covers_the_sampled_surface() {
        let g = Generator::new(11, WorldShape::DEFAULT);
        let s = CHUNK_SIZE as i64;
        for (cx, cz) in [(0, 0), (-1, -1), (37, -12), (-400, 250), (5_000, 3)] {
            let (lo, hi) = g.surface_span_chunks(cx, cz);
            assert!(lo <= hi);
            let e = s - 1;
            for (ox, oz) in [(0, 0), (e, 0), (0, e), (e, e), (e / 2, e / 2)] {
                let layer = g.surface_height(cx * s + ox, cz * s + oz).div_euclid(s);
                assert!(
                    (lo..=hi).contains(&layer),
                    "column ({cx}, {cz}): surface layer {layer} outside span ({lo}, {hi})"
                );
            }
        }
    }
}

#[cfg(test)]
mod modflag_tests {
    use super::*;
    #[test]
    fn generated_chunks_are_unmodified() {
        let g = Generator::new(0x0007_E22A_C0DE, WorldShape::DEFAULT);
        // Mixed (surface) chunk and uniform chunks alike must be unmodified.
        assert!(!g.generate_chunk(ChunkPos::new(0, 0, 0)).is_modified());
        assert!(!g.generate_chunk(ChunkPos::new(0, 100, 0)).is_modified()); // air
        assert!(!g.generate_chunk(ChunkPos::new(0, -100, 0)).is_modified()); // stone
    }

    /// Tool: what the real callers pay (`cargo test -p vox-worldgen
    /// --release generation_cost -- --ignored --nocapture`): generating
    /// the surface chunks of a chunk column, cold, and building one LOD
    /// node's surface at a near, a middle and a far level. Best of five.
    #[test]
    #[ignore]
    fn generation_cost() {
        let g = Generator::new(0x0007_E22A_C0DE, WorldShape::DEFAULT);
        g.drainage();
        g.climate();
        let places: Vec<(i64, i64)> = (0..48i64)
            .map(|k| (k * 7_919 % 6_400, k * 104_729 % 6_400))
            .collect();
        let best = |run: &dyn Fn() -> u64| {
            let mut best = f64::MAX;
            let mut sum = 0;
            for _ in 0..5 {
                let start = std::time::Instant::now();
                sum = run();
                best = best.min(start.elapsed().as_secs_f64() * 1e3);
            }
            (best, sum)
        };
        let (ms, sum) = best(&|| {
            let g = Generator {
                grounds: Arc::new(GroundCache::default()),
                ..g.clone()
            };
            let mut sum = 0u64;
            for &(cx, cz) in &places {
                let (lo, hi) = g.surface_span_chunks(cx, cz);
                for cy in lo..=hi {
                    sum += u64::from(
                        g.generate_chunk(ChunkPos::new(cx, cy, cz))
                            .get(LocalPos::new(1, 2, 3))
                            .0,
                    );
                }
            }
            sum
        });
        println!(
            "surface chunks of a column  {:7.3} ms   (checksum {sum})",
            ms / places.len() as f64
        );
        // Caves (M19), where they are: the surface chunks of a block of
        // limestone country, with and without carving.
        let karst: Vec<(i64, i64)> = (0..48i64)
            .map(|k| (147_000 / 32 + k % 8 * 3, 37_000 / 32 + k / 8 * 3))
            .collect();
        for carve in [false, true] {
            let (ms, sum) = best(&|| {
                let g = Generator {
                    grounds: Arc::new(GroundCache::default()),
                    ..g.clone()
                };
                let mut sum = 0u64;
                for &(cx, cz) in &karst {
                    let (lo, hi) = g.surface_span_chunks(cx, cz);
                    for cy in lo - 8..=hi {
                        let pos = ChunkPos::new(cx, cy, cz);
                        let c = if carve {
                            g.generate_chunk(pos)
                        } else {
                            g.generate_uncarved(pos)
                        };
                        sum += u64::from(c.get(LocalPos::new(1, 2, 3)).0);
                    }
                }
                sum
            });
            println!(
                "karst column, caves {carve:5}  {:7.3} ms   (checksum {sum})",
                ms / karst.len() as f64
            );
        }
        for stride in [2i64, 16, 128] {
            let (ms, sum) = best(&|| {
                let g = Generator {
                    grounds: Arc::new(GroundCache::default()),
                    ..g.clone()
                };
                places
                    .iter()
                    .take(24)
                    .map(|&(cx, cz)| {
                        let (h, _, _, _, _) =
                            g.lod_surface(cx * 32, cz * 32, stride, LodSampling::Sparse);
                        h.iter()
                            .map(|&v| v as i64 as u64)
                            .fold(0u64, u64::wrapping_add)
                    })
                    .fold(0u64, u64::wrapping_add)
            });
            println!(
                "LOD node, stride {stride:3}        {:7.3} ms   (checksum {sum})",
                ms / 24.0
            );
        }
    }

    /// Tool: what creating a world costs, stage by stage (`cargo test -p
    /// vox-worldgen --release creation_cost -- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn creation_cost() {
        for seed in [0x0007_E22A_C0DE_u64, 1, 2] {
            let start = std::time::Instant::now();
            let g = Generator::new(seed, WorldShape::DEFAULT);
            let elevation = start.elapsed().as_secs_f64();
            g.climate();
            let climate = start.elapsed().as_secs_f64() - elevation;
            g.drainage();
            let drainage = start.elapsed().as_secs_f64() - elevation - climate;
            g.placers();
            let placers = start.elapsed().as_secs_f64() - elevation - climate - drainage;
            println!(
                "seed {seed:#x}: elevation {elevation:.2} s, climate {climate:.2} s, drainage {drainage:.2} s, placers {placers:.2} s"
            );
        }
    }
}
#[cfg(test)]
mod cirque_tests {
    use super::*;

    /// A cirque is an armchair, open downhill — at most a low lip holds a
    /// tarn in it — never a crater walled all round. Found on the tectonic
    /// terrain (version 18): on a hillside gentler than the bowl was deep,
    /// the bowl's downhill wall stood up out of the slope as a ring.
    #[test]
    fn cirques_open_downhill() {
        let g = Generator::new(0x7e22ac0de, WorldShape::DEFAULT);
        let heads = g.drainage().glacier_heads();
        let (mut cirques, mut craters) = (0, Vec::new());
        for &(hx, hz, cut) in &heads {
            if cut < 8.0 {
                continue;
            }
            cirques += 1;
            let (x, z) = (hx.round() as i64, hz.round() as i64);
            let floor = g.ground(x, z).0.height;
            // The lowest way out: the ground just past the bowl's rim, in
            // sixteen directions, above its floor.
            let lip = (0..16)
                .map(|k| {
                    let a = f64::from(k) * std::f64::consts::TAU / 16.0;
                    let r = 140.0;
                    let (px, pz) = (hx + r * a.cos(), hz + r * a.sin());
                    g.ground(px.round() as i64, pz.round() as i64).0.height - floor
                })
                .min()
                .unwrap();
            if lip > 12 {
                craters.push((x, z, cut as i64, lip));
            }
        }
        assert!(cirques > 500, "only {cirques} cirques");
        assert!(
            craters.len() * 100 <= cirques,
            "{} of {cirques} cirques walled all round (x, z, cut, lowest way out), e.g. {:?}",
            craters.len(),
            &craters[..craters.len().min(6)]
        );
    }
}

#[cfg(test)]
mod valley_tests {
    use super::*;

    /// Valley depths in the chunks by discharge decade (0.01–0.1, 0.1–1,
    /// 1–10, 10+ m³/s), sorted: at every `step`th drainage node a river
    /// runs through, the mean of the final ground 384 blocks away in eight
    /// directions, less the river's water. The network's own numbers are
    /// the erosion stage's; this is what the player walks (M14's measure,
    /// "three cells around").
    fn valley_depths(g: &Generator, step: usize) -> [Vec<f64>; 4] {
        let d = g.drainage();
        let (nx, nz) = d.cells();
        let mut bins: [Vec<f64>; 4] = Default::default();
        for j in (0..nz).step_by(step) {
            for i in (0..nx).step_by(step) {
                let (_, _, q, _) = d.cell(i, j);
                if q < 0.01 || d.is_sea(i, j) || d.is_lake(i, j) {
                    continue;
                }
                let (x, z) = d.node(i as i64, j as i64);
                let (x, z) = (x.round() as i64, z.round() as i64);
                let (s, w) = g.ground(x, z);
                let Body::River(_) = w.body else { continue };
                let level = w.level.max(s.height);
                let around = (0..8)
                    .map(|a| {
                        let a = f64::from(a) * std::f64::consts::TAU / 8.0;
                        let (px, pz) = (x as f64 + 384.0 * a.cos(), z as f64 + 384.0 * a.sin());
                        g.ground(px.round() as i64, pz.round() as i64).0.height as f64
                    })
                    .sum::<f64>()
                    / 8.0;
                let b = match q {
                    q if q < 0.1 => 0,
                    q if q < 1.0 => 1,
                    q if q < 10.0 => 2,
                    _ => 3,
                };
                bins[b].push(around - level as f64);
            }
        }
        for v in &mut bins {
            v.sort_by(f64::total_cmp);
        }
        bins
    }

    /// M15 criterion 6 (M14's carried item): rivers of 1+ m³/s sit in
    /// valleys at least ~20 blocks deep in the chunks — they sat 11–13 at
    /// M14's close and 18–19 on the tectonic terrain, the erosion grid's
    /// 256-block cells opening valleys too wide to sink a river in. And
    /// valleys deepen with the water: a large river's is deeper than a
    /// stream's.
    #[test]
    fn large_rivers_run_in_valleys() {
        let g = Generator::new(0x7e22ac0de, WorldShape::DEFAULT);
        let bins = valley_depths(&g, 3);
        let p50 = |v: &Vec<f64>| v[v.len() / 2];
        let large: Vec<f64> = bins[2].iter().chain(&bins[3]).copied().collect();
        let mut large = large;
        large.sort_by(f64::total_cmp);
        assert!(large.len() > 100, "only {} large-river nodes", large.len());
        eprintln!(
            "valley depth medians: streams {:.0}, 1+ m³/s {:.0}",
            p50(&bins[0]),
            p50(&large)
        );
        // Held at 25, not the criterion's ~20: the tectonic terrain's
        // valleys measured ~20 before the inner valleys (version 20), and a
        // fall back to that is what this guards against.
        assert!(
            p50(&large) >= 25.0,
            "rivers of 1+ m³/s in valleys {:.0} deep (median)",
            p50(&large)
        );
        assert!(
            p50(&large) > p50(&bins[0]) + 5.0,
            "valleys do not deepen with the water: {:.0} against a stream's {:.0}",
            p50(&large),
            p50(&bins[0])
        );
    }

    /// The same over several worlds, with quartiles.
    /// `cargo test -p vox-worldgen --release valley_survey -- --ignored
    /// --nocapture`; env `SURVEY_SEEDS` (default 3).
    #[test]
    #[ignore]
    fn valley_survey() {
        let seeds = std::env::var("SURVEY_SEEDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(3u64);
        for k in 0..seeds {
            let seed = if k == 0 { 0x7e22ac0de } else { k };
            let g = Generator::new(seed, WorldShape::DEFAULT);
            let line: Vec<String> = valley_depths(&g, 2)
                .iter()
                .zip(["0.01–0.1", "0.1–1", "1–10", "10+"])
                .map(|(v, name)| {
                    let p = |f: f64| {
                        v.get((f * v.len() as f64) as usize)
                            .copied()
                            .unwrap_or(f64::NAN)
                    };
                    format!(
                        "{name} m³/s: n {} p25 {:.0} p50 {:.0} p75 {:.0}",
                        v.len(),
                        p(0.25),
                        p(0.5),
                        p(0.75)
                    )
                })
                .collect();
            println!("seed {seed:#x}: {}", line.join(" | "));
        }
    }
}

#[cfg(test)]
mod stream_tests {
    use super::*;

    /// Small streams (0.01–0.1 m³/s) on hillsides, at four points along
    /// every `step`th drainage cell's reach, each the channel column
    /// nearest its straight line: how much lower the natural ground under
    /// the channel is than on the line ("natural": landformed and eroded,
    /// before any river shapes it), and how high the ground 2 blocks
    /// either side of the channel stands over its water (4+ is a slot's
    /// wall).
    fn small_streams(g: &Generator, step: usize) -> Vec<(i64, i64)> {
        let d = g.drainage();
        let (nx, nz) = d.cells();
        let natural = |x: i64, z: i64| d.erode(x, z, g.landformed(x, z).1.height);
        let wrap = |v: i64, n: usize| {
            let k = v.rem_euclid(n as i64);
            if k > n as i64 / 2 { k - n as i64 } else { k }
        };
        let mut out = Vec::new();
        for j in (0..nz).step_by(step) {
            for i in (0..nx).step_by(step) {
                let (_, _, q, (ri, rj)) = d.cell(i, j);
                if !(0.01..0.1).contains(&q)
                    || d.is_sea(i, j)
                    || d.is_lake(i, j)
                    || d.is_sea(ri, rj)
                    || d.is_lake(ri, rj)
                {
                    continue;
                }
                let a = d.node(i as i64, j as i64);
                let b = d.node(
                    i as i64 + wrap(ri as i64 - i as i64, nx),
                    j as i64 + wrap(rj as i64 - j as i64, nz),
                );
                let (vx, vz) = (b.0 - a.0, b.1 - a.1);
                let len = (vx * vx + vz * vz).sqrt();
                let (ux, uz) = (vx / len, vz / len);
                let at = |p: (f64, f64), o: f64| {
                    ((p.0 - uz * o).round() as i64, (p.1 + ux * o).round() as i64)
                };
                for t in [0.2, 0.4, 0.6, 0.8] {
                    let line = (a.0 + vx * t, a.1 + vz * t);
                    let Some((x, z)) = (0..=40).find_map(|k: i64| {
                        [k, -k]
                            .into_iter()
                            .map(|o| at(line, o as f64))
                            .find(|&(x, z)| matches!(g.ground(x, z).1.body, Body::River(_)))
                    }) else {
                        continue;
                    };
                    let here = natural(x, z);
                    // Hillsides only: some relief across the line.
                    let side: Vec<i64> = [-24.0, -12.0, 12.0, 24.0]
                        .iter()
                        .map(|&o| {
                            let (px, pz) = at((x as f64, z as f64), o);
                            natural(px, pz)
                        })
                        .collect();
                    if side.iter().max().unwrap() - side.iter().min().unwrap().min(&here) < 8 {
                        continue;
                    }
                    let (s, w) = g.ground(x, z);
                    let water = w.level.max(s.height);
                    let wall = [-2.0, 2.0]
                        .iter()
                        .map(|&o| {
                            let (px, pz) = at((x as f64, z as f64), o);
                            g.ground(px, pz).0.height
                        })
                        .max()
                        .unwrap()
                        - water;
                    let (lx, lz) = at(line, 0.0);
                    out.push((natural(lx, lz) - here, wall));
                }
            }
        }
        out
    }

    /// M15 task 5 (the owner's first flight on version 9: "so many weird
    /// funky things with rivers ... worse in mountains"): a small stream
    /// takes the low ground beside its straight line — round spurs, down
    /// gullies — not the line. Version 20's channels ran on ground as high
    /// as the line's (median 0); their paths now bend to it.
    #[test]
    fn small_streams_take_the_low_ground() {
        let g = Generator::new(0x7e22ac0de, WorldShape::DEFAULT);
        let mut lower: Vec<i64> = small_streams(&g, 9).iter().map(|p| p.0).collect();
        assert!(
            lower.len() > 150,
            "only {} hillside stream points",
            lower.len()
        );
        lower.sort_unstable();
        let p50 = lower[lower.len() / 2];
        assert!(
            p50 >= 2,
            "small streams' channels on ground {p50} below their straight lines (median)"
        );
    }

    /// `cargo test -p vox-worldgen --release stream_survey -- --ignored
    /// --nocapture`; env `SURVEY_SEEDS` (default 3).
    #[test]
    #[ignore]
    fn stream_survey() {
        let seeds = std::env::var("SURVEY_SEEDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(3u64);
        for k in 0..seeds {
            let seed = if k == 0 { 0x7e22ac0de } else { k };
            let g = Generator::new(seed, WorldShape::DEFAULT);
            let points = small_streams(&g, 7);
            let mut lower: Vec<i64> = points.iter().map(|p| p.0).collect();
            lower.sort_unstable();
            let p = |f: f64| lower[((f * lower.len() as f64) as usize).min(lower.len() - 1)];
            let walls = points.iter().filter(|p| p.1 >= 4).count() as f64 / points.len() as f64;
            println!(
                "seed {seed:#x}: {} hillside stream points; channel's ground below its line's: p25 {} p50 {} p75 {}; slot walls (4+ above the water 2 off) {:.1}%",
                points.len(),
                p(0.25),
                p(0.5),
                p(0.75),
                100.0 * walls
            );
        }
    }
}

#[cfg(test)]
mod canyon_tests {
    use super::*;

    /// Drainage nodes on flash-flood ground (weight ≥ 0.5) every `step`
    /// cells, and of them how many stand in a canyon: the final ground 48
    /// blocks around 30+ above the node's on average.
    fn canyon_nodes(g: &Generator, step: usize) -> (usize, Vec<(i64, i64, i64)>) {
        let d = g.drainage();
        let (nx, nz) = d.cells();
        let (mut nodes, mut canyons) = (0, Vec::new());
        for j in (0..nz).step_by(step) {
            for i in (0..nx).step_by(step) {
                if d.is_sea(i, j) || d.is_lake(i, j) {
                    continue;
                }
                let (x, z) = d.node(i as i64, j as i64);
                let (x, z) = (x.round() as i64, z.round() as i64);
                if !g.process_map().floodable(x, z) || g.landformed_flood(x, z).3 < 0.5 {
                    continue;
                }
                nodes += 1;
                let here = g.ground(x, z).0.height;
                let around = (0..8)
                    .map(|a| {
                        let a = f64::from(a) * std::f64::consts::TAU / 8.0;
                        g.ground(x + (48.0 * a.cos()) as i64, z + (48.0 * a.sin()) as i64)
                            .0
                            .height
                    })
                    .sum::<i64>()
                    / 8;
                if around - here >= 30 {
                    canyons.push((x, z, around - here));
                }
            }
        }
        (nodes, canyons)
    }

    /// M15 criterion 3 ("mesas and canyons in dry uplands"): the dry
    /// uplands are cut by canyons. Version 21 had almost none: rivers of
    /// 0.1+ m³/s, the only ones the network cut canyons for, never cross
    /// them.
    #[test]
    fn canyons_cut_the_dry_plateaus() {
        let g = Generator::new(0x7e22ac0de, WorldShape::DEFAULT);
        let (nodes, canyons) = canyon_nodes(&g, 2);
        eprintln!(
            "{} of {nodes} flash-flood nodes in canyons, e.g. {:?}",
            canyons.len(),
            &canyons[..canyons.len().min(5)]
        );
        assert!(nodes > 1_000, "only {nodes} flash-flood nodes");
        // Version 21: 0.3%. Washes cut arroyos and canyons 15–50 deep
        // into the floors between mesas; the deep canyons of a whole
        // plateau want rivers from wetter ground crossing it, which these
        // worlds' dry uplands seldom have (carried, the spec's task 6).
        assert!(
            canyons.len() * 1000 >= nodes * 8,
            "{} of {nodes} flash-flood nodes stand in canyons",
            canyons.len()
        );
    }
}

#[cfg(test)]
mod cliff_tests {
    use super::*;
    use vox_core::registry as r;

    /// Mesa and butte walls show beds all the way down (the owner's first
    /// look at version 22: bands for 12 blocks, then a grey fluted wall of
    /// plain stone to the floor). Since version 27 the bands are a clastic
    /// bed's own bedding and other beds show as themselves (M16 task 5),
    /// so a wall is "plain" when it is one block from top to foot. Around
    /// the first mesa tops found in hot desert (until M18, the butte they
    /// flew past, which stood on no caprock and is gone since task 3).
    #[test]
    fn mesa_walls_show_beds_to_the_floor() {
        let g = Generator::new(0x7e22ac0de, WorldShape::DEFAULT);
        let (mut walls, mut plain) = (0u32, Vec::new());
        let n = CHUNK_SIZE as i64;
        let size = g.shape.size_x();
        let mut sites: Vec<(i64, i64)> = Vec::new();
        'find: for z in (0..size).step_by(211) {
            for x in (0..size).step_by(211) {
                if g.landformed(x, z).2 == Some(MesaPart::Top)
                    && g.column(x, z).biome == biome::Biome::HotDesert
                    && sites
                        .iter()
                        .all(|&(sx, sz)| (sx - x).abs() + (sz - z).abs() > 2_000)
                {
                    sites.push((x, z));
                    if sites.len() == 3 {
                        break 'find;
                    }
                }
            }
        }
        for &(sx, sz) in &sites {
            for dcz in -4..=4i64 {
                for dcx in -4..=4i64 {
                    let (cx, cz) = ((sx >> 5) + dcx, (sz >> 5) + dcz);
                    let ground = g.column_ground(cx, cz);
                    let h = |lx: i64, lz: i64| ground.cells[(lz * n + lx) as usize].0.height;
                    for lz in 1..n - 1 {
                        for lx in 1..n - 1 {
                            let here = h(lx, lz);
                            let low = h(lx + 1, lz)
                                .min(h(lx - 1, lz))
                                .min(h(lx, lz + 1))
                                .min(h(lx, lz - 1));
                            let (x, z) = (cx * n + lx, cz * n + lz);
                            if here - low < 20
                                || ground.cells[(lz * n + lx) as usize].1.body != Body::Dry
                            {
                                continue;
                            }
                            if !matches!(
                                g.column(x, z).biome,
                                biome::Biome::HotDesert
                                    | biome::Biome::HotSteppe
                                    | biome::Biome::ColdDesert
                                    | biome::Biome::Badlands
                            ) {
                                continue;
                            }
                            walls += 1;
                            let face: std::collections::HashSet<_> =
                                (low..=here - 2).map(|y| g.block_at(x, y, z)).collect();
                            if face.len() < 2 {
                                plain.push((x, z, here, low));
                            }
                        }
                    }
                }
            }
        }
        eprintln!("sites {sites:?}: {walls} walls, {} plain", plain.len());
        assert!(walls > 50, "only {walls} wall columns");
        assert!(
            plain.len() * 20 < walls as usize,
            "{} of {walls} dry-land walls one rock top to foot, e.g. {:?}",
            plain.len(),
            &plain[..plain.len().min(4)]
        );
    }

    /// A single terrace step on flat ground is no cliff: version 22 put
    /// bare rock on every column standing 3 over a neighbour, and terrace
    /// edges and shore steps came out as rows of stone posts between soil
    /// (the owner's first look at version 22). A steady steep slope is.
    #[test]
    fn a_terrace_step_is_not_a_cliff() {
        let n = CHUNK_SIZE as i64;
        // Flat at 100, a 3-block step up from x = 16.
        let step = |k: usize| if k as i64 % n >= 16 { 103 } else { 100 };
        assert!(
            cliff_mask(1, step).iter().all(|&c| !c),
            "a 3-block step made rock"
        );
        // A wall rising 2 blocks a block from x = 10 to 20.
        let wall = |k: usize| 100 + 2 * (k as i64 % n).clamp(10, 20);
        let mask = cliff_mask(1, wall);
        assert!(mask[16 * 32 + 15], "a 63° wall stayed soil");
    }

    /// M15 task 6: cliffs are bare rock — a dry column where the ground
    /// falls 6+ blocks across its two neighbours on an axis (in its chunk)
    /// wears no soil. (Until version 22 a
    /// trough's 3:1 walls, a cirque's headwall and a canyon's sides were
    /// grass from rim to floor.) Around a glacial trough, a cirque and a
    /// canyon on the default world.
    #[test]
    fn cliffs_are_bare_rock() {
        let g = Generator::new(0x7e22ac0de, WorldShape::DEFAULT);
        let (mut cliffs, mut soil) = (0u32, Vec::new());
        for (x, z) in [
            (169_536i64, 190_272i64),
            (169_758, 194_785),
            (41_529, 19_759),
        ] {
            for dcz in -3..=3i64 {
                for dcx in -3..=3i64 {
                    let (cx, cz) = ((x >> 5) + dcx, (z >> 5) + dcz);
                    let ground = g.column_ground(cx, cz);
                    let n = CHUNK_SIZE as i64;
                    let h = |lx: i64, lz: i64| ground.cells[(lz * n + lx) as usize].0.height;
                    for lz in 0..n {
                        for lx in 0..n {
                            let cell = ground.cells[(lz * n + lx) as usize];
                            if cell.1.body != Body::Dry || cell.0.height <= 0 {
                                continue;
                            }
                            let here = h(lx, lz);
                            if !(1..n - 1).contains(&lx) || !(1..n - 1).contains(&lz) {
                                continue;
                            }
                            let fall = (h(lx + 1, lz) - h(lx - 1, lz))
                                .abs()
                                .max((h(lx, lz + 1) - h(lx, lz - 1)).abs());
                            if fall < 6 {
                                continue;
                            }
                            cliffs += 1;
                            let chunk = g.generate_chunk(ChunkPos::new(cx, here >> 5, cz));
                            let top =
                                chunk.get(LocalPos::new(lx as u8, (here & 31) as u8, lz as u8));
                            if [r::GRASS, r::DIRT, r::COARSE_DIRT].contains(&top) {
                                soil.push((cx * n + lx, cz * n + lz, here));
                            }
                        }
                    }
                }
            }
        }
        assert!(cliffs > 500, "only {cliffs} cliff columns");
        assert!(
            soil.len() * 10 < cliffs as usize,
            "{} of {cliffs} cliff columns wear soil, e.g. {:?}",
            soil.len(),
            &soil[..soil.len().min(5)]
        );
    }
}

#[cfg(test)]
mod dome_tests {
    use super::*;

    /// Domes found on the default world's equatorial plains: for each,
    /// its rock heights (landformed less base) every 4 blocks over its
    /// footprint, as a grid, and its tallest.
    fn domes(g: &Generator) -> Vec<(i64, i64, Vec<Vec<f32>>)> {
        let mut found: Vec<(i64, i64)> = Vec::new();
        // Since M18 domes stand only on granite and gneiss: a wider band
        // of the tropics to find as many.
        for z in (-30_000..30_000i64).step_by(97) {
            for x in (0..204_800i64).step_by(193) {
                if g.landform(x, z) != Some("inselberg") {
                    continue;
                }
                if found
                    .iter()
                    .any(|&(fx, fz)| (fx - x).abs() < 900 && (fz - z).abs() < 900)
                {
                    continue;
                }
                found.push((x, z));
            }
        }
        found
            .into_iter()
            .take(24)
            .map(|(x, z)| {
                let grid: Vec<Vec<f32>> = (-100..=100)
                    .map(|j| {
                        (-100..=100)
                            .map(|i| {
                                let (px, pz) = (x + 4 * i, z + 4 * j);
                                let (b, f, _) = g.landformed(px, pz);
                                if f.dome > 0 {
                                    (f.height - b.height) as f32
                                } else {
                                    0.0
                                }
                            })
                            .collect()
                    })
                    .collect();
                (x, z, grid)
            })
            .collect()
    }

    /// Inselbergs are rock massifs, not smooth blobs (the owner's first
    /// look at version 22: "random bare big spheres-ish of rock"): many
    /// have more than one summit — Kata Tjuta's lobes, the Sugarloaf's
    /// shoulders — and their flanks are grooved where rain runs down them.
    #[test]
    fn domes_are_massifs_not_blobs() {
        let g = Generator::new(0x7e22ac0de, WorldShape::DEFAULT);
        let all = domes(&g);
        assert!(all.len() >= 8, "only {} domes found", all.len());
        let (mut lobed, mut rough_sum, mut flank_cols) = (0, 0.0f64, 0u32);
        for (_, _, h) in &all {
            let n = h.len();
            let top = h.iter().flatten().fold(0.0f32, |a, &b| a.max(b));
            // Summits: higher than everything within 24 blocks by 6+.
            let mut summits = 0;
            for j in 6..n - 6 {
                for i in 6..n - 6 {
                    let here = h[j][i];
                    if here < 0.3 * top {
                        continue;
                    }
                    let mut highest = true;
                    let mut lowest_round = f32::INFINITY;
                    for dj in -6i64..=6 {
                        for di in -6i64..=6 {
                            if di == 0 && dj == 0 {
                                continue;
                            }
                            let o = h[(j as i64 + dj) as usize][(i as i64 + di) as usize];
                            // Ties allowed (heights are whole blocks; a top
                            // is a little plateau), one cell of it counted.
                            let earlier = dj < 0 || (dj == 0 && di < 0);
                            highest &= if earlier { o < here } else { o <= here };
                            if di.abs() == 6 || dj.abs() == 6 {
                                lowest_round = lowest_round.min(o);
                            }
                        }
                    }
                    if highest && here - lowest_round >= 6.0 {
                        summits += 1;
                    }
                }
            }
            lobed += usize::from(summits >= 2);
            // Flank roughness: the second difference across 4 blocks on
            // the flanks (30–80% of the top).
            for j in 1..n - 1 {
                for i in 1..n - 1 {
                    let here = h[j][i];
                    if here < 0.3 * top || here > 0.8 * top {
                        continue;
                    }
                    let d2 = (h[j][i - 1] + h[j][i + 1] - 2.0 * here).abs()
                        + (h[j - 1][i] + h[j + 1][i] - 2.0 * here).abs();
                    rough_sum += f64::from(d2);
                    flank_cols += 1;
                }
            }
        }
        let rough = rough_sum / f64::from(flank_cols.max(1));
        eprintln!(
            "{} domes, {lobed} with 2+ summits; flank roughness {rough:.2}",
            all.len()
        );
        assert!(
            lobed * 3 >= all.len(),
            "only {lobed} of {} domes with 2+ summits",
            all.len()
        );
        // Version 24: 1.17, every flank a smooth curve.
        assert!(rough >= 1.4, "flanks smooth: roughness {rough:.2}");
    }
}
