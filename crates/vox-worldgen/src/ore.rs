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
//! Task 2's lie round M17's plutons; task 3's in old crust — gold veins in
//! greenstone and slate belts, massive sulphide lenses on an old sea
//! floor, chromite in ophiolites and layered gabbros, kimberlite pipes
//! through the oldest cratons, and iron ore in banded iron. Task 4's in
//! sediments and weathering: copper at the base of a grey shale on
//! redbeds, lead and zinc in the walls of dolostone's caves, and laterite
//! on the deep-weathered plains.

use vox_core::registry as r;
use vox_core::{BlockId, SEA_LEVEL_BLOCKS, WorldShape};

use crate::Generator;
use crate::caves::{Part, Shape};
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
    /// A shell of disseminated chalcopyrite (molybdenite deeper) round the
    /// top of an arc's granodiorite or diorite stock, in rings of altered
    /// rock, under a gossan where it nears the air (Bingham).
    Porphyry,
    /// Magnetite and chalcopyrite in pods where a pluton's heat met
    /// limestone, now marble, over its roof.
    Skarn,
    /// Sheeted quartz veins with cassiterite and wolframite in the roof of
    /// a collision belt's granite (Cornwall, the Erzgebirge).
    Greisen,
    /// A swarm of banded quartz veins with gold, from the ground down,
    /// over an arc's or a hotspot's buried intrusion (the Comstock).
    Epithermal,
    /// Gold in quartz veins along the shear zones of a greenstone or
    /// slate belt, deep and long (the Mother Lode, Kalgoorlie).
    OrogenicGold,
    /// A lens of massive sulphide — sphalerite, chalcopyrite, galena — on
    /// an old sea floor, where hot springs vented over pillow basalt and
    /// the mud buried them (Cyprus, Kidd Creek).
    Vms,
    /// Chromite in pods in an ophiolite's mantle rock, or in seams through
    /// a layered gabbro (the Bushveld).
    Chromite,
    /// A carrot-shaped pipe of kimberlite through the oldest craton,
    /// weathered at its top to clay (Kimberley, the Big Hole).
    Kimberlite,
    /// Banded iron leached of its chert near the ground, left as ore (the
    /// Pilbara, the Mesabi).
    IronFormation,
    /// Copper sulphide in the first blocks of a grey shale laid on desert
    /// redbeds, one bed thick for kilometres (the Kupferschiefer, the
    /// Zambian Copperbelt); malachite where it crops out.
    SedimentCopper,
    /// Galena and sphalerite lining the cavities a basin's brines opened
    /// in dolostone (Mississippi Valley, Pine Point): here, the walls of
    /// M19's caves.
    Mvt,
    /// The red-earth crust of a deep-weathered plain: bauxite over
    /// granite, gneiss, shale and basalt; over peridotite, nickel —
    /// garnierite under a limonite cap (Weipa, New Caledonia).
    Laterite,
}

impl Kind {
    pub const ALL: [Kind; 16] = [
        Kind::NativeCopper,
        Kind::BogIron,
        Kind::Potash,
        Kind::Clinker,
        Kind::Porphyry,
        Kind::Skarn,
        Kind::Greisen,
        Kind::Epithermal,
        Kind::OrogenicGold,
        Kind::Vms,
        Kind::Chromite,
        Kind::Kimberlite,
        Kind::IronFormation,
        Kind::SedimentCopper,
        Kind::Mvt,
        Kind::Laterite,
    ];

    /// Whether a type is placed by M17's plutons rather than a lattice of
    /// its own: the deposits around intrusions (task 2).
    pub fn on_plutons(self) -> bool {
        matches!(
            self,
            Kind::Porphyry | Kind::Skarn | Kind::Greisen | Kind::Epithermal
        )
    }

