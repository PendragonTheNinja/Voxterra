//! Block registry (Milestone 03 task 1).
//!
//! The single source of truth for what each [`BlockId`] *is*: its name,
//! its physical and visual properties, and which texture-array layer each of
//! its six faces uses. Replaces the placeholder hardcoded block constants that were
//! scattered across vox-worldgen and vox-app.
//!
//! Headless: no graphics dependency. The renderer consumes only the
//! resolved texture-array layer indices the registry provides; vox-mesh and
//! vox-worldgen depend on this module through vox-core.
//!
//! ## Stable IDs
//!
//! `STONE = 1`, `DIRT = 2`, `GRASS = 3` are unchanged from the placeholder
//! era ON PURPOSE: saved worlds (Milestone 02) store these numeric ids, so
//! preserving them keeps existing persisted edits valid. New blocks take
//! higher ids. Air is always 0.
//!
//! ## Face order
//!
//! `faces[i]` is indexed the same way vox-mesh's `FACE_DIRS` orders faces:
//! `0:+X (east) 1:-X (west) 2:+Y (top) 3:-Y (bottom) 4:+Z (south) 5:-Z (north)`.
//! Keep these in lockstep — the mesher uses this index to pick the layer.
//!
//! ## Three properties, not one (ADR-0011)
//!
//! `solid` once meant five different things at its call sites. It is now
//! three independent properties, and every caller asks the one it means:
//!
//! | property | question | asked by |
//! |---|---|---|
//! | `solid` | does it stop the player / can it be targeted? | collision, raycast, break/place, the terrain top the LOD draws |
//! | `opaque` | does it block light / hide the face behind it? | lighting, the skylight heightmap, meshing, AO |
//! | `renders` | does it have geometry at all? | meshing |
//!
//! Every block is either air (none of the three), an opaque cube (all three),
//! or water — rendered, but neither solid nor opaque. A new call site that picks the wrong property compiles, passes most
//! tests, and shows up in play — choose by the question being asked.

use crate::block::BlockId;

/// Face index constants, matching vox-mesh's `FACE_DIRS` order.
pub mod face {
    pub const POS_X: usize = 0;
    pub const NEG_X: usize = 1;
    pub const POS_Y: usize = 2; // top
    pub const NEG_Y: usize = 3; // bottom
    pub const POS_Z: usize = 4;
    pub const NEG_Z: usize = 5;
}

/// Definition of one block type.
#[derive(Debug, Clone)]
pub struct BlockType {
    /// The block's PERMANENT key (ADR-0024): what a saved world knows it by.
    /// Short, lowercase, never changed once a world has been saved with it —
    /// a block that is renamed keeps its key, or lists the old one in
    /// [`KEY_ALIASES`]. Not for display.
    pub key: &'static str,
    /// Human-readable name (debug/UI/logging). May change freely.
    pub name: &'static str,
    /// PHYSICAL: stops the player, can be targeted and broken, and counts as
    /// the terrain top. See the module docs for which property to ask.
    pub solid: bool,
    /// VISUAL: blocks light and hides the neighbouring face behind it.
    pub opaque: bool,
    /// VISUAL: has geometry. Only air does not.
    pub renders: bool,
    /// LIGHT (ADR-0027): how much light a non-opaque block takes from what
    /// passes into it, on top of the usual step — 0 for clear blocks (air,
    /// water), more for ice. Ignored for opaque blocks, which pass nothing.
    pub filter: u8,
    /// Texture-array layer index for each of the six faces (see module docs
    /// for face order). Used by meshing/rendering from task 2 onward.
    pub faces: [u32; 6],
    /// INTERIM (task 1): flat debug color, used until the texture pipeline
    /// (task 2) replaces flat colors with atlas/array sampling. Remove when
    /// the mesher emits texture coords instead of colors.
    pub color: [f32; 3],
    /// Block-light this block emits (0..=15), 0 for non-emitters. Seeds the
    /// lighting flood-fill (Milestone 04, ADR-0004).
    pub light_emission: u8,
}

impl BlockType {
    /// A block with the same texture layer on all six faces.
    const fn uniform(name: &'static str, layer: u32, color: [f32; 3]) -> Self {
        Self {
            key: "",
            name,
            solid: true,
            opaque: true,
            renders: true,
            filter: 0,
            faces: [layer; 6],
            color,
            light_emission: 0,
        }
    }

    /// A block with distinct top / side / bottom layers (e.g. grass).
    const fn tsb(name: &'static str, top: u32, side: u32, bottom: u32, color: [f32; 3]) -> Self {
        // Order: +X, -X, +Y(top), -Y(bottom), +Z, -Z.
        Self {
            key: "",
            name,
            solid: true,
            opaque: true,
            renders: true,
            filter: 0,
            faces: [side, side, top, bottom, side, side],
            color,
            light_emission: 0,
        }
    }

    /// A uniform-textured block that emits block light (e.g. a lamp).
    const fn emitter(name: &'static str, layer: u32, color: [f32; 3], emission: u8) -> Self {
        Self {
            key: "",
            name,
            solid: true,
            opaque: true,
            renders: true,
            filter: 0,
            faces: [layer; 6],
            color,
            light_emission: emission,
        }
    }

    /// Water (ADR-0011): drawn in the transparent pass, passes light
    /// undimmed (M10), and stops nobody — the player falls to the seabed.
    fn water() -> Self {
        Self {
            key: "",
            name: "water",
            solid: false,
            opaque: false,
            renders: true,
            filter: 0,
            faces: [L_WATER; 6],
            color: [0.20, 0.38, 0.62],
            light_emission: 0,
        }
    }

    /// Ice (ADR-0027): walked on like the ground, drawn in the transparent
    /// pass, and passes daylight dimmed — under sea or lake ice the water
    /// is dim, not black. It was an opaque cube until 2026-12.
    fn ice() -> Self {
        Self {
            key: "",
            name: "ice",
            solid: true,
            opaque: false,
            renders: true,
            filter: ICE_FILTER,
            faces: [L_ICE; 6],
            color: [0.70, 0.82, 0.95],
            light_emission: 0,
        }
    }

