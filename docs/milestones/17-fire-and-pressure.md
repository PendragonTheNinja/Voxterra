# Milestone 17 — Fire and Pressure

**Goal:** the rock records heat. Rock buried and squeezed in a mountain
belt is changed by it, more the deeper and nearer the belt's axis it
lies; magma rises through the crust as bodies with their own age, bakes
what it touches, and cools as granite, gabbro and their kin; some of it
reaches the surface and builds volcanoes, cones and calderas where the
plates make them. Hot water rises where the ground is hot. A geologist
crossing an orogen should meet the metamorphic zones in order; one
breaking a pluton's contact should find it baked; one looking at a
volcano should be able to say what kind it is and why it stands there.

The second of the five geology milestones. The design is
`docs/geology.md` (§§2, 6, 8 steps 5–7, 9, 10); read it first. Milestone
16 built the framework, the provinces, the ages and the strata (ADR-0025,
ADR-0028); this milestone adds the processes M16 left out of the column
(`docs/geology.md` §8 steps 5 and 6) and the first rock landforms.

**Status: spec written 2026-12-08** (the owner: "Let's start milestone 17
next. Let's do all of the geology milestones and then I will give you
some benches and tests"). Built in task order below; each task is
committed when it is done, and the owner's walk and bench close the
milestone with M16's.

## Why this milestone exists

After M16 every column has rock in order, but two of the checklist's
principles (`docs/geology.md` §2) have nothing to test:

- **Cross-cutting and baked contacts.** Nothing cuts across the strata.
  Granite exists only as a basement suite chosen by noise, never as a
  body that rose through older rock, so there are no contacts to bake.
- **Metamorphism has a geography.** An orogen's core is gneiss, schist
  or slate by a lateral weight; nothing deepens with burial, no rock
  carries its protolith, and blueschist — the signature of a subduction
  zone — does not exist.

And the land has no volcanoes: arcs are ranges of andesite with no cones
on them, hotspots are basalt with no islands over them. Volcanoes are the
most recognisable rock landform on Earth and pillar 2 names them.

## What it builds

From `docs/geology.md`:

- **§8 step 6, metamorphism** — a grade field, rising toward each
  orogen's axis and with depth, and the rock at each grade by its
  protolith: shale → slate → phyllite → schist → gneiss → migmatite;
  sandstone → quartzite; limestone → marble; basalt → greenstone →
  amphibolite. A high-pressure, low-temperature belt on the ocean side of
  every subduction zone and suture (blueschist, rare eclogite) beside the
  hot belt under the arc: the paired belts. Only rock older than the
  event is changed; younger cover lies unaltered on it.
- **§8 step 5, intrusions** — plutons as bodies in three dimensions, each
  with an age, a rock by its setting (granite in collisions and old
  orogens, granodiorite and diorite under arcs, gabbro in rifts and over
  plumes), a contact aureole of hornfels, marble and quartzite in the
  older rock it touches, and pegmatite in its outer shell; dikes (true
  size, 1–6 blocks wide) in swarms, and sills between beds. Each cuts
  only rock older than itself.
- **§10, volcanoes** — stratovolcanoes on arcs, shield volcanoes over
  hotspots (islands at sea, older ones worn down along the track),
  cinder cones in rifts and volcanic fields, lava domes, calderas with
  lakes, and fresh lava fields. Their insides are their flows and ash
  layers, dipping outward with the cone (the one place beds do follow the
  ground), over a conduit down to the magma that fed them.
- **§9, the rocks** — phyllite, migmatite, amphibolite, blueschist,
  eclogite, hornfels; granodiorite, diorite, pegmatite, dolerite; dacite,
  rhyolite, obsidian, tuff, pumice, scoria; and on the surface volcanic
  ash and black sand, travertine, siliceous sinter and sulphur.
- **Hot springs and fumaroles** — warm pools with their terraces of
  travertine (where the water crossed limestone) or sinter (in volcanic
  ground), and sulphur-crusted vents, where the crust is hot: volcanoes'
  flanks and calderas, rifts.

It does not build molten lava, eruptions, heat as a mechanic, ores in
or around any of this (milestone 20), or rock resistance in erosion
(milestone 18) — see *Non-goals*.

## Acceptance criteria

1. **ADR first**: how intrusions, metamorphism and volcanoes are computed
   inside the column model (ADR-0029). Every tunable is a per-world
   option (`docs/geology.md` §3) in `geology::Params`.
2. **Instruments**: the bedrock map and the cross-section tool show
   metamorphic zones, plutons with their aureoles, dikes and volcanoes;
   a volcano map; the readout names a volcano's kind.
3. **Metamorphism obeys the checklist**, as tests over many seeds: grade
   never falls with depth in a column; slate, phyllite, schist and gneiss
   lie in that order toward an orogen's axis; every metamorphic rock's
   protolith is one that can make it; blueschist and eclogite only in a
   subduction zone's or a suture's high-pressure belt; nothing younger
   than the event is metamorphosed (cover on an old orogen is not).
4. **Intrusions obey the checklist**: no pluton, dike or sill cuts a unit
   younger than itself; every pluton has an aureole in older country
   rock, and no younger bed is baked; each pluton's rock is one its
   setting makes; dikes are 1–6 blocks wide.
5. **Volcanoes are where Earth puts them**: stratovolcanoes on arcs,
   shields over hotspots, cinder cones in rifts and volcanic fields,
   nowhere else; a volcano's rock is its setting's (andesite and dacite
   on arcs, basalt over oceanic hotspots); every arc of any length has
   volcanoes; a crater or caldera lake holds water within its rim.
6. **Hot springs** only where the ground is hot (near a volcano, in a
   rift) and their deposit fits the rock (travertine from carbonate
   country, sinter in volcanic).
7. **Near and far agree**: volcanoes stand on the horizon in the LOD as
   they do near; their flanks show their rock; no seam.
8. **The earlier milestones still hold**: every biome and every landform
   in every world; every M14 water test; every M16 geology test, updated
   only where M17 deliberately changes it (the basement suite).
9. **Sound and fast**: determinism and per-chunk independence;
   `GENERATOR_VERSION` bumped and the fingerprint re-pinned at every
   terrain change; world creation within a stated budget; generation per
   chunk within ~10% of M16's; `--bench` within ~10%.
10. **The owner's walk** — across an orogen from foreland to axis; a
    pluton's contact; a stratovolcano climbed to its crater; a caldera
    lake; a hot spring — and a retrospective with maps and sections.

## Tasks (in order)

0. **This spec and ADR-0029.** **Written 2026-12-08.**
1. **Metamorphism**: the grade field and facies series; the protolith of
   every crystalline unit; rocks by grade; the paired belts; the bedrock
   map's grade layer. New rocks: phyllite, migmatite, amphibolite,
   blueschist, eclogite. One generator version. **Built 2026-12-08
   (`GENERATOR_VERSION` 28)** — see *Task 1 as built*.
2. **Intrusions**: plutons, their aureoles and pegmatite; dikes and
   sills; the cross-section shows them. New rocks: granodiorite, diorite,
   pegmatite, dolerite, hornfels. One generator version. **Built
   2026-12-08 (`GENERATOR_VERSION` 29)** — see *Task 2 as built*.
3. **Volcanoes**: the volcano layer before the drainage network (as
   M15's inselbergs are, so rivers flow round them); each kind's shape,
   insides and surface; crater and caldera lakes; volcanic soils and
   black sand; the LOD. New rocks: dacite, rhyolite, obsidian, tuff,
   pumice, scoria, volcanic ash, black sand. One generator version.
   **Built 2026-12-08 (`GENERATOR_VERSION` 30)** — see *Task 3 as
   built*.
4. **Hot springs and fumaroles**: where, and their deposits. New blocks:
   travertine, sinter, sulphur. One generator version.
   **Built 2026-12-08 (`GENERATOR_VERSION` 31)** — see *Task 4 as
   built*.
5. **Every world, the gallery, the retrospective draft.** **Built
   2026-12-08** — see *Task 5 and the retrospective*.

## Task 1 as built (2026-12-08)

- **The blocks.** All 21 of the milestone's blocks went into the registry
  at once (ids 58–78, `M17_ROCKS`, each with a key and a tile), so that
  the later tasks change only the generator. Blocks not yet generated
  are placeable, as every block is.
- **Units record their history.** `Unit` gained `protolith` and `zone`;
  `geology::metamorphic_rock(protolith, zone)` is ADR-0029's table, and
  never runs backwards (`grade_of`: gneiss is not made into slate).
- **The field.** Heat at the datum: 5.4 zone units on a collision's axis,
  2.4 at the edge of its core, falling to 0 across the fold belt (to the
  1.5 power); 4.4 on an old orogen's axis; 1.8 under an arc; a suture's
  ophiolite strip capped at 1.6. Depth adds a zone per 300 blocks
  (`Params::grade_depth`), faded in with the heat. Ocean floor is never
  altered: it is younger than any orogen's event and outside the crust
  it heated (the first run turned passive margins' oceanic peridotite to
  serpentinite).
- **Eligible rock:** older than the event; of its age only if it is the
  event's deep-sea flysch, or laid down in the Dawn Age (which has
  nothing older). So cover on an old orogen lies unaltered on its
  schist, and post-tectonic granite cuts the zones.
- **The paired belt:** a high-pressure strip from 0.8 of the ophiolite's
  half-width to 600 blocks, on the side that went down, at Orean
  collisions and Thalassian sutures. It turns mafic rock to blueschist,
  and to eclogite from grade 4.5 (deep in the belt, so the rarer find).
  None at older sutures: blueschist barely exists on Earth before
  ~800 Ma, when the mantle ran hotter.
- **The cores.** An orogen core's or old orogen's basement is now a
  protolith band (mud, with sand, lime and lava along strike; more lava
  in the high-pressure belt) passed through the field. Foreland molasse
  no longer caps the core it was shed from: it came from the fold
  weight's overlap with the core, and is now stripped as the core rises.
- **Units:** `MAX_UNITS` 40, but the stack is built with M16's 28
  (`BUILT_UNITS`), so ground no heat reaches is exactly as M16 laid it;
  `Strata` holds 32 (`MAX_STRATA`). The most in four worlds: 33 units,
  31 strata (`columns_fit_their_stores`) — tight for intrusions, which
  task 2 must answer.
- **Tests:** `metamorphism_has_a_geography` — grade never falls with
  depth (16 697 altered units in four worlds), every metamorphic rock is
  its protolith at its zone, nothing younger than its event, blueschist
  and eclogite only in the belt and only from the Thalassian on, and the
  mean zone at the surface falls away from a collision's line in every
  500-block step: 2.96, 2.06, 1.12, 0.55, 0.20, 0.17, 0.00.
  `beds_are_continuous` and `platforms_lie_on_their_basement_across_a_gap`
  now read a bed split by an isograd as one bed.
- **Instruments:** `geology_map` writes `grade-*.png` and lists the zones
  at the surface on land: unaltered 90.5%, slate 2.7, phyllite 3.0,
  schist 2.0, gneiss 0.7, migmatite 0.1, blueschist 1.0, eclogite <0.1.
  Outcrop: sedimentary 73.5%, metamorphic 17.7, plutonic 4.1, volcanic
  4.7. The readout names a metamorphic rock's zone and protolith
  ("schist (Thalassian, schist zone, once shale)").
- **Cost** (the container, release, best of five, each build twice; the
  container is noisy, ±15% run to run): the column function 0.61 →
  0.70 µs; surface chunks of a column 1.84 / 2.10 ms (v27) against
  1.89 / 3.04 (v28); a stride-2 LOD node 3.30 / 3.29 against 3.40 /
  5.36. The best runs agree within a few per cent; the owner's bench is
  the measure.

## Task 2 as built (2026-12-08)

- **Where it lives.** `geology/intrusions.rs`. Bodies come from three
  jittered lattices tiled with the world (plutons a cell per 2 048
  blocks, dikes and sills per 1 024), each cell's sites computed on first
  use into a `OnceLock` and kept for the world (`Intrusions`). A column
  reads the 3×3 cells round it in each, so chunks agree at their seams
  by construction. `Geology::intrude` runs after `metamorphose`:
  plutons oldest first, then sills, then dikes, every body replacing only
  units `older` than itself (older, or of its age and not laid down
  after it). The generic `edit(units, lo, hi, f)` splits units at an
  interval's ends and merges alike edited pieces; it leaves a column as
  it was rather than overflow, which never happened over the test grid
  (the most units is still 33 of 40, strata 31, mean 12.0).
- **Plutons by setting** (ADR-0029 §3), two tries a cell where
  batholiths form, one for gabbros: arcs granodiorite, diorite and some
  granite (island arcs mostly diorite), Orean; collision cores granite,
  Orean; old orogens granite at their suture's age; shields granite,
  Eoan; rifts, plumes and continental tracks gabbro (Orean, Nivean,
  Rhexian). Radius 150–900 blocks; roofs from 150 blocks above the
  terrain's envelope (a shield's or old orogen's plutons are bare) to
  320 below (a rift's gabbro), domed by 0.15 of the radius (30–120
  blocks), then a sheer wall to the floor. An arc's plutons are drawn out
  along the arc, 1.6–3 times longer than wide; others 1–1.8, any way.
  Their outlines wander ±30% (`LOBES`), so a batholith is lobes, not
  discs. The first run (roofs 150–420 below on arcs) brought plutonic
  outcrop down from M16's noise granite's 4.1% of land to 2.3%. Batholiths
  are exposed because arcs are lifted and worn, so the roofs were raised;
  now 3.8%.
- **Aureoles:** 16 blocks plus 5% of the radius over the roof and beside
  the wall, thinning outward; country rock older than the pluton and
  below the phyllite zone becomes hornfels (pelite, mafic), marble
  (carbonate) or quartzite (psammite), `Zone::Contact`. Gneiss, granite
  and salt are not baked, so an arc's plutons, in gneiss, have none.
- **Pegmatite:** a granite's outer 6 blocks are a `PEGMATITE` unit, and
  `rock_at` makes about a quarter of it pegmatite in pods (3×2×3 cells by
  hash) and the rest granite, as flint is in chalk.
- **Dikes:** sheets half a block to 3 either side of their line (1–6
  wide), a few hundred to 2 000 blocks long, tapering over their last 40,
  from the floor up through everything older: dolerite parallel to a
  rift's axis (Orean), andesite along an arc, dolerite radiating from a
  plume (Nivean), dolerite along a track's drift (Rhexian), and a
  Ferrian swarm across each shield with one strike for the continent
  (the Mackenzie swarm).
- **Sills:** dolerite sheets 3–14 blocks thick, thinning to their edges
  over 200–700 blocks, 15–160 below the envelope in a rift's or a track's
  sedimentary cover, replacing only sedimentary rock.
- **M16's interim granite is gone:** the noise granite in orogen cores
  and old orogens, and an arc's all-granite root (now its continent's
  basement, cut by the batholith).