    /// For maps, the readout and the assay.
    pub fn name(self) -> &'static str {
        match self {
            Kind::NativeCopper => "native copper in basalt flow tops",
            Kind::BogIron => "bog iron",
            Kind::Potash => "potash in rock salt",
            Kind::Clinker => "burnt coal seam (clinker)",
            Kind::Porphyry => "porphyry copper",
            Kind::Skarn => "skarn",
            Kind::Greisen => "tin-tungsten greisen",
            Kind::Epithermal => "epithermal gold veins",
            Kind::OrogenicGold => "orogenic gold veins",
            Kind::Vms => "massive sulphide lens (VMS)",
            Kind::Chromite => "chromite",
            Kind::Kimberlite => "kimberlite pipe",
            Kind::IronFormation => "iron ore in banded iron",
            Kind::SedimentCopper => "sediment-hosted copper",
            Kind::Mvt => "lead-zinc in dolostone (MVT)",
            Kind::Laterite => "laterite (bauxite, nickel)",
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
            Kind::Porphyry => 420,
            Kind::Skarn => 420,
            Kind::Greisen => 340,
            Kind::Epithermal => 120,
            Kind::OrogenicGold => 300,
            Kind::Vms => 300,
            Kind::Chromite => 300,
            Kind::Kimberlite => 500,
            Kind::IronFormation => 80,
            Kind::SedimentCopper => 400,
            Kind::Mvt => 300,
            Kind::Laterite => 8,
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
    /// The deposits round intrusions: `cell` unused (their sites are the
    /// plutons), `share` the plutons of the right kind that hold one.
    pub porphyry: Lattice,
    pub skarn: Lattice,
    pub greisen: Lattice,
    pub epithermal: Lattice,
    /// Old crust's (task 3), lattices of their own.
    pub orogenic_gold: Lattice,
    pub vms: Lattice,
    pub chromite: Lattice,
    pub kimberlite: Lattice,
    pub iron_formation: Lattice,
    /// Sediments' and weathering's (task 4).
    pub sediment_copper: Lattice,
    pub mvt: Lattice,
    pub laterite: Lattice,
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
    /// Porphyry: the ore shell's reach below and above the stock's roof;
    /// the share of the body's radius that is the core (inside it the
    /// shell, outside it the green ring); the share of altered rock taken;
    /// how far the shell must come to the ground for a gossan, the gossan's
    /// depth and its share.
    pub porphyry_shell: (f64, f64),
    pub porphyry_core: f64,
    pub altered: f64,
    pub gossan_reach: i64,
    pub gossan_depth: i64,
    pub gossan: f64,
    /// Skarn: how far above its contact, and the pods' size.
    pub skarn_reach: i64,
    pub pod: f64,
    /// Greisen: its sheets' reach below and above the granite's roof.
    pub greisen_span: (f64, f64),
    /// VMS: the lens's thickness at its centre, and how far from its
    /// horizon at the site a column's own sea floor may lie and still be
    /// the same horizon (sediment copper's shale base too).
    pub vms_thick: f64,
    pub vms_window: i64,
    /// The least thickness of the lava bed under it: a pile of pillows,
    /// not one flow through a platform's cover.
    pub vms_floor: i64,
    /// Chromite in a layered gabbro: its seams' spacing.
    pub chromite_seam: i64,
    /// Kimberlite: the depth over which a pipe narrows to a third of its
    /// width at the ground, and the depth of its weathered top (clay).
    pub kimberlite_taper: f64,
    pub yellow_ground: i64,
    /// Sediment copper: how many blocks at the base of the shale.
    pub copper_shale: i64,
    /// MVT: how far into a cave's wall the ore reaches, blocks; how far
    /// under the top of a dolostone bed the old cavities lie, and their
    /// lattice's cell (one cavity in a cell, at most).
    pub mvt_wall: f64,
    pub mvt_manto: i64,
    pub cavity: i64,
    /// Laterite: the least weathering weight (M15) at its site, the
    /// profile's depth, and its iron cap over nickel.
    pub weathered: f32,
    pub laterite_depth: i64,
    pub laterite_cap: i64,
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
            porphyry: Lattice {
                cell: 0,
                share: 0.6,
                radius: (75.0, 200.0),
                grade: 0.05,
            },
            skarn: Lattice {
                cell: 0,
                share: 0.5,
                radius: (50.0, 120.0),
                grade: 0.45,
            },
            greisen: Lattice {
                cell: 0,
                share: 1.0,
                radius: (100.0, 250.0),
                grade: 0.15,
            },
            epithermal: Lattice {
                cell: 0,
                share: 0.4,
                radius: (150.0, 350.0),
                grade: 0.08,
            },
            orogenic_gold: Lattice {
                cell: 1_500,
                share: 0.5,
                radius: (200.0, 500.0),
                grade: 0.06,
            },
            vms: Lattice {
                cell: 1_500,
                share: 0.8,
                radius: (60.0, 160.0),
                grade: 0.8,
            },
            chromite: Lattice {
                cell: 1_500,
                share: 0.5,
                radius: (80.0, 250.0),
                grade: 0.5,
            },
            kimberlite: Lattice {
                cell: 4_000,
                share: 0.35,
                radius: (35.0, 90.0),
                grade: 1.0,
            },
            iron_formation: Lattice {
                cell: 1_200,
                share: 0.6,
                radius: (150.0, 400.0),
                grade: 0.55,
            },
            sediment_copper: Lattice {
                cell: 4_000,
                share: 0.6,
                radius: (700.0, 1_800.0),
                grade: 0.2,
            },
            mvt: Lattice {
                cell: 2_000,
                share: 0.8,
                radius: (300.0, 700.0),
                grade: 0.35,
            },
            laterite: Lattice {
                cell: 2_000,
                share: 0.6,
                radius: (400.0, 1_000.0),
                grade: 0.7,
            },
            flow: (8, 16),
            flow_top: 2,
            stain: 0.35,
            potash_top: 3,
            bake: 5,
            burn_depth: 10,
            porphyry_shell: (60.0, 80.0),
            porphyry_core: 0.45,
            altered: 0.6,
            gossan_reach: 60,
            gossan_depth: 5,
            gossan: 0.85,
            skarn_reach: 14,
            pod: 5.0,
            greisen_span: (40.0, 25.0),
            vms_thick: 12.0,
            vms_window: 30,
            vms_floor: 20,
            chromite_seam: 24,
            kimberlite_taper: 700.0,
            yellow_ground: 6,
            copper_shale: 2,
            mvt_wall: 2.0,
            mvt_manto: 30,
            cavity: 8,
            weathered: 0.5,
            laterite_depth: 8,
            laterite_cap: 2,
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
    /// Round an intrusion: its pluton, as M17 placed it — centre (in the
    /// asking frame), long axis and stretch, radius, and its roof at the
    /// centre falling by `dome` to the wall ([`Deposit::roof`]).
    pub pluton: Option<Stock>,
    /// Veins (greisen, epithermal): their strike, a unit vector, the
    /// spacing between them and their half-thickness, and how many
    /// (epithermal's swarm; greisen's sheets fill the body).
    pub strike: (f64, f64),
    pub spacing: f64,
    pub thick: f64,
    pub veins: i64,
    /// VMS: the height of its sea-floor horizon at the site; sediment
    /// copper: of the shale's base over the redbeds.
    pub level: i64,
    /// Chromite: in a layered gabbro's seams rather than an ophiolite's
    /// pods.
    pub layered: bool,
}

/// The pluton a deposit round an intrusion belongs to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stock {
    pub x: f64,
    pub z: f64,
    pub dir: (f64, f64),
    pub aspect: f64,
    pub radius: f64,
    pub top: f64,
    pub dome: f64,
    pub rock: BlockId,
}

impl Stock {
    /// Its roof over a column, as M17's units have it (the outline's lobes
    /// aside, which move the wall, not the roof): `None` beyond the wall.
    pub fn roof(&self, x: f64, z: f64) -> Option<f64> {
        let (dx, dz) = (x - self.x, z - self.z);
        let along = dx * self.dir.0 + dz * self.dir.1;
        let across = dx * self.dir.1 - dz * self.dir.0;
        let s = self.aspect.sqrt();
        let t = ((along / s).powi(2) + (across * s).powi(2)).sqrt() / self.radius;
        (t < 1.0).then_some(self.top - self.dome * t * t)
    }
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
    /// The caves that reach its chunk column (M19), before they are cut.
    pub caves: &'a [Shape],
    /// The column's ground and its water.
    pub ground: i64,
    pub body: Body,
    /// The ground is bare: rock standing out of its soil (an inselberg,
    /// a tor) or a spring's own deposit. No soil, so no weathering crust.
    pub bare: bool,
}