    fn air() -> Self {
        Self {
            key: "",
            name: "air",
            solid: false,
            opaque: false,
            renders: false,
            filter: 0,
            faces: [0; 6],
            color: [0.0, 0.0, 0.0],
            light_emission: 0,
        }
    }
}

// --- Stable block ids. Air is 0; STONE/DIRT/GRASS keep their M01/M02 ids. ---
pub const AIR: BlockId = BlockId::AIR;
pub const STONE: BlockId = BlockId(1);
pub const DIRT: BlockId = BlockId(2);
pub const GRASS: BlockId = BlockId(3);
pub const SAND: BlockId = BlockId(4);
pub const COBBLESTONE: BlockId = BlockId(5);
pub const PLANKS: BlockId = BlockId(6);
/// A light-emitting block (Milestone 04). Solid, glows at near-max level.
pub const LAMP: BlockId = BlockId(7);
/// Sea water (M10 A1, ADR-0011). Rendered, not solid, not opaque.
pub const WATER: BlockId = BlockId(8);

// --- Natural surfaces (M13 task 3, `docs/biomes.md`). Every one an opaque,
// solid cube until block shapes exist — except ice, solid but translucent
// (ADR-0027): sea ice is walked on, and the water beneath it is dim. ---
pub const SNOW: BlockId = BlockId(9);
pub const ICE: BlockId = BlockId(10);
/// What ice takes from light passing into it (ADR-0027): under one block of
/// it daylight is 12, about two-thirds as bright on the light curve, and it
/// falls a level a block below.
pub const ICE_FILTER: u8 = 3;
pub const GRAVEL: BlockId = BlockId(11);
pub const RED_SAND: BlockId = BlockId(12);
pub const SANDSTONE: BlockId = BlockId(13);
pub const RED_SANDSTONE: BlockId = BlockId(14);
/// The banded rock of badlands, laid down in horizontal strata.
pub const BADLANDS_ORANGE: BlockId = BlockId(15);
pub const BADLANDS_RED: BlockId = BlockId(16);
pub const BADLANDS_TAN: BlockId = BlockId(17);
pub const COARSE_DIRT: BlockId = BlockId(18);
/// The ash-grey, needle-strewn soil of the boreal forest.
pub const PODZOL: BlockId = BlockId(19);
pub const CLAY: BlockId = BlockId(20);
pub const MUD: BlockId = BlockId(21);
/// Water-laid fines (M14): slow river beds, lake beds, floodplains.
pub const SILT: BlockId = BlockId(22);
/// The crust of a salt flat or a salt lake's bed (M14).
pub const SALT: BlockId = BlockId(23);
/// Rounded, water-worn gravel of a steep river's bed (M14).
pub const RIVER_GRAVEL: BlockId = BlockId(24);
/// Waterlogged, half-rotted plant matter of a bog (M14).
pub const PEAT: BlockId = BlockId(25);

// --- Milestone 16 (ADR-0028): the first rocks. Keyed where defined. ---
pub const CONGLOMERATE: BlockId = BlockId(26);
pub const SILTSTONE: BlockId = BlockId(27);
pub const SHALE: BlockId = BlockId(28);
pub const FOSSIL_SHALE: BlockId = BlockId(29);
pub const LIMESTONE: BlockId = BlockId(30);
pub const FOSSIL_LIMESTONE: BlockId = BlockId(31);
pub const DOLOSTONE: BlockId = BlockId(32);
pub const STROMATOLITE: BlockId = BlockId(33);
pub const CHALK: BlockId = BlockId(34);
pub const FOSSIL_CHALK: BlockId = BlockId(35);
pub const FLINT: BlockId = BlockId(36);
pub const COAL: BlockId = BlockId(37);
pub const FOSSIL_COAL: BlockId = BlockId(38);
pub const ROCK_SALT: BlockId = BlockId(39);
pub const GYPSUM: BlockId = BlockId(40);
pub const BANDED_IRON: BlockId = BlockId(41);
pub const GRANITE: BlockId = BlockId(42);
pub const GNEISS: BlockId = BlockId(43);
pub const SCHIST: BlockId = BlockId(44);
pub const SLATE: BlockId = BlockId(45);
pub const QUARTZITE: BlockId = BlockId(46);
pub const MARBLE: BlockId = BlockId(47);
pub const GREENSTONE: BlockId = BlockId(48);
pub const BASALT: BlockId = BlockId(49);
pub const GABBRO: BlockId = BlockId(50);
pub const PERIDOTITE: BlockId = BlockId(51);
pub const SERPENTINITE: BlockId = BlockId(52);
pub const CHERT: BlockId = BlockId(53);
pub const ANDESITE: BlockId = BlockId(54);
pub const TILL: BlockId = BlockId(55);
pub const LOESS: BlockId = BlockId(56);
pub const PLASTIC_ROCK: BlockId = BlockId(57);
// --- Milestone 17's rocks (ADR-0029): heat and pressure, volcanoes, hot
// springs. ---
pub const PHYLLITE: BlockId = BlockId(58);
pub const MIGMATITE: BlockId = BlockId(59);
pub const AMPHIBOLITE: BlockId = BlockId(60);
pub const BLUESCHIST: BlockId = BlockId(61);
pub const ECLOGITE: BlockId = BlockId(62);
pub const HORNFELS: BlockId = BlockId(63);
pub const GRANODIORITE: BlockId = BlockId(64);
pub const DIORITE: BlockId = BlockId(65);
pub const PEGMATITE: BlockId = BlockId(66);
pub const DOLERITE: BlockId = BlockId(67);
pub const DACITE: BlockId = BlockId(68);
pub const RHYOLITE: BlockId = BlockId(69);
pub const OBSIDIAN: BlockId = BlockId(70);
pub const TUFF: BlockId = BlockId(71);
pub const PUMICE: BlockId = BlockId(72);
pub const SCORIA: BlockId = BlockId(73);
pub const VOLCANIC_ASH: BlockId = BlockId(74);
pub const BLACK_SAND: BlockId = BlockId(75);
pub const TRAVERTINE: BlockId = BlockId(76);
pub const SINTER: BlockId = BlockId(77);
pub const SULPHUR: BlockId = BlockId(78);
// Milestone 20's ore minerals and the blocks their deposits need
// (ADR-0032 §1).
pub const CHALCOPYRITE: BlockId = BlockId(79);
pub const NATIVE_COPPER: BlockId = BlockId(80);
pub const MALACHITE: BlockId = BlockId(81);
pub const CASSITERITE: BlockId = BlockId(82);
pub const WOLFRAMITE: BlockId = BlockId(83);
pub const GOLD_QUARTZ: BlockId = BlockId(84);
pub const GALENA: BlockId = BlockId(85);
pub const SPHALERITE: BlockId = BlockId(86);
pub const MAGNETITE: BlockId = BlockId(87);
pub const LIMONITE: BlockId = BlockId(88);
pub const CHROMITE: BlockId = BlockId(89);
pub const BAUXITE: BlockId = BlockId(90);
pub const GARNIERITE: BlockId = BlockId(91);
pub const KIMBERLITE: BlockId = BlockId(92);
pub const MOLYBDENITE: BlockId = BlockId(93);
pub const SYLVITE: BlockId = BlockId(94);
pub const QUARTZ_VEIN: BlockId = BlockId(95);
pub const GOSSAN: BlockId = BlockId(96);
pub const ARGILLIC_ROCK: BlockId = BlockId(97);
pub const PROPYLITIC_ROCK: BlockId = BlockId(98);
pub const CLINKER: BlockId = BlockId(99);
pub const GOLD_GRAVEL: BlockId = BlockId(100);
pub const TIN_GRAVEL: BlockId = BlockId(101);
pub const GARNET_SAND: BlockId = BlockId(102);

