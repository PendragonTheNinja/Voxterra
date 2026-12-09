# Milestone 20 — Mineral Systems

**Goal:** ore lies where Earth's processes would put it, and the land
says so. Copper is in a shell round the top of an arc's granodiorite
stock under a rust-red gossan; tin streams drain the granite; gold is in
quartz veins in the greenstone and in the gravels downstream of them;
coal lies in seams between the sandstone and the shale; lead and zinc
fill old caves in dolostone. A geologist walking the world should be
able to say why every deposit is where it is, and a prospector should be
able to find one by reading the land: the stain, the gossan, the white
quartz ribs, the colour in the pan that gets richer upstream until the
lode is passed.

The last of the five geology milestones. The design is
`docs/geology.md` §13 (*Mineral systems*), with the owner's decisions of
2026-11-10 (§16.7): real in kind, place, size and shape; spacing
compressed; every tell built; the reach numbers low for now. The
decisions are ADR-0032.

**Status: spec written 2026-12-09.** The owner (2026-12-09) chose that
this milestone builds the world side only, checked with **debug
instruments** — a readout, maps, and keys that report what a pan or an
assay would — and no tools, inventory or anything a player keeps
(CLAUDE.md, *Intentionally deferred*: the pan and the assay as tools are
phase 2's). Built in task order below; each task is committed when it is
done; the owner's walk and bench close it with M16's to M19's.

## Why this milestone exists

After M19 the world has rock, landscape, water and caves, and no ore:

- **Nothing to find.** The rock catalogue has coal, flint, salt, gypsum,
  banded iron and obsidian as beds, but no metal. Pillar 2 names
  associative ore as one of its three parts.
- **The game's progression is geography** (`docs/geology.md` §13): the
  order of metals in history was set by where they lie, so the game
  inherits it without a rule — if, and only if, the ore lies where it
  should. Bronze needs travel because tin and copper rarely lie
  together; that is true only once they are placed by their geology.
- **Prospecting is the tell.** Every deposit above a small size shows
  something at the surface or sheds something downstream. Without the
  tells, ore realistic in place is ore nobody can find.

## What it builds

- **Ore storage** (ADR-0032 §1): one block per ore mineral, ~20 of them
  (chalcopyrite, native copper, malachite, cassiterite, wolframite,
  gold-bearing quartz, galena, sphalerite, magnetite, limonite (bog
  iron), chromite, bauxite, garnierite, kimberlite, molybdenite,
  sylvite, a quartz vein, a gossan, two altered rocks), appended to the
  registry with permanent keys (ADR-0024). A deposit's grade is how
  densely its ore blocks sit in the host rock; the host is the rock
  around them.
- **The deposit framework** (ADR-0032 §2): each deposit type is a
  process with a **setting** (province, host rock, age, a pluton or vent
  near), a **lattice** of candidate sites with its own abundance in a
  `Params`, a **geometry** (a shell round a stock, a vein swarm, a sheet
  at a contact, a lens on an old sea floor, a pod, a pipe, a crust, a
  seam), and its **indicators**. A chunk asks the lattices near it,
  without its neighbours, as caves do.
- **The catalogue** of `docs/geology.md` §13, in four groups:
  - **Around intrusions** (M17): porphyry copper–molybdenum–gold with
    its alteration rings and gossan; skarn at a pluton's contact with
    limestone; tin–tungsten greisen and pegmatite at the tops of
    collision-belt granites; epithermal gold–silver veins over arc and
    hotspot intrusions, near hot springs where they are young.
  - **In old crust**: orogenic gold in quartz veins along greenstone and
    slate belts; volcanogenic massive sulphide lenses on an old
    sea-floor horizon; chromite in layered gabbros and ophiolite
    serpentinite; kimberlite pipes in the oldest cratons.
  - **In sediments and weathering**: sediment-hosted copper at the
    contact of redbeds under grey shale; Mississippi-Valley lead–zinc
    in dolostone, filling old solution cavities (M19); laterite —
    bauxite over granite and clay, nickel laterite over peridotite — on
    M15's weathering plains; bog iron in M14's wetlands on iron-bearing
    ground; native copper in the tops of old basalt flows.
  - **Already present as beds** (M16), checked here against their
    settings and given their tells: coal, flint, evaporites (salt,
    gypsum, and potash added), banded iron.
- **Placers** (ADR-0032 §3): heavy grains — gold, cassiterite, chromite,
  garnet, black sand — shed by every lode the land has exposed and
  carried down M14's river network, computed once per world over the
  network's cells. They lie in the river gravel at inside bends and on
  bedrock under the gravel, richer upstream until the source is passed.
- **Indicators**: gossans over sulphide bodies near the surface;
  malachite stain along a copper bed's outcrop; white quartz ribs
  standing out of a slope; altered rock in rings round a porphyry;
  red garnets and black sand in streams; orange scum on bog-iron water;
  a round, clay-filled hollow over a kimberlite.
- **Instruments** (debug only, owner 2026-12-09): the readout names the
  deposit under the camera; an **assay** key reports the block looked
  at (its mineral, deposit and grade); a **pan** key reports the grains
  a pan of the river gravel under the camera would show, and from which
  side they came; `ore_map` (deposits in plan, by type, with placer
  trains) and deposits in `cross_section`.

## Acceptance criteria

1. **ADR first**: ADR-0032 — ore storage, the deposit framework, placer
   transport, the instruments, the reach guarantee. Every tunable a
   field of a `Params`, each deposit type's abundance among them.
2. **Instruments**: `ore_map`, deposits in `cross_section`, the readout
   line, the assay and pan keys, and a survey of every deposit type over
   every world (counts, settings, hosts).
3. **Every deposit in its setting and host**, as tests over many seeds:
   no porphyry off an arc, no tin off a collision granite, no kimberlite
   outside the oldest cratons, no MVT outside dolostone, no laterite
   outside a weathering plain, no coal in beds laid down in a desert, no
   banded iron younger than age 2.
4. **Real in size and shape**: a porphyry shell 150–400 across round its
   stock's top; veins 1–3 thick in swarms along a strike; a sediment
   copper sheet one bed thick over kilometres; VMS lenses on one
   horizon; seams in cycles. Not Minecraft's pockets.
5. **Every lode above a size tells**: something at the surface over it
   (a gossan, a stain, a rib, altered rock, a hollow) or a placer train
   downstream of it, and the train is richer upstream until its source
   is passed.
6. **Progression is geography**: copper and tin rarely in one place;
   the reach guarantee (`docs/geology.md` §13) as a test over many seeds
   and spawns — from any spawn, the Stone-Age materials within ~10
   minutes' walk, copper and tin each within ~45, iron and coal within
   ~60, the rare and late within 2–3 hours, at ground sprint.
7. **Near and far agree**: the LOD's heights unchanged; where an
   indicator is the top block (a gossan, a laterite crust), the LOD's top
   is full resolution's at stride 1.
8. **The earlier milestones still hold**: every biome and landform in
   every world; every M14 water test; every geology and cave test,
   updated only where this milestone changes them on purpose (listed in
   the retrospective).
9. **Sound and fast**: determinism and per-chunk independence;
   `GENERATOR_VERSION` bumped and the fingerprint re-pinned at every
   terrain change; chunk generation within ~10% of M19's (the deposit
   query is per chunk, rejected in a few comparisons where no lattice
   reaches); world creation within ~10% (the placer pass); `--bench`
   within ~10%.
