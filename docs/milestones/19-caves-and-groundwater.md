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
   retrospective draft.** **Built 2026-12-09 (version 41).**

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
  table; 45 shafts, each open to the sky — wrong: see *Task 6*, most
  were upside down and carved nothing); `caves_are_the_same_however_a_chunk_is_reached`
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

## Task 6 as built (2026-12-09, `GENERATOR_VERSION` 41)

- **`caves::Params`**: each kind's abundance (the share of cells with a
  node, the least cover, the shares of shafts and karst springs, tubes a
  shield and their skylights, shelters and their least riser), as
  `geology::Params` and `groundwater::Params` are. No terrain change.
- **Shafts were mostly upside down.** A shaft joined a cell's highest
  node to a doline nearby, but the ground at a doline is lower than at
  the node's own column, so the highest node often stood level with the
  doline's floor or above it: a shaft from y 20 "down" to y 10, carving
  nothing. Task 2's test looped from the shaft's floor up to the ground
  and so checked nothing for those, and its "45 shafts, each open" was
  45 shapes, not 45 shafts. Now a doline's shaft goes down to the
  highest of the cell's levels at least 4 blocks under its floor, and
  the test asserts that it does: 6 real shafts in task 2's 16 km²
  window, 7–11 blocks deep on that low pavement. The rest of the cells
  have no doline within reach (about nine in ten) or no level under it.
  The fingerprint now hashes three shafts.
- **No cave carves a hot spring's crust** (found by the full suite on
  version 40; *Task 5*).
- **The LOD** (criterion 7): `caves_in_the_lod_as_near` — at stride 1,
  over nodes holding doline shafts, rock shelters and tube skylights,
  the LOD's heights are the ground's at every column; full resolution
  differs only where a shaft, a spring's mouth, a shelter or a skylight
  opens at the ground (111 of 9 216 columns, 1.2%), never over a cave
  that is merely under it.
- **Lighting in caves** (criterion 8):
  `caves_are_dark_unless_open_whatever_arrives_first` (vox-app session):
  a real passage of the test world 256+ blocks under a mountain, with no
  opening within 24 blocks and the ground's chunks not resident, is dark
  at every air block near it in all four arrival orders, and the settled
  light is a fixed point; a rock shelter two blocks in from its face has
  skylight 12. With both sealed-cave rules broken (unknown columns open,
  no stack relight) it fails, as the dug-shaft test does.
- **Cost** (release, container, `generation_cost` and `creation_cost`,
  version 36 — M18's end — against 41 before the shaft fix, alternately,
  twice, best of five):
  - the surface chunks of a column: 2.51 → 2.68 ms, **+7%**;
  - a karst column, caves off → on: 4.48 → 4.79 ms, +7% where caves are
    (task 2's +22% was a single noisy run);
  - the LOD's ground at stride 2 / 16 / 128: +0% / +2% / +3%;
  - world creation, three seeds: 15.4 → 16.3 s mean, **+6%**.
  Within the ~15% and ~10% budgets. The shaft fix builds a few more
  capsules in a few karst cells and is not re-measured.


## The retrospective (draft, 2026-12-09)

**Not closed.** Every task is built and the automated criteria hold for
what was built; sea caves wait for cliffed coasts (the owner's word,
2026-12-09) and flood-basalt tubes are left out (likewise). The bench
that counts and the owner's walk (criterion 10) are his. This section
becomes the retrospective when he has walked version 41 or later.

### Task 6, the suite

The full suite passes on version 41: vox-core 311, vox-mesh 76,
vox-worldgen 187, vox-render 21, vox-app 21. `every_biome_in_every_world`
and `every_landform_in_every_world` pass (1 398 s, release).

### Criteria

1. **ADR first:** ADR-0031, written before task 1, with an *As built*
   for each task; the tunables are `groundwater::Params` and
   `caves::Params` (task 6). **Met, pending acceptance.**
2. **Instruments:** `cave_map` (every kind, by level), `water_table_map`
   (its own map rather than a layer of the bedrock map), caves and the
   water table in `cross_section`; the readout names solution caves with
   their part and level, lava tubes, rock shelters and contact springs,
   and the water table's depth. **Met** (no sea caves to name).
3. **The water table obeys the checklist:**
   `the_water_table_follows_the_ground`, two worlds: at the water's
   level wherever water stands, under the ground elsewhere, 12 blocks
   down under the lowest quarter of dry land and 163–176 under the
   highest, 0.19 of the way to the ground under aquifers against 0.45
   under aquitards. **Met** (two seeds, where the criterion says many).
4. **Caves need a reason:** `only_soluble_rock_takes_caves`,
   `caves_only_in_soluble_rock_and_water_only_below_the_table`,
   `lava_tubes_only_in_basalt_under_shields`,
   `rock_shelters_lie_under_caprock`. A shelter's caprock is relative
   (a bed at least twice as erodible under it), as ADR-0030's is, not an
   absolute "resistant bed". No chamber breakdown into the bed above is
   built in task 6; version 42 adds it (a chamber's fallen roof cuts
  any rock, as the criterion allows). **Met.**
5. **Caves are systems:** passages lie on the levels by construction
   (the present table and three former ones); level 0's nodes drain by
   spring passages to their base level; water only at or under the
   table, never over air (the test above); every doline shaft leads from
   the doline's floor down to a level (task 6 found most were upside
   down; the test now checks it). **Met.**