// --- Texture-array layer assignment (one layer per distinct tile). Used by
// the texture pipeline in task 2; declared here so the registry is the
// single source of truth. ---
const L_STONE: u32 = 0;
const L_DIRT: u32 = 1;
pub const L_GRASS_TOP: u32 = 2;
pub const L_GRASS_SIDE: u32 = 3;
const L_SAND: u32 = 4;
const L_COBBLE: u32 = 5;
const L_PLANKS: u32 = 6;
const L_LAMP: u32 = 7;
/// Water: translucent (the tile carries alpha), near and far alike — the LOD
/// draws the same surface over its own seabed (ADR-0011 decision 1c).
pub const L_WATER: u32 = 8;
pub const L_SNOW: u32 = 9;
pub const L_ICE: u32 = 10;
pub const L_GRAVEL: u32 = 11;
pub const L_RED_SAND: u32 = 12;
pub const L_SANDSTONE: u32 = 13;
pub const L_RED_SANDSTONE: u32 = 14;
pub const L_BADLANDS_ORANGE: u32 = 15;
pub const L_BADLANDS_RED: u32 = 16;
pub const L_BADLANDS_TAN: u32 = 17;
pub const L_COARSE_DIRT: u32 = 18;
pub const L_PODZOL: u32 = 19;
pub const L_CLAY: u32 = 20;
pub const L_MUD: u32 = 21;
pub const L_SILT: u32 = 22;
pub const L_SALT: u32 = 23;
pub const L_RIVER_GRAVEL: u32 = 24;
pub const L_PEAT: u32 = 25;
pub const L_CONGLOMERATE: u32 = 26;
pub const L_SILTSTONE: u32 = 27;
pub const L_SHALE: u32 = 28;
pub const L_FOSSIL_SHALE: u32 = 29;
pub const L_LIMESTONE: u32 = 30;
pub const L_FOSSIL_LIMESTONE: u32 = 31;
pub const L_DOLOSTONE: u32 = 32;
pub const L_STROMATOLITE: u32 = 33;
pub const L_CHALK: u32 = 34;
pub const L_FOSSIL_CHALK: u32 = 35;
pub const L_FLINT: u32 = 36;
pub const L_COAL: u32 = 37;
pub const L_FOSSIL_COAL: u32 = 38;
pub const L_ROCK_SALT: u32 = 39;
pub const L_GYPSUM: u32 = 40;
pub const L_BANDED_IRON: u32 = 41;
pub const L_GRANITE: u32 = 42;
pub const L_GNEISS: u32 = 43;
pub const L_SCHIST: u32 = 44;
pub const L_SLATE: u32 = 45;
pub const L_QUARTZITE: u32 = 46;
pub const L_MARBLE: u32 = 47;
pub const L_GREENSTONE: u32 = 48;
pub const L_BASALT: u32 = 49;
pub const L_GABBRO: u32 = 50;
pub const L_PERIDOTITE: u32 = 51;
pub const L_SERPENTINITE: u32 = 52;
pub const L_CHERT: u32 = 53;
pub const L_ANDESITE: u32 = 54;
pub const L_TILL: u32 = 55;
pub const L_LOESS: u32 = 56;
pub const L_PLASTIC_ROCK: u32 = 57;
pub const L_PHYLLITE: u32 = 58;
pub const L_MIGMATITE: u32 = 59;
pub const L_AMPHIBOLITE: u32 = 60;
pub const L_BLUESCHIST: u32 = 61;
pub const L_ECLOGITE: u32 = 62;
pub const L_HORNFELS: u32 = 63;
pub const L_GRANODIORITE: u32 = 64;
pub const L_DIORITE: u32 = 65;
pub const L_PEGMATITE: u32 = 66;
pub const L_DOLERITE: u32 = 67;
pub const L_DACITE: u32 = 68;
pub const L_RHYOLITE: u32 = 69;
pub const L_OBSIDIAN: u32 = 70;
pub const L_TUFF: u32 = 71;
pub const L_PUMICE: u32 = 72;
pub const L_SCORIA: u32 = 73;
pub const L_VOLCANIC_ASH: u32 = 74;
pub const L_BLACK_SAND: u32 = 75;
pub const L_TRAVERTINE: u32 = 76;
pub const L_SINTER: u32 = 77;
pub const L_SULPHUR: u32 = 78;
pub const L_CHALCOPYRITE: u32 = 79;
pub const L_NATIVE_COPPER: u32 = 80;
pub const L_MALACHITE: u32 = 81;
pub const L_CASSITERITE: u32 = 82;
pub const L_WOLFRAMITE: u32 = 83;
pub const L_GOLD_QUARTZ: u32 = 84;
pub const L_GALENA: u32 = 85;
pub const L_SPHALERITE: u32 = 86;
pub const L_MAGNETITE: u32 = 87;
pub const L_LIMONITE: u32 = 88;
pub const L_CHROMITE: u32 = 89;
pub const L_BAUXITE: u32 = 90;
pub const L_GARNIERITE: u32 = 91;
pub const L_KIMBERLITE: u32 = 92;
pub const L_MOLYBDENITE: u32 = 93;
pub const L_SYLVITE: u32 = 94;
pub const L_QUARTZ_VEIN: u32 = 95;
pub const L_GOSSAN: u32 = 96;
pub const L_ARGILLIC_ROCK: u32 = 97;
pub const L_PROPYLITIC_ROCK: u32 = 98;
pub const L_CLINKER: u32 = 99;
pub const L_GOLD_GRAVEL: u32 = 100;
pub const L_TIN_GRAVEL: u32 = 101;
pub const L_GARNET_SAND: u32 = 102;
/// Number of texture-array layers the default registry references. The
/// renderer builds exactly this many, so a new layer is one change here and
/// one tile in `vox-render`'s `tile_pixels`.
pub const DEFAULT_LAYER_COUNT: u32 = 103;

