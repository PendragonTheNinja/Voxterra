# ADR-0027: Translucent ice — blocks that let some light through

- **Status:** **Accepted (2026-12-16)** by the owner. Proposed (2026-12-07, milestone 16 task 2c). Accepted after
  the owner's look at it in game.
- **Context:** The owner, flying version 22 (2026-11-15): "went
  underwater around ice and the LOD has no idea what to do", and "ice
  should let some light through, no?". Two things were behind it:
  - **Ice is opaque** (M13, recorded in the registry: "sea ice is walked
    on, and the water beneath it is dark"). ADR-0011 split a block's
    properties into `solid`, `opaque` and `renders`, and every block is
    either air, water (clear: light passes undimmed) or an opaque cube.
    There is no block that passes *some* light.
  - **The LOD caps frozen water.** `lod_surface` raises a polar-sea cell
    to sea level and calls its top ice, and a frozen lake likewise; the
    seabed under it is never sampled. From below, distant sea ice is a
    slab with nothing beneath it but its own hanging skirts.

  Earth's sea ice and lake ice are translucent: a metre of clear lake
  ice passes most daylight, sea ice with its brine and snow much less,
  and under it the water is dim, not black. Glacier ice is blue because
  thick ice absorbs the red.

## Decision

1. **A fourth block property, `filter`** (0–15): how much light a block
   takes from what passes into it, on top of the usual step. Clear blocks
   (air, water) have 0; opaque blocks ignore it (nothing passes). A block
   with `filter > 0` is **not opaque**: light enters it, dimmed. ADR-0011's
   table gains a row:

   | property | question | asked by |
   |---|---|---|
   | `filter` | how much light does it take from what passes? | lighting, the skylight heightmap |

   The heightmap asks **"does it dim the sky?"** (`opaque || filter > 0`),
   not `opaque`: a column's sky stops being full at its highest block
   that takes anything from it. That keeps the invariant every fast path
   relies on — above the heightmap's top, a column is 15 all the way down
   — and puts everything under a filter in the honest flood.

2. **Light into a filter cell loses `filter` more.** Spreading into a
   cell costs 1 + its filter; daylight falling straight down at 15 keeps
   15 through clear cells, as now, and enters a filter cell at
   15 − filter. Below, it is ordinary light under 15 and falls by 1 a
   block, as any light that is not full daylight does. Block light obeys
   the same rule. Nothing else about either flood changes; the border
   ring stays a source only, and an unknown column is still covered.

3. **Ice: solid, not opaque, filter 3.** Under one block of sea or lake
   ice the water holds 12 (about two-thirds of full brightness on the
   light curve), falling a block at a time below — a dim world under the
   ice, dark at 12+ blocks down. Thick ice (an ice sheet's body, under its
   snow) is dark within four blocks. Ice stays solid: walked on, broken,
   targeted.

4. **Ice is drawn in the transparent pass**, near and far. The mesher
   already puts every rendered non-opaque block there and shows the face
   between two different see-through blocks (ice over water); ice gets a
   translucent texture (alpha ~0.7), and the opaque ground behind it is
   now meshed. Ice casts no ambient occlusion (AO asks `opaque`).

5. **The LOD keeps the seabed under frozen water.** `lod_surface` samples
   the ground under sea and lake ice like any other water, and marks the
   cell frozen; the LOD mesher draws a frozen cell's water surface with
   ice's texture. The special cases for ice as a top (the one-block skirt,
   the hand-made underside) go: the surface is seen from below as the
   water's is.

6. **No generator change.** The chunks hold the same blocks; what changes
   is how ice is lit and drawn, and what the LOD samples under it.
   `GENERATOR_VERSION` stays. Light is recomputed on load, so old worlds
   light correctly.

## Consequences

- One more property to ask the right one of. Lighting and the heightmap
  ask `filter`; meshing still asks `opaque`; physics `solid`. A site on
  the wrong one compiles and passes — the M05 lesson — so each gets a
  test that fails on the old code: daylight under one ice block, a
  uniform ice chunk under open sky, the heightmap's top at the ice.
- Uniform chunks of a filter block cannot take the all-clear shortcut
  (15 in every cell); they go through the flood unless no light reaches
  them. Ice is a few percent of a polar world's chunks.
- Under sea ice the deep water is dark (as a covered column is today); a
  diver needs a torch. That is the realistic answer and the one the
  owner asked about: light under the ice, not daylight at the seabed.
- Glass, stained glass and leaves, when they come, are filter blocks
  too; nothing here is ice-specific but the numbers.

## As built (2026-12-08)

Decisions 1–3, 5 and 6 as written. Decision 4 changed in the building,
each change found in a headless render of the default world's sea ice
(gallery `docs/gallery/m16/ice-2c-*`):

- **No face between water and ice** (`MeshInput::shows_face`). The
  mesher showed the face between any two different see-through blocks,
  so under sea ice there were three layers — the ice's top, the ice's
  underside, the water's top — and see-through faces blend in the order
  they are drawn, not by distance: chunk-sized squares of grey and blue
  (by chunk draw order), and pale lines where the ice's underside,
  emitted after its top, was blended over it. Sea ice is one surface,
  its top, seen from both sides (the transparent pass draws both).
- **The ice's top looks into the water** (`looks_into_water`,
  `seen_into_water`, both water shaders). From above it is ice laid over
  water that deepens to `DEEP_WATER` with the depth behind it — ice over
  deep water, not deep water itself; from below it is only itself, lit
  by the daylight on it, the bright ceiling under sea ice.
- **The far view draws one sheet** over frozen water, the ice's, and
  lights the ground under it as the flood would (`ground_sky`: 13 less
  the depth under the ice, so dark below ~12 blocks); ground of
  different light never merges.
- Ice's alpha is 190 of 255 (`ICE_ALPHA`), water's 150.

Tests that failed on the old code first: `daylight_is_dimmed_under_sea_ice`,
`torchlight_is_dimmed_through_ice`, `a_uniform_ice_chunk_under_open_sky_is_dimmed`
(vox-core); `water_under_sea_ice_is_dim_whatever_arrives_first` (vox-app,
top-down and bottom-up delivery); `lod_keeps_the_seabed_under_sea_ice`
(vox-worldgen); `water_and_ice_show_no_face_to_each_other`,
`lod_frozen_water_is_ice_over_water_over_its_bed` (vox-mesh);
`only_water_and_ice_are_translucent` and the shader pins (vox-render).
`ice_sets_the_skylight_heightmap` guards the heightmap's rule. The
generator's output is unchanged (fingerprint as pinned).

The headless renderer's `SPECK_LIT` now lights each column top-down by
the flood's rules (filters included) instead of 15 in every see-through
cell, which had lit the bed under opaque ice.