/// The mineral a type is known by: its colour on maps and in sections.
pub fn mineral(kind: Kind) -> BlockId {
    match kind {
        Kind::NativeCopper => r::NATIVE_COPPER,
        Kind::BogIron => r::LIMONITE,
        Kind::Potash => r::SYLVITE,
        Kind::Clinker => r::CLINKER,
        Kind::Porphyry => r::CHALCOPYRITE,
        Kind::Skarn => r::MAGNETITE,
        Kind::Greisen => r::CASSITERITE,
        Kind::Epithermal => r::QUARTZ_VEIN,
        Kind::OrogenicGold => r::GOLD_QUARTZ,
        Kind::Vms => r::SPHALERITE,
        Kind::Chromite => r::CHROMITE,
        Kind::Kimberlite => r::KIMBERLITE,
        Kind::IronFormation => r::MAGNETITE,
        Kind::SedimentCopper => r::CHALCOPYRITE,
        Kind::Mvt => r::GALENA,
        Kind::Laterite => r::BAUXITE,
    }
}

/// The top of a pluton's rock in a column between `lo` and `hi` (a
/// granite's pegmatite shell counted as it): where its contact is, if it
/// is there at all.
fn contact(strata: &Strata, rock: BlockId, lo: i64, hi: i64) -> Option<i64> {
    let mut top = None;
    strata.runs(lo, hi, |_, high, r| {
        if top.is_none() && (r == rock || (rock == r::GRANITE && r == r::PEGMATITE)) {
            top = Some(high);
        }
    });
    top
}

/// Whether a block is hard rock an alteration or a vein can take: not
/// soil, water, ice, sediment or air.
fn hard(b: BlockId) -> bool {
    geology::rock_class(b) != geology::RockClass::Other || b == r::PEGMATITE
}

/// The ground a gossan can make its own: rock or the soil over it, not
/// water, ice or snow.
fn crust(b: BlockId) -> bool {
    !matches!(b, r::AIR | r::WATER | r::ICE | r::SNOW)
}