/// Block-light level emitted by the lamp block.
pub const LAMP_EMISSION: u8 = 14;

/// The keys of the blocks as they stood at M14, in id order: ids 0–25.
///
/// Two jobs (ADR-0024). It keys the starter registry — and it is, frozen,
/// the block table of every world saved before worlds kept one, whose
/// chunks hold these ids. **Never reorder or edit an entry**: append new
/// blocks' keys to the registry instead ([`BlockRegistry::default_set`]).
pub const M14_BLOCK_KEYS: [&str; 26] = [
    "air",
    "stone",
    "dirt",
    "grass",
    "sand",
    "cobblestone",
    "planks",
    "lamp",
    "water",
    "snow",
    "ice",
    "gravel",
    "red_sand",
    "sandstone",
    "red_sandstone",
    "badlands_orange",
    "badlands_red",
    "badlands_tan",
    "coarse_dirt",
    "podzol",
    "clay",
    "mud",
    "silt",
    "salt",
    "river_gravel",
    "peat",
];

/// The rocks of milestone 16 (ADR-0028), in id order from 26: key, name,
/// layer and interim colour. Opaque, solid cubes.
const M16_ROCKS: [(&str, &str, u32, [f32; 3]); 32] = [
    (
        "conglomerate",
        "conglomerate",
        L_CONGLOMERATE,
        [0.59, 0.51, 0.43],
    ),
    ("siltstone", "siltstone", L_SILTSTONE, [0.59, 0.54, 0.46]),
    ("shale", "shale", L_SHALE, [0.36, 0.36, 0.38]),
    (
        "fossil_shale",
        "fossil-bearing shale",
        L_FOSSIL_SHALE,
        [0.39, 0.38, 0.39],
    ),
    ("limestone", "limestone", L_LIMESTONE, [0.69, 0.67, 0.62]),
    (
        "fossil_limestone",
        "fossil-bearing limestone",
        L_FOSSIL_LIMESTONE,
        [0.66, 0.64, 0.56],
    ),
    ("dolostone", "dolostone", L_DOLOSTONE, [0.72, 0.66, 0.59]),
    (
        "stromatolite",
        "stromatolitic dolostone",
        L_STROMATOLITE,
        [0.69, 0.62, 0.54],
    ),
    ("chalk", "chalk", L_CHALK, [0.91, 0.90, 0.86]),
    (
        "fossil_chalk",
        "fossil-bearing chalk",
        L_FOSSIL_CHALK,
        [0.88, 0.86, 0.81],
    ),
    ("flint", "flint", L_FLINT, [0.23, 0.23, 0.26]),
    ("coal", "coal", L_COAL, [0.13, 0.13, 0.13]),
    (
        "fossil_coal",
        "coal with plant fossils",
        L_FOSSIL_COAL,
        [0.18, 0.16, 0.14],
    ),
    ("rock_salt", "rock salt", L_ROCK_SALT, [0.86, 0.81, 0.81]),
    ("gypsum", "gypsum", L_GYPSUM, [0.89, 0.87, 0.83]),
    (
        "banded_iron",
        "banded iron",
        L_BANDED_IRON,
        [0.55, 0.27, 0.24],
    ),
    ("granite", "granite", L_GRANITE, [0.77, 0.71, 0.67]),
    ("gneiss", "gneiss", L_GNEISS, [0.55, 0.53, 0.53]),
    ("schist", "schist", L_SCHIST, [0.47, 0.49, 0.46]),
    ("slate", "slate", L_SLATE, [0.28, 0.31, 0.35]),
    ("quartzite", "quartzite", L_QUARTZITE, [0.84, 0.81, 0.78]),
    ("marble", "marble", L_MARBLE, [0.89, 0.89, 0.89]),
    ("greenstone", "greenstone", L_GREENSTONE, [0.34, 0.43, 0.35]),
    ("basalt", "basalt", L_BASALT, [0.23, 0.23, 0.24]),
    ("gabbro", "gabbro", L_GABBRO, [0.26, 0.27, 0.26]),
    ("peridotite", "peridotite", L_PERIDOTITE, [0.43, 0.47, 0.29]),
    (
        "serpentinite",
        "serpentinite",
        L_SERPENTINITE,
        [0.27, 0.43, 0.33],
    ),
    ("chert", "chert", L_CHERT, [0.59, 0.38, 0.32]),
    ("andesite", "andesite", L_ANDESITE, [0.43, 0.42, 0.43]),
    ("till", "till", L_TILL, [0.50, 0.46, 0.41]),
    ("loess", "loess", L_LOESS, [0.77, 0.68, 0.53]),
    (
        "plastic_rock",
        "plastic rock",
        L_PLASTIC_ROCK,
        [0.47, 0.20, 0.14],
    ),
];