10. **The owner's walk** — a porphyry under its gossan, its rings round
    it; a tin stream panned up to its granite; gold in the pan, richer
    upstream, to the vein; a copper bed's green stain; coal in a valley
    side; lead–zinc in an old cave — and a retrospective with maps and
    sections.

## Tasks (in order)

0. **This spec and ADR-0032.**
1. **Ore storage, the framework and the instruments**: the ore blocks;
   the lattice machinery and `Params`; the readout, the assay key,
   `ore_map`, deposits in sections; the first deposits that need no
   new process — native copper in old basalts, bog iron, potash in the
   evaporites — and the existing beds' tells. One generator version.
2. **Around intrusions**: porphyry with rings and gossan, skarn,
   greisen and pegmatite, epithermal veins. One generator version.
3. **In old crust**: orogenic gold, VMS, chromite, kimberlite. One
   generator version.
4. **In sediments and weathering**: sediment-hosted copper, MVT in
   dolostone and M19's caves, laterites. One generator version.
5. **Placers and the pan**: the transport pass over the network, grains
   in the river gravel, black sand and garnets, the pan key. One
   generator version.
6. **The reach guarantee, every world, the LOD, the gallery, the
   retrospective draft.**

## Non-goals

- **Tools, inventory, mining, smelting.** Phase 2. The assay and the pan
  are debug keys that report, not items a player uses.
- **Assay by instrument, the compass and drilling** as gameplay
  (`docs/geology.md` §13, *Instruments, later*): the debug assay stands
  in for all three until phase 2.
- **Magic sensing.** Phase 2 (vision §4).
- **Gem catalogue beyond diamond and garnet**, and ore textures beyond a
  colour per block: block shapes and texturing are their own work.
- **Supergene enrichment** as a separate zone under gossans: the gossan
  is built, the enriched blanket under it is left for a later look.
- **Moving water carrying grains in play.** Placers are generated where
  they lie; dynamic water is phase 2's.

## Risks

- **Too many blocks for one textureless colour each.** Twenty ore
  minerals read only as colours until texturing; a gossan and a laterite
  crust may look alike. The readout and the assay say what each is.
- **Chunk generation gets slower.** Fourteen new lattices asked per
  chunk. Each must reject a chunk in a few comparisons where its setting
  cannot be (the province and the pluton lists are already per column);
  measured against M19 at every task.
- **The placer pass costs world creation.** It is one sweep down the
  network's cells, as discharge is; measured.
- **The reach guarantee may fail on some seeds.** Abundance is the knob
  (`docs/geology.md` §13); the test over many seeds says whether the
  default is generous enough, and a seed that fails is a finding, not a
  reason to place ore without its setting.