/// Where a block lies across a deposit's veins: the distance from the
/// nearest vein's middle, blocks. Greisen's sheets repeat across the whole
/// body; epithermal's swarm is `veins` sheets centred on the deposit.
fn vein_distance(d: &Deposit, x: f64, z: f64) -> f64 {
    let across = (x - d.x) * d.strike.1 - (z - d.z) * d.strike.0;
    if d.veins == 0 {
        let m = across.rem_euclid(d.spacing);
        m.min(d.spacing - m)
    } else {
        let half = (d.veins - 1) as f64 * 0.5;
        let k = (across / d.spacing + half)
            .round()
            .clamp(0.0, (d.veins - 1) as f64);
        (across - (k - half) * d.spacing).abs()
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
    // Where bodies overlap, the one that laid the block names it (a vein
    // through a porphyry's halo is the vein's), else the first whose host
    // it is.
    let mut host = None;
    for d in deposits {
        if here.y > here.ground || here.y < here.ground - d.kind.depth() {
            continue;
        }
        let reach = d.reach(px, pz);
        if reach >= 1.0 || !in_host(d, params, here) {
            continue;
        }
        if body(d, params, here, reach).is_some() {
            return Some((d.kind, d.grade_at(reach)));
        }
        host.get_or_insert((d.kind, d.grade_at(reach)));
    }
    host
}

/// The old sea floor's lavas a massive sulphide lens lies on.
fn mafic(b: BlockId) -> bool {
    matches!(b, r::BASALT | r::GREENSTONE | r::AMPHIBOLITE)
}

/// Rock that weathers to bauxite: aluminous, not quartz sand or lime.
fn aluminous(b: BlockId) -> bool {
    matches!(
        b,
        r::GRANITE
            | r::GRANODIORITE
            | r::DIORITE
            | r::GNEISS
            | r::SCHIST
            | r::MIGMATITE
            | r::SHALE
            | r::FOSSIL_SHALE
            | r::SLATE
            | r::PHYLLITE
            | r::SILTSTONE
            | r::BASALT
            | r::GABBRO
            | r::DOLERITE
            | r::AMPHIBOLITE
            | r::GREENSTONE
            | r::ANDESITE
            | r::CLAY
    )
}

/// The rock a laterite's column weathered from: under its profile.
fn parent(p: &Params, h: &Here) -> BlockId {
    h.strata.rock(h.ground - p.laterite_depth)
}

/// Whether a block is in the wall of a dissolved cave, within `wall`
/// of its shape but not in it.
fn in_cave_wall(caves: &[Shape], x: i64, y: i64, z: i64, wall: f64) -> bool {
    let p = [x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5];
    caves.iter().any(|s| {
        matches!(
            s.part,
            Part::Passage | Part::Chamber | Part::Shaft | Part::Spring
        ) && Shape {
            rh: s.rh + wall,
            rv: s.rv + wall,
            ..*s
        }
        .contains(p)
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
    // A spring's apron is laid after every ore body under it, and holds
    // none (M17's deposit, not a host).
    if matches!(h.base, r::TRAVERTINE | r::SINTER | r::SULPHUR) {
        return false;
    }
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
        Kind::Porphyry => {
            let Some(stock) = d.pluton else { return false };
            if h.y >= h.ground - p.gossan_depth && crust(h.base) {
                // The cap: over a shell that comes near the air.
                return stock.top + p.porphyry_shell.1 >= (h.ground - p.gossan_reach) as f64;
            }
            hard(h.base) && h.y as f64 >= stock.top - p.porphyry_shell.0 - p.porphyry_shell.1
        }
        Kind::Skarn => {
            let Some(stock) = d.pluton else { return false };
            if !matches!(
                h.base,
                r::MARBLE | r::LIMESTONE | r::FOSSIL_LIMESTONE | r::DOLOSTONE | r::STROMATOLITE
            ) {
                return false;
            }
            // Within reach of the contact: the pluton's rock a few blocks
            // under it.
            (1..=p.skarn_reach).any(|k| {
                let r = h.strata.rock(h.y - k);
                r == stock.rock || (stock.rock == r::GRANITE && r == r::PEGMATITE)
            })
        }
        Kind::Greisen => {
            let Some(stock) = d.pluton else { return false };
            let (px, pz) = (h.x as f64 + 0.5, h.z as f64 + 0.5);
            let Some(roof) = stock.roof(px, pz) else {
                return false;
            };
            let z = h.y as f64 - roof;
            hard(h.base)
                && z >= -p.greisen_span.0
                && z <= p.greisen_span.1
                && vein_distance(d, px, pz) < d.thick
        }
        Kind::Epithermal | Kind::OrogenicGold => {
            let (px, pz) = (h.x as f64 + 0.5, h.z as f64 + 0.5);
            hard(h.base) && vein_distance(d, px, pz) < d.thick
        }
        Kind::Vms => {
            if h.y >= h.ground - p.gossan_depth && crust(h.base) {
                // The cap, over a lens near the air.
                return d.level >= h.ground - p.gossan_reach;
            }
            if !mafic(h.base) {
                return false;
            }
            // The top of a lava bed under sediment, on the site's horizon:
            // the lens thins to nothing at its edge.
            let (bottom, top) = h.strata.bed(h.y);
            if top == i64::MAX
                || (top - d.level).abs() > p.vms_window
                || top.saturating_sub(bottom) < p.vms_floor
            {
                return false;
            }
            let above = h.strata.rock(top + 1);
            if mafic(above) || !hard(above) {
                return false;
            }
            let reach = d.reach(h.x as f64 + 0.5, h.z as f64 + 0.5);
            (h.y as f64) > top as f64 - p.vms_thick * (1.0 - reach * reach)
        }
        Kind::Chromite => {
            if d.layered {
                h.base == r::GABBRO && h.y.rem_euclid(p.chromite_seam) == 0
            } else {
                matches!(h.base, r::PERIDOTITE | r::SERPENTINITE)
            }
        }
        Kind::Kimberlite => {
            if !crust(h.base) {
                return false;
            }
            // A carrot: narrowing with depth.
            let depth = (h.ground - h.y) as f64;
            let reach = d.reach(h.x as f64 + 0.5, h.z as f64 + 0.5);
            reach < 1.0 - 0.67 * (depth / p.kimberlite_taper).min(1.0)
        }
        Kind::IronFormation => h.base == r::BANDED_IRON,
        Kind::SedimentCopper => {
            if !matches!(h.base, r::SHALE | r::FOSSIL_SHALE) {
                return false;
            }
            // The first blocks of the shale, laid on the redbeds.
            // One horizon: the site's, where the sea first flooded the
            // desert.
            let (bottom, _) = h.strata.bed(h.y);
            bottom != i64::MIN
                && (bottom - d.level).abs() <= p.vms_window
                && h.y < bottom + p.copper_shale
                && h.strata.rock(bottom - 1) == r::RED_SANDSTONE
        }
        Kind::Mvt => {
            if h.base != r::DOLOSTONE || h.strata.rock(h.y) != r::DOLOSTONE || h.y >= h.ground - 2 {
                return false;
            }
            // Under the bed's top, where the brines ponded beneath its cap;
            // or in the wall of a cave the water has since reopened.
            let (_, top) = h.strata.bed(h.y);
            (top != i64::MAX && h.y > top - p.mvt_manto)
                || in_cave_wall(h.caves, h.x, h.y, h.z, p.mvt_wall)
        }
        Kind::Laterite => {
            if h.y <= h.ground - p.laterite_depth
                || h.bare
                || !crust(h.base)
                || !matches!(h.body, Body::Dry | Body::Floodplain)
            {
                return false;
            }
            let rock = parent(p, h);
            aluminous(rock) || matches!(rock, r::PERIDOTITE | r::SERPENTINITE)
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
        Kind::Porphyry => porphyry(d, p, h, reach, roll),
        Kind::Skarn => {
            // Pods: cells of a few blocks, some of them ore.
            let c = p.pod as i64;
            let pod = hash3(
                (h.x - d.x.floor() as i64).div_euclid(c),
                h.y.div_euclid(c),
                (h.z - d.z.floor() as i64).div_euclid(c),
                d.id ^ 0x90D,
            );
            if pod >= d.grade_at(reach) {
                None
            } else if roll < 0.55 {
                Some(r::MAGNETITE)
            } else if roll < 0.7 {
                Some(r::CHALCOPYRITE)
            } else {
                None
            }
        }
        Kind::Greisen => {
            let g = d.grade_at(reach);
            Some(if roll < g {
                r::CASSITERITE
            } else if roll < g * 1.35 {
                r::WOLFRAMITE
            } else {
                r::QUARTZ_VEIN
            })
        }
        Kind::Epithermal | Kind::OrogenicGold => Some(if roll < d.grade_at(reach) {
            r::GOLD_QUARTZ
        } else {
            r::QUARTZ_VEIN
        }),
        Kind::Vms => {
            if h.y >= h.ground - p.gossan_depth && crust(h.base) {
                return (reach < 0.6 && roll < p.gossan).then_some(r::GOSSAN);
            }
            // Massive: most of the lens is sulphide, zinc over copper, a
            // little lead.
            let g = d.grade_at(reach.min(0.7));
            (roll < g).then(|| {
                let f = roll / g;
                if f < 0.45 {
                    r::SPHALERITE
                } else if f < 0.8 {
                    r::CHALCOPYRITE
                } else {
                    r::GALENA
                }
            })
        }
        Kind::Chromite if d.layered => (roll < d.grade_at(reach)).then_some(r::CHROMITE),
        Kind::Chromite => {
            // Pods in the mantle rock.
            let c = p.pod as i64;
            let pod = hash3(
                (h.x - d.x.floor() as i64).div_euclid(c),
                h.y.div_euclid(c),
                (h.z - d.z.floor() as i64).div_euclid(c),
                d.id ^ 0xC40,
            );
            (pod < d.grade_at(reach) * 0.4 && roll < 0.8).then_some(r::CHROMITE)
        }
        Kind::Kimberlite => Some(if h.y > h.ground - p.yellow_ground {
            r::CLAY
        } else {
            r::KIMBERLITE
        }),
        Kind::IronFormation => (roll < d.grade_at(reach)).then_some(r::MAGNETITE),
        Kind::SedimentCopper if h.y >= h.ground - 1 && roll < p.stain * (1.0 - reach) => {
            Some(r::MALACHITE)
        }
        Kind::SedimentCopper => (roll < d.grade_at(reach)).then_some(r::CHALCOPYRITE),
        Kind::Mvt => {
            let g = d.grade_at(reach);
            let (dx, dz) = (h.x - d.x.floor() as i64, h.z - d.z.floor() as i64);
            let wall = in_cave_wall(h.caves, h.x, h.y, h.z, p.mvt_wall);
            // An old cavity, filled: one round pocket in a cell at most.
            let c = p.cavity;
            let (i, j, k) = (dx.div_euclid(c), h.y.div_euclid(c), dz.div_euclid(c));
            let u = |n: u64| hash3(i, j, k, d.id ^ 0x3A7 ^ n.wrapping_mul(0x9E37_79B9));
            let filled = u(0) < g && {
                let rad = 1.5 + 2.0 * u(1);
                let span = c as f64 - 2.0 * rad;
                let centre = [
                    (i * c) as f64 + rad + span * u(2),
                    (j * c) as f64 + rad + span * u(3),
                    (k * c) as f64 + rad + span * u(4),
                ];
                let q = [dx as f64 + 0.5, h.y as f64 + 0.5, dz as f64 + 0.5];
                (0..3).map(|n| (q[n] - centre[n]).powi(2)).sum::<f64>() <= rad * rad
            };
            ((wall && roll < g) || (filled && roll < 0.85)).then_some(if roll < 0.35 {
                r::GALENA
            } else {
                r::SPHALERITE
            })
        }
        Kind::Laterite => {
            // A crust: whole near the middle, patchy toward the edge.
            let g = d.grade * (1.0 - reach * reach * reach);
            if roll >= g {
                return None;
            }
            Some(if matches!(parent(p, h), r::PERIDOTITE | r::SERPENTINITE) {
                if h.y > h.ground - p.laterite_cap {
                    r::LIMONITE
                } else {
                    r::GARNIERITE
                }
            } else {
                r::BAUXITE
            })
        }
    }
}

/// A porphyry's block (`docs/geology.md` §13): the ore shell round the
/// stock's roof, chalcopyrite with molybdenite in its deeper half; pale
/// clay-altered rock over the core; green altered rock in a ring outside
/// it; a rust-red gossan over it where the shell comes near the air.
fn porphyry(d: &Deposit, p: &Params, h: &Here, reach: f64, roll: f64) -> Option<BlockId> {
    let stock = d.pluton.expect("a porphyry has its stock");
    if h.y >= h.ground - p.gossan_depth && crust(h.base) {
        return (reach < p.porphyry_core && roll < p.gossan).then_some(r::GOSSAN);
    }
    // The shell follows the roof.
    let z = h.y as f64
        - stock
            .roof(h.x as f64 + 0.5, h.z as f64 + 0.5)
            .unwrap_or(stock.top);
    let (below, above) = p.porphyry_shell;
    let core = reach / p.porphyry_core;
    if core < 1.0 && z >= -below && z <= above {
        let g = d.grade * (1.0 - core * core);
        if roll < g {
            return Some(if z < -below * 0.4 && roll < g * 0.3 {
                r::MOLYBDENITE
            } else {
                r::CHALCOPYRITE
            });
        }
    }
    if core < 0.7 && z > 0.0 {
        return (roll < p.altered).then_some(r::ARGILLIC_ROCK);
    }
    if core >= 1.0 && z > -below {
        return (roll < p.altered * (1.0 - reach)).then_some(r::PROPYLITIC_ROCK);
    }
    None
}

/// The ore lattices of one world.
#[derive(Clone, Copy, Debug)]
pub struct Ores {
    seed: u64,
    shape: WorldShape,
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
            shape,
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
            Kind::Porphyry => &self.params.porphyry,
            Kind::Skarn => &self.params.skarn,
            Kind::Greisen => &self.params.greisen,
            Kind::Epithermal => &self.params.epithermal,
            Kind::OrogenicGold => &self.params.orogenic_gold,
            Kind::Vms => &self.params.vms,
            Kind::Chromite => &self.params.chromite,
            Kind::Kimberlite => &self.params.kimberlite,
            Kind::IronFormation => &self.params.iron_formation,
            Kind::SedimentCopper => &self.params.sediment_copper,
            Kind::Mvt => &self.params.mvt,
            Kind::Laterite => &self.params.laterite,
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
        let plutons = self.plutons_in(g, x0, z0, x1, z1);
        Kind::ALL
            .iter()
            .flat_map(|&k| {
                if k.on_plutons() {
                    self.near_plutons(g, k, &plutons, (x0, z0, x1, z1))
                } else {
                    self.near_of(g, k, x0, z0, x1, z1)
                }
            })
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
        if kind.on_plutons() {
            let plutons = self.plutons_in(g, x0, z0, x1, z1);
            return self.near_plutons(g, kind, &plutons, (x0, z0, x1, z1));
        }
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
                let Some(site) = self.setting(g, kind, x as i64, z as i64) else {
                    continue;
                };
                let (fl, fh) = self.params.flow;
                // The cell's own, on every lap.
                let (nx, nz) = ((self.size.0 / l.cell).max(1), (self.size.1 / l.cell).max(1));
                let id = mix64(
                    self.seed
                        ^ kind.salt()
                        ^ ((i.rem_euclid(nx) as u64) << 24)
                        ^ (j.rem_euclid(nz) as u64),
                );
                // Gold veins: a swarm along the belt's shear zones.
                let a = self.h(kind, i, j, 6) * std::f64::consts::PI;
                let gold = kind == Kind::OrogenicGold;
                out.push(Deposit {
                    kind,
                    x,
                    z,
                    r: rad,
                    grade: l.grade * (0.7 + 0.6 * self.h(kind, i, j, 4)),
                    id,
                    flow: fl + (self.h(kind, i, j, 5) * (fh - fl + 1) as f64) as i64,
                    pluton: None,
                    strike: (a.cos(), a.sin()),
                    spacing: if gold {
                        20.0 + 40.0 * self.h(kind, i, j, 7)
                    } else {
                        0.0
                    },
                    thick: if gold {
                        0.6 + 0.9 * self.h(kind, i, j, 8)
                    } else {
                        0.0
                    },
                    veins: if gold {
                        2 + (self.h(kind, i, j, 9) * 4.0) as i64
                    } else {
                        0
                    },
                    level: site.level,
                    layered: site.layered,
                });
            }
        }
        out
    }

    /// The plutons whose cells lie round the box, each once, with its
    /// centre in the box's frame.
    fn plutons_in(
        &self,
        g: &Generator,
        x0: i64,
        z0: i64,
        x1: i64,
        z1: i64,
    ) -> Vec<(geology::Pluton, f64, f64)> {
        // Each call reads the 3×3 cells of 2 048 round its point.
        let step = 2_048;
        let (cx, cz) = ((x0 + x1) / 2, (z0 + z1) / 2);
        let mut seen = Vec::new();
        let mut out = Vec::new();
        // A box narrower than a cell is read from its middle alone.
        let points = |a0: i64, a1: i64| -> Vec<i64> {
            if a1 - a0 <= step {
                vec![(a0 + a1) / 2]
            } else {
                (a0..=a1).step_by(step as usize).chain([a1]).collect()
            }
        };
        for z in points(z0, z1) {
            for x in points(x0, x1) {
                for p in g.geology().plutons_near(g.elevation(), x, z) {
                    if seen.contains(&(p.x, p.z)) {
                        continue;
                    }
                    seen.push((p.x, p.z));
                    let fx = (cx + self.shape.delta_x(cx, p.x)) as f64;
                    let fz = (cz + self.shape.delta_z(cz, p.z)) as f64;
                    out.push((p, fx, fz));
                }
            }
        }
        out
    }

    /// The deposits round intrusions that could reach the box (task 2):
    /// each from a pluton of its kind, in its setting, kept by its share.
    fn near_plutons(
        &self,
        g: &Generator,
        kind: Kind,
        plutons: &[(geology::Pluton, f64, f64)],
        (x0, z0, x1, z1): (i64, i64, i64, i64),
    ) -> Vec<Deposit> {
        let l = *self.lattice(kind);
        let mut out = Vec::new();
        for &(p, fx, fz) in plutons {
            // The pluton's own hash, the same on every lap.
            let id =
                mix64(self.seed ^ kind.salt() ^ ((p.x as u64) << 24) ^ (p.z as u64).rotate_left(7));
            let u = |n: u64| {
                (mix64(id ^ n.wrapping_mul(0x9E37_79B9_7F4A_7C15)) >> 11) as f64
                    / (1u64 << 53) as f64
            };
            if u(0) >= l.share {
                continue;
            }
            let stock = Stock {
                x: fx,
                z: fz,
                dir: (p.dir.0 as f64, p.dir.1 as f64),
                aspect: p.aspect as f64,
                radius: p.radius as f64,
                top: p.top as f64,
                dome: p.dome as f64,
                rock: p.rock,
            };
            let rad = l.radius.0 + (l.radius.1 - l.radius.0) * u(3);
            // Where on the pluton: a porphyry and greisen on its roof's
            // crest; a skarn at its shoulder, where the roof turns down;
            // epithermal veins anywhere over it.
            let (x, z) = match kind {
                Kind::Skarn => {
                    let a = u(1) * std::f64::consts::TAU;
                    let t = 0.55 + 0.3 * u(2);
                    (
                        fx + a.cos() * stock.radius * t,
                        fz + a.sin() * stock.radius * t,
                    )
                }
                Kind::Epithermal => {
                    let a = u(1) * std::f64::consts::TAU;
                    let t = 0.5 * u(2);
                    (
                        fx + a.cos() * stock.radius * t,
                        fz + a.sin() * stock.radius * t,
                    )
                }
                _ => (fx, fz),
            };
            // The body's own reach; a porphyry's green ring is wider than
            // its core.
            let r_out = if kind == Kind::Porphyry {
                rad / self.params.porphyry_core
            } else {
                rad
            };
            let (nx, nz) = (x.clamp(x0 as f64, x1 as f64), z.clamp(z0 as f64, z1 as f64));
            if (nx - x).powi(2) + (nz - z).powi(2) > r_out * r_out {
                continue;
            }
            if !self.pluton_setting(g, kind, &p, &stock, x, z) {
                continue;
            }
            let a = u(5) * std::f64::consts::PI;
            out.push(Deposit {
                kind,
                x,
                z,
                r: r_out,
                grade: l.grade * (0.7 + 0.6 * u(4)),
                id,
                flow: 0,
                pluton: Some(stock),
                strike: (a.cos(), a.sin()),
                spacing: match kind {
                    Kind::Greisen => 7.0 + 6.0 * u(6),
                    _ => 14.0 + 24.0 * u(6),
                },
                thick: match kind {
                    Kind::Greisen => 0.6 + 0.6 * u(7),
                    _ => 0.6 + 0.9 * u(7),
                },
                veins: match kind {
                    Kind::Epithermal => 3 + (u(8) * 5.0) as i64,
                    _ => 0,
                },
                level: 0,
                layered: false,
            });
        }
        out
    }

    /// Whether a pluton holds a deposit of a type (ADR-0032 §2): its rock
    /// and province, and how near the ground its roof stands.
    fn pluton_setting(
        &self,
        g: &Generator,
        kind: Kind,
        p: &geology::Pluton,
        stock: &Stock,
        x: f64,
        z: f64,
    ) -> bool {
        let (xi, zi) = (x as i64, z as i64);
        let h = g.surface_height(xi, zi) as f64;
        if h <= SEA_LEVEL_BLOCKS as f64 {
            return false;
        }
        let province = g.province(stock.x as i64, stock.z as i64);
        let arc = matches!(province, Province::ContinentalArc | Province::IslandArc);
        match kind {
            // An arc's stock, its roof within reach of the ground: the
            // shell must be in the rock a column holds.
            Kind::Porphyry => {
                arc && matches!(p.rock, r::GRANODIORITE | r::DIORITE)
                    && stock.top <= h + 20.0
                    && stock.top >= h - 250.0
                    && contact(
                        &g.geology().strata(g.elevation(), xi, zi),
                        p.rock,
                        h as i64 - 400,
                        h as i64,
                    )
                    .is_some()
            }
            // Over the shoulder of a felsic pluton, under carbonate: marble
            // or limestone within reach over its roof there.
            Kind::Skarn => {
                if !matches!(p.rock, r::GRANITE | r::GRANODIORITE | r::DIORITE) {
                    return false;
                }
                // The contact as the column has it: M17 cuts only rock
                // older than the pluton, so younger cover lies on it
                // unbaked, or the pluton is not here at all.
                let strata = g.geology().strata(g.elevation(), xi, zi);
                let Some(r0) = contact(&strata, p.rock, h as i64 - 400, h as i64) else {
                    return false;
                };
                (r0 + 1..=r0 + self.params.skarn_reach).any(|y| {
                    matches!(
                        strata.rock(y),
                        r::MARBLE | r::LIMESTONE | r::FOSSIL_LIMESTONE | r::DOLOSTONE
                    )
                })
            }
            // A collision belt's granite, worn to its roof.
            Kind::Greisen => {
                p.rock == r::GRANITE
                    && matches!(
                        province,
                        Province::OrogenCore | Province::OldOrogen | Province::FoldThrustBelt
                    )
                    && stock.top <= h + 25.0
                    && stock.top >= h - 300.0
                    && contact(
                        &g.geology().strata(g.elevation(), xi, zi),
                        p.rock,
                        h as i64 - 400,
                        h as i64,
                    )
                    .is_some()
            }
            // Over an arc's or a hotspot's intrusion still buried: the
            // veins near the old surface, above it.
            Kind::Epithermal => {
                let hot = arc || matches!(province, Province::HotspotChain | Province::FloodBasalt);
                hot && stock.top < h - 100.0
            }
            _ => false,
        }
    }

    /// Whether a type's system can run at a site (ADR-0032 §2): judged
    /// once, at the site's column; what the body takes from the site.
    fn setting(&self, g: &Generator, kind: Kind, x: i64, z: i64) -> Option<Site> {
        let plain = Site::default();
        let ok = match kind {
            Kind::NativeCopper => {
                if !matches!(g.province(x, z), Province::FloodBasalt | Province::Rift) {
                    return None;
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
                    return None;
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
            Kind::Porphyry | Kind::Skarn | Kind::Greisen | Kind::Epithermal => false,
            Kind::OrogenicGold => {
                // A greenschist belt: greenstone, slate or phyllite in the
                // column, in old or crushed crust.
                if !matches!(
                    g.province(x, z),
                    Province::Shield
                        | Province::OldOrogen
                        | Province::OrogenCore
                        | Province::FoldThrustBelt
                        | Province::Suture
                ) {
                    return None;
                }
                let h = g.surface_height(x, z);
                if h <= SEA_LEVEL_BLOCKS {
                    return None;
                }
                let mut belt = false;
                g.geology()
                    .strata(g.elevation(), x, z)
                    .runs(h - kind.depth(), h, |_, _, rock| {
                        belt |= matches!(rock, r::GREENSTONE | r::SLATE | r::PHYLLITE);
                    });
                belt
            }
            Kind::Vms => {
                if !matches!(
                    g.province(x, z),
                    Province::IslandArc
                        | Province::Suture
                        | Province::Shield
                        | Province::OrogenCore
                        | Province::OldOrogen
                ) {
                    return None;
                }
                let h = g.surface_height(x, z);
                if h <= SEA_LEVEL_BLOCKS {
                    return None;
                }
                // The highest lava bed under sediment: its top is the old
                // sea floor.
                let strata = g.geology().strata(g.elevation(), x, z);
                let mut above = r::AIR;
                let mut level = None;
                let floor = self.params.vms_floor;
                strata.runs(h - kind.depth(), h, |_, high, rock| {
                    if level.is_none() && mafic(rock) && !mafic(above) && hard(above) {
                        let (bottom, top) = strata.bed(high);
                        if top != i64::MAX && top.saturating_sub(bottom) >= floor {
                            level = Some(top);
                        }
                    }
                    above = rock;
                });
                return level.map(|level| Site {
                    level,
                    ..Site::default()
                });
            }
            Kind::Chromite => {
                let province = g.province(x, z);
                let h = g.surface_height(x, z);
                if h <= SEA_LEVEL_BLOCKS {
                    return None;
                }
                let strata = g.geology().strata(g.elevation(), x, z);
                let (mut mantle, mut gabbro) = (false, false);
                strata.runs(h - kind.depth(), h, |_, _, rock| {
                    mantle |= matches!(rock, r::PERIDOTITE | r::SERPENTINITE);
                    gabbro |= rock == r::GABBRO;
                });
                // An ophiolite's mantle rock; else a gabbro intruded into a
                // continent's rift or over a plume, layered as it cooled.
                return if province == Province::Suture && mantle {
                    Some(plain)
                } else if gabbro
                    && matches!(
                        province,
                        Province::Rift | Province::HotspotChain | Province::FloodBasalt
                    )
                {
                    Some(Site {
                        layered: true,
                        ..plain
                    })
                } else {
                    None
                };
            }
            // Only the oldest crust is deep and cold enough for diamond.
            Kind::Kimberlite => {
                g.province(x, z) == Province::Shield && g.surface_height(x, z) > SEA_LEVEL_BLOCKS
            }
            Kind::IronFormation => {
                let h = g.surface_height(x, z);
                if h <= SEA_LEVEL_BLOCKS {
                    return None;
                }
                let mut iron = false;
                g.geology()
                    .strata(g.elevation(), x, z)
                    .runs(h - kind.depth(), h, |_, _, rock| {
                        iron |= rock == r::BANDED_IRON;
                    });
                iron
            }
            Kind::SedimentCopper => {
                let h = g.surface_height(x, z);
                if h <= SEA_LEVEL_BLOCKS {
                    return None;
                }
                // Grey shale straight on redbeds: a desert basin the sea
                // flooded.
                let strata = g.geology().strata(g.elevation(), x, z);
                let mut above = r::AIR;
                let mut level = None;
                strata.runs(h - kind.depth(), h, |_, high, rock| {
                    if level.is_none()
                        && rock == r::RED_SANDSTONE
                        && matches!(above, r::SHALE | r::FOSSIL_SHALE)
                    {
                        // The shale's first block, over the redbeds' top.
                        level = Some(strata.bed(high).1 + 1);
                    }
                    above = rock;
                });
                return level.map(|level| Site { level, ..plain });
            }
            Kind::Mvt => {
                // A basin's carbonate platform, its brines driven out of
                // the basin beside it.
                if !matches!(
                    g.province(x, z),
                    Province::Platform
                        | Province::IntracratonicBasin
                        | Province::ForelandBasin
                        | Province::PassiveMargin
                ) {
                    return None;
                }
                let h = g.surface_height(x, z);
                if h <= SEA_LEVEL_BLOCKS {
                    return None;
                }
                let mut dolostone = false;
                g.geology()
                    .strata(g.elevation(), x, z)
                    .runs(h - kind.depth(), h, |_, _, rock| {
                        dolostone |= rock == r::DOLOSTONE;
                    });
                dolostone
            }
            Kind::Laterite => {
                g.surface_height(x, z) > SEA_LEVEL_BLOCKS
                    && g.processes(x, z).weathering >= self.params.weathered
            }
            Kind::Clinker => {
                let h = g.surface_height(x, z);
                if h <= SEA_LEVEL_BLOCKS {
                    return None;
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
        };
        ok.then_some(plain)
    }
}

/// What a lattice site's body takes from its setting.
#[derive(Clone, Copy, Debug, Default)]
struct Site {
    level: i64,
    layered: bool,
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
            Kind::Porphyry => (31_881, 1_394),
            Kind::Skarn => (29_262, 12_956),
            Kind::Greisen => (38_367, 3_062),
            Kind::Epithermal => (29_043, 13_406),
            Kind::OrogenicGold => (39_945, 597),
            Kind::Vms => (142_158, 4_168),
            Kind::Chromite => (37_392, 525),
            Kind::Kimberlite => (47_087, 2_746),
            Kind::IronFormation => (139_368, 53_448),
            Kind::SedimentCopper => (34_967, 4_690),
            Kind::Mvt => (73_133, 106_095),
            Kind::Laterite => (33_002, 3_130),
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
            Kind::Porphyry => &[
                r::CHALCOPYRITE,
                r::MOLYBDENITE,
                r::ARGILLIC_ROCK,
                r::PROPYLITIC_ROCK,
                r::GOSSAN,
            ],
            Kind::Skarn => &[r::MAGNETITE, r::CHALCOPYRITE],
            Kind::Greisen => &[r::CASSITERITE, r::WOLFRAMITE, r::QUARTZ_VEIN],
            Kind::Epithermal | Kind::OrogenicGold => &[r::GOLD_QUARTZ, r::QUARTZ_VEIN],
            Kind::Vms => &[r::SPHALERITE, r::CHALCOPYRITE, r::GALENA],
            Kind::Chromite => &[r::CHROMITE],
            Kind::Kimberlite => &[r::KIMBERLITE],
            Kind::IronFormation => &[r::MAGNETITE],
            Kind::SedimentCopper => &[r::CHALCOPYRITE, r::MALACHITE],
            Kind::Mvt => &[r::GALENA, r::SPHALERITE],
            Kind::Laterite => &[r::BAUXITE, r::GARNIERITE],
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
                        Kind::OrogenicGold => assert!(
                            matches!(
                                g.province(d.x as i64, d.z as i64),
                                Province::Shield
                                    | Province::OldOrogen
                                    | Province::OrogenCore
                                    | Province::FoldThrustBelt
                                    | Province::Suture
                            ),
                            "({x}, {y}, {z})"
                        ),
                        Kind::Vms => {
                            assert!(mafic(strata.rock(y)), "({x}, {y}, {z})");
                            let (bottom, top) = strata.bed(y);
                            assert!((top - d.level).abs() <= p.vms_window, "({x}, {y}, {z})");
                            assert!(top - bottom >= p.vms_floor, "({x}, {y}, {z})");
                            assert!(!mafic(strata.rock(top + 1)), "({x}, {y}, {z})");
                        }
                        Kind::Chromite => {
                            let rock = strata.rock(y);
                            if d.layered {
                                assert_eq!(rock, r::GABBRO, "({x}, {y}, {z})");
                            } else {
                                assert!(
                                    matches!(rock, r::PERIDOTITE | r::SERPENTINITE),
                                    "({x}, {y}, {z})"
                                );
                                assert_eq!(g.province(d.x as i64, d.z as i64), Province::Suture);
                            }
                        }
                        Kind::Kimberlite => assert_eq!(
                            g.province(d.x as i64, d.z as i64),
                            Province::Shield,
                            "({x}, {y}, {z})"
                        ),
                        Kind::IronFormation => {
                            assert_eq!(strata.rock(y), r::BANDED_IRON, "({x}, {y}, {z})")
                        }
                        Kind::SedimentCopper => {
                            assert!(
                                matches!(strata.rock(y), r::SHALE | r::FOSSIL_SHALE),
                                "({x}, {y}, {z})"
                            );
                            let (bottom, _) = strata.bed(y);
                            assert!(y < bottom + p.copper_shale, "({x}, {y}, {z})");
                            assert!((bottom - d.level).abs() <= p.vms_window, "({x}, {y}, {z})");
                            assert_eq!(strata.rock(bottom - 1), r::RED_SANDSTONE);
                        }
                        Kind::Mvt => {
                            assert_eq!(strata.rock(y), r::DOLOSTONE, "({x}, {y}, {z})");
                            assert!(
                                matches!(
                                    g.province(d.x as i64, d.z as i64),
                                    Province::Platform
                                        | Province::IntracratonicBasin
                                        | Province::ForelandBasin
                                        | Province::PassiveMargin
                                ),
                                "({x}, {y}, {z})"
                            );
                            assert!(
                                g.cave_at(x, y, z).is_none(),
                                "({x}, {y}, {z}) is open cave, not wall"
                            );
                        }
                        Kind::Laterite => {
                            assert!(y > s.height - p.laterite_depth, "({x}, {y}, {z})");
                            assert!(
                                g.processes(d.x as i64, d.z as i64).weathering >= p.weathered,
                                "({x}, {y}, {z})"
                            );
                        }
                        // Round intrusions: the pluton of the right kind
                        // in the right province.
                        _ => {
                            let st = d.pluton.expect("a stock");
                            let prov = g.province(st.x as i64, st.z as i64);
                            let arc =
                                matches!(prov, Province::ContinentalArc | Province::IslandArc);
                            match kind {
                                Kind::Porphyry => {
                                    assert!(arc, "{prov:?}");
                                    assert!(matches!(st.rock, r::GRANODIORITE | r::DIORITE));
                                }
                                Kind::Skarn => {
                                    assert!(matches!(
                                        strata.rock(y),
                                        r::MARBLE
                                            | r::LIMESTONE
                                            | r::FOSSIL_LIMESTONE
                                            | r::DOLOSTONE
                                            | r::STROMATOLITE
                                    ));
                                    assert!(
                                        (1..=p.skarn_reach)
                                            .any(|k| matches!(strata.rock(y - k), r if r == st.rock || r == r::PEGMATITE)),
                                        "({x}, {y}, {z})"
                                    );
                                }
                                Kind::Greisen => {
                                    assert_eq!(st.rock, r::GRANITE);
                                    assert!(matches!(
                                        prov,
                                        Province::OrogenCore
                                            | Province::OldOrogen
                                            | Province::FoldThrustBelt
                                    ));
                                }
                                _ => assert!(
                                    arc || matches!(
                                        prov,
                                        Province::HotspotChain | Province::FloodBasalt
                                    ),
                                    "{prov:?}"
                                ),
                            }
                        }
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
        for kind in [
            Kind::BogIron,
            Kind::NativeCopper,
            Kind::Porphyry,
            Kind::Epithermal,
            Kind::Kimberlite,
            Kind::Laterite,
            Kind::SedimentCopper,
        ] {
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
                    .take(8)
                    .map(|d| (d.x as i64, d.z as i64))
                    .collect();
                println!("  {:<36} {:>6}  e.g. {first:?}", k.name(), of.len());
            }
        }
    }
}
