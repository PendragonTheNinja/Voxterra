# ADR-0031: Caves and groundwater — the water table, caves by process, and the first overhangs

- **Status:** **Accepted (2026-12-16)** by the owner. Proposed (2026-12-09, milestone 19). To be accepted with the
  milestone's retrospective, after the owner's walk.
- **Context:** Below its surface the world is solid rock in beds
  (ADR-0028), heated and intruded (ADR-0029), shaped at the top by its
  rock (ADR-0030). `docs/geology.md` §11 and §12 ask for caves only where
  Earth makes them — solution caves in soluble rock along old and present
  water tables, lava tubes in young basalt, sea caves at rocky coasts,
  rock shelters under caprock — and a water table that M14's network is
  the outcrop of. The owner decided caves are realistic only, each kind
  its own process with its own abundance, an unrealistic kind left
  possible as one more process (2026-11-10). The constraints: every chunk
  generates alone, deterministically, tiling with the torus; the LOD
  samples `ground()` (ADR-0008, ADR-0014); lighting is true 3D
  propagation with heightmaps as hints only (CLAUDE.md's invariants);
  chunk generation and world creation stay within budget. `docs/vision.md`
  §10.1 asks for a decision on the LOD before the first overhang.

## Decision

### 1. Permeability

Every rock gets a permeability class in the catalogue beside its
erodibility (ADR-0030 §1): **aquifer** (sandstone, conglomerate, loose
gravel and sand, fractured limestone and dolostone, basalt) or
**aquitard** (shale, mudstone, clay, salt, slate, and the unfractured
crystalline rocks: granite, gneiss, schist, quartzite, marble). Marble is
soluble but tight: it holds caves only where they are already open, so it
takes caves (§3) and is an aquitard for the water table.

### 2. The water table

A field generated with the world, sampled per column:

- **Base level.** Each network cell's *base level* is the water level of
  the first river (discharge over a threshold), lake or sea its flow
  reaches downstream, found once per cell at world creation by following
  receivers. It is the level groundwater under that cell drains to.
- **The table** at a column is `base + f · (ground − base)`, where
  `ground` is the network cell's height (the eroded ground, smooth at
  the cell's scale), bilinearly blended between cell centres, and `f`
  the *rise* of the rock at the column's ground: low under aquifers
  (water drains freely and the table is flat), high under aquitards
  (water is held up toward the ground). It is clamped one block below the
  column's ground except where water stands, where it is that water's
  level.

So the table meets the ground at rivers, lakes and the sea, lies deep
under ridges and shallow under valleys, and is near-flat under karst.

### 3. Solution caves

In limestone, dolostone, marble, gypsum and salt:

- **Levels.** Level 0 is the present water table. Levels 1–3 are former
  ones: the table as it stood when the valley was shallower, at shares of
  the height between the base level and the ground (from about a quarter
  to three quarters of the way up), each smooth so its passages slope
  gently toward the spring.
- **Nodes and passages.** A lattice of cells (about 96 blocks) holds at
  most one node per level per cell, jittered, kept where the rock at the
  node's level is soluble and where water reaches it (the column's
  wetness, as dolines read it). A passage joins a node to the node of the
  same level in a neighbouring cell when both exist, by a hashed choice
  of which neighbours, so systems are branching networks rather than a
  grid. A passage is a chain of capsules wobbled by noise, 2–15 wide and
  flatter than wide at its level (a phreatic tube is round, a vadose
  canyon tall and narrow: below level 0 round, above it taller).
- **Chambers** where three or more passages meet: an ellipsoid up to 80
  across and a third as high.
- **Shafts** join a doline's floor (M18's dolines, ADR-0030 §5) to the
  highest level below it, in some dolines: the entrances.
- **Carving.** A block is carved only if it lies in a passage, chamber
  or shaft *and* its rock is soluble, so passages follow the beds and
  stop at an insoluble one; a chamber may also take the bed directly
  above its soluble roof (breakdown).

### 4. Water in caves

A carved block is water if it lies at or below the water table at its
own column, and air above it. Because the table is one height per column,
no column holds water over air; water may stand beside air where the
table steps by a block between columns, as a stream's riffle does. Level
0 holds the stream; the levels below the table are flooded (sumps).

### 5. The other kinds

- **Lava tubes**: per volcano of M17 with basalt flows, a few tubes from
  near the crater down its flank, a chain of capsules 3–10 wide following
  the ground a few blocks under it, in the volcanic pile only; skylights
  where the hashed roof is thinnest.
- **Sea caves**: at rocky coasts, short tunnels at sea level into the
  cliff, widening seaward, a share of the coast's cells.
