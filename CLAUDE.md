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
- **LOD is an octree over chunks.** Full-resolution chunks at the leaves,
  downsampled voxel data at higher nodes. The chunk system and worldgen must
  stay compatible with generating/meshing at reduced resolution.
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

- Nathan applies all changes and runs all commands himself; provide exact,
  copy-pasteable edits and commands.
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

## AI collaborator sandbox workflow (how a Claude instance works this repo)

A Claude instance runs in a **Linux sandbox** and cannot see or run the game.
The division of labour:

- **Claude:** clones the repo to `/home/claude/voxterra`, edits and *headlessly
  verifies* `vox-core` and `vox-mesh`, then hands changed files back via
  `present_files`. After Nathan pushes, Claude re-syncs its clone to
  `origin/main` (`git fetch` + `reset --hard origin/main` + `clean -fd`).
- **Nathan:** applies the files on native Windows, runs the gauntlet, compiles
  the full app (incl. `vox-app`/`vox-render`), and is the **only** visual /
  GPU / runtime check. `vox-app` and `vox-render` are **review-only** in the
  sandbox — they need edition-2024 + a GPU and will not compile there.
- **Commit and push at every task boundary, not just at milestone ends.** The
  sandbox is wiped between sessions, so an unpushed change exists in exactly one
  place. M09's completion and four M10 tasks once sat uncommitted on one disk for
  weeks, and the `v0.9.0-m09` tag was cut from the in-progress commit because the
  tagging steps omitted `git add`/`git commit`. **Commit before tagging.**
  Commit messages are a single line (multi-line `-m` breaks in PowerShell).
- **At the start of a session, verify the remote before trusting it.** Check
  `git log` on a fresh clone; if the work under discussion isn't there, stop and
  say so before auditing or editing anything.
- **Keep every image.** Every map, render and screenshot made during a
  milestone goes into `docs/gallery/<milestone>/` with a line in its README
  (what it shows, the commit it shows) — before/after pairs especially.
  `target/` is gitignored and the container is wiped, so an image left
  there is lost. Palette-reduce maps and save renders as JPEG to keep the
  repository small. (Owner, 2026-11-01.)
- **Judge terrain at ground speed.** Survival sprint is 5.612 m/s; spectator
  sprint-flight is 120 m/s, **21× faster**. One minute of flight is twenty-one
  minutes on foot. Every walking-time figure in the docs is ground sprint.

**Cloud sessions (Claude Code on the web, from 2026-10).** The container
has Rust 1.97 with clippy and rustfmt, and the whole workspace — vox-render and
vox-app included — compiles, so `cargo test` on the headless crates,
`cargo clippy --workspace --all-targets -- -D warnings` and
`cargo fmt --all -- --check` run as they do natively, and the `fixcheck` and
clippy workarounds below are unnecessary there. vox-render's tests run too
(no GPU needed), including naga validation of every shader. Every visual
check, and every performance number that counts, is still Nathan's alone.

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

**Headless test setup (`fixcheck`).** The sandbox's stock toolchain is older
than the project's Rust 1.96 / edition 2024, so to run `vox-core`/`vox-mesh`
tests Claude builds a throwaway `fixcheck/` workspace: copy those two crates,
downgrade `edition = "2024"` → `"2021"` in both Cargo.tomls, restrict the
workspace `members` to just those two, and rewrite any edition-2024-only syntax
to a 2021 equivalent (e.g. let-chains → nested `if`, `Option::is_none_or` →
`map_or(true, …)`). **These shims are sandbox-only and must never be committed
— the real files stay on edition 2024.** Find the current 2024-only constructs
by letting the copy fail to compile; they move around as the code evolves, so
don't hard-code a fixed list.

**Clippy.** Cannot be installed in the sandbox (neither `rustup component add`
nor apt). **Read `docs/notes/clippy-lints.md` before handing off any Rust change** —
it lists every lint that has actually broken this build, with fixes and a
pre-handoff grep checklist, and it is the accumulated memory of round-trips
already paid for. Append to it whenever a new lint bites.

Note the trap it documents: clippy on edition 2024 sometimes *wants* syntax the
sandbox cannot compile (e.g. `collapsible_if` → let-chains). Write the modern
form in the real file and shim it only in the `fixcheck` copy.

`vox-render` and `vox-app` cannot be compiled in the sandbox at all, so their
lints surface only natively — scan those changes especially carefully. Nathan
runs the real clippy gauntlet natively before every commit; treat that pass as
authoritative.

**The gauntlet (Nathan runs before every commit, native PowerShell):**

    cargo build
    cargo clippy --workspace --all-targets -- -D warnings
    cargo fmt
    cargo test
    $env:RUST_LOG="vox_app=info"
    cargo run -p vox-app

