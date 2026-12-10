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

## Task 1 as built (2026-12-09, `GENERATOR_VERSION` 43)

- **Ore storage** (ADR-0032 §1): 21 blocks appended to the registry
  with permanent keys, ids 79–99 (`M20_ORES`): the twenty of the ADR and
  **clinker**, the brick-red rock baked over a burnt coal seam. Each has
  an interim colour and tile; none is placed by anything but a deposit.
- **The framework** (`ore.rs`): a deposit type is a `Kind` with a
  `Lattice` in `ore::Params` (cell, share kept — its abundance — radius
  and grade); a site's setting is judged once, at its column; its body
  is a disc with a three-lobed ragged edge, the grade falling to nothing
  at the edge; the column's beds choose which blocks of the disc are the
  host. A block is ore where it is in the host and a hash of it and its
  deposit falls under the grade. The hash and the deposit's id are taken
  in the deposit's own frame, so every lap of the world lays the same ore
  (the first version used unwrapped coordinates and the next-lap check
  caught it).
- **In the chunk**: a chunk column asks the lattices once and keeps the
  deposits that reach it with its ground (`ColumnGround::ores`); a
  chunk lays them after its rock and before its caves, which cut ore as
  they cut rock. A chunk below every body's depth or above the ground
  skips it. `block_at` does the same.
- **The first deposits**, needing no new process:
  - **Native copper** in old basalt flows (flood-basalt and rift
    provinces): flows 8–16 thick counted up from the pile's base, the top
    2 blocks of each vesicular and carrying the copper, ~6% at a body's
    centre, bodies 120–260 in radius; where a flow top meets the air it
    is stained green with **malachite** (35% at the centre).
  - **Bog iron**: limonite in a wetland's peat and mud, the top 4 blocks
    of the ground, ~45% at the centre, bodies 25–60 in radius, on any
    ground but limestone.
  - **Potash**: sylvite in the top 3 blocks of a rock-salt bed, ~60%,
    bodies 200–500 in radius, where salt lies within 400 of the ground.
  - **Clinker**: where a coal seam's top comes within 10 blocks of the
    ground, the beds up to 5 blocks over it baked through, bodies 40–90 in
    radius.
- **The existing beds** (M16) were already in their settings:
  `rocks_are_in_their_settings` holds coal to swamp beds, salt and
  gypsum to evaporite beds, banded iron to ages 1–2 (criterion 3's coal
  and banded iron). Their tells: clinker for coal (above); banded iron's
  striped ridges, flint's nodules in chalk and the salt flats were built
  by M16 and M14. Banded iron's enrichment near the surface is old
  crust's, task 3.
- **Instruments**: the readout names the deposits under the camera
  (`ore: …`); the **O** key logs an `ASSAY` line for the block looked
  at — its mineral, its deposit and the grade there
  (`Generator::deposit_at`); `ore_map` draws deposits in plan in their
  mineral's colour; `cross_section` draws each body in its host;
  `ore_survey` counts every type over three worlds.
- **The LOD** (ADR-0032 §6): where malachite or limonite is the top
  block, the LOD's top is it, up to stride 4 (`ORE_TOP_STRIDE`); beyond
  that a body is a few cells and the lattice is not asked.
- Tests: `ore_lies_in_its_host_however_a_chunk_is_reached` (every ore
  block of a deposit of each type in its host, the chunk the same alone,
  after its neighbours and on the next lap; `block_at` and the assay
  agree), `indicators_at_the_ground_are_the_lods_top`. The fingerprint
  hashes two chunks at a deposit of each type.

## Task 2 as built (2026-12-10, `GENERATOR_VERSION` 44–45)

- **Sites are M17's plutons**, not lattices of their own: each pluton of
  the right rock, in the right province, is asked once per type and kept
  by that type's share (`ore::Params`). A deposit carries its pluton as a
  `Stock` (centre, axis, stretch, radius, roof and dome), so its body
  follows the roof M17 gave the column. A setting is judged against the
  column's actual rock: M17 cuts only rock older than the pluton, so
  under younger cover the pluton is not there, and a deposit placed from
  its ideal roof would lie in nothing (the first skarn did).
