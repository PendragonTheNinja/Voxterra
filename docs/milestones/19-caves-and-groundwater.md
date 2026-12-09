# Milestone 19 — Caves and Groundwater

**Goal:** the ground has an inside. Water soaks into it, stands in it at
a water table that the rivers and lakes are the outcrop of, and comes
out again at springs. Where the rock dissolves, that water has made
caves. A caver should be able to read a system as on Earth: the shafts
come down from the sinkholes, the big passage runs along an old water
table, a lower one is flooded, and the stream comes out at the spring
below in the valley. Lava tubes run under young basalt, sea caves are cut
at the foot of rocky coasts, and rock shelters are worn under caprock.
Nowhere else is there a cave: a tunnel in granite is one the player dug.

The fourth of the five geology milestones. The design is
`docs/geology.md` §11 (*Caves*) and §12 (*Water underground*), and the
checklist entry *Caves need a reason* (§2); read them first. The owner
decided caves come only from Earth's processes (2026-11-10: "let's go
with realistic"), with each kind its own process and its own abundance,
so an unrealistic *extra caves* kind can be added later without touching
the rest. M18 made karst at the surface (ADR-0030 §5) and left where its
water goes to this milestone. The decisions are ADR-0031.

**Status: spec written 2026-12-09** (the owner, 2026-12-08: "Let's do
all of the geology milestones and then I will give you some benches and
tests"). Built in task order below; each task is committed when it is
done, and the owner's walk and bench close it with M16's to M18's.

## Why this milestone exists

After M18 the world is solid below its surface:

- **There are no caves.** The checklist's hardest line (`docs/geology.md`
  §11): in most voxel games caves are noise in every rock; on Earth they
  are in a few rocks, for a few reasons, and a caver can say why each one
  is where it is. Ours has none at all.
- **Karst has no inside.** M18's dolines are hollows that go nowhere,
  and karst rivers flow on the surface over rock that should swallow
  them.
- **There is no groundwater.** The water table that M14's rivers and
  lakes are the outcrop of does not exist; nothing says where a well
  would strike water, where a hillside spring rises or why a valley in
  limestone is dry.
- **Every block is under a sky or under rock.** The terrain is a
  heightfield. Nothing overhangs, so the LOD's heightfields have been
  exactly right; the first cave changes that, and `docs/vision.md` §10.1
  asks for an ADR before the first overhang ships.

## What it builds

- **The water table** for every column: a subdued copy of the ground,
  meeting it at the network's rivers, lakes and sea, lower and flatter
  under permeable rock than under tight rock. Aquifers and aquitards by
  rock, from a permeability in the rock catalogue.
- **Solution caves** in limestone, dolostone, marble, gypsum and salt
  where water reaches them: systems of passages on a lattice of nodes,
  each system draining to a spring at the network's present base level.
  **Levels**: gently sloping passages along the present water table and
  along two or three former ones above it (old base levels the valley
  has cut below); **shafts and canyons** joining doline floors to the
  levels below them; **chambers** where passages meet. Below the present
  water table the passages are flooded (sumps); a stream runs on the
  floor of the level at the water table. Entrances are where a passage
  meets the ground: collapsed dolines, shafts and springs.
- **Springs**: karst springs where a system's active level reaches a
  valley side (a stream comes out of the hill); contact springs along the
  outcrop of an aquifer resting on an aquitard, cut by a valley side.
  M17's hot springs stay as they are.
- **Lava tubes** under young basalt: on M17's volcanoes' flanks and in
  flood basalts, tunnels a few blocks under the ground running downslope,
  a few with collapsed skylights.