**Recurring gotchas (each has cost a build cycle):**
- `vox-core`'s public API is an **explicit re-export allowlist** in
  `crates/vox-core/src/lib.rs` (`pub use light::{…}`). Any new `pub fn` that
  `vox-app` calls must be added there; the sandbox can't catch the omission
  because it never compiles `vox-app`.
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

Multiplayer/networking, modding API, audio, entities/mobs, combat, survival
mechanics (hunger, temperature), the full LOD octree, real worldgen, and all
skill systems (mining cave-ins, tree felling). They are on the roadmap; their
absence is deliberate, not an oversight. Do not add speculative hooks for them
beyond what the invariants above already require.
The owner's ideas for all of them, and a proposed order, are recorded in
`docs/vision.md`; that file is a record of intent, not permission to build.

## Current status

- **Active milestone:** 16 — Tectonics & Bedrock
  (`docs/milestones/16-tectonics-and-bedrock.md`; design `docs/geology.md`).
  Tasks 1–2 (the framework, terrain placed by it) and 2b (polish) are
  built. **Task 2c, translucent ice, is built (2026-12-08, ADR-0027
  proposed):** ice passes light dimmed (a `filter` of 3), is drawn
  translucent near and far, and the far view keeps the seabed under
  frozen water; no generator change. **Task 3 is built (2026-12-08,
  ADR-0028 proposed):** `vox_worldgen::geology` — provinces, ages, the
  datum and every column's units; `geology_map` and `cross_section`; the
  32 rocks in the registry. **Task 4 is built (2026-12-08,
  `GENERATOR_VERSION` 26):** every block that was stone is its column's
  bed (strata cached per chunk column with the ground); buried chunks of
  several rocks are known opaque from their palette, so the mesher's
  hidden-chunk shortcut and the lighting's dark fast path take them.
  **Task 5 is built (2026-12-08, `GENERATOR_VERSION` 27):** soil on
  the true bed, bands only on clastic beds, inselbergs and tors granite
  through, till and loess, and the LOD's cliffs banded by their beds.
  **Task 6 is built (2026-12-08):** every biome and every landform in
  every world on version 27, gallery `task5-*`, and the retrospective
  drafted at the end of the spec. **Next: the owner's walk and bench of
  version 27**, then the retrospective and ADRs 0025, 0027 and 0028
  accepted; milestone 17 (intrusions, metamorphism, volcanoes) after.
  No low-end machine exists yet — M12's spec says how to judge low-end
  performance by proxy.
- **Last completed milestone:** 15 — Landforms by Climate (2026-12-07);
  retrospective at the end of `docs/milestones/15-landforms-by-climate.md`,
  catalogue `docs/landforms.md`, gallery `docs/gallery/m15/`, ADR-0026
  accepted, generator version 25, close bench
  `docs/bench/bench-1796686197.md`. Dune seas, mesas, buttes and benches,
  canyons, U-troughs, fjords, cirques, moraines and drumlins, inselbergs
  and tors, dissected hills; inner valleys for rivers (closed basins
  19.3%); small streams bent to the ground; bare rock on cliffs; LOD
  skirts to a cliff's foot. Closed after the owner's flight of version 22
  and its fixes (23–25). Carried: translucent ice, rare plateau canyons,
  streams across slopes, ocean streaming per chunk +19%.
- Milestone 14 — Rivers, Lakes & Valleys (2026-11-03);
  retrospective at the end of `docs/milestones/14-rivers-lakes-and-valleys.md`,
  gallery `docs/gallery/m14/`, ADRs 0019 (drainage and erosion) and 0020
  (water above sea level) accepted. Stage-1 drainage with closed basins by
  water budget and stream-power valleys, cached in the world folder
  (`drainage.cache`, format 4); rivers of four kinds with long profiles,
  waterfalls, lakes, salt flats, floodplains, wetlands, deltas, oxbows,
  ponds; nine water biomes (32 in all); flowing water in the shader; LOD
  water at its own levels. Closed after three owner flights in place of the
  walk (`GENERATOR_VERSION` 5–8 fixed what they found). Carried: closed
  basins ~29%, shallow large-river valleys, distant
  rivers as ribbons, reservoirs with the water simulation.