- **Rock shelters**: where a hard bed lies over a soft one in a steep
  slope (M18's caprock and bench risers), a notch a few blocks deep in
  the soft bed under the hard bed's base, along the cliff.

Each kind has its own abundance in `Params` (the world options of
`docs/geology.md` §3); an *extra caves* kind would be one more process.

### 6. How a chunk finds its caves

Every cave is a set of shapes from lattices and the stage-1 fields, so a
chunk asks only the cells within a passage's reach of it, and a chunk
generated alone carves exactly what it would with its neighbours. The
quick rejection: a chunk wholly above the ground or wholly below the
lowest level less the largest radius of every column has no solution
cave, and most deep rock and sky chunks never ask the lattice. Nodes are
built per chunk column and kept with its ground cache, as strata are.

### 7. The LOD and overhangs

**The LOD stays a heightfield of `ground()`, the top surface, and caves
never change `ground()`.** A cave is under the ground; its entrances
(shafts, collapsed dolines, sea caves, shelters) are holes and notches a
few blocks across, smaller than the LOD's finest cell, and they are
inside full resolution wherever they can be seen as holes. So nothing
the LOD draws is wrong by more than the size of an entrance, and the
rule that LOD never draws where full resolution does (ADR-0011) is
untouched. The heightfields-with-a-second-surface or voxel-LOD options
of `docs/vision.md` §10.1 are for overhangs larger than an entrance
(noise overhangs, arches), which are not built.

Lighting needs nothing new: a cave is enclosed air, lit by propagation
through its entrances; the skylight heightmap is the highest opaque
block, a hint, and the session's tests check it with a cave.

## Consequences

- The ground has an inside, and karst country has its caves.
- `surface_height` and `ground()` remain the top surface; anything that
  needs "the first solid block below a point" (spawn placement, the
  player standing on a shaft's edge) must ask the chunk, not the
  heightfield. Checked in task 2.
- Chunk generation does more work underground; §6 keeps it to the chunks
  that can hold a cave.
- A world's caves depend on its network (the base levels) and its strata
  (the soluble beds), so any change to either moves the caves.
- Generator versions bump at tasks 2–5.

## Alternatives considered

- **Noise caves (3D Perlin worms or cheese).** The usual voxel cave.
  Rejected by the owner's decision: caves in every rock, for no reason,
  are what the checklist forbids.
- **A cave simulation at world creation** (dissolve along a flow graph
  through the rock in 3D). Truer, and the systems would be connected by
  construction, but it is a 3D field at world creation over the whole
  torus: memory and time far over budget. The lattice gives the same
  reading (levels, shafts, drainage to springs) from fields the world
  already has.
- **Water decided per passage** (a passage is flooded or dry as a
  whole). Leaves a flooded passage's water beside, or over, a dry one at
  junctions; per-column water, from the table, cannot stand over air.
- **A second LOD surface for caves.** Nothing to see at the distances
  the LOD draws.

## As built: task 1 (2026-12-09)

As §1–2, with the rise 0.15 under an aquifer and 0.55 under an
aquitard, set per network cell by the rock at its centre's ground and
blended between cells. No terrain change.

## As built: task 2 (2026-12-09, version 37)

As §3–4 and §6, with these numbers: cells of 96 blocks; a node kept in
half the cells where the rock at its height is soluble, 12 blocks are
over it and the ground is wet (rain 0.6–1.6 over the aridity threshold);
passages 2.6–12 wide; chambers 16–52 across (§3 said up to 80); shafts
only where every bed from the level to the doline's floor is soluble.
No breakdown into the bed above a chamber yet. The tunables are
constants in `caves.rs`, not yet a `Params`. §6's quick rejection is per
chunk column: no soluble rock within 400 blocks under any of its
columns' ground. The consequence "spawn placement must ask the chunk"
was not checked: nothing yet places a player by the ground under a
point but the bench's fixed sites, and there is no fall damage.

## As built: task 3 (2026-12-09, version 38), amending §5

- **Karst springs** as §5 implies and the milestone spec asks: a
  passage from a node of the present level to the cell of the river,
  lake or sea that sets its base level, within 320 blocks, for half the
  nodes; it opens where a valley side cuts it.
- **Contact springs are fed by a perched table**, not the regional one.
  §2's table is a smooth field, tens of blocks down under most valley
  sides; requiring it at a contact spring's pool left 11 springs in
  1 600 km². A spring flows where an aquifer rests on an aquitard on a
  valley side in a wet climate; its pool (a block deep, held by its rim
  on every side) sets the table at its own columns, as every water body
  does. Criterion 6's "no spring stands above the water table" holds in
  that sense: at no column is the table below the water standing there.

## As built: task 4 (2026-12-09, version 39)

As §5 for shields: two to five tubes a basalt shield, from the summit
down the flank in segments whose heading wanders and is pulled downslope,
ending where the ground stops falling or at the sea, 1–8 blocks under the
ground, 3–9 wide; carved only in basalt. Skylights are not where the
roof happens to be thinnest but explicit: at a fifth of the nodes a short
shaft up through the roof, so each tube has some. Flood basalts' tubes
are not built yet.

## As built: task 5 (2026-12-09, version 40)

Rock shelters as §5, with the caprock relative (a bed at least twice as
erodible under it, as ADR-0030's caprock): a hollow 3 deep, 1.5–2.5 high
and 8–22 long along a riser at least 6 high, under the contact, carved
only in the soft bed. About 2.4 a square kilometre in the windows
tested. Sea caves are not built: the coasts are graded to the sea, with
no cliff to cut, so they wait for cliffed coasts.


## As built: task 6 (2026-12-09, version 41), amending §3

The tunables are `caves::Params` (each kind's abundance) beside
`groundwater::Params`. §3's shafts "from the highest node up to a doline"
are amended: a doline's shaft goes down to the highest of its cell's
levels at least 4 blocks under the doline's floor, since the ground at a
doline is lower than at the node's own column and the highest node often
stood above it (version 40's shafts were mostly upside down and carved
nothing). No cave carves a hot spring's crust. §7 holds as written: at
stride 1 the LOD's heights are the ground's over every kind of entrance,
and full resolution differs from them at 1.2% of the columns there, all
entrances. The session's lighting test has a real cave in it.

## As built: follow-up (2026-12-09, version 42), amending §3 and §7

A chamber under less than 6 blocks of roof has fallen in: a throat of
0.8 of its radius (at most 12) cuts every bed and the soil up to the
sky, a collapse doline or a cenote, and a breakdown heap that nothing
carves lies on the chamber's floor. §7's "entrances smaller than the
LOD's finest cell" is amended to "a few blocks to 24 across": the LOD
keeps the ground over a collapse as over any entrance, and full
resolution draws the hole wherever it is near enough to see as one.