/// The rocks of milestone 17 (ADR-0029), in id order from 58: key, name,
/// layer and colour. Opaque, solid cubes.
const M17_ROCKS: [(&str, &str, u32, [f32; 3]); 21] = [
    ("phyllite", "phyllite", L_PHYLLITE, [0.42, 0.44, 0.42]),
    ("migmatite", "migmatite", L_MIGMATITE, [0.60, 0.55, 0.54]),
    (
        "amphibolite",
        "amphibolite",
        L_AMPHIBOLITE,
        [0.21, 0.25, 0.22],
    ),
    ("blueschist", "blueschist", L_BLUESCHIST, [0.31, 0.37, 0.48]),
    ("eclogite", "eclogite", L_ECLOGITE, [0.38, 0.45, 0.32]),
    ("hornfels", "hornfels", L_HORNFELS, [0.23, 0.22, 0.23]),
    (
        "granodiorite",
        "granodiorite",
        L_GRANODIORITE,
        [0.66, 0.64, 0.62],
    ),
    ("diorite", "diorite", L_DIORITE, [0.52, 0.52, 0.52]),
    ("pegmatite", "pegmatite", L_PEGMATITE, [0.87, 0.79, 0.73]),
    ("dolerite", "dolerite", L_DOLERITE, [0.26, 0.28, 0.28]),
    ("dacite", "dacite", L_DACITE, [0.62, 0.60, 0.58]),
    ("rhyolite", "rhyolite", L_RHYOLITE, [0.78, 0.66, 0.62]),
    ("obsidian", "obsidian", L_OBSIDIAN, [0.08, 0.07, 0.10]),
    ("tuff", "tuff", L_TUFF, [0.76, 0.70, 0.58]),
    ("pumice", "pumice", L_PUMICE, [0.85, 0.84, 0.80]),
    ("scoria", "scoria", L_SCORIA, [0.40, 0.18, 0.14]),
    (
        "volcanic_ash",
        "volcanic ash",
        L_VOLCANIC_ASH,
        [0.45, 0.44, 0.43],
    ),
    ("black_sand", "black sand", L_BLACK_SAND, [0.20, 0.20, 0.21]),
    ("travertine", "travertine", L_TRAVERTINE, [0.86, 0.80, 0.66]),
    ("sinter", "siliceous sinter", L_SINTER, [0.88, 0.87, 0.83]),
    ("sulphur", "sulphur", L_SULPHUR, [0.90, 0.82, 0.25]),
];

/// The ore minerals of milestone 20 and the blocks their deposits need
/// (ADR-0032 §1), in id order from 79: key, name, layer and colour.
/// Opaque, solid cubes. A deposit's grade is how densely they sit in
/// their host. The last three are placers (task 5): river gravel and sand
/// rich in a heavy mineral's grains.
const M20_ORES: [(&str, &str, u32, [f32; 3]); 24] = [
    (
        "chalcopyrite",
        "chalcopyrite",
        L_CHALCOPYRITE,
        [0.71, 0.60, 0.27],
    ),
    (
        "native_copper",
        "native copper",
        L_NATIVE_COPPER,
        [0.72, 0.45, 0.20],
    ),
    ("malachite", "malachite", L_MALACHITE, [0.20, 0.55, 0.38]),
    (
        "cassiterite",
        "cassiterite",
        L_CASSITERITE,
        [0.27, 0.20, 0.16],
    ),
    ("wolframite", "wolframite", L_WOLFRAMITE, [0.20, 0.19, 0.18]),
    (
        "gold_quartz",
        "gold-bearing quartz",
        L_GOLD_QUARTZ,
        [0.90, 0.86, 0.70],
    ),
    ("galena", "galena", L_GALENA, [0.47, 0.49, 0.53]),
    ("sphalerite", "sphalerite", L_SPHALERITE, [0.45, 0.32, 0.18]),
    ("magnetite", "magnetite", L_MAGNETITE, [0.15, 0.15, 0.17]),
    ("limonite", "limonite", L_LIMONITE, [0.66, 0.40, 0.16]),
    ("chromite", "chromite", L_CHROMITE, [0.12, 0.12, 0.13]),
    ("bauxite", "bauxite", L_BAUXITE, [0.70, 0.38, 0.24]),
    ("garnierite", "garnierite", L_GARNIERITE, [0.42, 0.62, 0.42]),
    ("kimberlite", "kimberlite", L_KIMBERLITE, [0.30, 0.36, 0.32]),
    (
        "molybdenite",
        "molybdenite",
        L_MOLYBDENITE,
        [0.52, 0.54, 0.58],
    ),
    ("sylvite", "sylvite", L_SYLVITE, [0.86, 0.62, 0.58]),
    (
        "quartz_vein",
        "vein quartz",
        L_QUARTZ_VEIN,
        [0.94, 0.93, 0.90],
    ),
    ("gossan", "gossan", L_GOSSAN, [0.58, 0.25, 0.12]),
    (
        "argillic_rock",
        "argillic altered rock",
        L_ARGILLIC_ROCK,
        [0.84, 0.80, 0.70],
    ),
    (
        "propylitic_rock",
        "propylitic altered rock",
        L_PROPYLITIC_ROCK,
        [0.45, 0.53, 0.42],
    ),
    ("clinker", "clinker", L_CLINKER, [0.62, 0.30, 0.20]),
    (
        "gold_gravel",
        "gold-bearing gravel",
        L_GOLD_GRAVEL,
        [0.62, 0.55, 0.38],
    ),
    (
        "tin_gravel",
        "cassiterite gravel",
        L_TIN_GRAVEL,
        [0.40, 0.33, 0.29],
    ),
    (
        "garnet_sand",
        "garnet sand",
        L_GARNET_SAND,
        [0.55, 0.22, 0.25],
    ),
];

