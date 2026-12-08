# Milestone 16 — Tectonics & Bedrock

**Goal:** the world gets a geological foundation. Plates, their boundaries
and each continent's internal ages are worked out at world creation; the
terrain's continents, ranges and trenches are placed by them; and the
ground under the soil becomes real rock — strata laid in order, tilted and
folded where the land was squeezed, cut through by the valleys and
canyons already there — so that a geologist could map it.

This is the first of five geology milestones. The design all five are
written against is `docs/geology.md`; read it first. This spec is the
part of it built now.

**Status: draft; its deciding questions are answered (2026-11-10);
tasks 1 and 2 are built (2026-11-11) — task 2 awaits the owner's
flight and `--bench` on generator version 9.** The owner chose option C, the plate
framework, and answered every question in `docs/geology.md` §16;
ADR-0024 (block names in saves) is built. How the framework is made is
ADR-0025 (proposed, sections 1–3 built), and the order is the owner's
(2026-11-10): **this milestone's tasks 1 and 2 first, then M15's tasks
2–6, then this milestone's tasks 3–6** — so that landforms are tuned
once, on the terrain they ship on. **Next: the owner's flight and bench
on version 9** (see *Task 2 as built* below), then M15's task 2.

## Why this milestone exists

After M15 the world has Earth's climates, rivers and landforms on terrain
whose large-scale structure is four noise fields with no relation to one
another (`docs/geology.md` §4). Mountain belts are where ridged noise
happens to peak; trenches are somewhere else. Everything below the soil
is one block, "stone". Pillar 2 — "geology-driven worldgen:
tectonic-informed terrain, real stratigraphy" — is the one pillar with
nothing built under it.

Rock cannot be added honestly to terrain that has no cause. So this
milestone does two things in order: it gives the terrain its cause (the
tectonic framework), then lays the rock that cause implies.

## What it builds

From `docs/geology.md`:

- **§4, the framework** — plates, crust, boundaries, continents' internal
  ages, hotspots — as a stage-1 map built before climate.
- **Terrain placed by the framework.** ADR-0010's fields keep their
  shapes, amplitudes and wavelengths; their *placement* comes from the
  framework. New large features the framework makes possible: mid-ocean
  ridges, rift valleys, plateaus behind collisions.
- **§6, provinces** — every place assigned one, blended at edges.
- **§7, the six ages** and sequences.
- **§8 steps 1–4 and 7–8** — datum, structure, units, the surface cutting
  the stack. (Steps 5 and 6, intrusions and metamorphism, are milestone
  17; until then orogen cores and shields use a single crystalline
  "basement" suite of gneiss, schist and granite, by province.)
- **§9, the first rocks**: the sedimentary suite (conglomerate, sandstone,
  red sandstone, siltstone, shale, limestone, dolostone, chalk with
  flint, coal, rock salt, gypsum, banded iron), the basement suite
  (granite, gneiss, schist, slate, quartzite, marble), the ocean-floor
  and volcanic-province rocks (basalt, gabbro, peridotite, serpentinite,
  chert), and till and loess — about thirty; and the fossil-bearing
  versions of limestone, chalk, shale and coal, and stromatolitic
  dolostone, placed by age (`docs/geology.md` §7, *Fossils*).
