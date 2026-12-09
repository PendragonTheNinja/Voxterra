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
   in the chunks. One generator version.
3. **Springs**: karst springs where active levels meet valleys, contact
   springs along aquifer outcrops. One generator version.
4. **Lava tubes.** One generator version.
5. **Sea caves and rock shelters.** One generator version.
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