- **Porphyry copper** (arc granodiorite or diorite, roof within 250 of
  the ground, 35% of them): a shell from 60 under the roof to 80 over it,
  core radius 75–200, chalcopyrite up to ~5% with molybdenite in its
  deeper part; over the core, argillic (pale, clay-altered) rock; in a
  ring out to 2.2 times the core, propylitic (green) rock, thinning
  outward; where the shell comes within 60 of the ground, the top 5
  blocks over the core are a **gossan**, rock and soil alike.
- **Skarn** (any felsic pluton, half of them): at a point on its
  shoulder, 50–120 across, in marble, limestone or dolostone within 14
  blocks over the pluton's own rock: pods of 5 blocks, magnetite and
  chalcopyrite.
- **Greisen** (granite in an orogen core, old orogen or fold belt, roof
  within 300 of the ground, half of them): sheeted veins along one strike,
  1–2 thick, 7–13 apart, from 40 under the roof to 25 over it, 100–250 in
  radius: vein quartz with cassiterite (~15% at the centre) and
  wolframite.
- **Epithermal veins** (over an arc's or a hotspot's pluton whose roof is
  more than 100 under the ground, 40% of them): a swarm of 3–7 parallel
  veins, 1–3 thick, 14–38 apart, 150–350 long, from the ground down 120:
  vein quartz with gold-bearing quartz (~8% at the centre), white ribs
  where they reach the ground.
- Default world (`ore_survey`): 34 porphyries, 44 skarns, 102 greisens,
  26 epithermal swarms; the other two worlds alike. Porphyries and
  greisens lie in different provinces, so copper and tin are rarely in
  one place (criterion 6).
- **Version 45**: the next-lap check of `ore_lies_in_its_host_…` found a
  greisen's chunk differing in its *pegmatite*: M17's pegmatite veins and
  M16's flint nodules were hashed from unwrapped coordinates, so they
  differed on every lap of the world. Both now hash within the world-size
  quantum (`speckles_repeat_with_the_world`, which failed on version 44).
- Tests: the host test covers all eight types (each intrusion deposit's
  pluton in its rock and province, a skarn's ore within reach over its
  contact); the LOD test covers gossans and quartz ribs at the ground.
  The fingerprint hashes chunks at one of each.
- `cross_section` now draws each block as laid, so a porphyry's rings, a
  gossan and veins show; a sparse ore is still drawn over its whole host.

## Task 3 as built (2026-12-10, `GENERATOR_VERSION` 46)

Five lattices of their own, each kept only where its setting holds at
its site (`ore::Params`):

- **Orogenic gold** (shield, old orogen, orogen core, fold belt or
  suture, with greenstone, slate or phyllite within 300 of the ground;
  cell 1 500, half kept): a swarm of 2–5 parallel veins along one strike,
  1–3 thick, 20–60 apart, 200–500 long, from the ground down 300, through
  any hard rock of the belt: vein quartz with gold-bearing quartz (~6% at
  the centre). Their white ribs reach the ground as epithermal veins'
  do, under the soil.
- **Volcanogenic massive sulphide** (island arc, suture, shield, orogen
  core or old orogen; cell 1 500, 80% kept): the site's horizon is the top
  of the highest lava bed — basalt, greenstone or amphibolite — at least
  20 thick (`vms_floor`) with sediment on it, within 300 of the ground. A
  column's lens is the top of its own lava bed on that horizon (within
  30, `vms_window`), up to 12 thick at the centre and thinning to nothing
  at the edge, 60–160 in radius: massive, ~80% sulphide at the middle —
  sphalerite, chalcopyrite, a little galena. Where the horizon is within
  60 of the ground the top 5 blocks over its middle are a **gossan**. The
  first version took any lava bed, and its lenses were one flow thick in
  a platform's cover; the floor rule keeps them on real piles.
- **Chromite** (cell 1 500, half kept): in a suture's ophiolite, pods of
  5 blocks in its peridotite and serpentinite; in a rift's, a plume's or
  a flood basalt's gabbro, seams one block thick every 24 through the
  layered body (`chromite_seam`).