6. **Springs:** `karst_springs_open_on_valley_sides` (29 spring
   passages in a window, 18 open where a valley side cuts them);
   `contact_springs_sit_on_their_contact` (342 in 1 600 km², each on an
   aquitard under an aquifer within 6 blocks, on a valley side). A
   contact spring is fed by a perched table that the regional table does
   not know of, and where it stands its level is the table (ADR-0031,
   task 3). **Met, with that amendment.**
7. **Near and far agree:** `caves_in_the_lod_as_near`; the LOD stays a
   heightfield of `ground()` (ADR-0031 §7), and a pond's bed under a
   spring passage is kept (task 3). **Met.**
8. **The earlier milestones hold:** see *Task 6, the suite* below. Tests
   changed on purpose: `the_water_table_follows_the_ground` (the table is
   the sea's level under the sea, task 3) and
   `caves_only_in_soluble_rock_and_water_only_below_the_table` (shafts
   must go down, task 6). The lighting invariants hold in caves
   (`caves_are_dark_unless_open_whatever_arrives_first`). **Met.**
9. **Sound and fast:** `caves_are_the_same_however_a_chunk_is_reached`
   (a chunk alone, with its neighbours, and `block_at` agree);
   `GENERATOR_VERSION` 36 → 42, one a task (and the follow-up), each pinned. Chunk
   generation +7%, world creation +6%, the LOD +0–3% against M18
   (*Task 6*). `--bench` is the owner's. **Met but for the bench.**
10. **The owner's walk:** to come.

### For the walk

Default world (seed `0x7e22ac0de`); the readout names the cave and its
level. Heights are block y.

- **Down a shaft from a doline to the active level**: (147 827, 35 946),
  from y 13 to 2, level 0; (147 686, 36 077) and (147 629, 36 201)
  beside it. Shafts to level 1: (145 439, 36 002), 24 → 14;
  (146 835, 37 586). They are short (7–11 blocks): this is a low,
  glaciated limestone pavement, the gallery's karst window.
- **Along the active level to its spring**: the spring passages round
  (145 217, 9, 35 064), out to the river at (145 088, 35 264).
- **A dry upper level with a chamber**: level 2, a chamber 42 across at
  (148 573, 13, 38 440), 14 blocks under the ground.
- **A sump**: the active level under water at (147 902, 31, 35 085),
  (147 964, 29, 35 160).
- **A lava tube with a skylight**: on the coastal shield at
  (111 523, 8 272): skylights at (111 000, 8 348), y 277 → 268, and
  (110 892, 8 387); the gallery's section is along one.
- **A rock shelter**: (39 505, 82, 15 991) under a butte's cap (the
  gallery's section), (40 948, 115, 17 259) on the ridges below.
- **Contact springs**: (33 563, 140), pool at y 20; (35 618, 126),
  y 103; (36 409, 73), y 267.
- **A sea cave**: not built.

### What it carries forward

- **Sea caves**, after cliffed coasts (owner, 2026-12-09): the coasts are
  graded to the sea, 96% of shores no more than a block above it 8
  blocks inland.
- **Tubes in flood basalts**: left out (owner); the world's are old and
  buried.
- **Contact springs are pools only**: the perched aquifer behind one
  holds no water in the rock, so digging behind a spring finds dry
  stone. Wells and wet rock are phase 2's (groundwater that moves is a
  non-goal here).
- **Shafts are few where dolines are few**: one in about 3 km² on the
  pavement. Dolines decide them; more shafts means more dolines, or
  shafts that open without one (a pothole in bare rock), which is a
  choice to make on the walk.
- **No decoration** (stalactites wait for block shapes). Thin chamber
  roofs now fall in (*Follow-up*, version 42).
- **The test windows are the default world's**; the cave map over other
  seeds is a look worth taking before the walk closes it.

## Follow-up: thin roofs fall in (2026-12-09, `GENERATOR_VERSION` 42)

At the owner's word (2026-12-09), after the shaft section showed a
chamber under 2 blocks of roof: a chamber is 16–52 across and its node
keeps only 12 blocks of cover, so a big one can eat nearly all of it.
On Earth that roof falls in.

- **A chamber under less than 6 blocks of roof has fallen in**
  (`Caves::collapse`): a vertical throat of 0.8 of its radius (at most
  12) from the chamber up through every bed and the soil to the sky, so
  an overhanging rim is left as a cenote's is; it is a collapse doline,
  and a cenote where the chamber floods under the water table. The
  fallen rock is a **breakdown** heap on the chamber's floor, 0.75 of
  its radius across and 0.7 of its half-height high, which no shape
  carves (`caves::carved`, used by the chunks, `block_at` and
  `cross_section`).
- A collapse cuts any rock, as criterion 4 allows; every other cave
  still cuts only its own.
- Default world, the karst window of task 2: 1 of 33 chambers has
  fallen in. Test: `thin_roofs_fall_in` (every chamber keeps 6 blocks
  of roof or is open from its middle to the sky with breakdown on its
  floor; it failed on version 41). The soluble-rock test allows a
  collapse's throat; the LOD test counts it among the entrances. The
  fingerprint hashes one.
- The readout says "solution cave: collapse doline"; `cave_map` draws
  it white with the shafts.
- **The LOD**: a throat is up to 24 across, larger than a shaft but
  still a few pixels where the LOD draws it; the LOD keeps the ground
  over it (ADR-0031 §7), as for every entrance.

- **The full suite passes on version 42**: clippy clean, vox-core 311,
  vox-mesh 76, vox-worldgen 188, vox-render 21 and vox-app 21 (release,
  2026-12-09); every biome and every landform in every world (run with
  M20 task 1's ore code compiled in, which changes neither).
