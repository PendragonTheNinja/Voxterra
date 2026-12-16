# ADR-0032: Mineral systems — ore as blocks in their host, deposits by process, placers down the network

**Status:** **Accepted (2026-12-16)** by the owner. Proposed
2026-12-09, for milestone 20.

**Context.** `docs/geology.md` §13 is the design: ore is the result of a
system (a source, a fluid, a trap), each deposit type forms only in its
setting and host, every lode above a size tells at the surface or
downstream, and spacing is compressed while kind, place, size and shape
stay real (owner, 2026-11-10). It left one decision to this milestone:
**how ore is stored**. It also needs a way for a chunk to find the
deposits that cross it without its neighbours (as ADR-0031 §6 does for
caves), a transport for placers, and instruments to check it all before
phase 2 has tools (owner, 2026-12-09: debug instruments only).

## Decision

### 1. Ore storage: one block per ore mineral, grade as density

Each ore mineral is a block of its own (chalcopyrite, native copper,
malachite, cassiterite, wolframite, gold-bearing quartz, galena,
sphalerite, magnetite, limonite, chromite, bauxite, garnierite,
kimberlite, molybdenite, sylvite; and the non-ore blocks a deposit
needs: a quartz vein, a gossan, argillic and propylitic altered rock),
appended to the registry after `M14_BLOCK_KEYS` with permanent keys
(ADR-0024). A deposit is its body in its host rock: inside the body,
a share of the blocks — the **grade** — are the ore block, the rest the
host. A massive sulphide lens is nearly all ore; a porphyry shell a few
percent; a gold vein mostly quartz with a little gold-bearing quartz.

`docs/geology.md` §13 anticipated a block *state* (host × mineral ×
grade) instead. The engine has no block states: a block is a
`BlockType` with one colour, and the palette stores ids. States would
mean a state field in the chunk format, the mesher and the LOD, for
mineral-in-host combinations that read, until texturing, as one colour
each anyway. One block per mineral keeps every system as it is, costs
~20 registry entries, and lets the host show around the ore, which is
also how a prospector sees it. If texturing later wants "chalcopyrite in
granodiorite" to look different from "chalcopyrite in andesite", that is
a texture lookup by neighbour or a state field then, decided with the
block-shapes work; the saved worlds keep the mineral blocks either way.

### 2. Deposits by process, each on its own lattice

Each deposit type is a process with four parts:

- **Setting**: the province (M16), the host rock and its age, and
  where needed a body M17 or M19 already places — a pluton of the right
  kind, a vent, a cave level, a weathering plain.
- **Lattice**: candidate sites on a jittered grid of the type's own
  spacing, a share kept by its abundance (`Params`), each site kept only
  where its setting holds. Spacing is compressed (`docs/geology.md`
  §13): tens of minutes to a few hours' walk between deposits of a kind.
- **Geometry**: capsules and slabs, as caves are — a shell round a
  stock's top, a swarm of thin veins along a strike, a sheet along one
  bed's contact, a lens on a horizon, a pod, a pipe, a crust at the
  ground, a seam.
- **Indicators**: what it leaves at the surface where its body comes
  near it (a gossan over sulphides, a stain along an outcrop, a quartz
  rib, altered rock in rings, a hollow), and what it sheds into the
  rivers (§3).

A chunk column asks each type's lattice for the sites within that
type's reach of its footprint, once, and keeps them with its ground (as
`ColumnGround` keeps caves); a type whose setting cannot occur in the
column's provinces is rejected before any site is built. Ore replaces
rock only: never water, air, soil over a crust, or a cave.

### 3. Placers: grains down the network, once per world

Every lode whose body reaches within a few blocks of the ground sheds
heavy grains to the network cell it lies in. One sweep down the
network's cells in flow order (as discharge is accumulated) carries each
grain kind downstream, losing a share per cell (gold travels far, tin
less, garnet and black sand between), and keeps per cell a load of each
kind and the direction it came from. A river column's gravel holds
grains in proportion to its cell's load, concentrated at inside bends
and on bedrock under the gravel (M14's channel geometry), as a placer
block of its kind. The load is richer toward its source and stops above
it: *pan upstream to the lode*.

### 4. Instruments, debug only

The readout names the deposit under the camera. Two debug keys, beside
the P key's `VIEW` line: **assay** reports the block looked at (its
mineral, its deposit type and grade); **pan** reports what a pan of the
gravel in the river column under the camera would hold (grains per kind)
and the direction the load came from. `ore_map` and `cross_section` draw
deposits; a survey counts every type over every world. None of these is
an item or a tool; phase 2 makes the pan and the assay real.

### 5. The reach guarantee