- **Starting a new session:** clone fresh, confirm `git log` matches the
  commits the checklist names as done, run the headless tests (expect
  vox-core 311, vox-mesh 76, vox-worldgen 147, vox-render 21, vox-app 20
  passing (288, 72 and 11 before the 2026-11 audit; worldgen was 81
  before the tectonic framework and 103 before M15's landforms), plus the ignored
  `every_biome_in_every_world` and `biome_survey`, run in release), then
  start the first unchecked item.
- **Code audit, 2026-11-09:** `docs/notes/code-audit-2026-11.md` — what was
  measured, what was fixed (generation 3× cheaper per column, relight 2×,
  the frame no longer queued behind background jobs, autosave), and what
  is open. The open work is `docs/plans/engineering-backlog.md`, as
  packages with an order; they are proposals until the owner picks them.
  **Done since:** A1 (the world pipeline is `session.rs`, with six system
  tests) and D1 (ADR-0021 accepted; one edit path). Still the owner's to
  decide: D2 (world versions). D3 (block names in saves) is done
  (ADR-0024).
- **Geology is designed and agreed, not built (2026-11-10):** `docs/geology.md` — the checklist a geologist would test the
  world against, the plate-framework decision, provinces, six ages, strata
  in structural coordinates, the rock catalogue, caves, mineral systems,
  and the five milestones it becomes — and the draft spec for the first,
  `docs/milestones/16-tectonics-and-bedrock.md`. The owner answered all
  of its questions (§16): the terrain gets a plate framework (ADR-0025,
  proposed: terranes at walking scale, plates at world scale, replacing
  the noise *gates* and keeping ADR-0010's shapes); caves only where
  Earth has them; a floor of heat and plastic rock instead of bedrock;
  every tunable a per-world option. **The order of work is his
  (2026-11-10): milestone 16's tasks 1–2 (the framework, then terrain
  placed by it) FIRST, then M15's tasks 2–6, then the rest of milestone
  16** — so landforms are tuned once, on the terrain they ship on.
  **Milestone 16 task 1 is done (2026-11-11):** the tectonic framework,
  `vox_worldgen::tectonics` (`Generator::tectonics()`) — terranes,
  plates, continents grown from cratons, every boundary's kind, the
  `continentalness` and `belt` fields — with fifteen tests and four
  tools (`tectonics_map`, `tectonics_survey`, `belt_jump_scan`,
  `tectonics_cost`); map in `docs/gallery/m16/`. **Task 2 is built
  (2026-11-11): `GENERATOR_VERSION` 9, terrain placed by the framework**
  (continents from crust, ranges on belts, trenches, ocean ridges,
  rifts), at version 8's chunk-generation cost; ADR-0010's guard and
  every M13–M15 test and survey pass. ADR-0025's *As built: task 2* has
  the numbers and three things for the owner to judge (narrow shelves,
  smaller landmasses, rhombic basins). **The owner flew version 9
  (2026-11-11); the polish he asked for after it is done as
  `GENERATOR_VERSION` 10** (milestone 16 spec, task 2b): dry strips across
  ponds, seabeds fining outward, rough coasts alternating rock and beach,
  the LOD's slopes as bright as full resolution's, water darkening with
  depth. Small streams that follow the ground went to M15 (task 5);
  coastal landforms are proposed for M15's catalogue. Version 10's polish
  is carried into versions 18–25 by the M15 merge (2026-11-14). M15 closed
  on version 25 (2026-12-07); milestone 16 resumes with task 2c.
- **Open decision records (2026-11-11):** ADR-0022 (relight and mesh off
  the frame — proposed; **its gate is met** by the owner's bench: the two
  passes hold the frame thread ~320 ms of every sprinting second and the
  1% low is 72–77 fps against a median near 800 — worth building, not
  urgent, and *when* is the owner's to choose); ADR-0023
  (landform processes) is superseded by ADR-0026 (landforms as height
  layers — proposed, built as M15 tasks 1–4); ADR-0024 (block
  names in saves) is accepted and built; ADR-0025 (the tectonic
  framework) is proposed and built (tasks 1–2), to be accepted after the
  owner's flight and bench on version 9.
- **Instruments (from M11):** the P key logs a `VIEW` line (exact position,
  angles, window, settings) and a `hole_census` — the frame re-rendered six
  ways on the player's GPU with pinholes counted per variant. In the cloud
  container `apt-get install mesa-vulkan-drivers` (after `apt-get update`)
  gives lavapipe, and `Renderer::new_headless` + the ignored
  `specks_scratch::specks` test render real frames there (env vars take a
  `VIEW` line; `SPECK_FULLRES=1` adds full resolution).
- **Performance numbers come from `cargo run -p vox-app -- --bench`** (from
  M11): a fixed script over land and ocean at 6 and 8 LOD levels that writes
  `bench/bench-<time>.md` and quits. Compare runs from it, not hand-timed
  flights; close other heavy programs first. It runs in its own world,
  `bench/world-v<generator version>`, never the player's `world/`. `bench/`
  is git-ignored: copy a report worth keeping to `docs/bench/` and commit
  it there.
- **Roadmap after M12:** 13 — Climate & Biomes (spec not yet written; start
  from `docs/vision.md` §10's lessons on biomes and terrain shape). The
  longer-range order, and the owner's ideas for the whole game, are in
  `docs/vision.md` — ideas and a proposed order, not decisions; each becomes a
  milestone spec and ADRs before anything is built.
- **Numbering:** milestones (`M10`, `M11`…) and ADRs (`ADR-0010`, `ADR-0011`…)
  are separate counters. ADRs number decisions in the order they are made;
  milestones number work in the order it is built. Matching numbers are
  coincidence — ADR-0011 (transparency) belongs to milestone M10.
- Milestone 13 — Climate & Biomes (2026-11-01);
  retrospective at the end of `docs/milestones/13-climate-and-biomes.md`,
  catalogue `docs/biomes.md`, gallery `docs/gallery/m13/`. Stage-1 climate
  (ADR-0017: winds, rain shadows, exaggerated lapse rate, deterministic
  maths, built at world load); 23 biomes classified from climate and
  terrain (`Generator::column`); 13 new ground blocks with per-biome
  profiles, sea ice, badlands strata (`GENERATOR_VERSION` 3); the LOD wears
  each biome's ground and grass is tinted from the climate map near and far
  (ADR-0018); every biome in every legal world size. Tools: `world_map`,
  `biome_survey`, `every_biome_in_every_world`, `SPECK_LIT`. Carried: the
  far-horizon LOD pinholes (reproduced at the owner's M13 view), water
  absorbing with depth, seasons.
- Milestone 12 — Performance Pass (2026-11-01);
  retrospective with numbers at the end of
  `docs/milestones/12-performance-pass.md`. Meshing −88% CPU per chunk in
  game (uniform chunks sweep only their boundary, a bitwise face prefilter,
  the snapshot filled by rows, air and hidden uniform chunks skip it);
  sprint fps ~115 → ~740 and the sprint backlog ~1 040 → ~200; LOD as true
  triangles (no zero-area padding, −20% triangles, −28% GPU memory at 8
  levels); draw calls measured (~0.7 ms encode at 8 levels) and batching
  deferred. Carried into M13: relight is now the larger streaming cost
  (~180 ms/s, its M11→M12 doubling unexplained); encode on a weak CPU;
  modest defaults. Benchmarks so far are dev builds (`opt-level = 1`).
- **Milestone 11 — The Horizon** (2026-10-31); retrospective
  with numbers at the end of `docs/milestones/11-the-horizon.md`. Shipped:
  relight back under M10's cost (task 0); per-level ring centring (ADR-0014)
  and eight levels to 64 km; flat-cell LOD merging; Earth curvature and
  horizon culling (ADR-0015); aerial perspective (ADR-0016); `--bench`; the
  headless renderer and the hole census. The white specks were T-junctions in
  the full-resolution greedy mesh (`emit_sealed_rect`); census 84 → 2.
- Milestone 10 — Terrain & the Deep Vertical
  (2026-10-01); retrospective with numbers at the end of
  `docs/milestones/10-terrain-and-deep-vertical.md`. Shipped: the elevation
  field tuned to walking time (ADR-0010); surface- and camera-following
  streaming over a ~20 000-block vertical; the torus with per-world size and
  generator version in `world.meta` (ADR-0012); transparency and water with
  LOD seabed under a translucent sea (ADR-0011); `f64` world positions;
  heightmap pruning; the saved LOD edit overlay; the sparse LOD sampler;
  reversed-Z (ADR-0013). Criterion 8 **partly met**: backlog peaks 410 and
  drains as in M09, but sprint-fly median fell ~180 → ~130 fps with relight
  ~2× M09's — carried into M11 as task 0.
- Milestone 09 — LOD Levels & Streaming Quality (2026-08-25);
  retrospective at the end of `docs/milestones/09-lod-octree-streaming.md`.
  Nearest-first streaming queues and the first-light gate; multi-level
  `LodRing`; heightfield LOD; fog; the ESC settings menu; geomorph (ADR-0009);
  `EditedColumns`; LOD node retirement.
- Milestone 08 — Single-Level LOD (2026-07-09); retrospective at the end of
  `docs/milestones/08-lod-single-level.md`.
- Milestone 07 — Day/Night Cycle (2026-07-06); retrospective at the end of
  `docs/milestones/07-day-night.md`.
- Completed milestones have retrospectives in `docs/milestones/`.
- Milestones 02 (Infinite World, 2026-06-14) and 03 are complete; see their
  retrospectives in `docs/milestones/`.
- Update this section at the end of every working session.
- **Releases:** each completed milestone is tagged and published so every
  version stays playable — see `docs/releases.md` for the scheme, the
  retroactive tag commands, and the release checklist (tag, build, attach the
  binary, capture gallery media, note the fresh-world requirement).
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