/// Keys that blocks used to have: `(old, current)`. A world saved under the
/// old key loads as the current block (ADR-0024). A block is never removed
/// from the game without an entry here naming what replaces it.
pub const KEY_ALIASES: &[(&str, &str)] = &[];

/// The registry of all known block types, indexed by `BlockId`.
pub struct BlockRegistry {
    types: Vec<BlockType>,
    aliases: Vec<(&'static str, &'static str)>,
}

impl BlockRegistry {
    /// Build the default starter registry. Indices are dense and match the
    /// `BlockId` numeric values, so lookup is O(1) indexing.
    pub fn default_set() -> Self {
        // Order MUST match the BlockId values (0..=25); M16_ROCKS and
        // M17_ROCKS and M20_ORES follow.
        let types = vec![
            BlockType::air(),                                         // 0 AIR
            BlockType::uniform("stone", L_STONE, [0.55, 0.55, 0.58]), // 1
            BlockType::uniform("dirt", L_DIRT, [0.55, 0.40, 0.27]),   // 2
            BlockType::tsb(
                "grass",
                L_GRASS_TOP,
                L_GRASS_SIDE,
                L_DIRT,
                [0.33, 0.62, 0.28],
            ), // 3
            BlockType::uniform("sand", L_SAND, [0.82, 0.76, 0.55]),   // 4
            BlockType::uniform("cobblestone", L_COBBLE, [0.50, 0.50, 0.52]), // 5
            BlockType::uniform("planks", L_PLANKS, [0.62, 0.46, 0.28]), // 6
            BlockType::emitter("lamp", L_LAMP, [1.0, 0.93, 0.70], LAMP_EMISSION), // 7
            BlockType::water(),                                       // 8
            BlockType::uniform("snow", L_SNOW, [0.95, 0.97, 1.0]),    // 9
            BlockType::ice(),                                         // 10
            BlockType::uniform("gravel", L_GRAVEL, [0.52, 0.50, 0.48]), // 11
            BlockType::uniform("red sand", L_RED_SAND, [0.74, 0.42, 0.22]), // 12
            BlockType::uniform("sandstone", L_SANDSTONE, [0.84, 0.77, 0.58]), // 13
            BlockType::uniform("red sandstone", L_RED_SANDSTONE, [0.68, 0.36, 0.20]), // 14
            BlockType::uniform("badlands orange", L_BADLANDS_ORANGE, [0.78, 0.48, 0.26]), // 15
            BlockType::uniform("badlands red", L_BADLANDS_RED, [0.58, 0.27, 0.20]), // 16
            BlockType::uniform("badlands tan", L_BADLANDS_TAN, [0.80, 0.66, 0.52]), // 17
            BlockType::uniform("coarse dirt", L_COARSE_DIRT, [0.50, 0.38, 0.27]), // 18
            BlockType::uniform("podzol", L_PODZOL, [0.42, 0.31, 0.20]), // 19
            BlockType::uniform("clay", L_CLAY, [0.62, 0.64, 0.70]),   // 20
            BlockType::uniform("mud", L_MUD, [0.32, 0.27, 0.24]),     // 21
            BlockType::uniform("silt", L_SILT, [0.55, 0.50, 0.42]),   // 22
            BlockType::uniform("salt", L_SALT, [0.93, 0.92, 0.88]),   // 23
            BlockType::uniform("river gravel", L_RIVER_GRAVEL, [0.48, 0.47, 0.45]), // 24
            BlockType::uniform("peat", L_PEAT, [0.24, 0.18, 0.12]),   // 25
        ];
        // Keyed in id order by the frozen M14 table. A block added after
        // M14 is given its key where it is defined, after these.
        let mut types = types;
        assert!(types.len() >= M14_BLOCK_KEYS.len());
        for (t, key) in types.iter_mut().zip(M14_BLOCK_KEYS) {
            t.key = key;
        }
        for (key, name, layer, color) in M16_ROCKS.into_iter().chain(M17_ROCKS).chain(M20_ORES) {
            types.push(BlockType {
                key,
                ..BlockType::uniform(name, layer, color)
            });
        }
        let registry = Self {
            types,
            aliases: KEY_ALIASES.to_vec(),
        };
        registry.assert_keys_valid();
        registry
    }

    /// Every block has a key, no two share one, and air is `air` at id 0:
    /// the three things a saved world's table relies on.
    fn assert_keys_valid(&self) {
        assert_eq!(self.types[0].key, "air", "id 0 is air in every world");
        for (i, t) in self.types.iter().enumerate() {
            assert!(!t.key.is_empty(), "block {i} ({}) has no key", t.name);
            assert!(
                t.key.len() <= u8::MAX as usize && t.key.is_ascii(),
                "block key {:?} must be short ASCII",
                t.key
            );
            assert!(
                self.types[..i].iter().all(|o| o.key != t.key),
                "two blocks share the key {:?}",
                t.key
            );
        }
    }