`docs/geology.md` §13's ceiling, as a test over many seeds and spawns:
from any spawn the Stone-Age materials within ~10 minutes' walk, copper
and tin each within ~45, iron and coal within ~60, the rare and late
within 2–3 hours, at ground sprint. Abundance is the knob that meets
it; no deposit is placed outside its setting to meet it.

### 6. The LOD

Ore changes no heights. Where an indicator is the top block (a gossan, a
laterite crust, a stain), the LOD's top is full resolution's, as for
every surface block; nothing else in the LOD changes.

## Consequences

- ~20 new blocks; worlds made before this milestone are refused by
  `GENERATOR_VERSION` as always.
- Fourteen lattices asked per chunk column; each must reject a column
  cheaply where its setting cannot be. Measured against M19.
- One sweep over the network at world creation for placers.
- Phase 2's tools read what this builds: the pan reads the placer load,
  the assay the block; nothing is re-generated for them.

## Alternatives considered

- **A block state (host × mineral × grade)** — §1: needs a state field
  through the chunk format, the mesher and the LOD, for no visible
  difference until texturing.
- **Ore as noise blobs in any rock**, Minecraft's way — the opposite of
  the design; nothing a geologist or a prospector could read.
- **Placers by local noise in every river gravel** — cheap, but the
  pan could not lead upstream to a lode, which is the tell that matters
  most.
- **Placers by walking upstream per column** at chunk time — correct
  but costs a walk up the network for every river chunk; one sweep at
  world creation costs once.

## As built

- **Task 1 (version 43).** §1 as written, with one block more than the
  list: **clinker**, the baked rock over a burnt coal seam, coal's tell.
  §2's lattices are `ore::Ores`, one per `Kind`, each a `Lattice` in
  `ore::Params`; a body is a disc in plan with a ragged edge, the column's
  beds choosing its host (a flow top, a salt bed's top, a bog's peat). A
  chunk column keeps the deposits that reach it with its ground, as it
  keeps caves, and lays them before its caves are cut. Every hash is taken
  in the deposit's own frame, so the seam of the torus lays the same ore
  on every lap. §6: the LOD asks the lattices for its tops at strides up
  to 4 only; beyond that a body is a few cells wide.
- **Task 2 (versions 44–45).** The deposits round intrusions take no
  lattice of their own: their sites are M17's plutons, each asked once
  per type and kept by the type's share, the setting judged against the
  rock the column actually holds (M17 cuts only older rock).
- **Task 3 (version 46).** Old crust's five types are lattices again.
  A site may carry what its body needs from its setting: a VMS lens its
  sea-floor horizon, chromite whether it is an ophiolite's pods or a
  layered gabbro's seams. A kimberlite pipe's tell is clay at its top,
  not a hollow, so §6's heights are untouched.
- **Task 4 (version 47).** The ore sees the chunk's cave shapes, so
  lead–zinc can line M19's caves in dolostone; it also fills a lattice of
  old cavities of its own, since the platforms' caves are mostly in
  limestone over the dolostone. The LOD's tops are judged without caves:
  MVT never comes within 2 blocks of the ground.
- **Task 5 (version 48).** §3 as written, but each source is traced
  down its own path rather than all cells swept in flow order: a few
  hundred sources touch ~14 000 of 2.4 million cells, and only those are
  stored. Placers are three blocks (gold-bearing gravel, cassiterite
  gravel, garnet sand) plus M17's black sand. Inside bends are not yet
  favoured.
- **Task 6 (versions 49–50).** §5 is held as a ballpark (owner,
  2026-12-10): each need within twice its ceiling over 36 spawns, the
  Stone-Age needs within one and a half (`reach_guarantee`). A first
  metal leaves the Stone-Age tier for copper's and iron's. Real common
  sources meet that tier: chert nodules in limestone and dolostone,
  chert cobbles in gravel and till, overbank clay under floodplains,
  marshes and swamps. Greisen's share 1.0, porphyry's 0.6.

## Owner's decision on ore storage (2026-12-09)

§1 is accepted for this milestone: **one block per mineral, grade as
density**. The plan beyond it, so it is settled when that work comes:

1. **Block states belong to the block-shapes milestone**, which needs
   them anyway (stairs, slabs, slopes, orientation). The state system is
   designed once there, for every user, not around ore alone here.
2. **Ore gains a `host` state then**, so an ore block is drawn as its
   host rock with the mineral over it (tin in granite unlike tin in
   schist). The mineral blocks and their keys stay as they are; the
   generator already knows the host at every ore block, since it chose
   the ore from that rock's beds.
3. **Per-block grade is phase 2's decision**, made with smelting: a
   coarse grade state (poor, medium, rich) may be laid over density if
   assaying and yield want it. Density stays the tell a prospector reads.
