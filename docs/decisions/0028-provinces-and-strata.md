# ADR-0028: Provinces, ages and strata in structural coordinates

- **Status:** **Accepted (2026-12-16)** by the owner. Proposed (2026-12-08, milestone 16 tasks 3–5). To be
  accepted with the milestone's retrospective, after the owner's walk.
- **Context:** Milestone 16 gives the world rock (`docs/geology.md`
  §§5–9). ADR-0025 placed the terrain by a tectonic framework. Below the
  soil, though, every column is still one block, "stone", and
  `materials::MAX_PROFILE_DEPTH` keeps the soil profiles shallow so that
  stone stays uniform underground. The geology design has fixed what the
  rock must obey (§2, the checklist), where each rock belongs (§6, the
  provinces), the order of time (§7, the six ages) and how a column is
  computed (§8). What remains is how to compute it inside this engine's
  constraints:
  - every chunk generates alone, without its neighbours, and the LOD
    samples the same function (CLAUDE.md, ADR-0008, ADR-0018);
  - generation is deterministic on every machine, and tiles with the
    torus (ADR-0012);
  - underground chunks are the commonest in the stream, and uniform
    stone chunks have been nearly free (M12, CLAUDE.md lesson 6).

## Decision

### 1. A province for every column, from the framework

`Generator::geology(x, z)` names the column's province (`docs/geology.md`
§6: all fifteen) from its place in the tectonic framework:

| What the framework says near the column | Province |
|---|---|
| A collision, or a suture of the Orean or later | **Suture** along the line, **orogen core** to either side, **fold-and-thrust belt** across the rest of the belt, a **foreland basin** beyond it on the plate that went under |
| A continental arc, on its continent | **Continental arc** across the belt; a **foreland basin** behind it, inland |
| An island arc, on the plate above | **Island arc** |
| A Thalassian or older suture | **Old orogen**, as wide as its belt is strong; a Thalassian one has a **suture** strip of ophiolite down its line |
| A rift | **Rift**, its valley and shoulders |
| A plume (hotspot) under a continent | **Hotspot chain** over it; **flood basalt** along its track behind it, where the continent passed over it |
| A plume under ocean, or its track | **Hotspot chain** |
| Within reach of a coast with none of the above | **Passive margin**, on both sides of the shore |
| Continental interior | **Shield** where a craton's cover has been stripped (a noise field over the cratons); otherwise **platform**; an **intracratonic basin** where a slow sag field is deep |
| Oceanic, none of the above | **Ocean floor** |

The first row that applies wins; the table is ordered from the
strongest boundary to the quietest. Distances across a boundary are
moved by up to ~300 blocks by noise before they are compared, so
provinces interfinger at their edges instead of meeting at a line
(§8 step 1).

### 2. Ages and sequences, per continent

A province's story is a list of units, oldest at the bottom. Each unit
records its **rock**, its **age** (one of the six), the **environment**
it was laid down in (marine shelf, deep sea, swamp, desert, river,
lake, evaporite basin, volcanic, crystalline) and a nominal thickness.