    /// A block's permanent key (ADR-0024). Unknown ids give air's.
    pub fn key(&self, id: BlockId) -> &'static str {
        self.get(id).key
    }

    /// The block a key names in this build, following [`KEY_ALIASES`] for a
    /// key a block used to have. `None`: this build has no such block.
    pub fn id_of_key(&self, key: &str) -> Option<BlockId> {
        let current = self
            .aliases
            .iter()
            .find(|(old, _)| *old == key)
            .map_or(key, |(_, new)| new);
        self.types
            .iter()
            .position(|t| t.key == current)
            .map(|i| BlockId(i as u16))
    }

    /// Every block's key, in id order.
    pub fn keys(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.types.iter().map(|t| t.key)
    }

    /// A registry of exactly `types`, id = index. For tests that need a block
    /// the starter set lacks — above all one whose properties differ, like
    /// glass (solid, not opaque), which is how a site asking the wrong
    /// property gets caught (ADR-0011).
    #[cfg(test)]
    pub(crate) fn from_types(types: Vec<BlockType>) -> Self {
        Self::from_types_with_aliases(types, Vec::new())
    }

    /// As [`Self::from_types`], with key aliases: for tests of a world
    /// meeting a build whose blocks were reordered, added to or renamed.
    /// A type left without a key is keyed by its name.
    #[cfg(test)]
    pub(crate) fn from_types_with_aliases(
        mut types: Vec<BlockType>,
        aliases: Vec<(&'static str, &'static str)>,
    ) -> Self {
        for i in 0..types.len() {
            if types[i].key.is_empty() {
                // By name; a test registry that reuses a name gets the
                // index too, since keys must be unique (leaked: test-only).
                let name = types[i].name;
                types[i].key = if types[..i].iter().any(|o| o.key == name) {
                    Box::leak(format!("{name}_{i}").into_boxed_str())
                } else {
                    name
                };
            }
        }
        let registry = Self { types, aliases };
        registry.assert_keys_valid();
        registry
    }

    /// The starter set's block types, keyed: for tests that rearrange them.
    #[cfg(test)]
    pub(crate) fn types(&self) -> Vec<BlockType> {
        self.types.clone()
    }

    /// Look up a block type. Unknown ids resolve to air (defensive: a saved
    /// world referencing a since-removed id won't crash, it reads as empty).
    #[inline]
    pub fn get(&self, id: BlockId) -> &BlockType {
        self.types.get(id.0 as usize).unwrap_or(&self.types[0])
    }

    /// PHYSICAL: stops the player, can be targeted and broken, counts as the
    /// terrain top. Not "blocks light" — that is [`is_opaque`](Self::is_opaque).
    #[inline]
    pub fn is_solid(&self, id: BlockId) -> bool {
        self.get(id).solid
    }

    /// VISUAL: blocks light and hides the neighbouring face behind it.
    #[inline]
    pub fn is_opaque(&self, id: BlockId) -> bool {
        self.get(id).opaque
    }

    /// LIGHT (ADR-0027): what this block takes from light passing into it,
    /// beyond the usual step. 0 for clear and for opaque blocks.
    #[inline]
    pub fn filter(&self, id: BlockId) -> u8 {
        let b = self.get(id);
        if b.opaque { 0 } else { b.filter }
    }

    /// LIGHT (ADR-0027): does this block take anything from the sky — opaque,
    /// or a filter? What the skylight heightmap asks: above a column's
    /// highest such block, daylight is 15 all the way down.
    #[inline]
    pub fn dims_sky(&self, id: BlockId) -> bool {
        let b = self.get(id);
        b.opaque || b.filter > 0
    }

    /// VISUAL: has geometry at all.
    #[inline]
    pub fn renders(&self, id: BlockId) -> bool {
        self.get(id).renders
    }

    /// Block-light this block emits (0..=15), 0 for non-emitters.
    #[inline]
    pub fn emission(&self, id: BlockId) -> u8 {
        self.get(id).light_emission
    }

    /// Texture-array layer for a given face (see module docs for face index).
    #[inline]
    pub fn face_layer(&self, id: BlockId, face_index: usize) -> u32 {
        self.get(id).faces[face_index]
    }

    /// INTERIM (task 1): flat color for a block, until textures land.
    #[inline]
    pub fn color(&self, id: BlockId) -> [f32; 3] {
        self.get(id).color
    }

    /// All placeable block ids (everything solid), for block-selection UI in
    /// task 4. Excludes air.
    pub fn placeable(&self) -> impl Iterator<Item = BlockId> + '_ {
        (0..self.types.len())
            .map(|i| BlockId(i as u16))
            .filter(move |&id| self.get(id).solid)
    }

    pub fn len(&self) -> usize {
        self.types.len()
    }

    pub fn is_empty(&self) -> bool {
        self.types.is_empty()
    }
}