- **The chunk cache:** `Strata` became a list sized to its column
  (`MAX_STRATA` is gone), and `uniform` compares strata by index: a thin
  bed between two beds of one rock had been merged away
  (`a_thin_bed_between_two_of_one_rock_is_not_uniform` failed first).
- **Tests:** `intrusions_cut_what_is_older` builds each column twice,
  with and without intrusions (`Params::pluton_density` and
  `dike_density` at 0), and checks every block: unchanged, or a body over
  rock older than it, or that rock baked, of the same protolith, age and
  setting, within a pluton's reach (688 columns cut on a 70² grid in four
  worlds: 2 298 bodies, 524 baked; every one of granite, granodiorite,
  diorite, gabbro, dolerite and pegmatite present). Two mutations failed
  it: dikes cutting everything, and aureoles baking younger beds.
  `plutons_fit_their_settings` checks the table, radius and aspect.
  `dikes_are_a_few_blocks_wide`: no dike's rock runs more than 9 blocks
  along x or z across it. The M16 tests count intrusions as part of the
  basement (a shield may be bare granite, a platform's cover may lie on
  a pluton) and contact aureoles as outside the regional zones' order.
- **Instruments:** `bedrock_window` (new) maps the bedrock at the ground
  over a window (`WIN=x,z,size`, by default an arc's batholith), lit
  from the north-west; `cross_section` and `geology_map` show the bodies.
  Outcrop on land: plutonic 3.8% (granite 2.3, granodiorite 0.6,
  diorite 0.2, gabbro 0.2), hornfels 0.2%. The readout says "granite
  (Eoan, intruded)" and "hornfels (Thalassian, contact aureole, once
  shale)".
- **Cost** (release, best of three): the column function 0.51 µs (v28)
  against 0.75 (v29); the outline's noise is computed only where a
  pluton may reach. Strata are cached per chunk column, so that is a
  quarter of a millisecond for a chunk column's whole stack.

## Task 3 as built (2026-12-08)

- **Where it lives.** `geology/volcanoes.rs`. Four lattices tiled with
  the world (arc volcanoes and hotspot volcanoes a cell per 4 000 blocks,
  lava domes 2 500, cinder cones 1 200), filled on first use as the
  intrusions' are. `Geology::cone` gives a column's volcano and how much
  it raises the ground; `Generator::landformed_flood` adds it after the
  inselbergs, so the drainage network, the chunks and the LOD all see
  the same cones. `Geology::erupt` puts the pile into the column's units
  after the intrusions.
- **Where:** an arc's site climbs the arc's weight onto the front before
  it is judged, so a cell an arc crosses anywhere has its volcano on it:
  98% of arc columns (weight ≥ 0.8) are within 8 km of one
  (`every_arc_has_volcanoes`). Every hotspot has its volcano over it, a
  shield at sea and a caldera on a continent (Yellowstone); track cells
  keep a shield 60% of the time. Cinder cones: rifts, flood basalts and
  round plumes. Lava domes: continental arcs and continental hotspots.
  In the default world: 158 stratovolcanoes, 14 calderas, 9 shields,
  261 cinder cones, 27 lava domes.
- **Shapes** (integer and half powers only, so every machine agrees):
  - stratovolcano 150–420 above its foot (on an island arc, from the sea
    floor to 80–320 above the sea), concave, `h·u^1.5`, a crater a tenth
    of its radius, 15–40 deep;
  - caldera: a rim 60–150 high round a basin 400–900 across, a sheer
    inner wall, the floor 30–120 *below* the ground round it, a lake
    35–85% full where it rains, a lava dome on the floor six times in
    ten;
  - shield 1–3 km in radius, convex, a summit pit;
  - cinder cone 20–70 high, straight-sided, a bowl crater;
  - lava dome 30–90 high, steep and round-topped.
  Gullies cut a stratovolcano's flanks (12% of its height) and a
  shield's and a caldera's less; every cone but the small ones is
  stretched or shrunk by direction, ±18%, crater and rim with it.
- **Built on the ground:** the pile is laid on the higher of the ground
  and the volcano's foot from the rim inward, the ground alone at its
  edge, so a cone on a slope fills its low side and its rim is at
  least `Volcano::rim` all the way round.
- **The crater's water.** The drainage network sees each crater filled
  to its rim, so it makes no lake of it (the first run's caldera grew a
  square network lake on its outer flank); inside the rim the network's
  water is replaced by the volcano's lake or nothing, and its cutting and
  its channels are held off to 1.15–1.6 crater radii. A crater lake
  stands where the rain at the rim reaches Köppen's aridity threshold.
  `crater_lakes_hold_their_water`: in three worlds, 33 crater lakes,
  140 563 columns, each side the same lake or ground at least its level;
  letting the network cut inside the rim fails it.
- **Inside:** above the ground it stands on, a stratovolcano is flows
  (andesite, a continental one's often dacite) and tuff in turn, each a
  sixth of its height, counted down from its surface so they lie
  parallel to its slopes, under 3 blocks of ash; a shield, basalt flows
  with partings of scoria; a cinder cone scoria under ash; a dome dacite
  or rhyolite under obsidian; a caldera's rim tuff and rhyolite under
  pumice, its floor tuff. A conduit of its rock runs from the floor to
  the crater. All Nivean. `volcanoes_stand_on_their_pile` checks that the
  pile is young and its own and that the ground under it is as it was.
- **Black sand:** a sandy beach on volcanic bedrock is black
  (`volcanic_beaches_are_black`).
- **Instruments:** `volcano_map` (new) draws every volcano and lists
  them by kind and setting with one of each to fly to; `bedrock_window`
  now draws rivers and lakes. The readout names the kind ("stratovolcano").
- **Cost:** a mask of 512-block tiles, each worked out once, says
  whether any volcano reaches it, so most columns pay one lookup.
  `ground()` 0.84 µs a column (v28 0.81), the column function 0.78
  (v29 0.75), release, best of three.
- **Also:** the heat field's `powf(1.5)` (task 1) is now `u·√u`: `powf`
  is the platform's, and the fingerprint must agree on every machine
  (output unchanged here). Two `log10` calls in the drainage network
  (M14) are the same kind of risk; they have held so far, and are left
  for the owner's native run to confirm.

## Task 4 as built (2026-12-08)

- **Where it lives.** `geology/springs.rs` keeps the vents on one
  lattice of 512-block cells, each worked out on first use from the
  volcanoes round it and two rift draws of its own; `Generator::vent`
  lays them on the ground, after the crater's water and before dunes.
- **Where:** a volcano's vents are a pure function of the volcano. A
  stratovolcano has 2–4 fumaroles round its summit and up to 2 hot
  springs low on its flanks; a caldera 1–3 fumaroles and 2–5 springs on
  its floor and inner slopes; a shield (over a plume) 1–2 fumaroles at its
  pit and perhaps a spring; a lava dome a fumarole. Cinder cones and the
  extinct shields along a track have none. A continental rift has a
  spring in about a third of its cells' draws. A vent under water (a
  crater lake, a river) is not there. In three worlds: 1 620 fumaroles,
  651 volcano springs, 1 306 rift springs
  (`vents_only_where_the_crust_is_hot`).
- **Deposit:** travertine where carbonate (limestone, dolostone, chalk,
  marble) lies within 160 blocks below the spring's ground, sinter
  elsewhere; 1 157 travertine and 800 sinter springs in the three worlds.
  A rift's springs are mostly travertine, from its cover's limestone; a
  volcano's mostly sinter.
- **Shape:** a pool 1.5–3.5 blocks in radius and 1–2 deep at the vent's
  ground; an apron 8–18 blocks out, falling a block every four blocks
  from the pool's edge, laid where the ground is lower than that, so it
  spreads downhill only; lobed by direction (±18%) so its terraces are
  not circles. Each tread holds a pool a block deep behind a lip at its
  outer edge. At most 12 blocks are laid on the ground, less toward the
  apron's end, so its front steps down at two blocks a block instead of
  standing as a cliff. A fumarole is a crust of sulphur 1.5–4 blocks
  across with a ragged edge.
- **Every pool is held.** A pool's column asks its four neighbours,
  by the same rules, whether each will stand at its level or hold the
  same spring's water, and is a pool only if all do: the apron's cap had
  let a tread's pool leak past a neighbour on a steep slope
  (`hot_springs_hold_their_water`, which failed first; 1 396 springs
  with water, 93 716 pool columns, every one held). The water is its own
  body, `Body::Spring`: it never freezes and never makes a lake's biome.
- **Not in the fingerprint.** The pinned fingerprint did not change: its
  sample holds no vent. The version is bumped all the same, because the
  output changed.
- **Instruments:** `bedrock_window` draws a spring's or fumarole's
  crust and its pools.
- **Cost:** a column asks only the vent cells within 19 blocks of it,
  almost always one. `ground()` 0.90 µs a column (v30 0.84).
- **Not done:** a spring is too small for the LOD, which never draws
  where full resolution does. Springs fed by groundwater (at an
  aquifer's contact, a karst resurgence) are milestone 19's.

## Task 5 and the retrospective (draft, 2026-12-08)

**Not closed.** Every task is built and every automated criterion holds;
the bench that counts (criterion 9's, on the owner's machine) and the
owner's walk (criterion 10) are his. This section becomes the
retrospective when he has walked version 31.

### Task 5, built

- **Every world:** `every_biome_in_every_world` and
  `every_landform_in_every_world` pass on version 31 (850 s,
  release). Volcanoes raise the land (task 3), so M14's water and M15's
  landforms are re-checked by them and by every M14 test.
- **Near and far:** `volcanoes_and_springs_in_the_lod_as_near` (new):
  at stride 1 the LOD's heights, tops and spring water are full
  resolution's over one volcano of each kind and a spring; at strides 8
  and 32 each volcano still reaches half its height above its foot.
- **The game runs:** 60 s in the cloud container on version 31 settles (`gen`,
  `dirty`, `relight` 0; 1 420 chunks loaded) with no panics, and the
  readout names the province and the rock underfoot.
- **Cost:** chunk generation (a surface chunk and the two below it, over
  300 fresh chunk columns, release, the same probe in both builds) is
  768 µs a chunk at version 27 against 906 at version 31, best of seven
  (medians 822 and 985): **about 18% slower, over the ~10% budget**.
  The bodies M17 adds are not the cause: with volcanoes, plutons and
  dikes all switched off (`geology::Params`) the column function is
  0.78 µs against 0.84 with them. The rest of its rise from M16's ~0.5
  µs is the column's base, chiefly task 1's grade field and protoliths;
  a column's strata are built once per chunk column, which is where the
  ~140 µs a chunk goes. World creation (the generator and its drainage
  network) 9.7 s against 10.4 s, best of seven, the network now seeing
  volcanoes. `ground()` 0.90 µs a column against M16's ~0.81.

### Criteria

1. **ADR first:** ADR-0029, written before task 1 and amended with each
   task's *As built*; every tunable a field of `geology::Params`
   (`grade_depth`, `pluton_density`, `dike_density`,
   `volcano_density`), not yet saved with the world (ADR-0028 §7).
   **Met, pending acceptance.**
2. **Instruments:** `geology_map` writes the grade map; `cross_section`
   and `bedrock_window` show plutons, aureoles, dikes, sills, volcanoes'
   piles and conduits, springs' crusts and pools; `volcano_map` (new);
   the readout names the rock's age and "intruded", and a volcano's
   kind. **Met.**
3. **Metamorphism obeys the checklist:** `metamorphism_has_a_geography`
   and the protolith, pressure-belt and age tests of task 1. **Met.**
4. **Intrusions obey the checklist:** `intrusions_cut_what_is_older`,
   aureoles in older rock only, rock by setting, dikes 1–6 wide. **Met.**
5. **Volcanoes where Earth puts them:** `volcanoes_where_earth_puts_them`,
   `every_arc_has_volcanoes` (98% of arc columns within 8 km),
   `volcanoes_stand_on_their_pile`, `crater_lakes_hold_their_water`.
   **Met.**
6. **Hot springs:** `vents_only_where_the_crust_is_hot` (on a volcano or
   a continental rift; travertine exactly where carbonate lies within 160
   blocks below, sinter elsewhere), `hot_springs_hold_their_water`.
   **Met.**
7. **Near and far agree:** `volcanoes_and_springs_in_the_lod_as_near`;
   the LOD samples the same `ground()` and the same beds. **Met.** A
   spring is too small to show beyond full resolution.
8. **The earlier milestones hold:** every biome, every landform, every
   M14 test; the M16 suite updated only where M17 changed it on purpose
   (the basement's granites, cover over a pluton). **Met.**
9. **Sound and fast:** deterministic and per-chunk independent (the
   standing tests); `GENERATOR_VERSION` 28 → 31, one a task, each
   pinned; `powf` gone from the geology (two `log10` calls in M14's
   drainage remain, below). World creation +7%. Chunk generation **+18% in the container,
   over budget** (Task 5, *Cost*): the place to win it back is the
   column function's base, not the new bodies. **Not met here; the owner's bench
   decides whether it must be won back before M18.**
10. **The owner's walk:** to come.

### For the walk

Default world (seed `0x7e22ac0de`); the readout names the rock, its age
and a volcano's kind. Fly at spectator speed between them; walk each.

- **A stratovolcano to its crater:** (26 587, 8 719), a continental arc's,
  with its batholith's plutons round it.
- **A caldera lake** with a lava dome under it: (43 560, 42 190).
- **An island arc's volcano** rising from the sea: (57, 37 904).
- **An ocean island's shield:** (104 194, 73 177).
- **Fumaroles' sulphur** round two craters: (75 180, 191 300).
- **Travertine terraces** on a rift: (29 417, 88 367); **sinter** on a
  volcano's flank: (122 402, 38 858).
- **Across an orogen** from foreland to axis, slate to gneiss, and a
  pluton's contact: the sites in *Task 1 as built* and *Task 2 as built*.

### What it carries forward

- **Rock does not yet shape the land.** A granite pluton or a dike
  stands no higher than the shale round it: milestone 18's.
- **Volcanoes are dormant**: no lava, no eruptions (non-goal).
- **The drainage network's `log10`.** Task 3 replaced the geology's
  `powf` with `u·√u`, because a platform's `powf` may differ in its last
  bit and the terrain must be identical on every machine. M14's drainage
  calls `log10` twice, the same kind of risk. Nothing has shown a
  mismatch yet; the owner's native gauntlet runs
  `terrain_fingerprint_is_pinned`, and a failure there would point here
  first.
- **Chunk generation is 18% slower than M16's** in the container (see
  *Task 5*): the column function's base is the place to look.
- **Ore hosts are in place** for milestone 20: arc plutons (porphyry
  copper), carbonate contacts (skarn), granite pegmatites (tin),
  epithermal ground round young volcanoes and springs.

## Non-goals

- **Molten lava and eruptions.** Every volcano is dormant: a lava lake or
  a flow that moves is a fluid, a light source and a hazard, which are
  the simulation's and survival's (`docs/vision.md` §1.3). The volcano's
  crater is where one would go.
- **Heat as a mechanic.** Hot springs are warm only in their name until
  survival has temperature.
- **Ore.** Porphyry copper over the arc's plutons, skarn at their
  limestone contacts, tin in the granites' pegmatites: all milestone 20.
  This milestone puts the plutons, aureoles and pegmatites where those
  deposits will need them.
- **Rock in erosion.** Granite domes standing because granite resists:
  milestone 18. M15's inselbergs keep their own layer.
- **Lava tubes**: milestone 19, with the other caves.

## Risks

- **Strata get longer.** Grade isograds, plutons, dikes and sills split
  units. `geology::MAX_UNITS` grows; the cached `Strata` per column must
  not, much (it is held for 256 chunk columns). Measured in task 1.
- **Dikes make chunks mixed.** A dike crossing a stack makes every chunk
  it passes mixed; the M16 shortcuts (fully opaque mixed chunks are
  hidden and dark) keep those cheap. Measured by the bench.
- **Volcanoes are tall.** A 400-block cone is taller than most ranges'
  crests; it must still pass `high_ground_is_rare` and the walking-time
  tests, or those tests must say why a volcano is exempt.
- **Calderas and the drainage.** The network sees the world at ~100
  blocks a cell, too coarse for a crater; the volcano layer owns its own
  lakes and must not leave water held by air.
