# CLAUDE.md — Project Constitution

Read this file in full before doing anything else in this repository. It is the
single source of truth for what this project is, how it is built, and the
invariants that must never be violated. If a request conflicts with this file,
raise the conflict instead of silently complying.

## What this project is

A voxel-based survival/building game (working title: **Voxterra**) in the spirit of
Minecraft and Vintage Story, with three pillars that rank above everything else:

1. **Performance first.** The game must outperform Minecraft: very high render
   distances via a built-in LOD system (Distant Horizons-style), playable on
   low-end hardware. Every architectural decision is weighed against this.
2. **Realistic world generation.** Geology-driven worldgen: tectonic-informed
   terrain, real stratigraphy (sedimentary/igneous/metamorphic), Whittaker/Köppen
   biomes, and associative ore generation (ore appears where real geology would
   put it, e.g. porphyry copper near intrusions, placer gold in river gravels).
3. **Engaging, not tedious.** Realism must create interesting decisions
   (shore the tunnel or risk a cave-in?), never repetition. When realism and
   fun conflict, fun wins. Hardcore mechanics (cave-ins, tree felling danger)
   are toggleable options.

This is a long-horizon solo project (multi-year). There are no deadlines.
"Do it right" beats "do it fast" in every tradeoff.

**Two phases (owner, 2026-12-08).** The project starts as a test of
whether a world can be generated the way the real one is made: physics,
geology, hydrology, climate, topography. The aim of **phase 1, the world**,
is that someone expert in those fields could walk it and see, and
appreciate, why it looks the way it does. **Phase 2, the game**, begins
once the major worldgen systems are mostly done. They do not have to be
perfect: they stay adjustable afterwards. Until then gameplay waits (see
*Intentionally deferred*). Pillar 2 is therefore the current work.
Pillar 1 constrains it all the way through: the world must stay cheap to
generate and to draw. Pillar 3 governs phase 2 and every hardcore option
in it.

## Core technical decisions (see docs/decisions/ for rationale)

- **Custom engine.** No Unity, no Unreal, no engine forks. We use libraries for
  generic problems (see below) and write the voxel-specific core ourselves.