- **Sea caves and rock shelters** (the near-surface 3D pass): short
  caves cut at sea level into rocky coasts, widening seaward; shallow
  overhangs where a soft bed is worn back under a hard one in a cliff
  (M18's caprock and bench risers).
- **Instruments**: a cave map (passages in plan, coloured by level and by
  flooded or dry), the water table on the bedrock map, caves in the
  cross-section, and the readout naming a cave's kind, its level and
  whether a column is above or below the water table.

## Acceptance criteria

1. **ADR first**: ADR-0031 — the water table, the cave processes and
   their geometry, how a chunk finds the caves that cross it without its
   neighbours, water in caves, and what the LOD does with a world that
   overhangs. Every tunable a field of a `Params`.
2. **Instruments**: the cave map; the water table on the bedrock map;
   caves in `cross_section`; the readout names the cave kind (solution
   cave, lava tube, sea cave, rock shelter), the level, and the water
   table's depth.
3. **The water table obeys the checklist**, as tests over many seeds: it
   is never above the ground except where water stands; it meets the
   ground at rivers, lakes and the sea; it lies deeper below ridges than
   below valleys, and flatter under permeable rock than under tight rock.
4. **Caves need a reason**: every carved block of a solution cave is in
   soluble rock (or a chamber's collapse in the bed above it); every lava
   tube block in basalt under a volcano's flank or a flood basalt; every
   sea cave at sea level at a rocky coast; every rock shelter under a
   resistant bed. No cave in any other rock.
5. **Caves are systems, as Earth's are**: solution passages cluster at
   the levels (most passage length within a few blocks of the present or
   a former water table); every system drains toward its spring, which
   lies at the present base level beside a river or the sea; passages
   below the present water table are full of water and none above it
   holds water standing over air; a shaft leads from its doline's floor
   down to the level it was cut to.
6. **Springs**: every karst spring is where a system's active level meets
   a valley side; contact springs lie on an aquifer's outcrop over an
   aquitard; no spring stands above the water table.
7. **Near and far agree**: the LOD is unchanged by caves and overhangs
   (ADR-0031); a cave never makes a hole in the LOD, and full resolution
   and the LOD meet at the same ground where they meet.
8. **The earlier milestones still hold**: every biome and every landform
   in every world; every M14 water test; every geology test, updated only
   where this milestone changes them on purpose (listed in the
   retrospective). The lighting invariants hold in caves: a sealed cave is
   dark, an entrance lets light in only through itself (the session's
   tests, with a cave in them).
9. **Sound and fast**: determinism and per-chunk independence (any chunk
   generated alone carves the same caves as when its neighbours exist);
   `GENERATOR_VERSION` bumped and the fingerprint re-pinned at every
   terrain change; chunk generation within ~15% of M18's (the cave query
   is per chunk, not per block, where no cave can be); world creation
   within ~10%; `--bench` within ~10%.
10. **The owner's walk** — down a shaft from a doline to the active
    level, along it to the spring, out into the valley; a dry upper level
    with its chambers; a sump; a lava tube with a skylight; a sea cave;
    a rock shelter in a canyon wall — and a retrospective with maps and
    sections.

## Tasks (in order)

0. **This spec and ADR-0031.**
1. **The water table and aquifers**: each rock's permeability; the water
   table field from the network; its readout and map. No terrain change. **Built
   2026-12-09.**
2. **Solution caves**: the node lattice, levels, passages, shafts and
   chambers; flooded below the water table; entrances at dolines; carved
   in the chunks. One generator version. **Built 2026-12-09 (version
   37).**
3. **Springs**: karst springs where active levels meet valleys, contact
   springs along aquifer outcrops. One generator version. **Built
   2026-12-09 (version 38).**
4. **Lava tubes.** One generator version. **Built 2026-12-09 (version
   39).**
5. **Sea caves and rock shelters.** One generator version. **Rock
   shelters built 2026-12-09 (version 40); sea caves deferred** (below).
6. **Every world, the LOD, the lighting in caves, the gallery, the
   retrospective draft.**

## Non-goals

- **Cave decoration.** Stalactites, stalagmites and straws need block
  shapes (the slopes milestone); flowstone and gypsum crystals wait with
  them so the decoration is designed once.
- **Talus, fissure and glacier caves.** Small, and in the case of glacier
  caves, there are no glacier bodies yet to hold them.
- **Groundwater that moves.** The water table is a field generated with
  the world; water in caves is still water, as the sea and lakes are.
  Flowing water is phase 2's (vision §1.3).
- **Flooding when the player digs below the water table** (a toggle with
  the mining work in phase 2, `docs/geology.md` §12).
- **Sinking rivers and dry valleys at the surface.** The network keeps
  carrying karst rivers on the surface; the caves carry their own
  streams. Re-routing the network into the ground changes M14 and is
  left for a later look.
- **Arches, stacks and overhangs from noise.** The near-surface 3D pass
  is only sea caves and rock shelters; noise overhangs are the *extra
  caves* kind of world option, off by default and not built here.
- **Ore in caves** (Mississippi-Valley lead-zinc in old solution
  collapse): milestone 20.

## Risks

- **Chunk generation gets slower.** Every chunk that could hold a cave
  asks the cave lattice; a deep stone chunk that was one `rock_chunk`
  call becomes a carve. The cave lattice must reject a chunk in a few
  comparisons where no soluble rock, basalt or rocky coast is within its
  reach, and carve only blocks inside a passage's bounds. Measured.
- **The first overhang.** Every system downstream of generation has
  assumed nothing overhangs: the LOD, the skylight heightmap's fast path,
  `surface_height`. The lighting invariants were written for this
  (skylight is 3D propagation; heightmaps are hints), but caves are their
  first real test at scale. The session's tests get a cave.
- **Water in caves.** A flooded passage beside a dry one would show
  water standing on air. Water is decided per column, by the water table
  (ADR-0031 §4), so no column holds water over air; the test is
  criterion 5's.
- **Too few caves, or too many.** Systems are where the rock and water
  are; with limestone a fifth of sedimentary rock, most regions should
  have caving country within a walk (`docs/geology.md` §11). The cave map
  over every world shows whether that holds.

## Task 1 as built (2026-12-09, no terrain change)

- **Permeability** (`groundwater::permeable`): aquifers are sandstone,
  conglomerate, the carbonates and chalk, travertine, basalt and the
  loose volcanic rocks, and sand, gravel and till; every other rock holds
  water up.
- **Base levels**: each network cell's, found at first use by following
  receivers to the first river of 1 m³/s, lake or sea (its water level),
  or the cell where the flow ends (a closed basin's floor).
- **The table** is the base level plus a rise of 0.15 (aquifer) or 0.55
  (aquitard) of the height from it to the network's ground, blended
  between cell centres, the rise set by the rock at each cell centre's
  ground (asked once per cell, on demand: no cost at world creation);
  held a block under the column's ground, and at the water's own level
  where water stands. `Generator::water_table`.
- `the_water_table_follows_the_ground` (criterion 3, two worlds):
  the table is the water's level wherever water stands and under the
  ground elsewhere; 12 blocks down under the lowest quarter of dry land
  and 163–176 under the highest; up 0.19 of the way to the ground under
  aquifers against 0.45 under aquitards.
- Instruments: the readout's "water table N down"; `water_table_map`
  (gallery `task1-*`). Default world, dry land: depth quartiles 21 / 39 /
  68, 95th percentile 239.

## Task 2 as built (2026-12-09, `GENERATOR_VERSION` 37)

- **The lattice** (`caves.rs`): 96-block cells, each with one jittered
  column where its nodes stand, one per level. Level 0 is the present
  water table at that column; levels 1–3 stand a quarter, half and three
  quarters of the way from it up to the ground. A node is kept in half
  the cells where the rock at its height is soluble, at least 12 blocks
  are over it and the column is wet enough (rain 0.6–1.6 over the
  aridity threshold, as dolines read it).
- **Passages** join a node to the same level's node in a neighbouring
  cell: straight neighbours in half the cases, diagonals in 18%, so
  systems branch rather than grid. Each is two capsules bent from the
  straight line by up to 22% of its length, 2.6–12 wide, half to nine
  tenths as high as wide, the floor a block under the level so level 0
  carries a stream. **Climbs** join two levels in 40% of the cells with
  both. **Chambers** open where three or more passages meet, 16–52
  across and a third as high (ADR-0031 §3 said up to 80 across). **Shafts** join half the cells' highest
  node to the centre of a doline or uvala above, 2.6–5.2 wide, only where
  every bed from the level up to the ground is soluble, so every shaft
  opens.
- **Carving**: a block is cave only inside a shape, in soluble rock and
  under the ground; it is water at or below the column's water table,
  air above (ADR-0031 §4). No breakdown into the bed over a chamber yet.
- **A chunk alone**: the shapes near a chunk column are built once and
  kept with its ground (`ColumnGround`), from the cells within reach; a
  column with no soluble rock in the 400 blocks under its ground asks
  nothing. `generate_chunk` is the uncarved chunk and then the carve;
  `block_at` carves too.
- **Density**: a first version cut about 6 km of passage a square
  kilometre of cavernous limestone, which made the rock a sponge; now
  about 2.6.
- Tests: `capsules_hold_what_they_should`, `only_soluble_rock_takes_caves`
  (unit); `caves_only_in_soluble_rock_and_water_only_below_the_table`
  (a window of the default world's karst: 94 000 air and 18 000 water
  blocks carved, every one in soluble rock, water only at or under the
  table; 45 shafts, each open to the sky); `caves_are_the_same_however_a_chunk_is_reached`
  (criterion 9: a chunk alone and with its neighbours, and `block_at`,
  agree). The fingerprint hashes twelve chunks through caves.
- Instruments: `cave_map` (plan, coloured by level, water blue);
  `cross_section` draws caves (air dark, water blue) and the water table
  (cyan); the readout's "solution cave: passage, level 1".
- **The LOD is unchanged** (ADR-0031 §7): caves do not touch `ground()`.
- Cost (release, container, `generation_cost`): the surface chunks of a
  block of karst country 5.3 ms a chunk column uncarved, 6.5 carved
  (+22% where caves are); across the default probe's scattered columns
  2.87 → 3.10 ms (+8%, the run also holding task 3's springs). World
  creation is unchanged: the lattice is read per chunk.
- The full suite ran with task 3 (version 38), below.
- **Not yet**: the tunables are constants in `caves.rs`, not a `Params`
  (criterion 1); task 6 moves them.

## Task 3 as built (2026-12-09, `GENERATOR_VERSION` 38)

- **Karst springs**: half the present level's nodes whose outlet (the
  river of 1 m³/s, lake or sea that sets their base level,
  `WaterTable::outlet`) lies 8–320 blocks off get a passage of their own
  to it: two bent capsules 3–6 wide, falling from the node to the
  outlet's level, carved like every passage only in soluble rock and
  under the ground. Where a valley side cuts it, it opens: the stream
  comes out of the hill at the water table. Their cells are looked at
  over a wider ring than passages', cheaply first (a hash, then the
  outlet's place), so only those that can reach a chunk build their
  nodes. Readout: "solution cave: spring passage".
- **Contact springs**: a 160-block lattice, one candidate site a cell.
  A site flows where its pool and rim (1.5–3 radius, plus 1.5) are dry
  land in a wet climate (rain over the aridity threshold), the rim
  climbs 3 or more (a valley side), and the bed under the pool is an
  aquitard with an aquifer resting on it within 6 blocks above, read in
  the rim's highest column. The pool is cut a block deep at the lowest
  ground of pool and rim, so the rim holds it on every side; it is water
  of the same kind as M17's hot springs (`Body::Spring`). Readout:
  "contact spring".
- **A departure from ADR-0031 §5 and criterion 6's wording**: a contact
  spring is fed by a *perched* table, the aquifer's own water held up by
  the aquitard, which the regional table of task 1 does not hold (it is
  a smooth field, 20–70 blocks down under most valley sides). Required to
  stand within 3 blocks of the regional table, 11 sites in 1 600 km²
  flowed. The spring's pool sets the table where it stands, as every
  water body does, so no spring stands above the table at its own
  column; the ADR's *As built* says so.
- Default world, 40 × 40 km: 342 contact springs (one in about 5 km²);
  a 4 km karst window: 29 spring passages, 18 of them open.
- Tests: `karst_springs_open_on_valley_sides` (every open mouth below
  the hill over its node and within its passage, its water at the table;
  at least 5 open), `contact_springs_sit_on_their_contact` (every pool a
  block deep, held on every side, the table at its level, an aquitard
  floor under an aquifer; at least 100). The fingerprint hashes spring
  passages and four contact springs' columns; it was checked to change
  when the pools do.
- Instruments: `cave_map` draws spring passages cyan and contact
  springs as magenta squares.
- **Found by the full suite** (the first with caves in it, so task 2's
  too):
  - `lod_surface_matches_full_resolution_in_every_biome`: a spring
    passage ending under a pond carved the pond bed's top block, so full
    resolution's bed stood a block under the LOD's. Under standing water
    (a river, lake, spring or the sea) a cave now leaves the bed's top
    block: the passage meets the water as a sump under it.
  - `the_water_table_follows_the_ground` (task 1's test) still expected
    the table under the seabed; task 2 made it the sea's level, where the
    water stands. The test now says so (changed on purpose).

## Task 4 as built (2026-12-09, `GENERATOR_VERSION` 39)

- **Lava tubes** (`Caves::tubes_near`): two to five under each basalt
  shield (M17's ocean islands and hotspot shields), each starting just
  outside the summit crater and running down the flank to 40–80% of the
  radius in 24 straight segments. Its heading wanders (up to 0.35 rad a
  segment) and is pulled back toward straight down the slope; it ends
  where the ground stops falling or reaches the sea. Each node lies 1–8
  blocks of roof under the ground; the tube is 3–9 wide and 0.7 as high.
  At a fifth of the nodes the roof has fallen in: a skylight, a short
  shaft of the tube's width (at most 5) up through the ground.
- **Carved only in basalt** (`caves::carves`): a tube that leaves the
  pile, or meets a scoria parting, stops there. Water below the table as
  in every cave (the table is far below on a shield's flanks).
- A chunk column asks for tubes only where a volcano reaches it
  (`near_volcano`, the lattice scan M17's cones use), so nothing else
  pays for them.
- Default world: three shields on land tested, 275 tube segments, 29 910
  blocks carved, 231 of them open to the sky.
- Test: `lava_tubes_only_in_basalt_under_shields` (criterion 4). The
  fingerprint hashes six chunks along tubes; checked to change with their
  cover.
- Instruments: `cave_map` and `cross_section` draw tubes; the readout
  says "lava tube".
- **Not built: tubes in flood basalts.** Criterion 4 allows them and the
  spec's *What it builds* names them; a flood-basalt province's plains
  have no summit to flow from, and need a lattice of their own. **Owner,
  2026-12-09: left out.** The world's flood basalts are old (Rhexian)
  and mostly buried, and tubes that old are collapsed or filled on Earth.
- Two first versions, caught on the cave map: tubes turned about the
  summit rather than along their own heading, so each turn at a
  kilometre out jumped a hundred blocks sideways (zigzags); and tubes ran
  on from the summit onto higher land beside the shield, uphill.

## Task 5 as built (2026-12-09, `GENERATOR_VERSION` 40)

- **Rock shelters** (`Caves::shelters_near`): a site in each 40-block
  cell; where the ground 5 blocks uphill (the steepest of eight
  directions) rises at least 6, the riser is read for a contact: a bed at
  least twice as erodible as the one on it, between 3 blocks above the
  foot and the top. The hollow is a horizontal capsule along the face,
  under the contact, 3 blocks deep into the soft bed, 1.5–2.5 high and
  8–22 long. It carves only rock softer than ADR-0030's resistant beds
  and harder than loose sediment (`carves`), so the caprock stays as its
  roof.
- The caprock is **relative**, as ADR-0030's is: an absolute rule (a
  resistant bed over a soft one) found a handful in the default world,
  since most risers are sandstone on shale or limestone on marl.
- A chunk column asks for shelters only where its own relief is 4 blocks
  or more, so flat land pays nothing.
- No cave carves a hot spring's crust (M17's travertine and sinter):
  the deposit is laid on the ground after the rock was cut. Found by
  `hot_springs_hold_their_water`, where a shelter placed from the beds
  under an apron had hollowed its top.
- Default world: 115 shelters in three 4 km windows (48 km²), every one
  carving its middle chunk, 112 open at the face.
- Test: `rock_shelters_lie_under_caprock` (criterion 4). The fingerprint
  hashes six chunks at shelters; checked to change with their depth.
- Instruments: `cave_map` draws shelters yellow; `cross_section` cuts
  them; the readout says "rock shelter".
- **Not built: sea caves.** The coasts have no cliffs to cut them in:
  M14/M15's coasts are graded to the sea, and 96% of shore columns stand
  no more than 1 block above the sea 8 blocks inland. A sea cave there
  would be a hole in the beach. They need rocky, cliffed coasts first,
  which belongs with the coastal landforms (carried forward). **Owner,
  2026-12-09: cliffed coasts come before sea caves.**
- Owner, 2026-12-09, on chunk generation's cost (~29% over M17 after
  M18): acceptable for now; further optimisation later.