- **Kimberlite** (shields only; cell 4 000, 35% kept): a pipe 70–180
  across at the ground, narrowing to a third of that over 700 blocks
  (`kimberlite_taper`), from the ground down 500, through everything; its
  top 6 blocks weathered to clay (the "yellow ground"), its tell. No
  hollow: the heights stay the LOD's.
- **Iron ore in banded iron** (cell 1 200, 60% kept): where banded iron
  lies within 80 of the ground, the iron formation's blocks there become
  magnetite (~55% at the centre): the enrichment near the surface task 1
  left to old crust. Magnetite stands in for hematite, which has no
  block.
- Default world (`ore_survey`): 312 orogenic gold swarms, 39 VMS lenses,
  59 chromite bodies, 36 kimberlite pipes, 33 iron-ore bodies; the other
  two worlds 341/11/33/68/33 and 337/18/29/81/22. Gold is the commonest
  lode of old crust, as on Earth; VMS the rarest.
- Tests: the host test covers all thirteen types (gold's province, a
  VMS block on its horizon in a thick lava bed under sediment, chromite in
  its rock, kimberlite in a shield, iron ore in banded iron); the LOD test
  adds a kimberlite's clay cap. The fingerprint hashes chunks at one of
  each.
- `cross_section` no longer fills a VMS's or a chromite body's whole host
  with its mineral (only porphyry's had been left out): it draws the
  blocks laid.
- **Cost** (container, `generation_cost` and `creation_cost`, two runs
  each, alternated, against M19's version 42): the surface chunks of a
  column 3.52 ms against 3.27 (+8%, all three tasks' ore together, within
  criterion 9's ~10%); karst columns, LOD nodes and world creation
  unchanged within the runs' spread.

## Task 4 as built (2026-12-10, `GENERATOR_VERSION` 47)

- **Sediment-hosted copper** (cell 4 000, 60% kept; bodies 700–1 800 in
  radius): where grey shale lies straight on red sandstone — a desert
  basin the sea flooded — within 400 of the ground. The site's horizon is
  the highest such contact; a column's ore is the first two blocks
  (`copper_shale`) of its shale on that horizon (within 30), chalcopyrite
  ~20% at the centre, malachite where the bed meets the air. The first
  version took every contact in the stack, a copper bed in every cycle;
  one horizon is the Kupferschiefer's.
- **Lead–zinc in dolostone (MVT)** (platform, intracratonic or foreland
  basin, passive margin, dolostone within 300 of the ground; cell 2 000,
  80% kept; 300–700 in radius): galena and sphalerite in the dolostone's
  **old cavities** — round pockets of 1.5–3.5 blocks, one at most in a
  cell of 8 — in the top 30 blocks of a dolostone bed, under its cap
  (`mvt_manto`); and lining the walls of M19's caves, 2 blocks deep,
  wherever they cut the deposit's dolostone (the chunk's cave shapes are
  passed to the ore, `ore::Here::caves`). The first version laid ore only
  in cave walls: the platforms' caves are cut in their limestone, the
  dolostone lying deeper, and none of eight deposits had a block. The
  spec's "filling old solution cavities" is therefore the old cavities'
  lattice, with M19's caves the young ones reopened beside them.
- **Laterite** (any site whose M15 weathering weight is at least 0.5;
  cell 2 000, 60% kept; 400–1 000 in radius): the top 8 blocks of dry
  ground over aluminous rock (granite, gneiss, schist, shale, slate,
  basalt, gabbro…) are **bauxite**, ~70% at the centre; over peridotite
  or serpentinite, **garnierite** under a 2-block **limonite** cap
  (nickel laterite). Never under water, a wetland or a lake. Its top is
  the LOD's (criterion 7, tested).
- Default world (`ore_survey`): 252 copper-shale bodies, 77 MVT bodies,
  193 laterites; the other two 191/9/245 and 198/110/274.
- Tests: the host test covers all sixteen types (copper on its horizon at
  the base of shale on redbeds; MVT in dolostone, in its province, never
  in open cave; laterite within its depth on a weathering plain); the LOD
  test adds laterite and copper outcrops. The fingerprint hashes a chunk
  of each.
- **For the owner:** bauxite's interim colour is close to red sandstone's
  and the laterite barely shows in a section; worth a different colour
  when the ore blocks get textures.

## Task 5 as built (2026-12-10, `GENERATOR_VERSION` 48)

- **The pass** (`placer.rs`, ADR-0032 §3): every lode of a shedding type
  over the whole world is listed once (each type's lattice asked over the
  world's box, duplicates across the seam dropped), and kept if it
  reaches the ground — gold veins, epithermal veins and kimberlite pipes
  always; a greisen, chromite, banded-iron or porphyry deposit if its host
  is within 8 blocks of the ground at its centre. Each sheds into its
  network cell: gold (orogenic, epithermal; a porphyry less), cassiterite
  (greisen), garnet (kimberlite, twice as much: its indicator minerals),
  black sand (chromite, banded iron), in proportion to its radius. Each
  source's grains are followed down the receivers, keeping 98.5% a cell
  (97% for cassiterite), until spent, or in a lake or the sea. A cell
  keeps each grain's load and the side the largest share came from.
  Only cells with grains are stored (11 000–14 000 of 2.4 million).
- **Cost**: ~1 s a world in the container (`creation_cost` now times it),
  done at world load in vox-app after the network, so no chunk waits for
  it.
- **In the bed**: a river's bed of gravel or sand (2 blocks, M14) holds
  grains in proportion to its cell's load — up to 30% of its lowest
  block, the one on the bedrock, and 40% of that in its top block — as
  **gold-bearing gravel**, **cassiterite gravel**, **garnet sand** (three
  blocks added after the ores, ids 100–102, with permanent keys) or black
  sand. Hashed within the world-size quantum, so the same on every lap.
  Not yet concentrated at inside bends: M14's bend offsets are per reach,
  and a column does not know which side of its channel it is on; left for
  the walk to judge.
- **The pan** (debug, the **U** key): logs a `PAN` line for the column
  under the camera — the grains a pan would show (a load of 1 is ~20
  grains) and the way upstream toward them, by axis (+x, −z: "north"
  turns round at the poles of a looping world), or "here" at the lode's
  own reach.
- `ore_map` draws the trains under the deposits.
- Default world (`placer_survey`): 501 sources; gold along ~1 100 km of
  river, cassiterite ~270 km, garnet ~150 km, black sand ~290 km; the
  other two worlds alike.
- Tests: `a_train_fades_downstream_and_stops_at_its_source` (one real
  lode alone on the network: the load falls with every cell, each cell
  names the one before, nothing upstream or off the path — criterion 5's
  "richer upstream until the source is passed");
  `placers_lie_in_river_beds_however_a_chunk_is_reached` (the richest
  cells of each grain: placer blocks only in a river's bed where the cell
  has grains, the same alone and on the next lap, `block_at` and the
  LOD's top agree). The fingerprint hashes a gold and a tin train's beds.

## Task 6 as built (2026-12-10, `GENERATOR_VERSION` 49–50)

- **A seam fix first (v49).** Run in a debug build, 54 worldgen tests
  stopped at the lattice's "canonical coordinates" check: since M18's
  fault scarps (v36), a fault wall read its along-strike noise at an
  offset column that could lie past the world's seam, and a release
  build silently clamped the cell there. The reads are wrapped now.
  **Run the suite in the dev profile** (`cargo test`), not only in
  release: the release runs had hidden this for six versions.
- **Two older tests task 4 had broken (v50)**, found by the same run:
  a porphyry's gossan overprinted a hot spring's travertine, and a
  laterite crust turned an inselberg's bare granite dome to bauxite. A
  spring's apron now holds no ore (it is laid after every body under
  it), and a laterite needs soil: `ore::Here` carries `bare` (rock
  standing out of its soil, or a spring's deposit), the same for the
  chunk and the LOD (the LOD's cliff flag is its own and is not used).
- **The reach guarantee as a ballpark (owner, 2026-12-10).** `reach.rs`:
  from 12 land spawns in each of three default-size worlds, the nearest
  source of each need a player finds without a mine — a stratum within
  6 blocks of the ground, a lode whose body reaches the ground, a
  river cell a pan finds grains in — in minutes of ground sprint.
  `reach_guarantee` (ignored, release, ~2 min) holds every need within
  twice its §13 ceiling, the Stone-Age needs within one and a half:
  "if we are even hitting relatively ballpark numbers, that's fine" —
  faster travel is coming. A **first metal** (native copper, bog iron)
  is no longer a Stone-Age need (owner): bog iron is in every wetland
  already, and a spawn in a desert has no wetland; it counts toward
  copper and iron.
- **Common sources, real ones (v50, owner)**, for the ten-minute tier,
  which the first survey missed by 2× (flint and clay ~20 min away):
  - **chert nodules** in limestone and dolostone, as flint in chalk but
    sparser (every sixth level, one 2×2 cell in eight);
  - **chert cobbles** in gravel, river gravel and till, one block in
    sixteen — the hardest stone a river or a glacier carries survives
    furthest;
  - **overbank clay** under floodplains (grass, silt, clay 2, gravel 2)
    and under marsh and swamp mud.
- **Abundance turned** (§13's knob): every collision granite carries its
  greisen (share 0.5 → 1.0), porphyries on more stocks (0.35 → 0.6).
  Before, tin was out of reach (over 90 min) from 3 of 36 spawns.
- **Measured** (worst over 36 spawns, ceiling in brackets): tool stone
  6 min (10), clay 12 (10), copper 75 (45), tin 80 (45), iron 45 (60),
  coal 93 (60), gold 54 (180), gems 186 (180), the industrial metals
  103 (180). Tin, copper and coal are the ones a player may walk for.
- **Gallery**: `task6-floodplain-blocks.png`, drawn by a new instrument,
  `block_section` (`map.rs`, ignored): the blocks as generated along a
  line, each in its own colour — what `cross_section`'s units leave out.
- **Cost against M19** (version 42 in a worktree against version 50,
  release, run twice each, alternately): surface chunks of a column
  3.23/2.88 ms against 2.80/2.95 (no change); a karst column 4.53/4.59
  against 4.82/4.76 (+5%); LOD nodes at strides 2, 16 and 128 unchanged
  within noise. World creation adds the placer pass, 1.0–1.9 s on a
  network of 15–31 s (+5–8%). Both within the ~10% budgets.

## The retrospective (draft, 2026-12-10)

**Not closed.** Every task is built and the automated criteria hold for
what was built. The bench that counts and the owner's walk (criterion
10) are his. This section becomes the retrospective when he has walked
version 50 or later.

### The suite

The full suite passes on version 50 **in the dev profile**: vox-core
311, vox-mesh 76, vox-worldgen 193, vox-render 21, vox-app 21.
`every_biome_in_every_world` and `every_landform_in_every_world` pass
(1 660 s, release). `reach_guarantee` passes (121 s, release).

### Criteria

1. **ADR first:** ADR-0032, written before task 1, with an *As built*
   for each task; every tunable is a field of `ore::Params` or
   `placer::Params`, each type's abundance its lattice's `share`.
   **Met, pending acceptance.**
2. **Instruments:** `ore_map` (deposits and placer trains), deposits in
   `cross_section`, `block_section` (task 6), the readout's ore line,
   the **O** assay and **U** pan keys, `ore_survey` and `placer_survey`
   over three worlds. **Met.**
3. **Every deposit in its setting and host:**
   `ore_lies_in_its_host_however_a_chunk_is_reached` checks all sixteen
   types' hosts and settings over sample deposits; the settings are
   asked of the province, the pluton and the column before a site is
   kept (`setting`). The criterion's list — no porphyry off an arc, no
   tin off a collision granite, no kimberlite outside the oldest
   cratons, no MVT outside dolostone, no laterite outside a weathering
   plain, no coal in desert beds, no banded iron younger than age 2 —
   holds by construction and in the host test. **Met** (sample sites
   per type, where the criterion says many seeds).
4. **Real in size and shape:** porphyry shells 150–400 across round
   their stock's roof; veins 1–3 thick in swarms along a strike; a
   copper-shale sheet one bed thick on one horizon; VMS lenses on one
   lava top; chromite pods; kimberlite pipes tapering down. The
   gallery's sections show each. **Met.**
5. **Every lode above a size tells:** gossans over porphyry, skarn and
   VMS that reach the ground; a green stain over native copper and
   copper shale; white ribs over epithermal veins; yellow ground over a
   pipe; a laterite crust; clinker over burnt coal; and a placer train
   downstream of every exposed gold, tin, kimberlite, chromite and
   banded-iron lode, richer upstream until its source
   (`a_train_fades_downstream_and_stops_at_its_source`). **Met.**
6. **Progression is geography:** the reach guarantee as a ballpark
   (owner, 2026-12-10), each need within twice its §13 ceiling from 36
   spawns, the Stone-Age needs within one and a half. Worst: tool stone
   6 min, clay 12, copper 75, tin 80, iron 45, coal 93, gold 54, gems
   186, the industrial metals 103. A first metal is no longer a
   Stone-Age need (owner). Copper and tin rarely in one place: tin only
   on collision granites, copper on arc stocks, old basalts, sea-floor
   lavas and redbeds. **Met, as amended.**
7. **Near and far agree:** `indicators_at_the_ground_are_the_lods_top`
   and the placer test: where an indicator or a placer is the top block
   the LOD's top is full resolution's at stride 1 to 4; heights
   unchanged (`lod_surface_matches_full_resolution_in_every_biome`).
   **Met.**
8. **The earlier milestones hold:** the suite above. Tests changed on
   purpose: `lod_cliffs_wear_the_beds_full_resolution_shows` skips chert
   as it skipped flint (a nodule is not a bed), and
   `soil_lies_on_the_bedrock` counts a chert cobble as soil. Two
   earlier tests that task 4 broke were found in task 6 and fixed in
   the generator, not in the tests (`inselbergs_stand_on_weathered_plains`,
   `hot_springs_hold_their_water`). **Met.**
9. **Sound and fast:** `ore_lies_in_its_host_however_a_chunk_is_reached`
   and the placer test (a chunk alone, on the next lap, and `block_at`
   agree); `GENERATOR_VERSION` 42 → 50, each pinned. Chunk generation
   within noise of M19's (a karst column +5%), world creation +5–8%.
   `--bench` is the owner's. **Met but for the bench.**
10. **The owner's walk:** to come.

### For the walk

Default world (seed `0x7e22ac0de`). The readout's ore line names a
deposit; **O** assays the block under the crosshair, **U** pans the
column underfoot.

- **A porphyry under its gossan, its rings round it**: (31 881, 1 394)
  — the gallery's section; the arc's others are on its 16 km map.
- **A tin stream panned up to its granite**: the greisen at
  (38 367, 3 062); pan downstream of it and follow the `PAN` line's
  "upstream" back to the veins.
- **Gold in the pan, richer upstream, to the vein**: the orogenic swarm
  at (39 945, 597); its train is the gallery's yellow one.
- **A copper bed's green stain**: (34 967, 4 690).
- **Coal in a valley side**: clinker marks a burnt seam at
  (34 609, 3 528).
- **Lead–zinc in an old cave**: (73 133, 106 095), in dolostone.
- **Also**: a kimberlite's yellow ground (47 087, 2 746); chromite in an
  ophiolite (37 392, 525); a VMS lens (142 158, 4 168); iron ore in
  banded iron (139 368, 53 448); bauxite (33 002, 3 130); native copper
  (114 019, 9 204); bog iron (43 286, 1 051).
- **Stone-Age materials**: the floodplain at (141 831, 70 147) — clay
  under the banks, chert cobbles in the river, nodules in the limestone
  under it (the gallery's block section).

### What it carries forward

- **Ore reads as colour only.** Twenty-odd minerals are a colour each
  until texturing; bauxite is close to red sandstone (task 4's note).
- **Placers are not concentrated at inside bends** (task 5): left for
  the walk to judge.
- **Supergene enrichment** under gossans is not built (a non-goal).
- **The reach guarantee is a ballpark.** Copper, tin and coal are the
  needs a player may walk 1–1.5 hours for from an unlucky spawn; faster
  travel (phase 2) is the owner's answer, abundance the knob if not.
- **The suite runs in dev.** Release runs hid a seam bug (v36–v48);
  the debug assertions are part of the check.