- **Language: Rust.** Edition 2024 (`vox-app` alone still inherits the
  workspace's 2021 — backlog T2). Idiomatic Rust; no `unsafe` without an
  ADR-level justification and a `// SAFETY:` comment.
- **Graphics: wgpu.** Windowing: winit. Parallelism: rayon for data
  parallelism, dedicated job/thread patterns where appropriate.
- **Voxels are 1m³.** The player's jump clears a full block (~1.25, the
  code's `JUMP_SPEED`), with auto-step for half-block heights once block
  shapes exist; slopes/stairs matter. No sub-meter voxel grid. (This line
  said "~0.5m" until the 2026-11 audit; the code never did.)
- **Chunks are 32×32×32 and CUBIC.** The world is a 3D grid of cube chunks in
  all axes, including Y. There are no column-based chunks anywhere. Never write
  code that assumes a vertical column, a global sea-level-relative heightmap in
  storage, or a fixed world height. Build height is effectively unlimited.
- **Chunk storage is palette-compressed.** Each chunk stores a palette of block
  states plus a packed index array. This is how we afford hundreds of rock and
  mineral types at low memory cost. Code must never assume a fixed
  bits-per-voxel.
- **Lighting is true 3D propagation.** Skylight cannot be a top-down column
  scan (cubic chunks make that impossible). Heightmap hints are an optimization
  layer only, never the source of truth.
- **LOD is a stack of node rings drawn from the generator** (ADR-0008,
  ADR-0014, geomorph ADR-0009). Each level is a ring of heightfield nodes
  sampled straight from the seed (`lod_surface`), at twice the previous
  level's stride, out to 64 km at eight levels. Player edits reach it
  through the saved edit overlay. Full-resolution chunks are drawn inside
  the rings; LOD never draws where they do. The full octree, with
  downsampled voxel data at higher nodes, is deferred, so the chunk system
  and worldgen must stay able to generate and mesh at reduced resolution.
- **Worldgen is a two-stage pipeline.** Stage 1 (world creation): low-res
  planetary simulation — tectonics, climate, biome maps. Stage 2 (chunk gen):
  local detail derived deterministically from stage-1 maps. Any chunk at any
  coordinate must be generatable independently, without generating neighbors
  or anything "below" it.
- **All serialized formats are versioned.** Chunk format, save format, network
  protocol (future): every one carries a version field from day one.

## Workspace layout

```
voxterra/
├── CLAUDE.md             # this file
├── docs/
│   ├── decisions/        # ADRs: numbered, immutable once accepted
│   ├── milestones/       # one spec per milestone, written BEFORE building
│   ├── plans/            # proposed work not yet chosen (engineering backlog)
│   ├── notes/            # audits, clippy lints, debugging write-ups
│   ├── bench/            # bench reports worth keeping (bench/ is ignored)
│   └── gallery/          # every image, per milestone
├── crates/
│   ├── vox-core          # voxel/block types, chunk storage, palette, coords
│   ├── vox-mesh          # meshing algorithms; headless, unit-testable
│   ├── vox-worldgen      # generation pipeline
│   ├── vox-render        # wgpu renderer, camera, chunk render pipeline
│   └── vox-app           # binary: winit window, game loop, wiring;
│                         #   session.rs = the world pipeline, headless
```

Dependency direction: `vox-app` → everything; `vox-render`/`vox-mesh`/
`vox-worldgen` → `vox-core`; `vox-core` depends on nothing in the workspace.
`vox-core`, `vox-mesh`, and `vox-worldgen` must never depend on wgpu, winit, or
anything graphical — they must compile and test headlessly.

Do not create new crates until a milestone spec calls for them. Planned future
crates: `vox-sim`, `vox-net`, `vox-client`, `vox-server`.

## Coordinate conventions

- Right-handed, **Y-up**. World coordinates are `i64` per axis. Local
  (in-chunk) coordinates are `0..32` per axis.
- **The world is a torus (ADR-0012), and the seam lives only where content is
  addressed.** X and Z wrap; Y does not. The player's frame **never wraps**:
  the camera and every loaded chunk use unwrapped coordinates that keep counting
  past the world's width, so streaming, LOD, rendering, physics and the raycast
  subtract positions directly. Exactly three things canonicalise — terrain
  generation (noise tiles with the period), the save layer, and the LOD edit
  overlay — and each has a seam-straddling test. **Do not canonicalise
  positions anywhere else**; it puts the seam back into code that is free of it.
  `planet::delta_x/z` is only for comparing positions that may be on different
  laps. World size is a per-world `WorldShape` recorded in `world.meta`,
  quantised to 8 192 blocks; nothing may assume a fixed size.
- **Latitude loops** and is equal-area: one lap of Z passes equator, north pole,
  equator, south pole. Query it through `WorldShape::latitude_sine` (for
  generation) or `latitude_degrees` (for display), never derive it locally.
- **Depth is reversed-Z (ADR-0013).** Near is depth 1, far is 0, the buffer
  clears to 0, nearer is `Greater`. Build every projection with
  `vox_render::perspective` and every depth state from `vox-render`'s
  `DEPTH_*` constants — never glam's `perspective_rh` directly, never a literal
  `Less`. Anything that unprojects depth (the sky) reads near at 1, far at 0.
- **LOD never draws where full resolution does.** It used to underlap and
  rely on opaque ground in front; translucent water broke that (ADR-0011
  notes). One set, vox-app's `fullres_columns` — complete columns out to the
  unload radius — decides whole-node suppression, the per-column mask the LOD
  shader discards against, and where the transparent pass may draw near
  water. A second, independent judgement of "is full-res drawn here?" is how
  they would disagree at the edge; stopping at the load radius already did.
- **Ask the block property you mean (ADR-0011).** `solid` is physical:
  collision, targeting, breaking, placing, the terrain top the LOD draws.
  `opaque` is visual: blocks light, hides the face behind it, casts AO — so
  lighting, the skylight heightmap and meshing ask it. `renders` is whether it
  has geometry. They coincide for every block until water, which is rendered
  but neither solid nor opaque; a site on the wrong one compiles and passes.
  A fourth, `filter` (ADR-0027), is what a non-opaque block takes from
  light passing into it — ice 3, clear blocks 0; the skylight heightmap
  asks `dims_sky` (opaque or a filter), so above its top a column is 15
  all the way down. Water and ice show no face to each other: sea ice is
  one see-through surface, its top.
- **Terrain output is versioned.** Any change to what the generator produces
  for a given seed and size must bump `vox_worldgen::GENERATOR_VERSION` and
  re-pin `terrain_fingerprint_is_pinned` in the same commit; worlds made by
  another version are refused rather than opened with mismatched terrain.
  (Re-pinning *without* a bump is only correct before a version has ever been
  written to a world — as with version 1 during M10.)
- **World positions are `f64`** where they can be far from the origin (camera,
  player, physics). `f32` is used only after conversion to render-relative
  coordinates (ADR-0002). At 100 000 blocks an `f32` resolves only 0.0078, and
  high-frame-rate movement is lost to rounding entirely.
- `ChunkPos` = world position >> 5 (arithmetic shift; correct for negatives).
  Local = world & 31. NEVER use `/ 32` and `% 32` on signed integers for this —
  it is wrong for negative coordinates. Use the shared helpers in
  `vox-core::coords`; do not reimplement coordinate math at call sites.
- Distinct newtypes for `WorldPos`, `ChunkPos`, `LocalPos`. No raw tuples for
  positions crossing function boundaries.

## Code standards

- Every system of nontrivial complexity gets unit tests. Meshing, palette
  storage, coordinate math, and worldgen determinism are the highest-value
  test targets (e.g. greedy mesher output must equal naive mesher output on
  randomized chunks, palette round-trips must be lossless, same seed must
  produce byte-identical chunks).
- `cargo fmt` and `cargo clippy -D warnings` must pass before any commit.
- Performance-sensitive code paths (meshing, lighting, gen) get benchmarks
  (criterion) once they stabilize. Optimize from measurements, not vibes.
- Prefer plain data + functions over deep trait hierarchies. Avoid premature
  abstraction; three concrete uses before generalizing.
- Comments explain *why*, not *what*. Anything surprising gets a comment
  pointing at the relevant ADR.

## Workflow rules (human + LLM)

- Claude edits, builds, tests and commits in its cloud container and
  pushes to that session's branch (see below). Nathan reviews, merges to
  `main`, tags releases, and does every check that needs his eyes, his
  GPU or his machine. Commands for him are exact and copy-pasteable.
- Every milestone gets a spec in `docs/milestones/` (goal, acceptance criteria,
  non-goals) **before** implementation begins.
- Every significant architectural choice gets an ADR in `docs/decisions/`
  before or alongside the code that implements it. ADRs are immutable once
  accepted; supersede with a new ADR rather than editing history.
- When picking up the project cold: read this file, then the milestone spec
  currently in progress, then the most recent ADRs. Ask before deviating from
  any of them.
- Batch related changes; commits include a short changelog.
- "Primary dev platform is native Windows (PowerShell); commands should be PowerShell-compatible."

## AI collaborator workflow (how a Claude instance works this repo)

Claude works in a **cloud container** (Claude Code on the web, from
2026-10) with a fresh clone. The container has Rust 1.97 with clippy and
rustfmt, and the whole workspace (vox-render and vox-app included)
compiles. `cargo test`, `cargo clippy --workspace --all-targets -- -D
warnings` and `cargo fmt --all -- --check` run there as they do natively.
vox-render's tests run too (no GPU needed), including naga validation of
every shader. The division of labour:

- **Claude:** edits, runs the gauntlet's build, clippy, fmt and tests,
  runs the game under a software GPU where that tells anything (below),
  commits, and pushes to the session's branch. It never pushes to `main`
  without being asked.
- **Nathan:** merges the branch to `main`, tags each release, and is the
  **only** check of how anything looks or feels and of every performance
  number that counts (the bench on his GPU). The owner's walk or flight
  closes a milestone.
- **Commit and push at every task boundary, not just at milestone ends.** The
  container is wiped between sessions, so an unpushed change exists in exactly one
  place. M09's completion and four M10 tasks once sat uncommitted on one disk for
  weeks, and the `v0.9.0-m09` tag was cut from the in-progress commit because the
  tagging steps omitted `git add`/`git commit`. **Commit before tagging.**
  The commit subject is a single line (multi-line `-m` breaks in PowerShell).
- **At the start of a session, verify the remote before trusting it.** Check
  `git log` on a fresh clone, and compare it with the session branches
  that may hold work not yet merged. If the work under discussion isn't
  there, stop and say so before auditing or editing anything.
- **Keep every image.** Every map, render and screenshot made during a
  milestone goes into `docs/gallery/<milestone>/` with a line in its README
  (what it shows, the commit it shows) — before/after pairs especially.
  `target/` is gitignored and the container is wiped, so an image left
  there is lost. Palette-reduce maps and save renders as JPEG to keep the
  repository small. (Owner, 2026-11-01.)
- **Judge terrain at ground speed.** Survival sprint is 5.612 m/s; spectator
  sprint-flight is 120 m/s, **21× faster**. One minute of flight is twenty-one
  minutes on foot. Every walking-time figure in the docs is ground sprint.

**The game itself runs in the cloud container, slowly** (from the 2026-11
audit): a software GPU under a virtual display runs the real binary at
~10 fps — enough to see it start, stream, settle and not panic, and to run
`--bench` for a rough before/after. Once per container:

    apt-get update && apt-get install -y mesa-vulkan-drivers xvfb libxkbcommon-x11-0
    export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json

then, from a scratch directory (it creates `world/` where it runs):

    timeout 40 xvfb-run -a -s "-screen 0 1280x720x24" <repo>/target/debug/vox-app
    timeout 1500 xvfb-run -a -s "-screen 0 1280x720x24" <repo>/target/debug/vox-app --bench

Read the telemetry lines: the world has settled when `gen`, `dirty` and
`relight` are 0, and two builds that settle to the same `loaded`, `drawn`,
`tris` and `MB gpu` at spawn draw the same world. A change to vox-app's
streaming, lighting or meshing should be run this way, old build against
new, before it is handed over. It cannot judge how anything looks or feels.

**Clippy.** `docs/notes/clippy-lints.md` lists every lint that has broken
this build, with fixes. Append to it whenever a new one bites.

*Historical (before 2026-10):* Claude once worked in a Linux sandbox with
an old toolchain and no clippy, where vox-render and vox-app would not
compile. It tested vox-core and vox-mesh in a throwaway `fixcheck/`
workspace downgraded to edition 2021, and Nathan applied its files by
hand. None of that applies in the cloud container. Never commit an
edition shim.

**The gauntlet (before every commit; Claude runs all but the last line in
the container, Nathan runs it natively in PowerShell before he merges):**

    cargo build
    cargo clippy --workspace --all-targets -- -D warnings
    cargo fmt
    cargo test
    $env:RUST_LOG="vox_app=info"
    cargo run -p vox-app

**Recurring gotchas (each has cost a build cycle):**
- `vox-core`'s public API is an **explicit re-export allowlist** in
  `crates/vox-core/src/lib.rs` (`pub use light::{…}`). Any new `pub fn` that
  `vox-app` calls must be added there. Only a build of `vox-app` catches
  the omission; a test of `vox-core` alone does not.
- **A new block needs a permanent `key`** (ADR-0024), and
  `M14_BLOCK_KEYS` is frozen: it is the block table of every world saved
  before worlds kept one. Never reorder or edit it; append new blocks to
  the registry after it. A renamed block keeps its key or gets an entry
  in `KEY_ALIASES`; a block is never removed without one.
- **Verify file writes by reading back.** A generation script that reports
  success but skips the actual write has shipped a mismatched signature.
- `NEIGHBOR_OFFSETS.iter()` yields `&(i64,i64,i64)`; arithmetic auto-derefs
  (`pos.x + dx` is fine) but building an array for element `+=` needs explicit
  deref (`[*dx, *dy, *dz]`).
- **Streaming, lighting and meshing live in `vox-app/src/session.rs`** and
  have system tests (`session::tests`): a real world, a scripted camera,
  chunks delivered in an order the test picks. A change to that pipeline
  gets a test there, and the order it must survive is top-down or
  bottom-up — random arrival heals most ordering bugs by luck, nearest-
  first streaming does not.
- **Background work goes on the background pool (`Spawner::Pool`,
  `App::background`), never `rayon::spawn`.** The
  frame thread hands its relight and mesh batches to rayon's global pool and
  waits; anything spawned on that pool is queued ahead of them. Generation
  and LOD jobs there made a 6 ms relight batch take 43 ms (2026-11 audit).
- **The telemetry's `lt` is wall-clock**, so it includes any waiting. A rise
  in `lt` is not evidence that lighting got slower: compare the bench's
  `Relit /s` and `Relight µs/chunk (CPU)` columns, which are the work.

## Intentionally deferred (do not build these yet)

**All gameplay waits for phase 2** (see *Two phases*): inventory and
survival mechanics (hunger, temperature), entities/mobs, combat, progression,
and all skill systems (mining cave-ins, tree felling). Also deferred:
multiplayer/networking, modding API, audio, and the full LOD octree. They are
on the roadmap; their absence is deliberate, not an oversight. A phase-1
milestone may need a sliver of gameplay to be checked (milestone 20's
prospecting needs tools); its spec says so and asks the owner first. Do not add speculative hooks for them
beyond what the invariants above already require.
The owner's ideas for all of them, and a proposed order, are recorded in
`docs/vision.md`; that file is a record of intent, not permission to build.

## Current status

*Rewritten in the documentation pass of 2026-12-08. Update it at the end of
every working session, and keep it a status, not a diary: what happened
belongs in the milestone's retrospective.*

- **Phase 1, the world** (see *Two phases*). Done: terrain to walking
  scale (M10), the horizon (M11), climate and biomes (M13), rivers and
  lakes (M14), landforms by climate (M15), and the tectonic framework and
  bedrock (M16, built), and metamorphism, intrusions, volcanoes and hot
  springs (M17, built). Ahead: the rest of geology (M18 rock and
  landscape, M19 caves and groundwater, M20 ores), then block shapes and
  slopes, vegetation, and world-creation settings. The order is in
  `docs/vision.md` §9. Phase 2, the game, starts after that.
- **Active milestone:** none being built. Every geology milestone,
  M16–M20 (`GENERATOR_VERSION` 27 → 50), is **built and waits on the
  owner's walk**; each spec's retrospective draft has the places to look.
- **Waiting on the owner, in order:**
  1. ~~Merge the session branch to `main`~~ — done 2026-12-14 at the
     owner's word: `main` holds M15–M20 (version 50).
  2. The walk and `--bench` of version 50, through the five milestones'
     sites. Chunk generation grew most in M17 (~18% over M16's, budget
     ~10%) and M18 (~29% over M17's, budget ~15%); M19 and M20 stayed
     within theirs. The bench decides whether to win it back before
     moving on (the place to look is the column's strata).
  3. Close M16–M20 after the walk (ADRs 0025 and 0027–0032 were
     accepted 2026-12-16). Each milestone's tour, `docs/tours/`, is
     its walk's sites.
  4. Tag the releases still missing: `v0.15.0-m15` now, and
     `v0.16.0-m16` to `v0.20.0-m20` as each closes (`docs/releases.md`).
     M12 is never tagged: its work shipped with M13's release (owner,
     2026-11-01).

  Meanwhile, at the owner's word (2026-12-08: "all of the geology
  milestones"), milestone 18, *Rock Shapes the Land*
  (`docs/milestones/18-rock-shapes-the-land.md`, ADR-0030 proposed), is
  **built** (2026-12-09, v32–v36: rock in erosion, stripping to
  resistant beds, landforms on their rock, karst, fault scarps and salt
  domes; its retrospective draft has the walk's sites). World creation
  is within its budget; chunk generation is ~29% slower than M17's
  (budget ~15%), the place to win it back being the column's strata.
  Milestone 19, *Caves and Groundwater*
  (`docs/milestones/19-caves-and-groundwater.md`, ADR-0031 proposed), is
  **built** (2026-12-09, v37–v42: the water table, solution caves,
  springs, lava tubes, rock shelters, and task 6's wrap-up; its
  retrospective draft has the walk's sites; v42 lets thin chamber roofs
  fall in, at the owner's word). Sea caves wait for cliffed
  coasts and flood-basalt tubes are left out (owner, 2026-12-09). Chunk
  generation +7% and world creation +6% over M18's.
  Milestone 20, *Mineral Systems* (`docs/milestones/20-mineral-systems.md`,
  ADR-0032 proposed), the last geology milestone, is **built**:
  the world side only, checked with debug instruments (owner,
  2026-12-09). Task 1 built (v43): 21 ore blocks, the deposit lattices,
  native copper, bog iron, potash and clinker, the readout, the **O**
  assay key, `ore_map` and ore in `cross_section`. Task 2 built
  (v44–45): porphyry copper with its alteration and gossan, skarn,
  greisen and epithermal veins, on the M17 plutons; v45 also made flint
  and pegmatite repeat with the world's lap. Task 3 built (v46):
  orogenic gold, VMS lenses, chromite, kimberlite pipes, iron ore in
  banded iron. Task 4 built (v47): copper shale on redbeds, lead–zinc
  in dolostone, bauxite and nickel laterite. Task 5 built (v48):
  placers down the network (gold, cassiterite, garnet, black sand in
  river beds) and the **U** pan key. Task 6 built (v49–50): a seam fix
  in fault scarps (v36's, found by running the suite in dev), two older
  tests task 4 had broken, and the reach guarantee as a ballpark
  (owner, 2026-12-10: each need within twice its ceiling; a first metal
  is no longer a Stone-Age need), met with real common sources — chert
  nodules in limestone, chert cobbles in gravel and till, overbank clay
  — and more greisen and porphyry. Every world passes; cost within
  budget against M19. **M20 is built**; its retrospective draft has the
  walk's sites. Every geology milestone (M16–M20) now waits on the
  owner's walk.
- **Open decision records:** ADR-0022 (relight and mesh off the frame) is
  proposed and its gate is met: the passes hold the frame thread ~320 ms
  of every sprinting second, and the 1% low is 72–77 fps against a median
  near 800. It is worth building but not urgent, and *when* is the
  owner's call. ADR-0023 is superseded by ADR-0026. Every other ADR is
  accepted (0025 and 0027–0032 on 2026-12-16).
- **Engineering backlog:** `docs/plans/engineering-backlog.md`, from the
  2026-11-09 code audit (`docs/notes/code-audit-2026-11.md`). Its
  packages are proposals until the owner picks them. Done: A1 (the world
  pipeline is `session.rs`), D1 (ADR-0021), D3 (ADR-0024). Still the
  owner's to decide: D2 (what happens to a world when the generator
  changes).
- **Low-end performance is unmeasured.** No low-end machine exists yet;
  M12's spec says how to judge it by proxy. Pillar 1 needs this before
  phase 2.
- **Starting a new session:** clone fresh, confirm `git log` (and any
  unmerged session branch) holds the commits this section names, and run
  the tests **in the dev profile** (`cargo test`; debug assertions caught
  a seam bug six versions of release runs had missed). Expect vox-core
  311, vox-mesh 76, vox-worldgen 193,
  vox-render 21 and vox-app 27 passing. The ignored
  `every_biome_in_every_world` and `every_landform_in_every_world` run in
  release, about 28 minutes together; `reach_guarantee` about 2. Then start
  the first unchecked item.
- **Instruments (from M11):** the P key logs a `VIEW` line (exact position,
  angles, window, settings) and a `hole_census` — the frame re-rendered six
  ways on the player's GPU with pinholes counted per variant. In the cloud
  container lavapipe (above) with `Renderer::new_headless` and the ignored
  `specks_scratch::specks` test renders real frames (env vars take a
  `VIEW` line; `SPECK_FULLRES=1` adds full resolution). Worldgen tools
  (`world_map`, `geology_map`, `cross_section`, `tectonics_map`, the
  surveys) are listed in each milestone spec. **Places to go** (from
  2026-12-16): `--goto x,z` (or `x,y,z`, block y of the feet) starts the
  game there, and `--tour docs/tours/m20.txt` loads a milestone's walk
  sites, which **N** and **B** step through (each jump logs a `TOUR`
  line and flies). A new milestone's spec gets a tour file beside its
  "For the walk" list; a test reads every one.
- **Performance numbers come from `cargo run -p vox-app -- --bench`** (from
  M11): a fixed script over land and ocean at 6 and 8 LOD levels that writes
  `bench/bench-<time>.md` and quits. Compare runs from it, not hand-timed
  flights; close other heavy programs first. It runs in its own world,
  `bench/world-v<generator version>`, never the player's `world/`. `bench/`
  is git-ignored: copy a report worth keeping to `docs/bench/` and commit
  it there.
- **Numbering:** milestones (`M10`, `M11`…) and ADRs (`ADR-0010`, `ADR-0011`…)
  are separate counters. ADRs number decisions in the order they are made;
  milestones number work in the order it is built. Matching numbers are
  coincidence — ADR-0011 (transparency) belongs to milestone M10.
- **Releases:** each completed milestone is tagged and published so every
  version stays playable — see `docs/releases.md` for the scheme, the
  retroactive tag commands, and the release checklist (tag, build, attach the
  binary, capture gallery media, note the fresh-world requirement).
- **Completed milestones.** Each has a retrospective at the end of its spec
  in `docs/milestones/`, with numbers, and a gallery in `docs/gallery/`.
  What each one carried forward is listed there.

  | # | Milestone | Closed | Generator | Key ADRs |
  |---|---|---|---|---|
  | 15 | Landforms by Climate | 2026-12-07 | 25 | 0026 |
  | 14 | Rivers, Lakes & Valleys | 2026-11-03 | 8 | 0019, 0020 |
  | 13 | Climate & Biomes | 2026-11-01 | 3 | 0017, 0018 |
  | 12 | Performance Pass | 2026-11-01 | — | — |
  | 11 | The Horizon | 2026-10-31 | — | 0014, 0015, 0016 |
  | 10 | Terrain & the Deep Vertical | 2026-10-01 | 1 | 0010–0013 |
  | 09 | LOD Levels & Streaming Quality | 2026-08-25 | — | 0009 |
  | 08 | Single-Level LOD | 2026-07-09 | — | 0008 |
  | 00–07 | Spinning chunk to day/night | to 2026-07-06 | — | 0001–0007 |

## Lighting & streaming invariants (added post-M05 — do not violate)

These encode the root causes of the M05 sealed-cave daylight saga. Each one
was a real shipped bug. Regression tests exist for all of them (vox-core).

- **The padded border ring is light SOURCES only, never a CONDUIT.** Border
  cells of the 34³ relight volume stand in for neighbor light; they seed
  inward but must never receive or relay light (`LightVolume::accepts_spread`).
  Letting the ring conduct fabricates paths along chunk boundaries through
  space that is actually the neighbor's (possibly solid) territory — full
  daylight rode the ring down into sealed caves.
- **An unknown heightmap column is COVERED (top_sky = 0), never open.** During
  async streaming, air chunks load before the terrain below them; a missing
  column height must default dark. Assuming "open" injects daylight that the
  uniform fast path commits and nothing ever corrects. Dark-then-brighten is
  always safe; lit-then-frozen is the bug.
- **When a column's height becomes known or rises, relight its whole loaded
  chunk stack** (same chunk x,z) — chunks lit during the unknown window hold
  stale light that only a recompute clears. Keep this O(loaded) with cheap
  integer compares; never scan per-column against all loaded chunks.
- **The heightmap lives exactly as long as its chunk column is resident.**
  `ColumnHeights` drops a column's heights with its last resident chunk and
  ignores writes to non-resident columns. Every insert into and removal from
  the `World` must be reported to it (`chunk_loaded` / `chunk_unloaded`);
  a missed report either leaks or drops heights still in use.
- **A sealed +Y neighbour's skylight comes from the heightmap; an absent one
  still coming gets none.** Over deep ocean only the seabed and the sea
  surface are resident, and the seabed must be lit through the water between
  (ADR-0011). `ColumnHeights::sky_plane_above` gives 15 where the column's
  highest opaque block is below the chunk above and 0 elsewhere — unknown
  included. Applying it to a neighbour that IS coming would light caves under
  surface chunks that have not arrived yet: lit-then-frozen, the old bug.
- **Never mesh a chunk that is still queued for relight.** Light first, mesh
  once. Meshing before lighting bakes zero light (dark chunk checkerboard)
  and forces a second mesh — the single biggest streaming-burst cost found.
- **A changed border must re-mesh neighbors, not just re-light them.**
  Neighbor meshes sample this chunk's border cells; relight alone leaves
  stale dark seam faces.
- **Chunk arrival only RAISES a column's height; an edit SETS it to the
  column's true top, up or down (ADR-0021, 2026-11-10).** Arrival is
  raise-only because a column's chunks stream in any order and the highest
  wins. An edit must be able to lower: otherwise the column keeps the
  shadow of a block that has been removed for as long as any of its chunks
  stay loaded (the owner: "a shadow should not remain"). What must never
  happen is a height set BELOW the truth — a too-low height invents
  daylight — so an edit's height comes only from `ColumnHeights::rescan`,
  which reads every resident chunk of the column from the heightmap's own
  record of them. Never set a height from a scan of "the layers that ought
  to be loaded". (This paragraph said "raise-only, edits never lower it"
  from M05 until the 2026-11 audit found the code had lowered since M09.)
- The live relight entry point is `compute_chunk_light_2ch` via
  `relight_chunks_parallel`. Older single-channel functions in light.rs are
  legacy — do not extend them.
- **Day/night is a per-frame UNIFORM, never baked into the mesh** (added M07).
  `sky_scale`, sun/moon directions live in shader uniforms; the sun moving must
  re-mesh nothing. Vertices carry sky and block light as SEPARATE channels
  (ADR-0007) so night dims sky without touching torches; the shader combines
  them as `max(light_curve(sky) × sky_scale, light_curve(block))` — curve each
  source, THEN dim sky, so the falloff exponent and day/night dimming stay
  independent (monotonicity makes daytime identical to the pre-M07 formula).
- **Ambient floor is 0.004 ("almost black"), NOT 0.035** (changed M07,
  reversing the M06 "dark but not pure black" choice at the owner's request).
  Enclosed space with no light source now reads genuinely dark and requires a
  torch. A moonless open field is kept faintly visible ABOVE this floor via
  `vox_core::NIGHT_SKY_MIN` (skylight × sky_scale), not by the floor. The floor
  lives in two synced spots: `vox_mesh::light_curve_f` and the WGSL
  `light_curve()`; the falloff exponent (1.8) lives with them. Keep them in
  sync.

## Hard-won debugging lessons (M05 saga — read before any lighting work)

1. **A fix ships only after a reproduction test that FAILS on current code.**
   Multiple confident fixes shipped during M05 changed nothing in-game
   because they were built against passing tests instead of a failing one.
   The bug that ended the saga was found the same day this rule was applied.
2. **Isolated unit tests cannot validate multi-chunk systems.** Every M05
   root cause lived in interactions: chunk seams, async load order, the
   relight/mesh pipeline. Write tests that model the seam and the streaming
   order (feed real neighbor planes, vary load order), not just one chunk.
3. **When in-game behavior contradicts passing tests, believe the game.**
   The gap IS the diagnosis: the tests are feeding inputs the game doesn't.
   Instrument the live game (temporary probes in `break_block` logging via
   RUST_LOG worked well: VPROBE/SRCPROBE/PLANEDUMP pattern) instead of
   theorizing another round. Remove probes before commit.
4. **Take the user's bug reports literally.** Twice during M05, real bugs
   were rationalized as "actually correct behavior" (horizontal light spread,
   thin-terrain bleed). If Nathan says a sealed hole is lit, a sealed hole is
   lit; find the mechanism.
5. **"The recompute produces the same wrong value" is a diagnosis, not a
   dead end.** If forced relights change nothing, either the inputs are
   self-consistently contaminated or the computation itself has a
   path-fabricating flaw — check what the algorithm treats as traversable.
6. **Measure performance under streaming, not standing still**, and keep
   per-chunk-load work near O(1): no scans of all loaded chunks or all
   columns per event. Uniform chunks are ~86% of the stream — fast-path them
   (relight, column heights), and verify the fast path against the slow path
   in tests.