- **§5, the floor**: the heat gradient per province, and plastic rock
  below it (the heat *mechanic* is the survival milestone's).

It does not yet build volcanoes, intrusions as bodies, metamorphic zones,
caves, ore, or rock's effect on erosion (milestones 17–20).

## Acceptance criteria

1. **ADRs first**: the tectonic framework and how terrain is placed by it
   (superseding the placement parts of ADR-0010, keeping its scale);
   strata in structural coordinates; the block additions. Accepted with
   the retrospective. (The first is drafted: ADR-0025.) Every tunable
   the milestone adds is a per-world option (`docs/geology.md` §3,
   *World options*).
2. **Instruments first**: world maps of plates and boundaries, provinces,
   bedrock at the surface, and a cross-section tool (a vertical slice
   along any line, as a geologist draws one); the readout names the
   province and the rock underfoot.
3. **The framework is tectonics** — as tests, over many seeds and every
   legal size: every high range lies along a convergent boundary and
   every subdued one along an old suture; every trench has its arc on the
   overriding side; every continent has at least one craton; both passive
   and active margins exist; boundary kinds follow from plate motions.
4. **The terrain is still ADR-0010's**: walking-time statistics
   (`terrain_changes_as_you_travel` and its companions), land fraction,
   height distribution and relief distribution within stated tolerances
   of generator version 8's. A range is still crossed in ~21 minutes.
5. **Strata obey the checklist** (`docs/geology.md` §2), as tests:
   superposition in every sampled column; lateral continuity of every
   unit across its province; flat beds on cratons, folds in fold belts,
   tilted blocks in rifts; unconformities where the history has gaps; the
   same bed on both walls of a valley.
6. **Rocks are in their settings**: nothing outside a province that can
   make it; banded iron only of ages 1–2; coal only in beds laid down in
   humid latitudes; outcrop shares near Earth's (about two-thirds
   sedimentary).
7. **Every world, every size**: a stated minimum set of provinces in the
   smallest legal world; all of them from a stated size up.
8. **The earlier milestones still hold**: every biome in every world
   (M13); every M14 water test; M15's landforms where its catalogue puts
   them. Each is re-run and its tuning re-checked on the new terrain;
   closed basins are re-measured (they should fall — `docs/geology.md`
   §4).
9. **Near and far agree**: the LOD shows bare rock in its own colour and
   beds as bands on cliffs; no seam.
10. **Sound and fast**: determinism and per-chunk independence;
    `GENERATOR_VERSION` bumped, fingerprint re-pinned; world creation
    within a stated budget; the mesher's hidden-chunk shortcut extended
    to fully opaque mixed chunks; `--bench` within ~10% of M15's close,
    with underground chunks no longer uniform.
11. **The owner's walk** — a canyon whose walls show the same beds on
    both sides; a fold belt's ridges; a shield; a coast of each kind —
    and a retrospective with maps and cross-sections.

## Tasks (proposed order)

0. **Decisions and catalogue.** The owner's answers to `docs/geology.md`
   §16. The rock catalogue's first thirty, with textures. ADR-0024 built.
1. **The framework** in stage 1, with its maps and its tests. No terrain
   change yet: the framework is drawn beside the existing terrain.
   **Done 2026-11-11.**
2. **Terrain placed by the framework.** Continents, belts and trenches
   move; ridges and rifts appear. The ADR-0010 statistics are held. This
   is the task that bumps the generator and re-runs M13–M15.
   **Built 2026-11-11 (`GENERATOR_VERSION` 9); the owner's flight and
   bench to come.**
