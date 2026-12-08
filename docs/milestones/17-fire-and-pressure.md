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
   blueschist, eclogite. One generator version.
2. **Intrusions**: plutons, their aureoles and pegmatite; dikes and
   sills; the cross-section shows them. New rocks: granodiorite, diorite,
   pegmatite, dolerite, hornfels. One generator version.
3. **Volcanoes**: the volcano layer before the drainage network (as
   M15's inselbergs are, so rivers flow round them); each kind's shape,
   insides and surface; crater and caldera lakes; volcanic soils and
   black sand; the LOD. New rocks: dacite, rhyolite, obsidian, tuff,
   pumice, scoria, volcanic ash, black sand. One generator version.
4. **Hot springs and fumaroles**: where, and their deposits. New blocks:
   travertine, sinter, sulphur. One generator version.
5. **Every world, the gallery, the retrospective draft.**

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