impl Default for BlockRegistry {
    fn default() -> Self {
        Self::default_set()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_stable() {
        // These must never change — saved worlds depend on them (M02).
        assert_eq!(STONE, BlockId(1));
        assert_eq!(DIRT, BlockId(2));
        assert_eq!(GRASS, BlockId(3));
        assert_eq!(AIR, BlockId(0));
    }

    #[test]
    fn registry_indices_match_ids() {
        let reg = BlockRegistry::default_set();
        assert_eq!(reg.get(STONE).name, "stone");
        assert_eq!(reg.get(DIRT).name, "dirt");
        assert_eq!(reg.get(GRASS).name, "grass");
        assert_eq!(reg.get(SAND).name, "sand");
        assert_eq!(reg.get(COBBLESTONE).name, "cobblestone");
        assert_eq!(reg.get(PLANKS).name, "planks");
        assert_eq!(reg.get(SNOW).name, "snow");
        assert_eq!(reg.get(MUD).name, "mud");
        assert_eq!(reg.get(SILT).name, "silt");
        assert_eq!(reg.get(SALT).name, "salt");
        assert_eq!(reg.get(RIVER_GRAVEL).name, "river gravel");
        assert_eq!(reg.get(PEAT).name, "peat");
        assert_eq!(
            reg.len(),
            26 + M16_ROCKS.len() + M17_ROCKS.len() + M20_ORES.len()
        );
        // Every natural surface is an opaque solid cube (ADR-0011's three
        // properties) but ice, which is solid and translucent (ADR-0027):
        // walked on, unlike water, and passing light dimmed.
        for id in
            (9..=25).chain(26..(26 + M16_ROCKS.len() + M17_ROCKS.len() + M20_ORES.len()) as u16)
        {
            let b = BlockId(id);
            assert!(reg.is_solid(b) && reg.renders(b), "{id}");
            assert_eq!(reg.is_opaque(b), b != ICE, "{id}");
            assert_eq!(reg.filter(b) > 0, b == ICE, "{id}");
            assert!(reg.dims_sky(b), "{id}");
        }
        assert!(!reg.dims_sky(WATER) && !reg.dims_sky(AIR));
    }

    #[test]
    fn air_is_not_solid_others_are() {
        let reg = BlockRegistry::default_set();
        assert!(!reg.is_solid(AIR));
        assert!(reg.is_solid(STONE));
        assert!(reg.is_solid(GRASS));
    }

    /// The three properties are what they claim for every block, and the
    /// shortcut the mesher relies on holds: air is the only block that does
    /// not render, so `is_air` answers "renders nothing".
    #[test]
    fn properties_are_consistent() {
        let reg = BlockRegistry::default_set();
        assert!(!reg.is_opaque(AIR) && !reg.renders(AIR));
        for i in 0..reg.len() {
            let id = BlockId(i as u16);
            assert_eq!(reg.renders(id), !id.is_air(), "{}", reg.get(id).name);
            // Opaque implies renders: nothing hides a face while drawing none.
            assert!(
                !reg.is_opaque(id) || reg.renders(id),
                "{}",
                reg.get(id).name
            );
        }
        for id in [STONE, DIRT, GRASS, SAND, COBBLESTONE, PLANKS, LAMP] {
            assert!(reg.is_solid(id) && reg.is_opaque(id) && reg.renders(id));
        }
    }

    /// Water is the block the split exists for: drawn, but it stops nobody
    /// and blocks no light — and it is not something to place from the
    /// hotbar.
    #[test]
    fn water_renders_but_is_neither_solid_nor_opaque() {
        let reg = BlockRegistry::default_set();
        assert_eq!(reg.get(WATER).name, "water");
        assert!(reg.renders(WATER));
        assert!(!reg.is_solid(WATER), "the player would stand on the sea");
        assert!(!reg.is_opaque(WATER), "the seabed would be dark and hidden");
        assert!(!reg.placeable().any(|b| b == WATER));
    }

    #[test]
    fn grass_has_distinct_faces() {
        let reg = BlockRegistry::default_set();
        let top = reg.face_layer(GRASS, face::POS_Y);
        let bottom = reg.face_layer(GRASS, face::NEG_Y);
        let side = reg.face_layer(GRASS, face::POS_X);
        assert_eq!(top, L_GRASS_TOP);
        assert_eq!(side, L_GRASS_SIDE);
        assert_eq!(bottom, L_DIRT); // grass sits on dirt
        assert_ne!(top, side);
        assert_ne!(side, bottom);
        // Side faces are all the same.
        assert_eq!(reg.face_layer(GRASS, face::NEG_X), side);
        assert_eq!(reg.face_layer(GRASS, face::POS_Z), side);
        assert_eq!(reg.face_layer(GRASS, face::NEG_Z), side);
    }

    #[test]
    fn uniform_block_same_on_all_faces() {
        let reg = BlockRegistry::default_set();
        for f in 0..6 {
            assert_eq!(reg.face_layer(STONE, f), L_STONE);
        }
    }

    #[test]
    fn unknown_id_resolves_to_air() {
        let reg = BlockRegistry::default_set();
        let unknown = BlockId(9999);
        assert_eq!(reg.get(unknown).name, "air");
        assert!(!reg.is_solid(unknown));
    }

    #[test]
    fn all_face_layers_within_array_bounds() {
        let reg = BlockRegistry::default_set();
        for i in 0..reg.len() {
            for f in 0..6 {
                let layer = reg.face_layer(BlockId(i as u16), f);
                assert!(layer < DEFAULT_LAYER_COUNT, "layer {layer} out of bounds");
            }
        }
    }

    #[test]
    fn placeable_excludes_air() {
        let reg = BlockRegistry::default_set();
        let placeable: Vec<BlockId> = reg.placeable().collect();
        assert!(!placeable.contains(&AIR));
        assert!(placeable.contains(&STONE));
        // stone..lamp, snow..mud (M13), silt..peat (M14), the rocks (M16)
        assert_eq!(
            placeable.len(),
            24 + M16_ROCKS.len() + M17_ROCKS.len() + M20_ORES.len()
        );
    }

    #[test]
    fn lamp_emits_others_dark() {
        let reg = BlockRegistry::default_set();
        assert_eq!(reg.emission(LAMP), LAMP_EMISSION);
        assert!(reg.emission(LAMP) > 0);
        assert_eq!(reg.emission(STONE), 0);
        assert_eq!(reg.emission(GRASS), 0);
        assert_eq!(reg.emission(AIR), 0);
    }

    #[test]
    fn lamp_is_placeable_and_solid() {
        let reg = BlockRegistry::default_set();
        assert!(reg.is_solid(LAMP));
        let placeable: Vec<BlockId> = reg.placeable().collect();
        assert!(placeable.contains(&LAMP));
    }
}

#[cfg(test)]
mod color_parity {
    use super::*;
    #[test]
    fn interim_colors_match_milestone02_values() {
        let reg = BlockRegistry::default_set();
        assert_eq!(reg.color(STONE), [0.55, 0.55, 0.58]);
        assert_eq!(reg.color(DIRT), [0.55, 0.40, 0.27]);
        assert_eq!(reg.color(GRASS), [0.33, 0.62, 0.28]);
    }
}