2b. **Polish after the owner's first flight** (2026-11-11, agreed): what
   he found on version 9 that is not M15's, in this order — (1) dry lines
   across ponds; (2) seabeds grading sand → silt → mud with depth, not
   one hard line; (3) coasts with real variety, not materials in bands
   parallel to the shore; (4) the near LOD's colour and shading matched
   to full resolution, and water darkening with depth alike in both.
   One generator version (10) for the lot. Small streams that follow the
   ground went to M15 (its task 5). The flight's views are
   `docs/gallery/m16/flight1-*.jpg`. **Done 2026-11-11** (each with a test
   that failed first, and a before/after in the gallery):
   - (1) **Ponds**: ground at a pond's own level is its floor, a block
     down (81 strip columns at the owner's view, 6 after — where two
     rivers' ponds meet, a natural levee). The "lines" were a pond's, not
     a lake's: a river held over a flat plain flooded its 54s and left its
     55s dry. The circles near lakes are the banks that hold a lake where
     the ground outside its reach is lower; M14's design, left as it is.
   - (2) **Seabeds** fine outward: sand or gravel, silt from ~85 down,
     mud from ~175, the bands moved by patch noise (150 sand-against-mud
     places → 0).
   - (3) **Coasts, partly.** A rough coast now alternates rocky headlands
     and beaches in its bays (`Surface::headland`), and a guard holds
     coastal speckle under 3% (0.9%). The owner's view itself is
     unchanged: its bands are the coast's *shape*, one smooth slope, and
     three tries at shaping it here failed — folded cliffs along the shore
     (one even wall), cliffs on headlands only (still a wall), a domain
     warp of the shoreline (too faint at 45 blocks; more would fold
     contours). Real coasts need a landform family — sea cliffs, coves,
     bayhead beaches, spits, stacks — **proposed for M15's catalogue**.
   - (4a) **The LOD's slopes** darken as full resolution's do: tops 0.4
     per unit of slope, walls 0.6, measured from both meshers and held by
     `lod_slopes_are_as_bright_as_full_resolution`. The near-LOD band is
     gone.
   - (4b) **Water darkens with depth**, near and far alike: the opaque
     depth is copied after it is drawn and both water shaders absorb by
     the water between surface and bed. A depth copy a frame — the
     owner's `--bench` should show whether it costs anything.
2c. **Translucent ice** (the owner, 2026-12-07: "we might as well do
   translucent ice AND the rest of milestone 16"; asked for on his
   flight of version 22): ice lets some light through and is drawn
   translucent, near and far, and the LOD keeps the seabed under frozen
   water (ADR-0027). No generator change. **Built 2026-12-08** — see
   ADR-0027's *As built*; before/after in `docs/gallery/m16/ice-2c-*`.
3. **Provinces and ages**; the bedrock map; the cross-section tool.
   **Built 2026-12-08** (ADR-0028, proposed) — see *Task 3 as built*.
4. **Strata in the chunks**: datum, structure, units; the engine's
   hidden-opaque-chunk shortcut; the bench. **Built 2026-12-08
   (`GENERATOR_VERSION` 26)** — see *Task 4 as built*.
5. **The surface**: soil profiles over real rock (M13's "stone beneath"
   becomes the unit there); bare rock on cliffs, peaks and deserts; the
   LOD. **Built 2026-12-08 (`GENERATOR_VERSION` 27)** — see *Task 5 as
   built*.
6. **Every world, the walk, the retrospective.**

## Task 1 as built (2026-11-11)

`vox_worldgen::tectonics` — `Tectonics`, held by the `Generator`
(`Generator::tectonics()`), read by nothing in generation, so
`GENERATOR_VERSION` is still 8 and no world changes. What it holds, what
the building corrected in the design, and the survey numbers are in
ADR-0025's *As built*; the map is `docs/gallery/m16/`.

What a caller can ask:

| Call | Gives |
|---|---|
| `terranes()`, `plates()`, `hotspots()` | The tables: each terrane's plate, crust, continent, craton flag, accretion step and age; each plate's drift |
| `boundary(a, b)` | What the boundary between two terranes is: quiet, passive margin, suture or seam (with age), convergent (collision, continental arc, island arc, and which side is over), ridge, rift, transform |
| `site(x, z)` | A column's terrane, the terrane across its nearest boundary, the distance to it and its kind — what task 3's provinces are read from |
| `column(x, z)` → `continentalness()`, `belt()` | The two fields terrain is placed by: signed distance to the coast (clamped at ±3 500) and the mountain-belt envelope in `[0, 1]` |

Fifteen tests hold it: the same seed and size give the same framework;
it is periodic to the bit on every lap; the lattice fits every legal
size (and the search window is proven wide enough for every one);
plates and continents are each one piece; continents are grown outward
from one to three cratons; every boundary follows from crust and drift
(`docs/geology.md` §4's table, pair by pair, both ways round); active
margins are Orean; a default world has both kinds of coast, an arc, a
ridge and sutures; the smallest world has land, sea and a plate
boundary; and — walking lines across whole worlds — a terrane changes
only at its edge, the belt is full on a boundary and nothing beyond its
half-width, and neither field ever jumps.

**Where task 2 starts** (ADR-0025 *As built* has the reasoning):

1. **Cost first.** One search per column is ~165 ns against ~112 ns for
   today's whole height; called naively, height would cost about twice
   what it does. Do the search once per patch (chunk columns, LOD grids
   and stage-1 maps are all patches) and measure with `tectonics_cost`,
   the generation benches and `--bench` before any terrain is judged.
2. **Then placement**, one input at a time, each behind the ADR-0010
   guard: the continent field (`continentalness` scaled into the coastal
   profile, plus the fine coastal octaves, then the 42% calibration);
   the belt gate (`belt`, with strengths calibrated — the envelope is
   much narrower than version 8's gate, so expect to widen belts by
   kind, not only scale them); trenches along the subducting side of
   convergent boundaries.
3. **Then the new shapes**: mid-ocean ridges, rift valleys, foreland
   sags.
4. **The smallest world** has no guaranteed passive margin or collision;
   criterion 7's "stated minimum" should be: land and sea, one plate
   boundary with a belt, one craton.

## Task 2 as built (2026-11-11)

Generator version 9: continents are continental crust, ranges stand on
collisions, arcs and old welds, trenches lie off subduction zones, ocean
ridges rise and rifts drop. ADR-0025's *As built: task 2* has the
numbers; the gallery (`docs/gallery/m16/`) has version 8 and 9 side by
side.

**Criterion 4's tolerances**, stated now that both versions are
measured (`terrain_stats`, six seeds, default size): land within a
point of 42%; land under ranges within ±25% of version 8's 5.0–7.6%;
median, 99th-percentile and highest land heights within ±15%; near-flat
land within 5 points; the walk spreads no lower than version 8's (more
variety is not a failure). Version 9 meets all of these. Two numbers
moved that criterion 4 did not name, and they are the owner's to judge:
**shelves are 4–6× narrower** and **landmasses ~30% smaller** (ADR-0025
lists both, and what would change them).

**Criterion 3**, as tests: `mountains_and_trenches_are_where_the_plates_put_them`
(no uplift off a belt; every massif of 700+ on a strong boundary; every
trench on the plate going under), `ridges_rise_and_rifts_drop`, and
task 1's framework tests.

**Criterion 8**, re-run: every biome in every world; every M14 test
(four found real flaws in M14's water code on the new ground, fixed;
two were re-anchored from places version 9 moved — ADR-0025 says which
and why); M15's process survey, nothing misplaced. Closed basins fell
from 29% to 22%.

**Criterion 10** so far: deterministic, pinned, chunk generation at
version 8's cost, world creation ~10–15% dearer (6.6–7.4 s). The
`--bench` is the owner's.

**What the owner should look at** in flight: coasts (narrow shelves);
continent sizes; ranges — cordilleras on arcs and collisions, worn
massifs on old welds; trenches and ridges from the air; a rift valley;
an enclosed basin (rhombic, filled flat, `docs/gallery/m16/task2-basin-close-up.jpg`).

## Task 3 as built (2026-12-08)

`vox_worldgen::geology` (ADR-0028): every column's province and its
units, youngest first, down to the floor's plastic rock. Nothing in the
chunks reads it yet; task 4 lays it there. The 32 rocks of ADR-0028 §6
are in the registry (keys after M14's), with tiles, and are not yet
generated.

- **Provinces** from the framework's boundaries, as smooth weights; the
  province is the strongest (ADR-0028 §1). All fifteen in the default
  world; the smallest has a shield, a platform, a passive margin, ocean
  floor and an active margin (`provinces_in_every_world`).
- **Ages and sequences** per continent: a Rhexian sequence, two to four
  Thalassian cycles (humid ones with coal, arid ones with salt), a
  Ferrian one. Fossil-bearing beds by age and setting.
- **The datum** is the envelope of the base terrain on a 1 024-block
  lattice, blended by a cubic B-spline; folds in fold belts, fault blocks
  in rifts, a bowl in basins, a gentle dip elsewhere.
- **The floor** hangs 600–1 400 below the lowest ground near the
  column — measured from the highest, it cut the deepest valleys under
  arcs.
- **Instruments:** `geology_map` (provinces, bedrock at the ground, the
  shares) and `cross_section` (`XS="x0,z0,x1,z1"`), both in `map.rs`;
  the readout's `VIEW` and telemetry lines name the province and the
  bedrock under the soil with its age.
- **Tests** (eleven): superposition, the floor, rocks in their settings
  (banded iron and stromatolites no younger than Ferrian; fossils no
  older than Thalassian; coal only in swamps; serpentinite only in
  sutures; andesite only over a subducting plate), lateral continuity,
  folds where the stress is, nonconformities under platforms, bare
  shields, strata as units, determinism on every lap, every province.
- **Shares, default world**: land outcrop 76% sedimentary, 15%
  metamorphic, 4% plutonic, 4% volcanic; the smallest world 57%
  sedimentary. Earth's is about two-thirds. Shields 3.6% of the world
  (cratons are 12.5% of its continental crust, and most border today's
  belts, so the Ferrian belts round them count as shield too).

Gallery: `task3-provinces-bedrock-*`, `task3-sections-*`.

## Task 4 as built (2026-12-08)

Rock is in the chunks: `GENERATOR_VERSION` 26 (ADR-0028 §§4–5).

- **Stone becomes the rock.** `materials::block_in` is unchanged; the
  generator replaces every `stone` it returns, and every block below the
  soil profiles, with the column's rock at that height
  (`geology::rock_at`: the bed, and flint in chalk). The same rule in
  `generate_chunk`, `block_at` and the LOD's top block, so near and far
  agree and every chunk still equals `block_at` block for block. Stone is
  no longer generated (`no_stone_is_generated`).
- **The strata are cached with the ground.** A chunk column's 1 024
  stacks are worked out the first time one of its chunks meets rock and
  kept with its ground in `GroundCache` (`ColumnGround::strata`): 0.42 ms
  a chunk column, release. Surface chunks of a column cost 1.71 ms (1.21
  before; `generation_cost`).
- **Buried chunks.** One rock throughout when no bed boundary crosses
  the chunk (filled uniform, as stone was); otherwise filled by runs down
  each column. 65% of the chunks 1–12 layers under the surface span are
  still uniform (64 places, default world); the mixed ones hold about
  three rocks.
- **The engine's shortcuts take mixed rock** (criterion 10): a chunk
  whose every block type is opaque meshes from its outer layers only,
  and is hidden — no snapshot — when its neighbours' touching layers all
  occlude (`a_mixed_opaque_chunk_meshes_from_its_boundary`); its light is
  settled dark without the flood when its palette is opaque and emits
  nothing (`a_mixed_opaque_chunk_is_settled_dark`). Both are asked of the
  palette, so a surface chunk with no air left drops air from its palette
  when generated.
- **Criterion 5's last test**: `the_same_bed_on_both_walls_of_a_valley`
  — 157 of 158 valleys 64 across show one bed on both walls at its
  structural depth (the other is a thin bed pinching out).
- **The bench** (cloud container, llvmpipe; `docs/bench/2026-12-m16-task4-*`):
  settle, relight and mesh rates, per-chunk CPU, triangles and GPU memory
  within run-to-run noise of task 3's build. The owner's bench is the one
  that counts against M15's close.
- **Left for task 5:** the badlands' banded cliffs (`stratum_block`)
  still band over the real rock; `mesa_walls_are_banded_to_the_floor`
  now passes trivially (no stone at all), and is to be restated as "the
  wall shows beds"; soil profiles over rock; the LOD's bands.

## Task 5 as built (2026-12-08)

The surface over real rock: `GENERATOR_VERSION` 27.

- **Soil on the bedrock.** Task 4 made every "stone" the bed; task 5
  removes the profiles' stand-ins for rock — the sandstone M13 laid
  under hot desert sand, beach sand and warm shallows. A hamada (rocky
  desert) is bare bedrock with sand in hollows. Alpine rock, rocky
  coasts and cliffs were "stone" and are their beds already
  (`soil_lies_on_the_bedrock`: 1 703 land columns, every one's first
  rock its own bed, a clastic bed's bands, or a dome's granite).
- **Bands are bedding.** The badlands' and dry cliffs' coloured bands
  (`stratum_block`, M13/M15) now show only where the bed is clastic —
  sandstone, siltstone, shale, conglomerate — as that bed's own thin
  bedding; a limestone or granite wall in the same desert is its rock.
  `mesa_walls_are_banded_to_the_floor` is restated as
  `mesa_walls_show_beds_to_the_floor` (no wall one rock top to foot).
- **Inselbergs and tors are granite through** — to a profile's depth
  under their foot (`materials::profile_depth`, `Surface::dome`), so
  the rock quarried from one is the rock it shows; the chunk fast path
  reads the deepest profile of its column (`ColumnGround::min_profile`).
  Until milestone 17, a placeholder pluton (ADR-0028 §2).
- **Drift** (`biome::Drift`, `docs/geology.md` §9): **till** for the
  subsoil where the ice age's glaciation weight (M15's) is 0.5 or more,
  **loess** on temperate grassland and steppe at the ice's margin
  (0.15–0.5) or at a desert's edge (aridity 0.6–1.3). Till under 21% of
  land columns in the default world, loess under 8% (Earth: about 10%).
- **The LOD's cliffs show their beds** (criterion 9). `lod_surface`
  returns, for every bare-rock cell, its beds below its top (eight at
  most, `LOD_BEDS`; a dome's granite first); `mesh_lod_cells` cuts the
  cell's walls at each boundary and gives each piece its bed's texture,
  every piece morphing along the whole wall's line
  (`lod_cliffs_show_their_beds`). Near and far agree at 2 498 bare-rock
  cells, 45 830 heights (`lod_cliffs_wear_the_beds_full_resolution_shows`).
  The far view shows beds, not a clastic bed's thin coloured bands.

## Non-goals

- **Intrusions, metamorphic zones, volcanoes** — milestone 17.
- **Rock resistance shaping the land; karst** — milestone 18.
- **Caves, groundwater** — milestone 19.
- **Ore, prospecting** — milestone 20.
- **Moving plates, earthquakes, eruptions** as events in play.
- **Mining mechanics** (collapse, support, heat) — the gameplay track.

## Risks

- **Task 2 is a second M10.** M10 tuned the terrain twice before it was
  walkable (ADR-0010). Changing placement without changing shape is meant
  to avoid a third time, and criterion 4 is the guard; if the statistics
  cannot be held, stop and say so before M13–M15 are re-tuned around a
  worse world.
- **The smallest world** (32 km) has room for perhaps three plates. The
  framework must degrade to "one continent, one active margin, one
  passive" rather than fail.
- **Cost.** Mixed underground chunks cost memory and meshing that uniform
  stone never did. Measure at task 4, not at the end.

## Task 6 and the retrospective (draft, 2026-12-08)

**Not closed.** Every task is built and every automated criterion holds;
criterion 11 (the owner's walk) and the bench that counts (the owner's,
against M15's close, criterion 10) are his. This section becomes the
retrospective when he has walked version 27.

### Task 6, built

- **Every world:** `every_biome_in_every_world` and
  `every_landform_in_every_world` pass on version 27 (738 s, release);
  `provinces_in_every_world` holds the minimum set in the smallest world.
  The terrain's shape is unchanged since version 25 — rock does not yet
  shape the land (milestone 18) — so M14's water and M15's landforms are
  where they were; closed basins stay at 19.3%.
- **The game runs:** 60 s in the cloud container on version 27 settles
  (`gen`, `dirty`, `relight` 0), no panics, and the readout names the
  province and the rock underfoot.
- **Gallery:** `task5-mesa-wall-before-after.jpg` (a mesa's wall, near)
  and `task5-far-mesas-before-after.jpg` (the same, far): versions 25
  and 27.

### Criteria

1. **ADRs:** 0025 (the framework), 0027 (translucent ice) and 0028
   (provinces and strata) are written, built and proposed; to be accepted
   with the retrospective. Every tunable is a field of
   `tectonics::Params` or `geology::Params`, not yet written to
   `world.meta` (ADR-0028 §7). **Met, pending acceptance.**
2. **Instruments:** `tectonics_map`, `geology_map` (provinces, bedrock),
   `cross_section`, the readout. **Met.**
3. **The framework is tectonics:** task 1's fifteen tests. **Met.**
4. **The terrain is ADR-0010's:** task 2's statistics. **Met.**
5. **Strata obey the checklist:** superposition, continuity, folds and
   flat beds, nonconformities under platforms, the same bed on both walls
   of a valley (157 of 158). **Met.** Rifts' tilted blocks are in the
   datum but have no test of their own.
6. **Rocks in their settings:** banded iron and stromatolites no younger
   than Ferrian, coal only in swamps, fossils no older than Thalassian;
   outcrop 76% sedimentary in the default world, 57% in the smallest
   (Earth about two-thirds). **Met.**
7. **Every world, every size:** all fifteen provinces in the default
   world, the minimum set in the smallest. **Met.**
8. **The earlier milestones hold:** every biome, every landform, every
   M14 test. **Met.**
9. **Near and far agree:** bare rock in its colour and beds on LOD
   cliffs, `lod_cliffs_wear_the_beds_full_resolution_shows`. **Met.** The
   far view shows beds, not a clastic bed's thin coloured bedding.
10. **Sound and fast:** deterministic, per-chunk independent
    (`the_ground_cache_never_changes_a_chunk`, `generation_is_deterministic`);
    version 27, fingerprint pinned; the hidden-chunk shortcut and a dark
    lighting shortcut for mixed opaque chunks; 65% of buried chunks still
    uniform; world creation unchanged (the datum fills lazily). The cloud
    bench is within noise. **Met here; the owner's bench decides.**
11. **The owner's walk** — a canyon with the same beds on both walls, a
    fold belt's ridges, a shield, a coast of each kind. **To come.**

### For the walk

The readout names the province and the rock under the soil (with its
age); the P key's `VIEW` line, as always, lets any view be re-rendered.
Places to start, default world (seed `0x7e22ac0de`):

- **Mesas and a coal seam:** (43 151, 80, 18 383), looking west.
- **A shield and a fold belt:** the bottom section of
  `task3-sections-7e22ac0de.jpg`, (60 000, 150 000) → (120 000, 165 000).
- Anything cut deep: canyons, fjords, U-troughs show the beds in their
  walls; the mine in any hillside shows them underfoot.

Things to judge, each a number to change: the thickness of the cover
(`Params::cover_scale`), how often a shield shows (`shield_below`), the
coal and salt shares, the badlands' banding (only clastic beds), till's
and loess's reach (`TILL_FROM`, `LOESS_FROM`, `LOESS_ARIDITY`), and ice
(`ICE_ALPHA` 190, `ICE_FILTER` 3, ADR-0027).