The platform cover is the **continent's**: two to four Thalassian
sequences (sandstone → shale → limestone, Walther's order), a Rhexian
one (red sandstone, then chalk or limestone), built once per continent
from a hash of the seed and the continent. So the same beds are found
across a whole continent (§7, *Sequences*), and a player who learns
"the coal is under the grey shale" can use it a day's walk away. Each
sequence has a **paleoclimate**, humid or arid, from the same hash. A
humid one carries coal seams in its shale; an arid one carries gypsum
and rock salt instead. So coal is only ever in beds laid down in humid
latitudes, by construction (criterion 6).

Basins, forelands, fold belts and passive margins read the continent's
sequences and change their thickness (thicker toward a basin's centre,
a foreland's range, a margin's sea) or add their own units (flysch and
molasse, rift fill). Shields, cores and old orogens are basement:
gneiss, granite, schist, slate, quartzite, marble, greenstone with
banded iron, chosen by grade and by noise. Until milestone 17 a granite
body is a column-shaped blob, not a pluton with an aureole.

**Fossils** (§7): a unit of limestone, chalk, shale or coal of the
Thalassian or later, laid down in the sea or a swamp, is fossil-bearing
by a per-unit hash (about half of them). A Ferrian dolostone can be
stromatolitic. An Eoan unit never is.

### 3. Strata in structural coordinates

Beds are not draped over the ground (§8 step 2). Every unit's top and
base are measured down from a smooth **datum**, which is where the top
of the youngest bed lay before erosion:

- **The datum is the envelope of the base terrain.** On a lattice of
  nodes [`DATUM_SPACING`] (1 024) apart, each node holds the highest
  base surface (`Elevation::surface`, before erosion, rivers and
  landforms) in the kilometre round it. Between nodes the datum is
  blended smoothly. So it rises over ranges and sinks over basins, as
  uplift and subsidence carry beds. It knows nothing of the valleys, canyons
  and landforms cut later, so they cut into the beds, and the same bed
  is found on both walls. A node is computed the first time it is asked
  for and kept for the life of the generator (`OnceLock` per node). It
  is a pure function of the seed, so which chunk asked first changes
  nothing.
- **Structure bends the datum** by province (§8 step 3): a regional dip
  of a degree or two on platforms (a long-wavelength noise); a bowl in a
  basin; trains of folds 300–900 across in a fold-and-thrust belt, their
  axes parallel to the boundary (a periodic function of the distance
  across it); tilted fault blocks in a rift, each dropped up to 200
  against the next, every unit offset alike.
- **Units fill down from the datum** (§8 step 4), each with its
  thickness varying slowly by noise and by the province's own rule.
  Where the ground stands above the datum (the envelope is sampled, so
  this can happen on a narrow peak), the youngest unit continues up to
  it.
- **The floor** (§5): below the depth where rock flows, about 600 blocks
  under rifts, arcs and ocean, 1 000 under most ground and 1 400 under
  cratons, is one block, **plastic rock**. Nothing below it is
  generated in detail.

The periodic fold uses a smoothstep wave, not `sin`: `sin` is not
bit-exact across platforms' maths libraries, and generation must be
(ADR-0025's rule).

### 4. A column's stack is computed once

The column's units, as a short list of (bottom, rock) pairs, top
first, are computed once per block column. The chunk generator keeps
the 1 024 stacks of a chunk column with its ground (`GroundCache`), so
every chunk of the stack reads them. A chunk that meets no unit
boundary in any column is filled uniform without a per-block pass, as
stone was; a chunk that does is filled by runs down each column. Chalk
carries flint in nodule bands (a pure function of position), so a
chalk chunk is never uniform.

### 5. "Stone" becomes the rock

`materials::block_in` keeps its soil and water profiles and keeps
returning `STONE` where they end and where rock is bare (cliffs, peaks,
domes). The generator replaces every `STONE` it returns with the
column's rock at that height. So soil lies on the real bedrock, a cliff
shows the beds it cuts, and the profiles need no change. The LOD reads
the same function at a cell's sampled column, so a distant cliff is
its own rock's colour (§8, *The LOD*). The `stone` block stays in the
registry (it is in the frozen key table) and is no longer generated.

### 6. The blocks

Thirty-two blocks are added after the M14 table (ADR-0024), keyed:
conglomerate, siltstone, shale, limestone, dolostone, chalk, flint,
coal, rock salt, gypsum, banded iron, granite, gneiss, schist, slate,
quartzite, marble, greenstone, basalt, gabbro, peridotite, serpentinite,
chert, andesite, till, loess, plastic rock, and the fossil-bearing
limestone, chalk, shale and coal, and stromatolitic dolostone. Sandstone
and red sandstone are already there. All are opaque, solid cubes with
procedural tiles, like every block so far. Andesite is added for the
arcs, which otherwise have no rock of their own until milestone 17's
volcanoes.

### 7. Options

The province thresholds, cover thicknesses and floor depths are fields
of one `geology::Params` (default `Params::default()`), passed to the
generator like `tectonics::Params`. They are not yet recorded in
`world.meta`, as with tectonics: a setting added later records its
value there and passes it, and nothing else changes
(`docs/geology.md` §3, *World options*).

## Consequences

- **Every world changes.** `GENERATOR_VERSION` is bumped and the
  fingerprint re-pinned when chunks first carry rock (task 4). Saved
  worlds of version 25 are refused, as every version change has been.
- **Underground chunks are no longer all uniform.** Flat beds thicker
  than a chunk keep most of them uniform; folds, dips and thin seams do
  not. That cost is measured by `--bench` at task 4, against M15's close
  (criterion 10: within ~10%). The mesher's shortcut for a hidden uniform
  chunk becomes one for a hidden **fully opaque** chunk of any palette,
  so a buried mixed chunk still meshes to nothing for free.
- **The datum lattice is per-generator memory**: one `f32` per node,
  40 000 nodes in the default world, filled lazily. Each node costs 25
  base-surface samples.
- **Rock is not yet hardness.** Ridges are not yet made of harder rock
  than valleys; that is milestone 18. Until then the beds are a map laid
  under the landscape, not a cause of it.
- **Granite is a placeholder body** until milestone 17's intrusions.

## As built: task 4 (2026-12-08)

Sections 4 and 5 as written, `GENERATOR_VERSION` 26. The strata are
cached as decided (`ColumnGround::strata`, a `OnceLock` per chunk
column: 0.42 ms and ~115 KB a chunk column, ~30 MB with the cache
full). 65% of buried chunks near the
surface are still uniform. The mesher's shortcut is now "every block
type occludes", not "uniform", and the lighting gained the same palette
test (opaque, no emitter: dark). Because both read the palette, a
generated chunk with no air left is compacted, so air it was built from
does not linger there. Numbers in milestone 16's *Task 4 as built*.

## As built: task 5 (2026-12-08)

Section 5 completed, `GENERATOR_VERSION` 27. `materials::block_in`
still says "stone" where rock begins, but no profile keeps a stand-in
rock of its own (the sandstone under deserts and beaches is gone), and
the bands it gives dry cliffs and badlands are asked of the generator,
which bands only clastic beds. Two additions to the decision:

- **A dome is granite through**: §2's placeholder granite body is the
  inselbergs' and tors' (M15), down to a profile's depth under the
  dome's foot, instead of a skin over whatever bed it stands on.
- **The LOD shows beds on its walls**, not only its tops: each
  bare-rock cell carries up to eight beds below its top, and the LOD
  mesher cuts its walls at their boundaries.

Till and loess are the first Nivean (§7, age 6) cover: a subsoil, not
yet a mapped unit. Numbers in milestone 16's *Task 5 as built*.
