//! vox-mesh: chunk → triangle mesh conversion.
//!
//! Headless crate: depends only on vox-core (+ bytemuck for byte casting).
//! Must never depend on wgpu/winit — meshing is pure data transformation
//! and is unit-tested without a GPU.
//!
//! Two meshers live here, permanently:
//!
//! - [`mesh_chunk_naive`]: culled meshing — one quad per visible block
//!   face. Simple, obviously correct, kept forever as the **test oracle**
//!   (NOT dead code; see the differential test).
//! - [`mesh_chunk`]: greedy meshing — coplanar same-block same-facing
//!   visible faces merged into maximal rectangles. Same visible surface,
//!   far fewer quads. The default mesher.
//!
//! Merge criterion: identical block AND identical face direction. When
//! per-face data later grows (textures, ambient occlusion), the criterion
//! must tighten accordingly — and the differential test must keep passing
//! regardless (Milestone 01 spec, criterion 4).

use std::collections::{HashMap, HashSet};
use vox_core::{BlockId, CHUNK_SIZE, Chunk, ChunkPos, LocalPos, World};

/// One mesh vertex. `repr(C)` + Pod so vox-render can cast the vertex
/// buffer straight to bytes for GPU upload.
///
/// Milestone 03 format (texture array, ADR-0003): position, plus texture
/// coordinates `uv` that run `0..W` / `0..H` across a greedy-merged quad (so
/// the layer tiles W×H times under a Repeat sampler) and the texture-array
/// `layer` index for this face.
///
/// M07 (ADR-0007) replaces the single baked `brightness` scalar with the two
/// light channels kept separate so day/night can scale sky without dimming
/// torches:
///
/// - `sky`, `block`: per-corner light, normalized to `0.0..=1.0` (level/15).
///   The shader combines them as `max(sky * sky_scale, block)` — `sky_scale`
///   is a per-frame uniform — then applies the light curve.
/// - `shade`: the time-independent multiplier baked at mesh time — directional
///   face brightness × ambient-occlusion factor. The shader multiplies it in
///   after the light curve.
///
/// Full formula the shader evaluates:
/// `color = tex * shade * light_curve(max(sky * sky_scale, block))`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub layer: u32,
    pub sky: f32,
    pub block: f32,
    pub shade: f32,
}

/// CPU-side mesh: vertex + index buffers ready for GPU upload.
#[derive(Debug, Default)]
pub struct MeshData {
    pub vertices: Vec<Vertex>,
    /// Opaque faces' indices first, then transparent ones (ADR-0011), sharing
    /// the one vertex buffer.
    pub indices: Vec<u32>,
    /// How many of `indices` are opaque: the renderer draws
    /// `indices[..opaque_index_count]` in the opaque pass and the rest in the
    /// transparent pass. One `u32` rather than a second mesh per chunk.
    pub opaque_index_count: u32,
}

impl MeshData {
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// Indices of opaque faces (the opaque pass).
    pub fn opaque_indices(&self) -> &[u32] {
        &self.indices[..self.opaque_index_count as usize]
    }

    /// Indices of transparent faces (the transparent pass), after the opaque
    /// ones in the same buffer.
    pub fn transparent_indices(&self) -> &[u32] {
        &self.indices[self.opaque_index_count as usize..]
    }

    /// Join separately built opaque and transparent faces into one mesh, in
    /// the order the renderer relies on.
    fn joined(mut opaque: MeshData, transparent: MeshData) -> MeshData {
        opaque.opaque_index_count = opaque.indices.len() as u32;
        let base = opaque.vertices.len() as u32;
        opaque.vertices.extend(transparent.vertices);
        opaque
            .indices
            .extend(transparent.indices.iter().map(|&i| i + base));
        opaque
    }

    pub fn quad_count(&self) -> usize {
        self.indices.len() / 6
    }

    /// How many of the triangles in `indices` (a slice of this mesh's, e.g.
    /// [`Self::opaque_indices`]) cover any area — see [`area_triangles`].
    pub fn area_triangles(&self, indices: &[u32]) -> usize {
        area_triangles(indices, |i| self.vertices[i as usize].position)
    }
}

/// How many triangles of `indices` cover area: all but the zero-area ones,
/// whose corners are collinear (a quad's padding half with a repeated
/// corner). The GPU discards those after paying to fetch and transform them,
/// so "submitted" minus this is pure waste (M12 criterion 4). Exact, no
/// tolerance: mesh positions are on a block grid, and a padding corner is a
/// bit-for-bit copy.
pub fn area_triangles(indices: &[u32], position: impl Fn(u32) -> [f32; 3]) -> usize {
    indices
        .chunks_exact(3)
        .filter(|t| has_area(position(t[0]), position(t[1]), position(t[2])))
        .count()
}

/// Are the three corners not collinear? Exact (see [`area_triangles`]).
fn has_area(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> bool {
    let (u, v) = (
        [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
        [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
    );
    u[1] * v[2] - u[2] * v[1] != 0.0
        || u[2] * v[0] - u[0] * v[2] != 0.0
        || u[0] * v[1] - u[1] * v[0] != 0.0
}

/// Vertex format for coarse LOD terrain (ADR-0009).
///
/// Deliberately a separate type from [`Vertex`], not a reuse of it:
///
/// - LOD carries no **block light**. "No block light / caves at distance;
///   LOD stays skylight-only surface" is an explicit M09 non-goal, so that
///   channel was hard-coded `0.0` on every LOD vertex — a field that existed
///   only to be zero.
/// - LOD carries a **morph target** that full-resolution terrain has no use
///   for: the Y this vertex takes at the next coarser level, which the vertex
///   shader lerps toward as the camera approaches the ring boundary so the
///   level swap replaces geometry with geometry that already matches
///   (ADR-0009).
///
/// Trading one for the other keeps this at the same 32 bytes as [`Vertex`],
/// so the honest format costs nothing over aliasing the block-light slot,
/// which would have left `Vertex::block` meaning two different things
/// depending on which pipeline read it.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LodVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub layer: u32,
    pub sky: f32,
    /// Y this vertex morphs to at full morph, in the same node-local space as
    /// `position`. Always emitted — the mesher does not know its node's level —
    /// so the coarsest ring, which has no coarser neighbour to morph toward,
    /// is handled by the shader instead (its morph distance is set to 0,
    /// which holds the factor at 0).
    pub morph_y: f32,
    pub shade: f32,
}

/// CPU-side LOD mesh, ready for GPU upload.
#[derive(Debug, Default)]
pub struct LodMeshData {
    pub vertices: Vec<LodVertex>,
    /// Ground first, then the sea surface (ADR-0011): the renderer draws
    /// `indices[..opaque_index_count]` in the opaque LOD pass and the rest in
    /// the transparent pass, exactly as for chunk meshes.
    pub indices: Vec<u32>,
    /// How many of `indices` are opaque.
    pub opaque_index_count: u32,
    /// Node-local Y bounds of everything this mesh can occupy, morph targets
    /// and skirts included.
    ///
    /// The renderer builds the culling AABB from these rather than from the
    /// world's Y band. That mattered little when the world was 256 blocks tall;
    /// with M10's ~20 000-block range, a band-height AABB would span the whole
    /// world and vertical frustum culling would stop rejecting anything.
    pub y_min: f32,
    pub y_max: f32,
}

impl LodMeshData {
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// Indices of the ground (the opaque pass).
    pub fn opaque_indices(&self) -> &[u32] {
        &self.indices[..self.opaque_index_count as usize]
    }

    /// Indices of the sea surface (the transparent pass).
    pub fn transparent_indices(&self) -> &[u32] {
        &self.indices[self.opaque_index_count as usize..]
    }

    /// Triangles, three indices each. LOD is not made of quads: fans and
    /// zipped walls share vertices between triangles (M12 task 2).
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// As [`MeshData::area_triangles`], counting a triangle with area at
    /// rest OR at full morph (ADR-0009). A wall between two cells level now
    /// but not once morphed has zero height at rest and opens as the camera
    /// nears its ring's edge; it is geometry the morph needs, not padding,
    /// and dropping it is the see-through hole `mesh_lod_heightfield_with`
    /// documents. Morph moves only Y, to `morph_y`.
    pub fn area_triangles(&self, indices: &[u32]) -> usize {
        let rest = |i: u32| self.vertices[i as usize].position;
        let morphed = |i: u32| {
            let v = &self.vertices[i as usize];
            [v.position[0], v.morph_y, v.position[2]]
        };
        indices
            .chunks_exact(3)
            .filter(|t| {
                has_area(rest(t[0]), rest(t[1]), rest(t[2]))
                    || has_area(morphed(t[0]), morphed(t[1]), morphed(t[2]))
            })
            .count()
    }
}

/// Read-only views of a chunk's six face-neighbors, used for cross-chunk
/// face culling. A `None` neighbor (unloaded / nonexistent chunk) is
/// treated as air, so faces on the edge of the loaded world are emitted —
/// unless the caller marks it SEALED (M10 A3): absent and never coming, and
/// meshed as the chunk's own edge continued outward. See
/// [`ChunkNeighbors::with_sealed`].
///
/// This type — rather than `&World` — is the mesher input so that meshing
/// stays trivially parallelizable: a meshing job borrows exactly seven
/// chunks and nothing else.
///
/// Task 2 (M06) widened this from the 6 face neighbors to all **26**: smooth
/// per-vertex lighting samples diagonally, so a face on a chunk edge reads
/// cells that live in edge- and corner-adjacent chunks. Neighbors are indexed
/// by a `(dx,dy,dz)` offset in `{-1,0,1}³` (excluding `0,0,0`). The public
/// constructors are unchanged (`NONE`, `of`), so callers need no edits.
#[derive(Clone, Copy)]
pub struct ChunkNeighbors<'a> {
    /// Indexed by `neighbor_slot(dx,dy,dz)`; `None` = unloaded/absent (air).
    slots: [Option<&'a Chunk>; 27],
    /// Same indexing. `true` on an absent FACE slot = never coming: the shell
    /// there continues the chunk's own edge. Ignored where the slot holds a
    /// chunk.
    sealed: [bool; 27],
}

impl Default for ChunkNeighbors<'_> {
    fn default() -> Self {
        Self::NONE
    }
}

/// Map an offset in `{-1,0,1}³` to a 0..27 slot (the center `0,0,0` slot is
/// unused but kept so the index math is a simple base-3 pack).
#[inline]
fn neighbor_slot(dx: i64, dy: i64, dz: i64) -> usize {
    (((dx + 1) * 3 + (dy + 1)) * 3 + (dz + 1)) as usize
}

impl<'a> ChunkNeighbors<'a> {
    /// No neighbors: standalone-chunk behavior (all border faces emitted).
    pub const NONE: ChunkNeighbors<'static> = ChunkNeighbors {
        slots: [None; 27],
        sealed: [false; 27],
    };

    /// Gather all 26 neighbors of `pos` from a world.
    pub fn of(world: &'a World, pos: ChunkPos) -> Self {
        let mut slots = [None; 27];
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if dx == 0 && dy == 0 && dz == 0 {
                        continue;
                    }
                    slots[neighbor_slot(dx, dy, dz)] =
                        world.chunk(ChunkPos::new(pos.x + dx, pos.y + dy, pos.z + dz));
                }
            }
        }
        Self {
            slots,
            sealed: [false; 27],
        }
    }

    /// The neighbor chunk at offset `(dx,dy,dz)` (each in -1..=1).
    #[inline]
    fn at(&self, dx: i64, dy: i64, dz: i64) -> Option<&'a Chunk> {
        self.slots[neighbor_slot(dx, dy, dz)]
    }

    /// Builder: set the neighbor at offset `(dx,dy,dz)`. Chainable; mainly for
    /// tests that supply a specific neighbor against `NONE`.
    pub fn with(mut self, dx: i64, dy: i64, dz: i64, chunk: &'a Chunk) -> Self {
        self.slots[neighbor_slot(dx, dy, dz)] = Some(chunk);
        self
    }

    /// Mark the FACE neighbour at `(dx,dy,dz)` as sealed: absent and never
    /// coming (M10 A3). The mesher treats it as **the chunk's own edge
    /// continued outward**: each shell cell on that side copies the nearest
    /// cell of the chunk — block, sky light and block light alike.
    ///
    /// Both halves of that matter. As plain air with no light, an absent
    /// neighbour (a) drew a floor into the void under every column's lowest
    /// loaded chunk, plainly visible from underground, and (b) dragged the
    /// smooth light and AO of every face on the chunk's edge toward zero, so
    /// the rim of the loaded disc drew as a dark jagged line — the chunk
    /// staircase — right across flat ground. Continuing the edge fixes both at
    /// once: the shell cell across any face is a copy of the cell itself, so
    /// no face toward the seal is ever open, and edge vertices average the
    /// same light and occlusion as interior ones.
    ///
    /// Whether a neighbour is coming is a streaming question the mesher cannot
    /// answer, so the caller decides. A present chunk in the slot takes
    /// precedence; the flag is then ignored. Only the six face offsets can be
    /// sealed; edge and corner shell cells follow the faces they lie beyond.
    pub fn with_sealed(mut self, dx: i64, dy: i64, dz: i64) -> Self {
        assert!(
            dx.abs() + dy.abs() + dz.abs() == 1,
            "only face neighbours can be sealed (got {dx}, {dy}, {dz})"
        );
        self.sealed[neighbor_slot(dx, dy, dz)] = true;
        self
    }

    /// Face-neighbor builder shortcuts.
    pub fn with_neg_x(self, c: &'a Chunk) -> Self {
        self.with(-1, 0, 0, c)
    }
    pub fn with_pos_x(self, c: &'a Chunk) -> Self {
        self.with(1, 0, 0, c)
    }
    pub fn with_neg_y(self, c: &'a Chunk) -> Self {
        self.with(0, -1, 0, c)
    }
    pub fn with_pos_y(self, c: &'a Chunk) -> Self {
        self.with(0, 1, 0, c)
    }
    pub fn with_neg_z(self, c: &'a Chunk) -> Self {
        self.with(0, 0, -1, c)
    }
    pub fn with_pos_z(self, c: &'a Chunk) -> Self {
        self.with(0, 0, 1, c)
    }
}

/// Padded 34³ snapshot of everything the meshers sample (ADR-0006): per cell
/// the block id and the packed light scalar (`max(block_light, sky_light)`),
/// center from the chunk, the 1-cell shell from neighbors (absent cells read
/// as air / light 0 — the same standalone behavior as before). The hot
/// meshing loops then run against flat arrays with no palette decodes and no
/// chunk-boundary branching — the same "pay one bounded gather up front"
/// design as the relight engine's `PaddedChunk` (M05).
///
/// Task 1 (M06) fills the shell from the six FACE neighbors only, because
/// that is all today's per-face sampling reads; edge/corner cells stay air
/// until per-vertex sampling lands (task 2), which will widen the fill to
/// all 26 neighbors.
pub struct MeshInput {
    /// 34³ block ids; shell cells default to AIR.
    block: Vec<BlockId>,
    /// 34³ sky light levels (0..=15); shell defaults to 0. Kept separate from
    /// block light (M07 / ADR-0007) so the shader can scale sky by time of day
    /// without touching torches. The M06 `max(sky, block)` collapse is gone.
    sky: Vec<u8>,
    /// 34³ block light levels (0..=15); shell defaults to 0.
    block_light: Vec<u8>,
    /// 34³: does the cell's block occlude (hide the face behind it, cast AO)?
    /// Evaluated once per cell from the caller's `occludes`, so the hot loops
    /// index a map instead of calling back (ADR-0011).
    opaque: Vec<bool>,
    all_air: bool,
}

const PAD: usize = CHUNK_SIZE + 2;

impl MeshInput {
    #[inline]
    fn idx(x: usize, y: usize, z: usize) -> usize {
        x + y * PAD + z * PAD * PAD
    }

    /// Chunk-relative coords (each in `-1..=32`) to the padded index.
    #[inline]
    fn cidx(x: i32, y: i32, z: i32) -> usize {
        Self::idx((x + 1) as usize, (y + 1) as usize, (z + 1) as usize)
    }

    /// Is the cell at chunk-relative coords air? (Absent neighbors are air.)
    /// Air is the only block that renders nothing, so this is also "has no
    /// geometry" — the registry asserts the equivalence.
    #[inline]
    pub fn is_air(&self, x: i32, y: i32, z: i32) -> bool {
        self.block[Self::cidx(x, y, z)].is_air()
    }

    /// Does the cell's block occlude — hide the face behind it, cast AO?
    #[inline]
    pub fn is_opaque(&self, x: i32, y: i32, z: i32) -> bool {
        self.opaque[Self::cidx(x, y, z)]
    }

    /// THE face rule (ADR-0011), for a face of `block` toward the cell at
    /// chunk-relative `n`:
    ///
    /// - the neighbour renders nothing (air): emit;
    /// - the neighbour is opaque: cull;
    /// - the neighbour renders but is not opaque: cull if it is the same block.
    ///
    /// The last clause is what makes an ocean cost a surface instead of a
    /// volume: water-water faces vanish. Both meshers use this, or the
    /// differential test catches the drift.
    ///
    /// And between water and ice no face is drawn (ADR-0027): sea ice is one
    /// surface, its top, seen from either side. See-through faces blend in
    /// the order they are drawn, not by distance, and a second face under
    /// the ice — the water's, or the ice's own underside — came out as
    /// chunk-sized squares of grey and blue.
    #[inline]
    fn shows_face(&self, block: BlockId, n: [i32; 3]) -> bool {
        use vox_core::registry::{ICE, WATER};
        let nb = self.block(n[0], n[1], n[2]);
        !self.is_opaque(n[0], n[1], n[2])
            && nb != block
            && !matches!((block, nb), (WATER, ICE) | (ICE, WATER))
    }

    /// Block id at chunk-relative coords.
    #[inline]
    pub fn block(&self, x: i32, y: i32, z: i32) -> BlockId {
        self.block[Self::cidx(x, y, z)]
    }

    /// Sky light level (0..=15) at chunk-relative coords (0 in absent
    /// neighbors).
    #[inline]
    pub fn sky(&self, x: i32, y: i32, z: i32) -> u8 {
        self.sky[Self::cidx(x, y, z)]
    }

    /// Block light level (0..=15) at chunk-relative coords (0 in absent
    /// neighbors).
    #[inline]
    pub fn block_light(&self, x: i32, y: i32, z: i32) -> u8 {
        self.block_light[Self::cidx(x, y, z)]
    }

    /// Build the snapshot from a chunk and its face neighbors. `occludes`
    /// answers the registry's `is_opaque` for a block id.
    pub fn build(
        chunk: &Chunk,
        neighbors: &ChunkNeighbors,
        mut occludes: impl FnMut(BlockId) -> bool,
    ) -> Self {
        let n = CHUNK_SIZE;
        let mut block = vec![BlockId::AIR; PAD * PAD * PAD];
        let mut sky = vec![0u8; PAD * PAD * PAD];
        let mut block_light = vec![0u8; PAD * PAD * PAD];

        // Center. Uniform chunks skip the per-cell palette decode entirely.
        if chunk.is_uniform() {
            let b = chunk.get(LocalPos::new(0, 0, 0));
            if !b.is_air() {
                for z in 1..=n {
                    for y in 1..=n {
                        let row = Self::idx(1, y, z);
                        block[row..row + n].fill(b);
                    }
                }
            }
        } else {
            // A row at a time: X runs are contiguous here and in the chunk,
            // and `decode_row` unpacks without a division per cell (M12).
            let mut row = [BlockId::AIR; CHUNK_SIZE];
            for z in 0..n {
                for y in 0..n {
                    chunk.decode_row(y, z, &mut row);
                    let at = Self::idx(1, y + 1, z + 1);
                    block[at..at + n].copy_from_slice(&row);
                }
            }
        }
        // Light likewise; a dark chunk (buried rock, the deep sea) has none.
        if chunk.has_light() {
            let (mut s_row, mut b_row) = ([0u8; CHUNK_SIZE], [0u8; CHUNK_SIZE]);
            for z in 0..n {
                for y in 0..n {
                    chunk.light_row(y, z, &mut s_row, &mut b_row);
                    let at = Self::idx(1, y + 1, z + 1);
                    sky[at..at + n].copy_from_slice(&s_row);
                    block_light[at..at + n].copy_from_slice(&b_row);
                }
            }
        }

        // Shell: every cell with a component at -1 or n (edges and corners
        // included, not just faces — smooth lighting samples diagonally). For
        // each shell coord, the offset of the out-of-range components picks the
        // owning neighbor; the in-range components index into it (wrapping the
        // out-of-range ones to the neighbor's touching layer). Absent
        // neighbors stay AIR / light 0 (standalone-chunk behavior).
        let sz = n as i32;
        let wrap = |c: i32| -> (i64, u8) {
            // (neighbor offset along this axis, local coord within it).
            if c < 0 {
                (-1, (n as i32 - 1) as u8)
            } else if c >= sz {
                (1, 0)
            } else {
                (0, c as u8)
            }
        };
        for z in -1..=sz {
            for y in -1..=sz {
                // Where y and z are inside, only the row's two ends are shell.
                let inside = (0..sz).contains(&y) && (0..sz).contains(&z);
                let xs = if inside { 1 + sz } else { 1 };
                for x in (-1..=sz).step_by(xs as usize) {
                    let (dx, lx) = wrap(x);
                    let (dy, ly) = wrap(y);
                    let (dz, lz) = wrap(z);
                    let Some(nb) = neighbors.at(dx, dy, dz) else {
                        continue;
                    };
                    let lp = LocalPos::new(lx, ly, lz);
                    let i = Self::cidx(x, y, z);
                    block[i] = nb.get(lp);
                    sky[i] = nb.sky_light(lp);
                    block_light[i] = nb.block_light(lp);
                }
            }
        }

        // Sealed neighbours: continue the chunk's own edge outward (see
        // `ChunkNeighbors::with_sealed`). Each shell cell in an ABSENT slot
        // with a sealed axis copies the cell reached by clamping its sealed
        // axes back into the chunk. That source never has a sealed axis
        // itself, so nothing this pass writes is read by it again, and the
        // order of the walk does not matter.
        if neighbors.sealed.iter().any(|&s| s) {
            let off = |c: i32| -> i64 {
                if c < 0 {
                    -1
                } else if c >= sz {
                    1
                } else {
                    0
                }
            };
            for z in -1..=sz {
                for y in -1..=sz {
                    for x in -1..=sz {
                        let (dx, dy, dz) = (off(x), off(y), off(z));
                        if (dx, dy, dz) == (0, 0, 0)
                            || neighbors.slots[neighbor_slot(dx, dy, dz)].is_some()
                        {
                            continue; // interior, or a present neighbour's real cells
                        }
                        let sealed_axis = |d: i64, slot: usize| d != 0 && neighbors.sealed[slot];
                        let clamp_if = |c: i32, d: i64, slot: usize| {
                            if sealed_axis(d, slot) {
                                c.clamp(0, sz - 1)
                            } else {
                                c
                            }
                        };
                        let from = (
                            clamp_if(x, dx, neighbor_slot(dx, 0, 0)),
                            clamp_if(y, dy, neighbor_slot(0, dy, 0)),
                            clamp_if(z, dz, neighbor_slot(0, 0, dz)),
                        );
                        if from == (x, y, z) {
                            continue; // no sealed axis: stays air, light 0
                        }
                        let (src, dst) = (Self::cidx(from.0, from.1, from.2), Self::cidx(x, y, z));
                        block[dst] = block[src];
                        sky[dst] = sky[src];
                        block_light[dst] = block_light[src];
                    }
                }
            }
        }

        // After the shell (sealed extension included), so every cell's
        // opacity follows the block it finally holds. Memoised per block id:
        // a chunk and its neighbours hold a handful of distinct blocks.
        let mut memo: Vec<(BlockId, bool)> = Vec::new();
        let opaque = block
            .iter()
            .map(|&b| {
                if b.is_air() {
                    return false;
                }
                if let Some(&(_, o)) = memo.iter().find(|&&(id, _)| id == b) {
                    return o;
                }
                let o = occludes(b);
                memo.push((b, o));
                o
            })
            .collect();

        Self {
            block,
            sky,
            block_light,
            opaque,
            all_air: chunk.is_all_air(),
        }
    }
}

/// Directional shading per (axis, positive sign): top brightest, bottom
/// darkest, so geometry reads as 3D before real lighting exists. Shared by
/// both meshers — the differential test compares vertex colors, so any
/// divergence between the two is caught.
fn face_brightness(axis: usize, positive: bool) -> f32 {
    match (axis, positive) {
        (0, true) => 0.75,  // +X east
        (0, false) => 0.65, // -X west
        (1, true) => 1.0,   // +Y top
        (1, false) => 0.45, // -Y bottom
        (2, true) => 0.8,   // +Z south
        (2, false) => 0.6,  // -Z north
        _ => unreachable!("axis is 0..3"),
    }
}

/// Map a 0..=15 light level to a brightness multiplier. Non-linear so the
/// falloff looks natural, with a small ambient floor so unlit areas are dim
/// but not pure black (caves stay barely navigable). Combined multiplicatively
/// with the directional face shading.
/// Map a fractional 0..=15 light amount to a brightness multiplier. Smooth
/// per-corner light averages neighboring cells, so the value is not an
/// integer. Non-linear (gamma) with a small ambient floor so unlit areas are
/// dim but not pure black; combined multiplicatively with directional face
/// shading.
fn light_curve_f(level: f32) -> f32 {
    // Ambient floor: brightness where NO light reaches (sealed cave, overhang
    // underside). M07 task 4: a hair above zero — "almost black" rather than a
    // dead #000, at the owner's request (softens the M06 0.035 choice). Night
    // darkness comes from the sky channel × sky_scale, not this floor. Must
    // match the WGSL light_curve() and the CLAUDE.md note.
    const AMBIENT: f32 = 0.004;
    let t = (level / 15.0).clamp(0.0, 1.0);
    // Steep falloff (exponent > 1, ~inverse-square feel) so light fades
    // GRADUALLY into darkness across the low levels instead of holding bright
    // then snapping to black. Higher = more dramatic; lower = flatter.
    let curved = t.powf(1.8);
    AMBIENT + (1.0 - AMBIENT) * curved
}

/// Unit vector along `axis`.
fn axis_unit(axis: usize) -> [f32; 3] {
    let mut v = [0.0; 3];
    v[axis] = 1.0;
    v
}

/// The four corners of a face, as (du, dv) in {0,1}², in emit order
/// (0,0)→(1,0)→(1,1)→(0,1) so it matches `emit_rect`'s corner walk.
const CORNER_DUV: [(i32, i32); 4] = [(0, 0), (1, 0), (1, 1), (0, 1)];

/// Smooth per-corner light for one visible face cell (ADR-0006 / M06 task 2).
///
/// `cell` is the solid block's chunk-relative coords; `axis`/`positive` its
/// outward face; `u_axis`/`v_axis` the in-plane axes (matching `FACE_DIRS`).
/// The face's light comes from the AIR side — the plane one step out along
/// the normal. Each corner averages the (up to 4) cells of that air-plane
/// which touch the corner: the face cell itself, its two edge-neighbors along
/// ±u and ±v, and the diagonal. This yields gradients across the face instead
/// of one flat value, and darkens corners tucked against geometry.
///
/// Ambient-occlusion-aware averaging: a solid diagonal that sits behind two
/// solid edges is fully occluded, so it (and its light, 0) still drags the
/// corner down — which is exactly the soft contact-shadow AO wants. We keep
/// the average over all four samples (solid cells contribute their light,
/// which is ~0 inside geometry), giving smooth light and AO in one pass. The
/// dedicated 3-neighbor AO term lands in task 3; this is the light half.
///
/// M07 (ADR-0007): returns the **sky** and **block** light averages as two
/// independent channels (each 0.0..=15.0 fractional), so the shader can scale
/// sky by time of day while leaving block light (torches) alone. The averaging
/// — including AO-darkening from solid neighbors contributing their ~0 light —
/// happens per channel identically.
fn corner_lights_2ch(
    input: &MeshInput,
    cell: [i32; 3],
    axis: usize,
    positive: bool,
    u_axis: usize,
    v_axis: usize,
) -> ([f32; 4], [f32; 4]) {
    // The air cell directly in front of the face.
    let mut front = cell;
    front[axis] += if positive { 1 } else { -1 };

    let sample = |du: i32, dv: i32| -> (u8, u8) {
        let mut c = front;
        c[u_axis] += du;
        c[v_axis] += dv;
        (
            input.sky(c[0], c[1], c[2]),
            input.block_light(c[0], c[1], c[2]),
        )
    };

    let mut sky = [0.0f32; 4];
    let mut block = [0.0f32; 4];
    for (k, &(cu, cv)) in CORNER_DUV.iter().enumerate() {
        // Corner (cu,cv) in {0,1}² touches the front cell and its neighbors
        // toward that corner: the four touching air cells are at
        // (0,0), (su,0), (0,sv), (su,sv) where su = 2*cu-1, sv = 2*cv-1.
        let su = 2 * cu - 1;
        let sv = 2 * cv - 1;
        let (sa, ba) = sample(0, 0);
        let (sb, bb) = sample(su, 0);
        let (sc, bc) = sample(0, sv);
        let (sd, bd) = sample(su, sv);
        sky[k] = (sa as f32 + sb as f32 + sc as f32 + sd as f32) / 4.0;
        block[k] = (ba as f32 + bb as f32 + bc as f32 + bd as f32) / 4.0;
    }
    (sky, block)
}

/// Classic per-corner ambient occlusion (M06 task 3). Independent of light:
/// a corner tucked into solid geometry darkens even under full skylight,
/// which is what gives blocks their sense of contact shadow and depth.
///
/// For each face corner, look at the three cells that border it IN THE
/// AIR-SIDE PLANE (one step out along the face normal): the two "side" cells
/// (edge-adjacent along ±u and ±v toward the corner) and the "corner" cell
/// (the diagonal). Occluders are non-air cells. The standard rule:
///   - both sides occluded            -> level 0 (darkest)
///   - otherwise 3 - (s1 + s2 + corn) -> level 1..3
///
/// Returned as a 0..=3 level per corner (emit order), mapped to a brightness
/// factor by `ao_factor`.
fn corner_ao(
    input: &MeshInput,
    cell: [i32; 3],
    axis: usize,
    positive: bool,
    u_axis: usize,
    v_axis: usize,
) -> [u8; 4] {
    let mut front = cell;
    front[axis] += if positive { 1 } else { -1 };

    // Occluder = non-air cell one step out, offset by (du,dv) in the plane.
    let occ = |du: i32, dv: i32| -> u8 {
        let mut c = front;
        c[u_axis] += du;
        c[v_axis] += dv;
        // Occluders are OPAQUE cells (ADR-0011): water beside the seabed must
        // not darken it.
        u8::from(input.is_opaque(c[0], c[1], c[2]))
    };

    let mut out = [3u8; 4];
    for (k, &(cu, cv)) in CORNER_DUV.iter().enumerate() {
        let su = 2 * cu - 1; // -1 or +1 toward this corner along u
        let sv = 2 * cv - 1; // and along v
        let side1 = occ(su, 0);
        let side2 = occ(0, sv);
        let corner = occ(su, sv);
        out[k] = if side1 == 1 && side2 == 1 {
            0
        } else {
            3 - (side1 + side2 + corner)
        };
    }
    out
}

/// Map an AO level (0 darkest .. 3 none) to a brightness multiplier. Tuned in
/// task 5 against real scenes; kept gentle so AO shapes creases without
/// crushing them to black.
fn ao_factor(level: u8) -> f32 {
    // level: 0,1,2,3 -> increasing brightness. 3 = fully lit (1.0).
    const AO: [f32; 4] = [0.55, 0.70, 0.85, 1.0];
    AO[level as usize]
}

/// The six face directions as (normal axis, positive sign, u axis, v axis).
/// The u/v axes are chosen so that unit(u) × unit(v) == the outward normal
/// (verified by hand; don't reorder casually):
///   +X: Y×Z=+X   -X: Z×Y=-X
///   +Y: Z×X=+Y   -Y: X×Z=-Y
///   +Z: X×Y=+Z   -Z: Y×X=-Z
/// With this choice, emitting corners base, base+u, base+u+v, base+v gives
/// CCW winding viewed from outside — matching wgpu's default front face.
/// Which cells could show a face, per direction, as bit rows — the greedy
/// mesher's prefilter (M12 task 1).
///
/// The mask sweep visits 6 × 32³ cells per chunk, and before this asked each
/// one the full face question through the padded arrays — ~180 instructions
/// a cell, nearly all of them answering "no": a surface chunk has a few
/// thousand visible faces among its 196 608 candidates. Rows of 32 cells
/// along X as `u64` bits answer the cheap part of the question for 32 cells
/// at once: a face needs a block that renders, against a neighbour that does
/// not occlude, and — when only one non-occluding block is anywhere in reach
/// (water, in practice) — not two of those meeting. Only cells that pass are
/// asked the real question (`MeshInput::shows_face`), so this can only drop
/// cells that question would reject: the mesh is identical, which
/// `prefiltered_greedy_mesh_is_identical` pins.
struct FaceCandidates {
    /// Per direction (`FACE_DIRS` order), per `(y, z)` at `y * 32 + z`: bit
    /// `x` set if the cell at `(x, y, z)` might show that face.
    rows: Vec<u32>,
    /// Per direction and slice: does any cell in the slice pass?
    slice_any: [[bool; CHUNK_SIZE]; 6],
}

impl FaceCandidates {
    fn new(input: &MeshInput) -> Self {
        // Padded rows: bit x + 1 is chunk x (-1..=32), row (y + 1) + (z + 1) * PAD.
        let mut renders = vec![0u64; PAD * PAD];
        let mut opaque = vec![0u64; PAD * PAD];
        let mut clear = vec![0u64; PAD * PAD];
        let mut clear_block: Option<BlockId> = None;
        let mut one_clear = true;
        for z in 0..PAD {
            for y in 0..PAD {
                let r = y + z * PAD;
                for x in 0..PAD {
                    let i = MeshInput::idx(x, y, z);
                    let b = input.block[i];
                    if b.is_air() {
                        continue;
                    }
                    renders[r] |= 1 << x;
                    if input.opaque[i] {
                        opaque[r] |= 1 << x;
                    } else {
                        clear[r] |= 1 << x;
                        match clear_block {
                            None => clear_block = Some(b),
                            Some(c) if c != b => one_clear = false,
                            Some(_) => {}
                        }
                    }
                }
            }
        }
        let n = CHUNK_SIZE;
        let mut rows = vec![0u32; 6 * n * n];
        let mut slice_any = [[false; CHUNK_SIZE]; 6];
        for (d, &(axis, positive, _, _)) in FACE_DIRS.iter().enumerate() {
            let step: isize = if positive { 1 } else { -1 };
            let mut all_rows = 0u32;
            for z in 0..n {
                for y in 0..n {
                    let r = (y + 1) + (z + 1) * PAD;
                    // The neighbour's row, shifted so its bits line up with
                    // this row's cells.
                    let neighbour = |plane: &[u64]| match axis {
                        0 if positive => plane[r] >> 1,
                        0 => plane[r] << 1,
                        1 => plane[(r as isize + step) as usize],
                        _ => plane[(r as isize + step * PAD as isize) as usize],
                    };
                    let mut cand = renders[r] & !neighbour(&opaque);
                    if one_clear {
                        cand &= !(clear[r] & neighbour(&clear));
                    }
                    let bits = (cand >> 1) as u32;
                    rows[d * n * n + y * n + z] = bits;
                    all_rows |= bits;
                    if bits != 0 {
                        match axis {
                            1 => slice_any[d][y] = true,
                            2 => slice_any[d][z] = true,
                            _ => {}
                        }
                    }
                }
            }
            if axis == 0 {
                for (x, any) in slice_any[d].iter_mut().enumerate() {
                    *any = all_rows >> x & 1 != 0;
                }
            }
        }
        Self { rows, slice_any }
    }

    /// Might the cell at chunk coords `c` show face `d`?
    #[inline]
    fn has(&self, d: usize, c: [i32; 3]) -> bool {
        let n = CHUNK_SIZE;
        self.rows[d * n * n + c[1] as usize * n + c[2] as usize] >> c[0] & 1 != 0
    }
}

const FACE_DIRS: [(usize, bool, usize, usize); 6] = [
    (0, true, 1, 2),
    (0, false, 2, 1),
    (1, true, 2, 0),
    (1, false, 0, 2),
    (2, true, 0, 1),
    (2, false, 1, 0),
];

/// Push one axis-aligned `w`×`h` rectangle (4 vertices, 2 CCW triangles).
#[allow(clippy::too_many_arguments)]
fn emit_rect(
    mesh: &mut MeshData,
    base: [f32; 3],
    u_dir: [f32; 3],
    v_dir: [f32; 3],
    w: f32,
    h: f32,
    layer: u32,
    // Per-corner light channels + baked shade, in emit order
    // (0,0)→(w,0)→(w,h)→(0,h). `sky`/`block` are normalized 0..=1; `shade` is
    // face-brightness × AO. Smooth lighting varies these across the quad; the
    // shader interpolates them (ADR-0007).
    corner_sky: [f32; 4],
    corner_block: [f32; 4],
    corner_shade: [f32; 4],
    // Whether to flip the triangle diagonal (00-11 vs 01-10). Chosen so AO/
    // light interpolation never produces the "butterfly" anisotropy on a
    // gradient (M06). false = default diagonal (0,2); true = (1,3).
    flip: bool,
) {
    // UVs run 0..w / 0..h so the texture-array layer tiles w×h times across
    // a greedy-merged quad under a Repeat sampler (ADR-0003).
    let corner = |du: f32, dv: f32, sky: f32, block: f32, shade: f32| Vertex {
        position: [
            base[0] + u_dir[0] * du + v_dir[0] * dv,
            base[1] + u_dir[1] * du + v_dir[1] * dv,
            base[2] + u_dir[2] * du + v_dir[2] * dv,
        ],
        uv: [du, dv],
        layer,
        sky,
        block,
        shade,
    };

    let base_index = mesh.vertices.len() as u32;
    mesh.vertices.push(corner(
        0.0,
        0.0,
        corner_sky[0],
        corner_block[0],
        corner_shade[0],
    ));
    mesh.vertices.push(corner(
        w,
        0.0,
        corner_sky[1],
        corner_block[1],
        corner_shade[1],
    ));
    mesh.vertices.push(corner(
        w,
        h,
        corner_sky[2],
        corner_block[2],
        corner_shade[2],
    ));
    mesh.vertices.push(corner(
        0.0,
        h,
        corner_sky[3],
        corner_block[3],
        corner_shade[3],
    ));
    let b = base_index;
    if flip {
        // Diagonal through corners 1 and 3.
        mesh.indices
            .extend_from_slice(&[b + 1, b + 2, b + 3, b + 1, b + 3, b]);
    } else {
        // Default diagonal through corners 0 and 2.
        mesh.indices
            .extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    }
}

/// Per-corner displayed brightness at **full daylight** (`sky_scale = 1`):
/// `shade * light_curve(max(sky, block))`. Used only to pick the triangulation
/// diagonal. The true runtime brightness depends on the per-frame `sky_scale`,
/// but the diagonal must be baked at mesh time, so we bake it for the daytime
/// gradient — the case where smooth gradients are brightest and butterfly
/// artifacts most visible. At full day with no block light this equals the M06
/// value exactly, so flip decisions are unchanged there. `sky`/`block` are the
/// normalized (0..=1) per-corner channels.
fn daytime_brightness(sky: [f32; 4], block: [f32; 4], shade: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|k| shade[k] * light_curve_f(sky[k].max(block[k]) * 15.0))
}

/// Choose the triangulation diagonal so the two triangles' shared edge runs
/// between the corners with the CLOSER brightness — the standard fix for the
/// anisotropic-interpolation ("butterfly") artifact on AO/light gradients.
fn choose_flip(c: [f32; 4]) -> bool {
    // Flip when the 0-2 diagonal spans the larger contrast.
    (c[0] - c[2]).abs() > (c[1] - c[3]).abs()
}

// ---------------------------------------------------------------------------
// Naive culled mesher — the oracle
// ---------------------------------------------------------------------------

/// Culled meshing: one quad per solid-block face bordering a non-solid
/// block. Kept forever as the correctness oracle for [`mesh_chunk`].
///
/// `layer_of(block, face_index)` returns the texture-array layer for that
/// block's given face. `face_index` matches `FACE_DIRS` order
/// (0:+X 1:-X 2:+Y 3:-Y 4:+Z 5:-Z), which is also the registry's face order.
pub fn mesh_chunk_naive(
    chunk: &Chunk,
    neighbors: &ChunkNeighbors,
    mut layer_of: impl FnMut(BlockId, usize) -> u32,
    occludes: impl FnMut(BlockId) -> bool,
) -> MeshData {
    let mut mesh = MeshData::default();
    let mut transparent = MeshData::default();
    let input = MeshInput::build(chunk, neighbors, occludes);
    if input.all_air {
        return mesh;
    }

    for pos in LocalPos::iter() {
        let coords = [pos.x() as i32, pos.y() as i32, pos.z() as i32];
        let block = input.block(coords[0], coords[1], coords[2]);
        if block.is_air() {
            continue;
        }

        for (face_index, &(axis, positive, u_axis, v_axis)) in FACE_DIRS.iter().enumerate() {
            let mut neighbor = coords;
            neighbor[axis] += if positive { 1 } else { -1 };
            if !input.shows_face(block, neighbor) {
                continue;
            }

            // Positive faces sit at the far side of the block cell.
            let mut base = [coords[0] as f32, coords[1] as f32, coords[2] as f32];
            if positive {
                base[axis] += 1.0;
            }
            // Smooth per-corner sky/block light from the air side (kept
            // separate for day/night), plus the baked time-independent shade
            // (directional face brightness × AO).
            let dir_shade = face_brightness(axis, positive);
            let (sky15, block15) =
                corner_lights_2ch(&input, coords, axis, positive, u_axis, v_axis);
            let ao = corner_ao(&input, coords, axis, positive, u_axis, v_axis);
            let c_sky = [
                sky15[0] / 15.0,
                sky15[1] / 15.0,
                sky15[2] / 15.0,
                sky15[3] / 15.0,
            ];
            let c_block = [
                block15[0] / 15.0,
                block15[1] / 15.0,
                block15[2] / 15.0,
                block15[3] / 15.0,
            ];
            let c_shade = [
                dir_shade * ao_factor(ao[0]),
                dir_shade * ao_factor(ao[1]),
                dir_shade * ao_factor(ao[2]),
                dir_shade * ao_factor(ao[3]),
            ];
            let flip = choose_flip(daytime_brightness(c_sky, c_block, c_shade));
            // A face belongs to the pass of the block it is ON.
            let target = if input.is_opaque(coords[0], coords[1], coords[2]) {
                &mut mesh
            } else {
                &mut transparent
            };
            emit_rect(
                target,
                base,
                axis_unit(u_axis),
                axis_unit(v_axis),
                1.0,
                1.0,
                layer_of(block, face_index),
                c_sky,
                c_block,
                c_shade,
                flip,
            );
        }
    }

    MeshData::joined(mesh, transparent)
}

// ---------------------------------------------------------------------------
// Greedy mesher — the default
// ---------------------------------------------------------------------------

/// Greedy meshing: for each of the six face directions, sweep the chunk one
/// slice at a time; in each slice build a 2D mask of visible faces, then
/// merge same-block cells into maximal rectangles (grow width along u, then
/// height along v).
///
/// Produces the same visible surface as [`mesh_chunk_naive`] with far fewer
/// quads (a flat 32×32 face becomes a single quad rather than 1,024).
pub fn mesh_chunk(
    chunk: &Chunk,
    neighbors: &ChunkNeighbors,
    layer_of: impl FnMut(BlockId, usize) -> u32,
    mut occludes: impl FnMut(BlockId) -> bool,
) -> MeshData {
    let boundary_only = boundary_only(chunk, &mut occludes);
    mesh_chunk_greedy(chunk, neighbors, layer_of, occludes, boundary_only, true)
}

/// Whether a chunk can show faces only on its outermost layers (see
/// `boundary_only` in [`mesh_chunk_greedy`]): a uniform chunk, or one whose
/// every block type occludes — buried rock of several kinds (ADR-0028),
/// where every inner face is between two opaque cells. Asked of the
/// palette; a stale entry only makes it say no.
fn boundary_only(chunk: &Chunk, occludes: &mut impl FnMut(BlockId) -> bool) -> bool {
    chunk.is_uniform() || !chunk.may_contain(|b| !occludes(b))
}

/// Can a `boundary_only` chunk show no face at all? Only its outermost
/// layers can, each against the face neighbour's touching layer, and
/// `shows_face` hides a face whose neighbour occludes or (for a uniform
/// chunk) is the same block. An absent neighbour is air, so shows faces; a
/// SEALED one continues this chunk's own edge, so hides them. Exact;
/// answered from the neighbours alone, before any snapshot — buried rock
/// beside buried rock is the commonest chunk in the stream and costs a few
/// comparisons.
fn boundary_chunk_is_hidden(
    chunk: &Chunk,
    neighbors: &ChunkNeighbors,
    occludes: &mut impl FnMut(BlockId) -> bool,
) -> bool {
    let b = chunk.get(LocalPos::new(0, 0, 0));
    let uniform = chunk.is_uniform();
    let mut hides = |c: BlockId| (uniform && c == b) || occludes(c);
    let n = CHUNK_SIZE;
    for (dx, dy, dz) in [
        (-1, 0, 0),
        (1, 0, 0),
        (0, -1, 0),
        (0, 1, 0),
        (0, 0, -1),
        (0, 0, 1),
    ] {
        let slot = neighbor_slot(dx, dy, dz);
        let Some(nb) = neighbors.slots[slot] else {
            if neighbors.sealed[slot] {
                continue;
            }
            return false;
        };
        if nb.is_uniform() {
            if !hides(nb.get(LocalPos::new(0, 0, 0))) {
                return false;
            }
            continue;
        }
        // The neighbour's layer touching this chunk.
        let layer = |d: i64| if d < 0 { n - 1 } else { 0 };
        let mut row = [BlockId::AIR; CHUNK_SIZE];
        for a in 0..n {
            if dx != 0 {
                // A plane of constant x: one cell from each (y, z) row.
                for z in 0..n {
                    let p = LocalPos::new(layer(dx) as u8, a as u8, z as u8);
                    if !hides(nb.get(p)) {
                        return false;
                    }
                }
            } else {
                let (y, z) = if dy != 0 {
                    (layer(dy), a)
                } else {
                    (a, layer(dz))
                };
                nb.decode_row(y, z, &mut row);
                if !row.iter().all(|&c| hides(c)) {
                    return false;
                }
            }
        }
    }
    true
}

/// [`mesh_chunk`], with its two shortcuts parameters so tests can compare
/// each against the full sweep.
///
/// `prefilter`: ask the face question only of cells [`FaceCandidates`] lets
/// through, and skip slices where it lets none through.
///
/// `boundary_only`: sweep only each direction's outermost slice. Exact for a
/// chunk whose every block type occludes (no face inside it is shown), and
/// for a uniform chunk — inside it every face is between two cells of one block,
/// which `shows_face` always culls (opaque against opaque, water against
/// water), so faces can only appear where the chunk meets a neighbour. Most
/// of the stream is uniform: buried rock and deep sea, which emit nothing
/// and used to cost a surface chunk's full 6 × 32-slice sweep (M12 task 1:
/// ~3 ms each, two thirds of the mesh jobs along the benchmark's path).
fn mesh_chunk_greedy(
    chunk: &Chunk,
    neighbors: &ChunkNeighbors,
    mut layer_of: impl FnMut(BlockId, usize) -> u32,
    occludes: impl FnMut(BlockId) -> bool,
    boundary_only: bool,
    prefilter: bool,
) -> MeshData {
    let mut mesh = MeshData::default();
    let mut transparent = MeshData::default();
    // Faces belong to the block they are on, so air has none — decided before
    // paying for the snapshot, as is a uniform chunk its neighbours hide.
    let mut occludes = occludes;
    if chunk.is_all_air()
        || (boundary_only && boundary_chunk_is_hidden(chunk, neighbors, &mut occludes))
    {
        return mesh;
    }
    let input = MeshInput::build(chunk, neighbors, occludes);
    if input.all_air {
        return mesh;
    }
    let candidates = prefilter.then(|| FaceCandidates::new(&input));

    let size = CHUNK_SIZE;
    // Per-slice mask: each visible face cell carries its block AND its four
    // per-corner light SUMS for BOTH channels (sky and block, each 0..=60 = sum
    // of four 0..=15 samples — an exact integer, so the tuple is Eq/Hashable and
    // merging is exact) AND its four AO levels. Cells merge only when block AND
    // all four sky sums AND all four block sums AND all four AO levels match, so
    // any gradient in either light channel or in AO correctly subdivides the
    // merged rectangles. Splitting the old single `max` sum into two channels
    // (M07/ADR-0007) is what can lower the merge ratio — measured by the bench.
    // Corner order is emit order (0,0),(1,0),(1,1),(0,1) in (u,v).
    type CellMask = (BlockId, [u16; 4], [u16; 4], [u8; 4]);
    let mut mask: Vec<Option<CellMask>> = vec![None; size * size];
    // Every merged rectangle, emitted only once all are known, so each can
    // carry a vertex wherever another one's corner touches its edge
    // (`emit_sealed_rect`).
    let mut rects: Vec<MergedRect> = Vec::new();
    let at = |u: usize, v: usize| u + v * size;

    for (face_index, &(axis, positive, u_axis, v_axis)) in FACE_DIRS.iter().enumerate() {
        let dir_shade = face_brightness(axis, positive);
        let slices = match (boundary_only, positive) {
            (false, _) => 0..size,
            (true, false) => 0..1,
            (true, true) => size - 1..size,
        };

        for slice in slices {
            if candidates
                .as_ref()
                .is_some_and(|c| !c.slice_any[face_index][slice])
            {
                continue;
            }
            // --- Build the visibility mask for this slice. ---
            let mut any = false;
            for v in 0..size {
                for u in 0..size {
                    let mut coords = [0i32; 3];
                    coords[axis] = slice as i32;
                    coords[u_axis] = u as i32;
                    coords[v_axis] = v as i32;

                    let cell = &mut mask[at(u, v)];
                    if candidates
                        .as_ref()
                        .is_some_and(|c| !c.has(face_index, coords))
                    {
                        *cell = None;
                        continue;
                    }
                    let block = input.block(coords[0], coords[1], coords[2]);

                    if block.is_air() {
                        *cell = None;
                        continue;
                    }

                    let mut n = coords;
                    n[axis] += if positive { 1 } else { -1 };
                    if input.shows_face(block, n) {
                        let (sky15, block15) =
                            corner_lights_2ch(&input, coords, axis, positive, u_axis, v_axis);
                        let ao = corner_ao(&input, coords, axis, positive, u_axis, v_axis);
                        // Store each channel as integer sums (×4) to keep the
                        // key exact and Hashable.
                        let sky_sums = [
                            (sky15[0] * 4.0).round() as u16,
                            (sky15[1] * 4.0).round() as u16,
                            (sky15[2] * 4.0).round() as u16,
                            (sky15[3] * 4.0).round() as u16,
                        ];
                        let block_sums = [
                            (block15[0] * 4.0).round() as u16,
                            (block15[1] * 4.0).round() as u16,
                            (block15[2] * 4.0).round() as u16,
                            (block15[3] * 4.0).round() as u16,
                        ];
                        *cell = Some((block, sky_sums, block_sums, ao));
                        any = true;
                    } else {
                        *cell = None;
                    }
                }
            }
            if !any {
                continue;
            }

            // --- Merge mask cells into maximal rectangles. ---
            for v0 in 0..size {
                for u0 in 0..size {
                    let Some(key) = mask[at(u0, v0)] else {
                        continue;
                    };
                    let (block, sky_sums, block_sums, ao) = key;

                    // Grow width along u.
                    let mut w = 1;
                    while u0 + w < size && mask[at(u0 + w, v0)] == Some(key) {
                        w += 1;
                    }

                    // Grow height along v while every cell in the row matches.
                    let mut h = 1;
                    'grow: while v0 + h < size {
                        for du in 0..w {
                            if mask[at(u0 + du, v0 + h)] != Some(key) {
                                break 'grow;
                            }
                        }
                        h += 1;
                    }

                    // Consume the rectangle so cells aren't emitted twice.
                    for dv in 0..h {
                        for du in 0..w {
                            mask[at(u0 + du, v0 + dv)] = None;
                        }
                    }

                    // Positive faces sit at the far plane of the slice.
                    let plane = slice + usize::from(positive);

                    // Recover per-corner channels: sums ÷4 gives the mean level
                    // (0..=15), ÷15 normalizes to 0..=1. Shade is the baked
                    // directional × AO term.
                    let c_sky = [
                        sky_sums[0] as f32 / 60.0,
                        sky_sums[1] as f32 / 60.0,
                        sky_sums[2] as f32 / 60.0,
                        sky_sums[3] as f32 / 60.0,
                    ];
                    let c_block = [
                        block_sums[0] as f32 / 60.0,
                        block_sums[1] as f32 / 60.0,
                        block_sums[2] as f32 / 60.0,
                        block_sums[3] as f32 / 60.0,
                    ];
                    let c_shade = [
                        dir_shade * ao_factor(ao[0]),
                        dir_shade * ao_factor(ao[1]),
                        dir_shade * ao_factor(ao[2]),
                        dir_shade * ao_factor(ao[3]),
                    ];
                    let flip = choose_flip(daytime_brightness(c_sky, c_block, c_shade));
                    // Merged cells share their block, so the rectangle's pass
                    // is the block's: a face belongs to the block it is ON.
                    let mut on = [0i32; 3];
                    on[axis] = slice as i32;
                    on[u_axis] = u0 as i32;
                    on[v_axis] = v0 as i32;
                    let mut corner = [0i32; 3];
                    corner[axis] = plane as i32;
                    corner[u_axis] = u0 as i32;
                    corner[v_axis] = v0 as i32;
                    rects.push(MergedRect {
                        corner,
                        u_axis,
                        v_axis,
                        w: w as i32,
                        h: h as i32,
                        layer: layer_of(block, face_index),
                        sky: c_sky,
                        block: c_block,
                        shade: c_shade,
                        flip,
                        opaque: input.is_opaque(on[0], on[1], on[2]),
                    });
                }
            }
        }
    }

    let corners: HashSet<[i32; 3]> = rects.iter().flat_map(MergedRect::corners).collect();
    for rect in &rects {
        let target = if rect.opaque {
            &mut mesh
        } else {
            &mut transparent
        };
        emit_sealed_rect(target, rect, &corners);
    }
    MeshData::joined(mesh, transparent)
}

/// One greedy-merged face rectangle, in chunk-local block units: `corner`
/// is its (0,0) corner, `w` cells along `u_axis` and `h` along `v_axis`.
/// Per-corner attributes are in `emit_rect`'s order.
struct MergedRect {
    corner: [i32; 3],
    u_axis: usize,
    v_axis: usize,
    w: i32,
    h: i32,
    layer: u32,
    sky: [f32; 4],
    block: [f32; 4],
    shade: [f32; 4],
    flip: bool,
    opaque: bool,
}

impl MergedRect {
    /// The point `du` along u and `dv` along v from the (0,0) corner.
    fn at(&self, du: i32, dv: i32) -> [i32; 3] {
        let mut p = self.corner;
        p[self.u_axis] += du;
        p[self.v_axis] += dv;
        p
    }

    fn corners(&self) -> [[i32; 3]; 4] {
        [
            self.at(0, 0),
            self.at(self.w, 0),
            self.at(self.w, self.h),
            self.at(0, self.h),
        ]
    }
}

/// Emit a merged rectangle with no T-junctions: a vertex at every point of
/// its border where another rectangle has a corner, and at every block corner
/// of its border lying on a face of the chunk — the neighbouring chunk's
/// rectangles end there at points this chunk cannot see. Rasterization does
/// not promise to close a T-junction, and at a distance, where triangles are
/// a pixel wide, each one leaked single pixels of sky: the white specks
/// (2026-10-31, found by `hole_census`). A rectangle with nothing on its
/// border stays one quad. Otherwise its border splits at the (0,0) and (w,h)
/// corners into two chains, zipped into n − 2 triangles for n border
/// vertices — one more per added vertex, never more than one quad per cell,
/// none degenerate — sharing the n vertices. Unlike everything else in a
/// `MeshData`, these are not quads: three indices per triangle.
fn emit_sealed_rect(mesh: &mut MeshData, rect: &MergedRect, corners: &HashSet<[i32; 3]>) {
    let n = CHUNK_SIZE as i32;
    let splits = |p: [i32; 3]| corners.contains(&p) || p.iter().any(|&c| c == 0 || c == n);
    let (w, h) = (rect.w, rect.h);
    // Interior points of one side, from `from` stepping by (du, dv).
    let side = |(u0, v0): (i32, i32), (du, dv): (i32, i32), len: i32| {
        (1..len)
            .map(move |k| (u0 + du * k, v0 + dv * k))
            .filter(|&(u, v)| splits(rect.at(u, v)))
    };
    // Counter-clockwise from (0,0): along the bottom, up the right side.
    let mut lower = vec![(0, 0)];
    lower.extend(side((0, 0), (1, 0), w));
    lower.push((w, 0));
    lower.extend(side((w, 0), (0, 1), h));
    lower.push((w, h));
    // Clockwise from (0,0): up the left side, along the top.
    let mut upper = vec![(0, 0)];
    upper.extend(side((0, 0), (0, 1), h));
    upper.push((0, h));
    upper.extend(side((0, h), (1, 0), w));
    upper.push((w, h));

    let u_dir = axis_unit(rect.u_axis);
    let v_dir = axis_unit(rect.v_axis);
    let base = rect.corner.map(|c| c as f32);
    if lower.len() + upper.len() == 6 {
        emit_rect(
            mesh, base, u_dir, v_dir, w as f32, h as f32, rect.layer, rect.sky, rect.block,
            rect.shade, rect.flip,
        );
        return;
    }
    // Attributes at (du, dv), bilinear between the four corners. Merged cells
    // share their corner values, so a rectangle varies along at most one axis
    // and this is exactly what its quad showed.
    let (wf, hf) = (w as f32, h as f32);
    let lerp4 = |c: [f32; 4], du: f32, dv: f32| {
        let (s, t) = (du / wf, dv / hf);
        let bottom = c[0] + (c[1] - c[0]) * s;
        let top = c[3] + (c[2] - c[3]) * s;
        bottom + (top - bottom) * t
    };
    let vert = |(du, dv): (i32, i32)| {
        let (du, dv) = (du as f32, dv as f32);
        Vertex {
            position: std::array::from_fn(|k| base[k] + u_dir[k] * du + v_dir[k] * dv),
            uv: [du, dv],
            layer: rect.layer,
            sky: lerp4(rect.sky, du, dv),
            block: lerp4(rect.block, du, dv),
            shade: lerp4(rect.shade, du, dv),
        }
    };
    let area = |a: (i32, i32), b: (i32, i32), c: (i32, i32)| {
        (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
    };
    // Each border vertex once, shared by every triangle that uses it.
    let mut index: HashMap<(i32, i32), u32> = HashMap::new();
    for &p in lower.iter().chain(&upper) {
        index.entry(p).or_insert_with(|| {
            mesh.vertices.push(vert(p));
            mesh.vertices.len() as u32 - 1
        });
    }
    let mut emit = |a: (i32, i32), b: (i32, i32), c: (i32, i32)| {
        debug_assert!(
            area(a, b, c) > 0,
            "zipper made a clockwise or empty triangle"
        );
        mesh.indices
            .extend_from_slice(&[index[&a], index[&b], index[&c]]);
    };
    // The chains share (0,0), so the first triangle steps along both.
    emit(lower[0], lower[1], upper[1]);
    // Zip: after that, each step takes the next point of one chain, and
    // neither steps onto (w,h) alone — the last triangle closes on it from
    // both. Between those ends no step is ever zero-area: three collinear
    // points lie along one side, and each chain's points are on its own two
    // sides, which meet the other's only at (0,0) and (w,h).
    let (last_l, last_u) = (lower.len() - 1, upper.len() - 1);
    let (mut i, mut j) = (1, 1);
    while i + 1 < last_l || j + 1 < last_u {
        // Advance the chain that is further behind, by share of its length.
        let take_lower = j + 1 >= last_u
            || (i + 1 < last_l && i as f32 / last_l as f32 <= j as f32 / last_u as f32);
        if take_lower {
            emit(lower[i], lower[i + 1], upper[j]);
            i += 1;
        } else {
            emit(lower[i], upper[j + 1], upper[j]);
            j += 1;
        }
    }
    emit(lower[i], lower[last_l], upper[j]);
}

#[cfg(test)]
mod tests {
    /// A slope is as bright in the LOD as at full resolution (the owner's
    /// first version 9 flight: near hillsides were a darker band against
    /// the LOD beyond them). Lit staircases of slope `g`, open sky above,
    /// meshed both ways; the area-weighted brightness of their walls agree
    /// within 0.02 and of their tops within 0.035 at every slope and
    /// stride. (The finest LOD on the gentlest slopes is the 0.03: its flat
    /// stretches between risers merge into one shape with one shade, which
    /// loses the slight darkening at each riser's foot; splitting them
    /// would cost triangles over every gentle slope for a difference under
    /// 4%.) Before
    /// `LOD_SLOPE_DARKEN` and `LOD_WALL_SHADE`, the LOD's walls were 0.650
    /// against 0.391 and its tops 1.0 against down to 0.70. Prints the
    /// table with `--nocapture`: it is what calibrates them.
    #[test]
    fn lod_slopes_are_as_bright_as_full_resolution() {
        use vox_core::{
            Chunk, LocalPos,
            registry::{AIR, STONE},
        };
        fn mean(
            tris: impl Iterator<Item = ([f32; 3], [f32; 3], [f32; 3], [f32; 3])>,
        ) -> (f64, f64, f64, f64) {
            // (top area, top brightness·area, wall area, wall brightness·area)
            let (mut ta, mut tb, mut wa, mut wb) = (0.0, 0.0, 0.0, 0.0);
            for (a, b, c, br) in tris {
                let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
                let n = [
                    u[1] * v[2] - u[2] * v[1],
                    u[2] * v[0] - u[0] * v[2],
                    u[0] * v[1] - u[1] * v[0],
                ];
                let area = 0.5 * ((n[0] * n[0] + n[1] * n[1] + n[2] * n[2]) as f64).sqrt();
                let bright = f64::from((br[0] + br[1] + br[2]) / 3.0);
                if (n[1] as f64).abs() > 0.9 * 2.0 * area && n[1] > 0.0 {
                    ta += area;
                    tb += area * bright;
                } else if (n[1] as f64).abs() < 0.1 * 2.0 * area {
                    wa += area;
                    wb += area * bright;
                }
            }
            (ta, tb, wa, wb)
        }
        println!("slope | full: top wall mean | lod s=2: top wall mean | s=8 | s=32");
        for g in [0.05f32, 0.1, 0.2, 0.3, 0.45, 0.6, 0.75] {
            let h = |x: f32| 4 + (g * x).floor() as i32;
            let mut chunk = Chunk::new_air();
            let mut light = vec![0u8; vox_core::CHUNK_VOLUME];
            for x in 0..32 {
                for z in 0..32 {
                    for y in 0..32 {
                        let p = LocalPos::new(x, y, z);
                        if (y as i32) <= h(x as f32) {
                            chunk.set(p, STONE);
                        } else {
                            light[p.index()] = 15 << 4;
                        }
                    }
                }
            }
            chunk.set_light_packed(&light);
            let mesh = mesh_chunk(&chunk, &ChunkNeighbors::NONE, |_, _| 0, |b| b != AIR);
            let vb = |v: &Vertex| v.shade * light_curve_f(v.sky.max(v.block) * 15.0);
            let full = mean(
                mesh.indices[..mesh.opaque_index_count as usize]
                    .chunks(3)
                    .filter_map(|t| {
                        let [a, b, c] = [t[0], t[1], t[2]].map(|i| &mesh.vertices[i as usize]);
                        let cx = (a.position[0] + b.position[0] + c.position[0]) / 3.0;
                        let cz = (a.position[2] + b.position[2] + c.position[2]) / 3.0;
                        ((6.0..26.0).contains(&cx) && (6.0..26.0).contains(&cz))
                            .then(|| (a.position, b.position, c.position, [vb(a), vb(b), vb(c)]))
                    }),
            );
            let mut row = format!(
                "{g:5.2} | {:.3} {:.3} {:.3}",
                full.1 / full.0.max(1e-9),
                full.3 / full.2.max(1e-9),
                (full.1 + full.3) / (full.0 + full.2)
            );
            for s in [2i32, 8, 32] {
                let heights: Vec<i32> = (0..LOD_CELLS * LOD_CELLS)
                    .map(|k| (4.0 + (g * ((k % LOD_CELLS) as i32 * s) as f32).floor()) as i32)
                    .collect();
                let lod = mesh_lod_heightfield(&heights, s, 0, |_, _| 0, 0);
                let lb = |v: &LodVertex| v.shade * light_curve_f(v.sky * 15.0);
                let span = (LOD_CELLS as f32) * s as f32;
                let m = mean(lod.indices.chunks(3).filter_map(|t| {
                    let [a, b, c] = [t[0], t[1], t[2]].map(|i| &lod.vertices[i as usize]);
                    let cx = (a.position[0] + b.position[0] + c.position[0]) / 3.0;
                    let cz = (a.position[2] + b.position[2] + c.position[2]) / 3.0;
                    ((0.2 * span..0.8 * span).contains(&cx)
                        && (0.2 * span..0.8 * span).contains(&cz))
                    .then(|| (a.position, b.position, c.position, [lb(a), lb(b), lb(c)]))
                }));
                row += &format!(
                    " | {:.3} {:.3} {:.3}",
                    m.1 / m.0.max(1e-9),
                    m.3 / m.2.max(1e-9),
                    (m.1 + m.3) / (m.0 + m.2)
                );
                let (full_top, full_wall) = (full.1 / full.0, full.3 / full.2);
                let (lod_top, lod_wall) = (m.1 / m.0, m.3 / m.2);
                assert!(
                    (full_top - lod_top).abs() < 0.035 && (full_wall - lod_wall).abs() < 0.02,
                    "slope {g}, stride {s}: tops {full_top:.3} / {lod_top:.3}, walls {full_wall:.3} / {lod_wall:.3}"
                );
            }
            println!("{row}");
        }
    }

    use super::*;
    use std::collections::HashMap;

    // A layer closure for tests: distinct layer per (block, face) so the
    // differential test also exercises per-face layer correctness. For the
    // simple count tests, the exact layer doesn't matter.
    fn layers(b: BlockId, face: usize) -> u32 {
        (b.0 as u32) * 6 + face as u32
    }
    const WHITE: fn(BlockId, usize) -> u32 = layers;

    /// Every non-air block is an opaque cube — the world before ADR-0011, and
    /// what every test written before it assumes.
    fn cubes(b: BlockId) -> bool {
        !b.is_air()
    }
    const STONE: BlockId = BlockId(1);
    const N: usize = CHUNK_SIZE;

    // -----------------------------------------------------------------
    // Naive oracle: exact quad counts (Milestone 00 + 01 contract).
    // -----------------------------------------------------------------

    #[test]
    fn naive_empty_chunk_produces_empty_mesh() {
        let mesh = mesh_chunk_naive(&Chunk::new_air(), &ChunkNeighbors::NONE, WHITE, cubes);
        assert!(mesh.is_empty());
    }

    #[test]
    fn naive_isolated_block_has_six_quads() {
        let mut chunk = Chunk::new_air();
        chunk.set(LocalPos::new(5, 5, 5), STONE);
        let mesh = mesh_chunk_naive(&chunk, &ChunkNeighbors::NONE, WHITE, cubes);
        assert_eq!(mesh.quad_count(), 6);
        assert_eq!(mesh.vertices.len(), 24);
        assert_eq!(mesh.indices.len(), 36);
    }

    #[test]
    fn naive_adjacent_pair_has_ten_quads() {
        let mut chunk = Chunk::new_air();
        chunk.set(LocalPos::new(5, 5, 5), STONE);
        chunk.set(LocalPos::new(6, 5, 5), STONE);
        let mesh = mesh_chunk_naive(&chunk, &ChunkNeighbors::NONE, WHITE, cubes);
        assert_eq!(mesh.quad_count(), 10);
    }

    #[test]
    fn naive_solid_chunk_meshes_to_shell_only() {
        let mesh = mesh_chunk_naive(&Chunk::filled(STONE), &ChunkNeighbors::NONE, WHITE, cubes);
        assert_eq!(mesh.quad_count(), 6 * N * N);
    }

    #[test]
    fn naive_solid_neighbor_culls_shared_border() {
        let chunk = Chunk::filled(STONE);
        let neighbor = Chunk::filled(STONE);
        let neighbors = ChunkNeighbors::NONE.with_pos_x(&neighbor);
        let mesh = mesh_chunk_naive(&chunk, &neighbors, WHITE, cubes);
        assert_eq!(mesh.quad_count(), 5 * N * N);
    }

    #[test]
    fn naive_fully_enclosed_chunk_meshes_to_nothing() {
        let chunk = Chunk::filled(STONE);
        let solid = Chunk::filled(STONE);
        let neighbors = ChunkNeighbors::NONE
            .with_neg_x(&solid)
            .with_pos_x(&solid)
            .with_neg_y(&solid)
            .with_pos_y(&solid)
            .with_neg_z(&solid)
            .with_pos_z(&solid);
        let mesh = mesh_chunk_naive(&chunk, &neighbors, WHITE, cubes);
        assert!(mesh.is_empty());
    }

    #[test]
    fn naive_single_blocks_touching_across_border() {
        let mut chunk = Chunk::new_air();
        chunk.set(LocalPos::new(31, 5, 5), STONE);
        let mut neighbor = Chunk::new_air();
        neighbor.set(LocalPos::new(0, 5, 5), STONE);
        let neighbors = ChunkNeighbors::NONE.with_pos_x(&neighbor);
        let mesh = mesh_chunk_naive(&chunk, &neighbors, WHITE, cubes);
        assert_eq!(mesh.quad_count(), 5);
    }

    // -----------------------------------------------------------------
    // Transparent blocks (ADR-0011). WATER here is a stand-in: any block
    // the caller says does not occlude.
    // -----------------------------------------------------------------

    const WATER: BlockId = BlockId(9);

    fn water_passes(b: BlockId) -> bool {
        !b.is_air() && b != WATER
    }

    /// Just the opaque or just the transparent part of a mesh, as a mesh, so
    /// the coverage helpers can inspect each pass on its own.
    fn pass(m: &MeshData, opaque: bool) -> MeshData {
        let indices = if opaque {
            m.opaque_indices()
        } else {
            m.transparent_indices()
        };
        MeshData {
            vertices: m.vertices.clone(),
            indices: indices.to_vec(),
            opaque_index_count: 0,
        }
    }

    /// THE point of the same-block rule: an ocean costs a surface, not a
    /// volume. A 4x4x4 body of water meshes its 6 x 16 outer faces and none
    /// of the 144 faces between water cells — all in the transparent pass.
    #[test]
    fn a_water_body_meshes_its_surface_not_its_volume() {
        let mut chunk = Chunk::new_air();
        for z in 10..14 {
            for y in 10..14 {
                for x in 10..14 {
                    chunk.set(LocalPos::new(x, y, z), WATER);
                }
            }
        }
        let mesh = mesh_chunk_naive(&chunk, &ChunkNeighbors::NONE, WHITE, water_passes);
        assert_eq!(mesh.quad_count(), 6 * 16);
        assert_eq!(mesh.opaque_index_count, 0, "water drew in the opaque pass");
        assert_eq!(mesh.transparent_indices().len(), 6 * 16 * 6);
    }

    /// The same-block clause, and only that clause: two DIFFERENT
    /// transparent blocks touching both show the face between them (water
    /// against glass). Culling any non-air neighbour would hide both.
    #[test]
    fn different_transparent_blocks_show_the_face_between_them() {
        const GLASS: BlockId = BlockId(10);
        let clear = |b: BlockId| !b.is_air() && b != WATER && b != GLASS;
        let mut chunk = Chunk::new_air();
        chunk.set(LocalPos::new(8, 8, 8), WATER);
        chunk.set(LocalPos::new(9, 8, 8), GLASS);
        let mesh = mesh_chunk_naive(&chunk, &ChunkNeighbors::NONE, WHITE, clear);
        // Each cube shows all six faces: five to air, one to the other block.
        assert_eq!(mesh.quad_count(), 12);
        assert_eq!(mesh.opaque_index_count, 0);
    }

    /// Water over stone: the seabed is drawn (in the opaque pass) because
    /// water does not hide it; water's own face against the stone is not,
    /// because stone does.
    #[test]
    fn the_seabed_shows_through_water() {
        let mut chunk = Chunk::new_air();
        for z in 0..N as u8 {
            for x in 0..N as u8 {
                chunk.set(LocalPos::new(x, 5, z), STONE);
                for y in 6..10 {
                    chunk.set(LocalPos::new(x, y, z), WATER);
                }
            }
        }
        let mesh = mesh_chunk_naive(&chunk, &ChunkNeighbors::NONE, WHITE, water_passes);
        let faces_at = |m: &MeshData, y: f32, up: bool| -> usize {
            m.indices
                .chunks_exact(6)
                .filter(|q| {
                    let b = q[0] as usize;
                    let quad = &m.vertices[b..b + 4];
                    let e1 = sub(quad[1].position, quad[0].position);
                    let e2 = sub(quad[2].position, quad[0].position);
                    let normal_up = cross(e1, e2)[1] > 0.0;
                    quad.iter().all(|v| v.position[1] == y) && normal_up == up
                })
                .count()
        };
        let (opaque, transparent) = (pass(&mesh, true), pass(&mesh, false));
        assert_eq!(faces_at(&opaque, 6.0, true), N * N, "the seabed is missing");
        assert_eq!(
            faces_at(&transparent, 6.0, false),
            0,
            "water drew a face on the stone"
        );
        assert_eq!(
            faces_at(&transparent, 10.0, true),
            N * N,
            "the water surface is missing"
        );
        for &i in mesh.transparent_indices() {
            let layer = mesh.vertices[i as usize].layer;
            assert_eq!(
                layer / 6,
                WATER.0 as u32,
                "a non-water face in the transparent pass"
            );
        }
    }

    /// Between water and ice no face is drawn (ADR-0027): sea ice is one
    /// surface, its top, seen from above and below. See-through faces blend
    /// in the order they are drawn, not by distance: the water's face under
    /// the ice gave chunk-sized squares of grey and blue (by chunk draw
    /// order), and the ice's own underside, emitted after its top, was
    /// blended over it from above. The ice's top absorbs by the water under
    /// it in the shader, as the water's own surface does.
    #[test]
    fn water_and_ice_show_no_face_to_each_other() {
        use vox_core::registry::{BlockRegistry, ICE, WATER as REAL_WATER};
        let reg = BlockRegistry::default_set();
        let mut chunk = Chunk::new_air();
        for z in 0..N as u8 {
            for x in 0..N as u8 {
                chunk.set(LocalPos::new(x, 5, z), STONE);
                for y in 6..10 {
                    chunk.set(LocalPos::new(x, y, z), REAL_WATER);
                }
                chunk.set(LocalPos::new(x, 10, z), ICE);
            }
        }
        // Ice beside open water, too: its side shows, the water's does not.
        chunk.set(LocalPos::new(4, 10, 4), REAL_WATER);
        let naive = mesh_chunk_naive(&chunk, &ChunkNeighbors::NONE, WHITE, |b| reg.is_opaque(b));
        let greedy = mesh_chunk(&chunk, &ChunkNeighbors::NONE, WHITE, |b| reg.is_opaque(b));
        // Area of the transparent triangles of `block` lying flat at height
        // `y` — by triangle, since the greedy mesher fans its quads.
        let area = |m: &MeshData, block: BlockId, y: f32| -> f32 {
            m.transparent_indices()
                .chunks_exact(3)
                .map(|t| [0, 1, 2].map(|k| m.vertices[t[k] as usize]))
                .filter(|v| v[0].layer / 6 == u32::from(block.0))
                .filter(|v| v.iter().all(|v| v.position[1] == y))
                .map(|[a, b, c]| {
                    let (e1, e2) = (sub(b.position, a.position), sub(c.position, a.position));
                    cross(e1, e2)[1].abs() / 2.0
                })
                .sum()
        };
        let cells = (N * N - 1) as f32;
        for (name, mesh) in [("naive", &naive), ("greedy", &greedy)] {
            assert_eq!(
                area(mesh, REAL_WATER, 10.0),
                0.0,
                "{name}: water's face under the ice"
            );
            assert_eq!(
                area(mesh, ICE, 10.0),
                0.0,
                "{name}: the ice's face on the water"
            );
            assert_eq!(area(mesh, ICE, 11.0), cells, "{name}: the ice's top");
            // The hole's own surface, against the air, is still water's.
            assert_eq!(
                area(mesh, REAL_WATER, 11.0),
                1.0,
                "{name}: the hole's surface"
            );
        }
    }

    /// Water must not darken what it sits beside: occlusion comes from opaque
    /// cells only.
    #[test]
    fn water_casts_no_ambient_occlusion() {
        let floor = |beside: BlockId| {
            let mut chunk = Chunk::new_air();
            for z in 0..N as u8 {
                for x in 0..N as u8 {
                    chunk.set(LocalPos::new(x, 5, z), STONE);
                }
            }
            chunk.set(LocalPos::new(9, 6, 8), beside);
            MeshInput::build(&chunk, &ChunkNeighbors::NONE, water_passes)
        };
        let ao = |input: &MeshInput| corner_ao(input, [8, 5, 8], 1, true, 2, 0);
        let open = ao(&floor(BlockId::AIR));
        assert_eq!(ao(&floor(WATER)), open, "water cast AO");
        assert_ne!(ao(&floor(STONE)), open, "setup: stone should cast AO here");
    }

    /// The same rule in both meshers, pass by pass, on random mixtures of
    /// opaque blocks, water and air.
    #[test]
    fn greedy_equals_naive_in_both_passes() {
        let layered = |b: BlockId, face: usize| (b.0 as u32) * 6 + face as u32;
        for seed in 0..6u64 {
            let mut rng = SplitMix64::new(0xA11CE + seed);
            let mut chunk = random_chunk(&mut rng, 20 + seed * 12, 4);
            for pos in LocalPos::iter() {
                if rng.next() % 100 < 30 {
                    chunk.set(pos, WATER);
                }
            }
            let naive = mesh_chunk_naive(&chunk, &ChunkNeighbors::NONE, layered, water_passes);
            let greedy = mesh_chunk(&chunk, &ChunkNeighbors::NONE, layered, water_passes);
            for opaque in [true, false] {
                assert_eq!(
                    coverage(&pass(&naive, opaque)),
                    coverage(&pass(&greedy, opaque)),
                    "seed {seed}: meshers disagree on the {} pass",
                    if opaque { "opaque" } else { "transparent" }
                );
            }
            assert!(
                !naive.transparent_indices().is_empty(),
                "setup: no water faces"
            );
        }
    }

    /// THE white specks, at last (2026-10-31): the owner's in-game census
    /// (`Renderer::hole_census`) found 84 pinholes as drawn and none with LOD
    /// alone — they are in the full-resolution meshes. A merged rectangle's
    /// edge runs past the corners of the smaller faces beside it, a
    /// T-junction, which rasterization need not close: single pixels of sky
    /// where triangles are a pixel wide, far out in the full-res disc. No
    /// end of an axis-aligned opaque edge may lie strictly inside another
    /// edge on the same line.
    #[test]
    fn greedy_mesh_has_no_t_junctions() {
        use std::collections::HashMap;
        // Terraces of grass over stone, steps one to three blocks high, in
        // both directions — the ground the specks were seen over.
        let mut chunk = Chunk::new_air();
        for z in 0..N {
            for x in 0..N {
                let top = 6 + (x / 5 + z / 7) % 4 + (x * 3 + z) % 11 / 7;
                for y in 0..=top {
                    let b = if y == top {
                        vox_core::registry::GRASS
                    } else {
                        STONE
                    };
                    chunk.set(LocalPos::new(x as u8, y as u8, z as u8), b);
                }
            }
        }
        let mesh = mesh_chunk(&chunk, &ChunkNeighbors::NONE, WHITE, cubes);
        let mut on_line: HashMap<(usize, i64, i64), Vec<(i64, i64)>> = HashMap::new();
        let q = |v: f32| (v * 16.0).round() as i64;
        for tri in mesh.opaque_indices().chunks_exact(3) {
            let p: Vec<[i64; 3]> = tri
                .iter()
                .map(|&i| mesh.vertices[i as usize].position.map(q))
                .collect();
            for (a, b) in [(p[0], p[1]), (p[1], p[2]), (p[2], p[0])] {
                let differ: Vec<usize> = (0..3).filter(|&k| a[k] != b[k]).collect();
                let [axis] = differ[..] else { continue };
                let key = match axis {
                    0 => (0, a[1], a[2]),
                    1 => (1, a[0], a[2]),
                    _ => (2, a[0], a[1]),
                };
                on_line
                    .entry(key)
                    .or_default()
                    .push((a[axis].min(b[axis]), a[axis].max(b[axis])));
            }
        }
        let mut junctions = 0;
        for spans in on_line.values() {
            for &(lo, hi) in spans {
                for &(a, b) in spans {
                    let inside = |v: i64| lo < v && v < hi;
                    if a < hi && lo < b && (inside(a) || inside(b)) {
                        junctions += 1;
                    }
                }
            }
        }
        assert_eq!(junctions, 0, "T-junctions in the greedy mesh");
    }

    // -----------------------------------------------------------------
    // Sealed neighbours (M10 A3): no faces toward chunks that never load.
    // -----------------------------------------------------------------

    /// THE bug: the lowest loaded chunk of every column drew a floor into the
    /// void beneath it, because an absent neighbour reads as air.
    #[test]
    fn sealed_neighbor_gets_no_faces() {
        let chunk = Chunk::filled(STONE);
        let open = mesh_chunk_naive(&chunk, &ChunkNeighbors::NONE, WHITE, cubes);
        let sealed = ChunkNeighbors::NONE.with_sealed(0, -1, 0);
        let naive = mesh_chunk_naive(&chunk, &sealed, WHITE, cubes);
        let greedy = mesh_chunk(&chunk, &sealed, WHITE, cubes);
        assert_eq!(open.quad_count(), 6 * N * N);
        assert_eq!(naive.quad_count(), 5 * N * N, "naive drew the void floor");
        // Five sides, each with a vertex at every block corner of its border
        // (faces on the chunk's face: `emit_sealed_rect`).
        assert_eq!(
            drawn_triangles(&greedy),
            5 * (4 * N - 2),
            "greedy drew the void floor"
        );
        let floor_face = naive.indices.chunks_exact(6).any(|q| {
            let b = q[0] as usize;
            naive.vertices[b..b + 4]
                .iter()
                .all(|v| v.position[1] == 0.0)
        });
        assert!(!floor_face, "a face remains on the sealed -Y side");
    }

    /// Every face can be sealed; a chunk sealed on all six sides draws
    /// nothing, as if buried.
    #[test]
    fn sealed_on_every_side_draws_nothing() {
        let mut all = ChunkNeighbors::NONE;
        for (dx, dy, dz) in [
            (1, 0, 0),
            (-1, 0, 0),
            (0, 1, 0),
            (0, -1, 0),
            (0, 0, 1),
            (0, 0, -1),
        ] {
            all = all.with_sealed(dx, dy, dz);
        }
        assert!(mesh_chunk_naive(&Chunk::filled(STONE), &all, WHITE, cubes).is_empty());
        assert!(mesh_chunk(&Chunk::filled(STONE), &all, WHITE, cubes).is_empty());
    }

    /// A seal describes ABSENCE. If the neighbour is present, its real cells
    /// decide — a stale seal must never hide a face toward real air.
    #[test]
    fn a_present_neighbor_overrides_a_seal() {
        let chunk = Chunk::filled(STONE);
        let air = Chunk::new_air();
        let neighbors = ChunkNeighbors::NONE.with_pos_x(&air).with_sealed(1, 0, 0);
        let mesh = mesh_chunk_naive(&chunk, &neighbors, WHITE, cubes);
        assert_eq!(mesh.quad_count(), 6 * N * N);
    }

    /// A floor at y = 10 across the whole chunk, with full sky light above.
    fn floor_with_sky() -> Chunk {
        let mut chunk = Chunk::new_air();
        for z in 0..N as u8 {
            for x in 0..N as u8 {
                chunk.set(LocalPos::new(x, 10, z), STONE);
                for y in 11..N as u8 {
                    chunk.set_sky_light(LocalPos::new(x, y, z), 15);
                }
            }
        }
        chunk
    }

    /// THE bug: the rim of the loaded disc drew as a dark jagged line across
    /// flat ground. An edge face's smooth light averaged in the absent
    /// neighbour's shell as light 0. Sealed, the shell continues the chunk,
    /// so a top face on the edge is lit exactly like one in the middle.
    #[test]
    fn a_sealed_edge_is_lit_like_the_interior() {
        let chunk = floor_with_sky();
        let interior = MeshInput::build(&chunk, &ChunkNeighbors::NONE, cubes);
        let (mid, _) = corner_lights_2ch(&interior, [15, 10, 15], 1, true, 2, 0);
        assert_eq!(mid, [15.0; 4], "setup: interior top face is fully lit");

        // Unsealed, the east edge is dragged dark — the reported line.
        let (dark, _) = corner_lights_2ch(&interior, [31, 10, 15], 1, true, 2, 0);
        assert!(
            dark.iter().any(|&c| c < 15.0),
            "setup: an unsealed edge should darken, got {dark:?}"
        );

        let sealed = MeshInput::build(&chunk, &ChunkNeighbors::NONE.with_sealed(1, 0, 0), cubes);
        let (edge, _) = corner_lights_2ch(&sealed, [31, 10, 15], 1, true, 2, 0);
        assert_eq!(edge, mid, "a sealed edge must be lit like the interior");
        // The corner cell, which is also beyond a sealed face along Z.
        let corner = MeshInput::build(
            &chunk,
            &ChunkNeighbors::NONE
                .with_sealed(1, 0, 0)
                .with_sealed(0, 0, 1),
            cubes,
        );
        let (c, _) = corner_lights_2ch(&corner, [31, 10, 31], 1, true, 2, 0);
        assert_eq!(c, mid, "a sealed corner must be lit like the interior");
    }

    /// Occlusion continues too: an edge corner sees the same occluders it
    /// would if the chunk carried on, not open air.
    #[test]
    fn a_sealed_edge_is_occluded_like_the_interior() {
        let mut chunk = floor_with_sky();
        // A wall along the whole east edge at y = 11: a top face beside it
        // is occluded on that side, in the middle of the chunk and at its edge.
        for z in 0..N as u8 {
            chunk.set(LocalPos::new(31, 11, z), STONE);
        }
        let sealed = MeshInput::build(&chunk, &ChunkNeighbors::NONE.with_sealed(0, 0, 1), cubes);
        let mid = corner_ao(&sealed, [30, 10, 15], 1, true, 2, 0);
        let edge = corner_ao(&sealed, [30, 10, 31], 1, true, 2, 0);
        assert_eq!(edge, mid, "the wall's occlusion stopped at the sealed edge");
    }

    /// Continuing the edge closes every face toward the seal — the cell
    /// across a face is a copy of the cell itself — and only those faces.
    #[test]
    fn sealing_removes_exactly_the_faces_toward_the_seal() {
        let mut chunk = Chunk::new_air();
        for z in 0..N as u8 {
            for x in 0..N as u8 {
                chunk.set(LocalPos::new(x, 0, z), STONE);
            }
            chunk.set(LocalPos::new(0, 1, z), STONE);
            chunk.set(LocalPos::new(1, 1, z), STONE);
        }
        let open = mesh_chunk_naive(&chunk, &ChunkNeighbors::NONE, WHITE, cubes);
        let sealed_mesh = mesh_chunk_naive(
            &chunk,
            &ChunkNeighbors::NONE.with_sealed(-1, 0, 0),
            WHITE,
            cubes,
        );
        // One -X face per cell of the floor edge and one per cell of the step.
        assert_eq!(open.quad_count() - sealed_mesh.quad_count(), 2 * N);
        let on_seal = |m: &MeshData| {
            m.indices.chunks_exact(6).any(|q| {
                let b = q[0] as usize;
                m.vertices[b..b + 4].iter().all(|v| v.position[0] == 0.0)
            })
        };
        assert!(on_seal(&open), "the test setup has no face on the seal");
        assert!(!on_seal(&sealed_mesh), "a face on the sealed side survived");
    }

    #[test]
    #[should_panic]
    fn only_face_neighbors_can_be_sealed() {
        ChunkNeighbors::NONE.with_sealed(1, 1, 0);
    }

    #[test]
    fn naive_top_face_winding_points_up() {
        let mut chunk = Chunk::new_air();
        chunk.set(LocalPos::new(0, 0, 0), STONE);
        assert_top_winding_up(&mesh_chunk_naive(
            &chunk,
            &ChunkNeighbors::NONE,
            WHITE,
            cubes,
        ));
    }

    // -----------------------------------------------------------------
    // Greedy: merging behavior.
    // -----------------------------------------------------------------

    /// A solid box clear of the chunk's faces, `lo..hi` on every axis.
    fn interior_box(lo: u8, hi: u8) -> Chunk {
        let mut chunk = Chunk::new_air();
        for pos in LocalPos::iter() {
            let (x, y, z) = (pos.x(), pos.y(), pos.z());
            if (lo..hi).contains(&x) && (lo..hi).contains(&y) && (lo..hi).contains(&z) {
                chunk.set(pos, STONE);
            }
        }
        chunk
    }

    /// The zipper on its own: a rectangle lying on the chunk's face, with a
    /// vertex at every block corner of its border, covers each cell exactly
    /// once, counter-clockwise, in n − 2 triangles for its n border vertices.
    #[test]
    fn a_sealed_rectangle_covers_each_cell_once() {
        for (w, h) in [(3, 2), (2, 3), (1, 4), (4, 1), (1, 1), (5, 5)] {
            let rect = MergedRect {
                corner: [4, 5, 0],
                u_axis: 0,
                v_axis: 1,
                w,
                h,
                layer: 0,
                sky: [1.0; 4],
                block: [0.0; 4],
                shade: [1.0; 4],
                flip: false,
                opaque: true,
            };
            let mut mesh = MeshData::default();
            emit_sealed_rect(&mut mesh, &rect, &HashSet::new());
            let cov = coverage(&mesh);
            assert_eq!(cov.len(), (w * h) as usize, "{w}x{h}: cells missed");
            assert!(
                cov.values().all(|&c| c == 1),
                "{w}x{h}: a cell covered twice"
            );
            assert!(
                cov.keys().all(|k| k.1),
                "{w}x{h}: wound the wrong way (u × v is +Z here)"
            );
            assert_eq!(drawn_triangles(&mesh) as i32, 2 * (w + h) - 2, "{w}x{h}");
        }
    }

    /// Triangles that cover area: everything but the zero-area padding of
    /// `emit_sealed_rect`'s triangles.
    fn drawn_triangles(mesh: &MeshData) -> usize {
        mesh.area_triangles(&mesh.indices)
    }

    /// The signature greedy result: a solid box is exactly 6 quads — one
    /// maximal rectangle per side.
    #[test]
    fn greedy_solid_box_is_six_quads() {
        let mesh = mesh_chunk(&interior_box(1, 31), &ChunkNeighbors::NONE, WHITE, cubes);
        assert_eq!(mesh.quad_count(), 6);
    }

    /// Faces ON the chunk's faces are the exception: the neighbouring
    /// chunk's rectangles end at points this chunk cannot see, so each of
    /// a solid chunk's sides carries a vertex at every block corner of its
    /// border — 4 × 32 of them, zipped into 4 × 32 − 2 triangles
    /// (`emit_sealed_rect`). Still a fraction of naive's 2 × 32 × 32.
    #[test]
    fn faces_on_the_chunk_face_have_a_vertex_at_every_border_corner() {
        let mesh = mesh_chunk(&Chunk::filled(STONE), &ChunkNeighbors::NONE, WHITE, cubes);
        assert_eq!(drawn_triangles(&mesh), 6 * (4 * N - 2));
    }

    /// Two adjacent same-type blocks: each exposed side merges into one
    /// rectangle → 6 quads total (vs naive's 10).
    #[test]
    fn greedy_adjacent_pair_is_six_quads() {
        let mut chunk = Chunk::new_air();
        chunk.set(LocalPos::new(5, 5, 5), STONE);
        chunk.set(LocalPos::new(6, 5, 5), STONE);
        let mesh = mesh_chunk(&chunk, &ChunkNeighbors::NONE, WHITE, cubes);
        assert_eq!(mesh.quad_count(), 6);
    }

    /// Different block types must NOT merge.
    #[test]
    fn greedy_does_not_merge_different_blocks() {
        let mut chunk = Chunk::new_air();
        chunk.set(LocalPos::new(5, 5, 5), STONE);
        chunk.set(LocalPos::new(6, 5, 5), BlockId(2));
        let mesh = mesh_chunk(&chunk, &ChunkNeighbors::NONE, WHITE, cubes);
        assert_eq!(mesh.quad_count(), 10);
    }

    /// A 3D checkerboard has no mergeable faces: greedy must equal naive's
    /// count exactly — the worst case is still correct.
    #[test]
    fn greedy_checkerboard_equals_naive_count() {
        let mut chunk = Chunk::new_air();
        for pos in LocalPos::iter() {
            if (pos.x() + pos.y() + pos.z()) % 2 == 0 {
                chunk.set(pos, STONE);
            }
        }
        let greedy = mesh_chunk(&chunk, &ChunkNeighbors::NONE, WHITE, cubes);
        let naive = mesh_chunk_naive(&chunk, &ChunkNeighbors::NONE, WHITE, cubes);
        assert_eq!(greedy.quad_count(), naive.quad_count());
    }

    #[test]
    fn greedy_top_face_winding_points_up() {
        let mut chunk = Chunk::new_air();
        chunk.set(LocalPos::new(0, 0, 0), STONE);
        assert_top_winding_up(&mesh_chunk(&chunk, &ChunkNeighbors::NONE, WHITE, cubes));
    }

    // -----------------------------------------------------------------
    // THE differential test: greedy and naive must cover exactly the same
    // set of unit face cells, with the same colors, each exactly once —
    // over randomized chunks with randomized neighbors.
    // -----------------------------------------------------------------

    /// A unit face cell: (axis, outward sign, plane, a, b, layer).
    ///
    /// This is a GEOMETRY key: it deliberately excludes brightness. Greedy
    /// merging must cover the exact same set of visible face cells, with the
    /// same texture layers, as the naive mesher — that invariant is what this
    /// oracle guards, and it is independent of light and AO.
    ///
    /// Brightness is intentionally NOT compared here. Smooth light is
    /// vertex-shared, so it reconstructs affinely across a merged rectangle and
    /// would match; but classic per-corner AO is cell-anchored (each corner
    /// excludes its own quadrant), so a greedy run legitimately stretches an AO
    /// gradient that the naive mesher keeps per-cell. That is an accepted
    /// property of AO-on-greedy-meshes, not a meshing bug — greedy is the
    /// shipping mesher and its interpolation is the intended result. Light and
    /// AO correctness are pinned directly by the smooth-light gradient/seam
    /// tests and the `corner_ao` truth-table test below.
    type CellKey = (usize, bool, i32, i32, i32, u32);

    /// The four quad corners in emit order (0,0),(1,0),(1,1),(0,1), recovered
    /// from a 6-index quad regardless of which diagonal it was triangulated
    /// on. Returns (positions, brightnesses) in that order.
    fn quad_corners(mesh: &MeshData, quad: &[u32]) -> ([[f32; 3]; 4], [f32; 4]) {
        // Both triangulations share all four vertices; the 4 distinct indices
        // in ascending order are the base..base+3 block emit_rect pushed.
        let mut idxs: Vec<u32> = quad.to_vec();
        idxs.sort_unstable();
        idxs.dedup();
        assert_eq!(idxs.len(), 4, "quad must reference exactly 4 vertices");
        let b = idxs[0] as usize;
        assert_eq!(
            idxs,
            vec![b as u32, b as u32 + 1, b as u32 + 2, b as u32 + 3]
        );
        let pos = [
            mesh.vertices[b].position,
            mesh.vertices[b + 1].position,
            mesh.vertices[b + 2].position,
            mesh.vertices[b + 3].position,
        ];
        // Reconstruct the displayed brightness at full daylight (sky_scale = 1)
        // from the split channels, so brightness-based assertions keep working
        // after the M07 vertex-format change.
        let bright = [
            vertex_daytime_brightness(&mesh.vertices[b]),
            vertex_daytime_brightness(&mesh.vertices[b + 1]),
            vertex_daytime_brightness(&mesh.vertices[b + 2]),
            vertex_daytime_brightness(&mesh.vertices[b + 3]),
        ];
        (pos, bright)
    }

    /// The brightness a vertex displays at full daylight: the same value the
    /// shader computes with `sky_scale = 1`, reconstructed from the split
    /// channels for tests that assert on brightness.
    fn vertex_daytime_brightness(v: &Vertex) -> f32 {
        v.shade * light_curve_f(v.sky.max(v.block) * 15.0)
    }

    /// Decompose a mesh into the unit face cells its quads cover (geometry
    /// only — see `CellKey` on why brightness is excluded).
    fn coverage(mesh: &MeshData) -> HashMap<CellKey, u32> {
        let mut map: HashMap<CellKey, u32> = HashMap::new();

        // Triangle by triangle, so a sealed rectangle's fan (`emit_sealed_rect`)
        // counts like the quad it replaces: a cell is covered by the triangle
        // holding its sample point, off-centre so no fan edge passes through.
        assert_eq!(mesh.indices.len() % 3, 0, "triangles are 3 indices each");
        for tri in mesh.indices.chunks_exact(3) {
            let c: Vec<[f32; 3]> = tri
                .iter()
                .map(|&i| mesh.vertices[i as usize].position)
                .collect();
            let layer = mesh.vertices[tri[0] as usize].layer;
            assert!(
                tri.iter()
                    .all(|&i| mesh.vertices[i as usize].layer == layer),
                "triangle has inconsistent layer"
            );
            let normal = cross(sub(c[1], c[0]), sub(c[2], c[0]));
            let Some(axis) = (0..3).find(|&a| normal[a] != 0.0) else {
                continue; // a fan's zero-area padding
            };
            assert!(
                c.iter().all(|p| p[axis] == c[0][axis]),
                "triangle is not axis-aligned"
            );
            let positive = normal[axis] > 0.0;
            let plane = c[0][axis] as i32;
            let (a1, a2) = other_axes(axis);
            let lo = |a: usize| c.iter().map(|p| p[a]).fold(f32::INFINITY, f32::min).floor() as i32;
            let hi = |a: usize| {
                c.iter()
                    .map(|p| p[a])
                    .fold(f32::NEG_INFINITY, f32::max)
                    .ceil() as i32
            };
            let inside = |x: f32, y: f32| {
                let d: Vec<f32> = (0..3)
                    .map(|k| {
                        let (p, q) = (c[k], c[(k + 1) % 3]);
                        (q[a1] - p[a1]) * (y - p[a2]) - (q[a2] - p[a2]) * (x - p[a1])
                    })
                    .collect();
                d.iter().all(|&v| v > 0.0) || d.iter().all(|&v| v < 0.0)
            };
            for p in lo(a1)..hi(a1) {
                for q in lo(a2)..hi(a2) {
                    if inside(p as f32 + 0.37, q as f32 + 0.61) {
                        *map.entry((axis, positive, plane, p, q, layer)).or_insert(0) += 1;
                    }
                }
            }
        }
        map
    }

    fn other_axes(axis: usize) -> (usize, usize) {
        match axis {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        }
    }

    fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
        [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
    }

    fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    }

    fn random_chunk(rng: &mut SplitMix64, fill_percent: u64, types: u16) -> Chunk {
        let mut chunk = Chunk::new_air();
        for pos in LocalPos::iter() {
            if rng.next() % 100 < fill_percent {
                chunk.set(pos, BlockId(1 + (rng.next() % types as u64) as u16));
            }
        }
        chunk
    }

    /// A uniform chunk beside a MIXED neighbour is hidden exactly when that
    /// neighbour's touching layer hides it: all occluding or all the same
    /// block. One hole in that layer — and only in that layer — shows a face.
    /// Every direction, compared with the full sweep.
    #[test]
    fn a_mixed_neighbours_touching_layer_decides_whether_a_uniform_chunk_is_hidden() {
        let offsets = [
            (-1, 0, 0),
            (1, 0, 0),
            (0, -1, 0),
            (0, 1, 0),
            (0, 0, -1),
            (0, 0, 1),
        ];
        let rock = Chunk::filled(STONE);
        for (fill, occludes) in [
            (STONE, &water_passes as &dyn Fn(BlockId) -> bool),
            (WATER, &water_passes),
        ] {
            let chunk = Chunk::filled(fill);
            for (k, &(dx, dy, dz)) in offsets.iter().enumerate() {
                // The touching layer of the neighbour at (dx, dy, dz), and a
                // layer just behind it.
                let touching = |p: LocalPos, layer: u8| {
                    let c = [p.x(), p.y(), p.z()];
                    let (axis, d) = [(0, dx), (1, dy), (2, dz)][k / 2];
                    c[axis] == if d < 0 { 31 - layer } else { layer }
                };
                for (hole_layer, hidden) in [(None, true), (Some(1), true), (Some(0), false)] {
                    let mut nb = Chunk::new_air();
                    for p in LocalPos::iter() {
                        // Mixed: the touching layer is this chunk's block or
                        // rock, the rest air and rock.
                        let b = if touching(p, 0) {
                            if (p.x() + p.y() + p.z()) % 2 == 0 {
                                fill
                            } else {
                                STONE
                            }
                        } else if p.y() % 3 == 0 {
                            BlockId::AIR
                        } else {
                            STONE
                        };
                        nb.set(p, b);
                    }
                    if let Some(layer) = hole_layer {
                        let p = LocalPos::iter().find(|&p| touching(p, layer)).unwrap();
                        nb.set(p, BlockId::AIR);
                    }
                    assert!(!nb.is_uniform());
                    let mut n = ChunkNeighbors::NONE;
                    for (j, &(ox, oy, oz)) in offsets.iter().enumerate() {
                        n = n.with(ox, oy, oz, if j == k { &nb } else { &rock });
                    }
                    let full = mesh_chunk_greedy(&chunk, &n, WHITE, occludes, false, false);
                    let fast = mesh_chunk_greedy(&chunk, &n, WHITE, occludes, true, true);
                    let at = format!("{fill:?}, neighbour {k}, hole {hole_layer:?}");
                    assert_eq!(full.vertices, fast.vertices, "{at}");
                    assert_eq!(full.indices, fast.indices, "{at}");
                    assert_eq!(full.is_empty(), hidden, "{at}");
                    assert_eq!(
                        boundary_chunk_is_hidden(&chunk, &n, &mut |b| occludes(b)),
                        hidden,
                        "{at}"
                    );
                }
            }
        }
    }

    /// Buried rock of several kinds (ADR-0028) takes the boundary shortcut
    /// as uniform rock does: a chunk whose every block type occludes meshes
    /// from its outer layers exactly as from the full sweep, against every
    /// kind of neighbour, and is hidden — empty, before any snapshot — when
    /// its neighbours' touching layers all occlude. A palette that lets
    /// anything through (water among the rock) does not take it.
    #[test]
    fn a_mixed_opaque_chunk_meshes_from_its_boundary() {
        let mut rng = SplitMix64::new(0x0B5E);
        let mut rock = Chunk::filled(STONE);
        for pos in LocalPos::iter() {
            rock.set(pos, BlockId(1 + (rng.next() % 5) as u16));
        }
        for pos in LocalPos::iter() {
            if rng.next().is_multiple_of(3) {
                rock.set_sky_light(pos, (rng.next() % 16) as u8);
            }
        }
        assert!(!rock.is_uniform());
        assert!(boundary_only(&rock, &mut water_passes));
        let mut wet = Chunk::filled(STONE);
        wet.set(LocalPos::new(5, 5, 5), WATER);
        wet.set(LocalPos::new(6, 5, 5), BlockId(2));
        assert!(!boundary_only(&wet, &mut water_passes));

        let solid = Chunk::filled(STONE);
        let mixed: Vec<Chunk> = (0..6).map(|_| random_chunk(&mut rng, 50, 10)).collect();
        let offsets = [
            (-1, 0, 0),
            (1, 0, 0),
            (0, -1, 0),
            (0, 1, 0),
            (0, 0, -1),
            (0, 0, 1),
        ];
        for case in 0..5 {
            let mut n = ChunkNeighbors::NONE;
            for (k, &(dx, dy, dz)) in offsets.iter().enumerate() {
                n = match case {
                    0 => n,
                    1 => n.with_sealed(dx, dy, dz),
                    2 => n.with(dx, dy, dz, &mixed[k]),
                    3 => n.with(dx, dy, dz, &solid),
                    _ => n.with(dx, dy, dz, &rock),
                };
            }
            let full = mesh_chunk_greedy(&rock, &n, WHITE, water_passes, false, false);
            let fast = mesh_chunk(&rock, &n, WHITE, water_passes);
            assert_eq!(full.vertices, fast.vertices, "case {case}");
            assert_eq!(full.indices, fast.indices, "case {case}");
            let hidden = matches!(case, 1 | 3 | 4);
            assert_eq!(full.is_empty(), hidden, "case {case}");
            assert_eq!(
                boundary_chunk_is_hidden(&rock, &n, &mut water_passes),
                hidden,
                "case {case}"
            );
        }
    }

    /// The snapshot's row-wise fill (M12 task 1) reads exactly what per-cell
    /// reads do: every interior cell from the chunk, every shell cell — faces,
    /// edges and corners — from the neighbour that owns it, absent ones air
    /// and dark. Chunks of every palette width, lit and dark.
    #[test]
    fn snapshot_matches_per_cell_reads() {
        let mut rng = SplitMix64::new(0x5A4E);
        let lit_random = |rng: &mut SplitMix64, kinds: u16, lit: bool| {
            let mut c = random_chunk(rng, 60, kinds);
            if lit {
                for pos in LocalPos::iter() {
                    if rng.next().is_multiple_of(3) {
                        c.set_sky_light(pos, (rng.next() % 16) as u8);
                        c.set_block_light(pos, (rng.next() % 16) as u8);
                    }
                }
            }
            c
        };
        for (kinds, lit) in [(1, true), (3, false), (12, true), (200, true), (600, false)] {
            let chunk = lit_random(&mut rng, kinds, lit);
            let mut offsets = Vec::new();
            for dz in -1..=1i64 {
                for dy in -1..=1i64 {
                    for dx in -1..=1i64 {
                        if (dx, dy, dz) != (0, 0, 0) {
                            offsets.push((dx, dy, dz));
                        }
                    }
                }
            }
            let nbrs: Vec<Chunk> = offsets
                .iter()
                .map(|_| {
                    let lit = rng.next().is_multiple_of(2);
                    lit_random(&mut rng, 5, lit)
                })
                .collect();
            let mut n = ChunkNeighbors::NONE;
            for (k, &(dx, dy, dz)) in offsets.iter().enumerate() {
                if k % 4 != 3 {
                    n = n.with(dx, dy, dz, &nbrs[k]);
                }
            }
            let input = MeshInput::build(&chunk, &n, |b| !b.is_air());
            let owner = |c: i32| -> (i64, u8) {
                match c {
                    -1 => (-1, 31),
                    32 => (1, 0),
                    _ => (0, c as u8),
                }
            };
            for z in -1..=32 {
                for y in -1..=32 {
                    for x in -1..=32 {
                        let ((dx, lx), (dy, ly), (dz, lz)) = (owner(x), owner(y), owner(z));
                        let lp = LocalPos::new(lx, ly, lz);
                        let src = if (dx, dy, dz) == (0, 0, 0) {
                            Some(&chunk)
                        } else {
                            n.at(dx, dy, dz)
                        };
                        let want = src.map_or((BlockId::AIR, 0, 0), |c| {
                            (c.get(lp), c.sky_light(lp), c.block_light(lp))
                        });
                        let got = (
                            input.block(x, y, z),
                            input.sky(x, y, z),
                            input.block_light(x, y, z),
                        );
                        assert_eq!(got, want, "{kinds} kinds, lit {lit}, at {x},{y},{z}");
                    }
                }
            }
        }
    }

    /// The prefilter (`FaceCandidates`, M12 task 1) must change nothing:
    /// over random chunks — sparse to dense, with water, and with two
    /// different see-through blocks meeting (where it cannot drop clear-clear
    /// pairs) — against random, sealed and absent neighbours, with light
    /// varying, the mesh is identical to the unfiltered sweep's.
    #[test]
    fn prefiltered_greedy_mesh_is_identical() {
        const GLASS: BlockId = BlockId(10);
        let water_only = |b: BlockId| !b.is_air() && b != WATER;
        let two_clear = |b: BlockId| !b.is_air() && b != WATER && b != GLASS;
        let offsets = [
            (-1, 0, 0),
            (1, 0, 0),
            (0, -1, 0),
            (0, 1, 0),
            (0, 0, -1),
            (0, 0, 1),
        ];
        let mut faces = 0;
        for seed in 0..12u64 {
            let mut rng = SplitMix64::new(0xFACE + seed);
            let fill = 5 + (seed * 17) % 95;
            // Blocks 1..=10: 9 is water, 10 is glass.
            let mut chunk = random_chunk(&mut rng, fill, 10);
            if seed % 3 == 0 {
                // A sea over a seabed: the common ocean chunk.
                for pos in LocalPos::iter() {
                    let b = if pos.y() < 12 { STONE } else { WATER };
                    chunk.set(pos, b);
                }
            }
            for pos in LocalPos::iter() {
                if rng.next().is_multiple_of(4) {
                    chunk.set_sky_light(pos, (rng.next() % 16) as u8);
                }
            }
            let nbrs: Vec<Chunk> = (0..6)
                .map(|_| {
                    let fill = 30 + rng.next() % 60;
                    random_chunk(&mut rng, fill, 10)
                })
                .collect();
            let mut n = ChunkNeighbors::NONE;
            for (k, &(dx, dy, dz)) in offsets.iter().enumerate() {
                n = match (seed + k as u64) % 3 {
                    0 => n.with(dx, dy, dz, &nbrs[k]),
                    1 => n.with_sealed(dx, dy, dz),
                    _ => n,
                };
            }
            for (name, occludes) in [
                ("water", &water_only as &dyn Fn(BlockId) -> bool),
                ("water and glass", &two_clear),
            ] {
                let full = mesh_chunk_greedy(&chunk, &n, WHITE, occludes, false, false);
                let fast = mesh_chunk_greedy(&chunk, &n, WHITE, occludes, false, true);
                assert_eq!(full.vertices, fast.vertices, "seed {seed}, {name}");
                assert_eq!(full.indices, fast.indices, "seed {seed}, {name}");
                assert_eq!(
                    full.opaque_index_count, fast.opaque_index_count,
                    "seed {seed}, {name}"
                );
                faces += full.indices.len();
            }
        }
        assert!(faces > 0);
    }

    /// The uniform shortcut (`boundary_only`, M12 task 1) must change
    /// nothing: for uniform chunks of rock, water and air, against every kind
    /// of neighbour — none, sealed, random, like, unlike — the mesh is
    /// identical, vertex for vertex, to the full 32-slice sweep's.
    #[test]
    fn uniform_chunks_mesh_the_same_from_their_boundary_slices() {
        let mut rng = SplitMix64::new(0x5EED);
        let rock = Chunk::filled(STONE);
        let sea = Chunk::filled(WATER);
        let other = Chunk::filled(BlockId(4));
        let air = Chunk::new_air();
        let mixed: Vec<Chunk> = (0..6).map(|_| random_chunk(&mut rng, 50, 10)).collect();
        for (fill, name) in [(STONE, "rock"), (WATER, "water"), (BlockId::AIR, "air")] {
            let mut chunk = if fill.is_air() {
                Chunk::new_air()
            } else {
                Chunk::filled(fill)
            };
            // Light varying across the chunk, so corner light and merging
            // are under test too, not just which faces appear.
            for pos in LocalPos::iter() {
                if rng.next().is_multiple_of(3) {
                    chunk.set_sky_light(pos, (rng.next() % 16) as u8);
                }
            }
            assert!(chunk.is_uniform(), "{name}");
            let offsets = [
                (-1, 0, 0),
                (1, 0, 0),
                (0, -1, 0),
                (0, 1, 0),
                (0, 0, -1),
                (0, 0, 1),
            ];
            for case in 0..7 {
                let mut n = ChunkNeighbors::NONE;
                for (k, &(dx, dy, dz)) in offsets.iter().enumerate() {
                    n = match (case, k % 3) {
                        (0, _) => n,
                        (1, _) => n.with_sealed(dx, dy, dz),
                        (2, _) => n.with(dx, dy, dz, &mixed[k]),
                        (3, _) => n.with(dx, dy, dz, &rock),
                        (4, _) => n.with(dx, dy, dz, &sea),
                        (5, 0) => n.with(dx, dy, dz, &air),
                        (5, 1) => n.with(dx, dy, dz, &other),
                        (5, _) => n.with(dx, dy, dz, &sea),
                        (_, 0) => n.with_sealed(dx, dy, dz),
                        (_, _) => n.with(dx, dy, dz, &mixed[k]),
                    };
                }
                let full = mesh_chunk_greedy(&chunk, &n, WHITE, water_passes, false, false);
                let fast = mesh_chunk_greedy(&chunk, &n, WHITE, water_passes, true, false);
                assert_eq!(full.vertices, fast.vertices, "{name}, case {case}");
                assert_eq!(full.indices, fast.indices, "{name}, case {case}");
                assert_eq!(
                    full.opaque_index_count, fast.opaque_index_count,
                    "{name}, case {case}"
                );
                if case == 2 && !fill.is_air() {
                    assert!(!full.is_empty(), "{name}: the test should see faces");
                }
            }
        }
    }

    /// A greedy-merged W×H quad must carry UVs spanning 0..W / 0..H so the
    /// texture-array layer tiles W×H times (not stretched). For a 30-block
    /// solid box, each of the 6 faces is one 30×30 quad whose UVs span 0..30.
    #[test]
    fn greedy_quad_uvs_tile_across_merge() {
        let mesh = mesh_chunk(&interior_box(1, 31), &ChunkNeighbors::NONE, WHITE, cubes);
        assert_eq!(mesh.quad_count(), 6);
        for quad in mesh.indices.chunks_exact(6) {
            let bi = quad[0] as usize;
            let uvs: Vec<[f32; 2]> = (0..4).map(|k| mesh.vertices[bi + k].uv).collect();
            let max_u = uvs.iter().map(|c| c[0]).fold(0.0_f32, f32::max);
            let max_v = uvs.iter().map(|c| c[1]).fold(0.0_f32, f32::max);
            assert_eq!(max_u, 30.0, "merged face U should span the full 30");
            assert_eq!(max_v, 30.0, "merged face V should span the full 30");
            assert_eq!(uvs[0], [0.0, 0.0]);
        }
    }

    /// A single isolated block's faces are 1×1, UVs span 0..1 (one tile).
    #[test]
    fn unit_quad_uvs_are_unit() {
        let mut chunk = Chunk::new_air();
        chunk.set(LocalPos::new(5, 5, 5), STONE);
        let mesh = mesh_chunk(&chunk, &ChunkNeighbors::NONE, WHITE, cubes);
        for quad in mesh.indices.chunks_exact(6) {
            let bi = quad[0] as usize;
            let uvs: Vec<[f32; 2]> = (0..4).map(|k| mesh.vertices[bi + k].uv).collect();
            let max_u = uvs.iter().map(|c| c[0]).fold(0.0_f32, f32::max);
            let max_v = uvs.iter().map(|c| c[1]).fold(0.0_f32, f32::max);
            assert_eq!(max_u, 1.0);
            assert_eq!(max_v, 1.0);
        }
    }

    #[test]
    fn differential_greedy_equals_naive_coverage() {
        // Distinct layer per (block, face) so per-face layer equality is
        // also under test (a uniform layer would hide face-mixups).
        let layered = |b: BlockId, face: usize| (b.0 as u32) * 6 + face as u32;

        for seed in 0..8u64 {
            let mut rng = SplitMix64::new(0xC0FFEE + seed);
            let fill = 10 + (seed * 12) % 85; // sparse through dense
            let chunk = random_chunk(&mut rng, fill, 6);

            // A random subset of neighbors, themselves random.
            let nx = random_chunk(&mut rng, 50, 6);
            let py = random_chunk(&mut rng, 50, 6);
            let mut neighbors = ChunkNeighbors::NONE;
            if seed % 2 == 0 {
                neighbors = neighbors.with_neg_x(&nx);
            }
            if seed % 3 == 0 {
                neighbors = neighbors.with_pos_y(&py);
            }
            // Sealed faces (M10 A3) go through the same rule in both meshers.
            // -X is sometimes present and sealed at once, where presence wins.
            if seed % 4 == 1 {
                neighbors = neighbors.with_sealed(0, 0, 1);
            }
            if seed % 3 != 1 {
                neighbors = neighbors.with_sealed(-1, 0, 0);
            }

            let naive = mesh_chunk_naive(&chunk, &neighbors, layered, cubes);
            let greedy = mesh_chunk(&chunk, &neighbors, layered, cubes);

            let naive_cov = coverage(&naive);
            let greedy_cov = coverage(&greedy);

            assert!(
                naive_cov.values().all(|&c| c == 1),
                "seed {seed}: naive double-covers a cell"
            );
            assert!(
                greedy_cov.values().all(|&c| c == 1),
                "seed {seed}: greedy double-covers a cell"
            );
            assert_eq!(
                naive_cov, greedy_cov,
                "seed {seed}: greedy and naive disagree on the visible surface"
            );
            assert!(
                drawn_triangles(&greedy) <= drawn_triangles(&naive),
                "seed {seed}: greedy drew more triangles than naive"
            );
        }
    }

    // -----------------------------------------------------------------
    // Shared helpers.
    // -----------------------------------------------------------------

    fn assert_top_winding_up(mesh: &MeshData) {
        let mut found_top = false;
        for tri in mesh.indices.chunks_exact(3) {
            let [a, b, c] = [
                mesh.vertices[tri[0] as usize].position,
                mesh.vertices[tri[1] as usize].position,
                mesh.vertices[tri[2] as usize].position,
            ];
            if a[1] == 1.0 && b[1] == 1.0 && c[1] == 1.0 {
                found_top = true;
                let e1 = sub(b, a);
                let e2 = sub(c, a);
                let normal_y = e1[2] * e2[0] - e1[0] * e2[2];
                assert!(normal_y > 0.0, "top face winding is not CCW from above");
            }
        }
        assert!(found_top, "no top face found");
    }

    /// Minimal deterministic RNG for tests — no external crates in the
    /// dependency graph.
    struct SplitMix64(u64);

    impl SplitMix64 {
        fn new(seed: u64) -> Self {
            Self(seed)
        }
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
            z ^ (z >> 31)
        }
    }
    #[test]
    fn snapshot_matches_chunk_and_neighbors() {
        // The snapshot must agree with direct chunk reads: interior cells,
        // a present face neighbor's touching layer, and absent neighbors as
        // air / light 0.
        let mut chunk = Chunk::new_air();
        chunk.set(LocalPos::new(3, 4, 5), STONE);
        chunk.set_sky_light(LocalPos::new(3, 5, 5), 12);
        let mut west = Chunk::filled(STONE);
        west.set(LocalPos::new(31, 7, 7), BlockId::AIR);
        west.set_block_light(LocalPos::new(31, 7, 7), 9);
        let neighbors = ChunkNeighbors::NONE.with_neg_x(&west);
        let input = MeshInput::build(&chunk, &neighbors, cubes);
        // Interior: sky present, block absent — the two channels stay separate.
        assert!(!input.is_air(3, 4, 5));
        assert_eq!(input.block(3, 4, 5), STONE);
        assert!(input.is_air(3, 5, 5));
        assert_eq!(input.sky(3, 5, 5), 12);
        assert_eq!(input.block_light(3, 5, 5), 0);
        // Present neighbor's touching layer (x = -1 maps to west x = 31): block
        // light present, sky absent.
        assert!(input.is_air(-1, 7, 7));
        assert_eq!(input.block_light(-1, 7, 7), 9);
        assert_eq!(input.sky(-1, 7, 7), 0);
        assert!(!input.is_air(-1, 8, 8));
        // Absent neighbors: air, both channels dark.
        assert!(input.is_air(32, 0, 0));
        assert_eq!(input.sky(32, 0, 0), 0);
        assert_eq!(input.block_light(32, 0, 0), 0);
        assert!(input.is_air(0, -1, 0));
    }

    /// Perf yardstick, not a correctness test. Run with:
    /// `cargo test --release -p vox-mesh bench_mesh -- --ignored --nocapture`
    /// History: 2736us (per-visit palette decodes) -> 1876us (MeshInput
    /// snapshot, ADR-0006) -> ~2526us (M06 task 2: per-vertex smooth light +
    /// AO-aware corner sampling + 26-neighbor shell) -> ~2670us (M07 task 2:
    /// two-channel sky/block vertex light, ADR-0007), July 2026. The M07 step
    /// is +5.7% and 84 -> 84 quads (NO merge change) on this scene because it
    /// has no block-light sources, so the block channel is all-zero and merging
    /// stays sky-driven. The merge-ratio cost of the split only appears where a
    /// block-light gradient diverges from sky (e.g. torches under open sky);
    /// this bench does not exercise that — a torch-lit variant is a good future
    /// addition. Still well under the pre-snapshot 2736us.
    #[test]
    #[ignore]
    fn bench_mesh_realistic_surface_chunk() {
        use vox_core::{BlockRegistry, apply_chunk_light, compute_chunk_light_2ch, open_sky_top};
        let reg = BlockRegistry::default_set();
        let n = CHUNK_SIZE;
        let mut chunk = Chunk::new_air();
        for z in 0..n {
            for x in 0..n {
                for y in 0..=18usize {
                    chunk.set(LocalPos::new(x as u8, y as u8, z as u8), STONE);
                }
            }
        }
        for z in 8..=14u8 {
            for x in 8..=14u8 {
                for y in 4..=9u8 {
                    chunk.set(LocalPos::new(x, y, z), BlockId::AIR);
                }
            }
        }
        for y in 2..=31u8 {
            chunk.set(LocalPos::new(20, y, 20), BlockId::AIR);
        }
        // Real light so greedy merge behavior is realistic.
        let (light, _) = compute_chunk_light_2ch(
            &chunk,
            &reg,
            &[None, None, None, None, None, None],
            &[None, None, None, None, None, None],
            &open_sky_top(),
            true,
        );
        apply_chunk_light(&mut chunk, &light);
        let iters = 300;
        let start = std::time::Instant::now();
        let mut quads = 0usize;
        for _ in 0..iters {
            let m = mesh_chunk(&chunk, &ChunkNeighbors::NONE, |_, _| 0, cubes);
            quads = m.quad_count();
        }
        let total = start.elapsed();
        println!(
            "mesh x{iters}: per-chunk {:.0}us, {quads} quads",
            total.as_secs_f64() * 1e6 / iters as f64
        );
    }
    #[test]
    fn smooth_light_creates_gradient_across_face() {
        let mut chunk = Chunk::filled(STONE);
        for z in 0..CHUNK_SIZE as u8 {
            for x in 0..CHUNK_SIZE as u8 {
                for y in 16..CHUNK_SIZE as u8 {
                    chunk.set(LocalPos::new(x, y, z), BlockId::AIR);
                }
            }
        }
        for z in 0..CHUNK_SIZE as u8 {
            for x in 0..CHUNK_SIZE as u8 {
                chunk.set_sky_light(LocalPos::new(x, 16, z), (x / 2).min(15));
            }
        }
        let input = MeshInput::build(&chunk, &ChunkNeighbors::NONE, cubes);
        let (sky, _block) = corner_lights_2ch(&input, [4, 15, 4], 1, true, 2, 0);
        let spread = sky.iter().cloned().fold(0.0f32, f32::max)
            - sky.iter().cloned().fold(f32::MAX, f32::min);
        assert!(
            spread > 0.25,
            "expected a gradient across the face, got {sky:?}"
        );
    }

    #[test]
    fn smooth_light_seam_continuity_across_chunk_boundary() {
        let mut left = Chunk::new_air();
        for y in 0..CHUNK_SIZE as u8 {
            for z in 0..CHUNK_SIZE as u8 {
                left.set(LocalPos::new(31, y, z), STONE);
            }
        }
        let mut right = Chunk::new_air();
        for y in 0..CHUNK_SIZE as u8 {
            for z in 0..CHUNK_SIZE as u8 {
                right.set_sky_light(LocalPos::new(0, y, z), 10);
            }
        }
        let nb = ChunkNeighbors::NONE.with_pos_x(&right);
        let input = MeshInput::build(&left, &nb, cubes);
        let (sky, _block) = corner_lights_2ch(&input, [31, 8, 8], 0, true, 1, 2);
        for (k, &c) in sky.iter().enumerate() {
            assert!((c - 10.0).abs() < 1e-6, "corner {k} = {c}");
        }
    }

    #[test]
    fn smooth_light_diagonal_seam_reads_edge_neighbor() {
        // A +Y face on the chunk EDGE (x=31) samples diagonally into the
        // +X neighbor's cells — an edge-neighbor read that the 26-neighbor
        // shell must supply. Without it the corner would be darkened by a
        // phantom-dark shell cell.
        let mut chunk = Chunk::new_air();
        // Solid floor across the top-edge row so +Y faces exist at x=31.
        for z in 0..CHUNK_SIZE as u8 {
            for x in 0..CHUNK_SIZE as u8 {
                chunk.set(LocalPos::new(x, 10, z), STONE);
            }
        }
        for z in 0..CHUNK_SIZE as u8 {
            for x in 0..CHUNK_SIZE as u8 {
                chunk.set_sky_light(LocalPos::new(x, 11, z), 15);
            }
        }
        // +X neighbor: air with sky 15 at x=0 (the diagonal cell from x=31).
        let mut east = Chunk::new_air();
        for y in 0..CHUNK_SIZE as u8 {
            for z in 0..CHUNK_SIZE as u8 {
                east.set_sky_light(LocalPos::new(0, y, z), 15);
            }
        }
        let nb = ChunkNeighbors::NONE.with_pos_x(&east);
        let input = MeshInput::build(&chunk, &nb, cubes);
        // Top face of the edge block (31,10,8): all four corners should be 15
        // (uniform bright), including the corner that samples into +X.
        let (sky, _block) = corner_lights_2ch(&input, [31, 10, 8], 1, true, 2, 0);
        for (k, &c) in sky.iter().enumerate() {
            assert!(
                (c - 15.0).abs() < 1e-6,
                "edge corner {k} = {c}, expected 15 (no phantom-dark seam)"
            );
        }
    }

    /// M07 task 2: sky and block light must cross a chunk seam *independently*.
    /// The old single-channel `max` collapse could not express this — a bright
    /// torch on one side and open sky on the other would have merged into one
    /// scalar. Here the +X face on the seam (left x=31) reads its air-side light
    /// from the right neighbor's x=0 plane, which carries sky=10 AND block=7.
    /// Both channels must arrive uniform (all four corners) and unmixed.
    #[test]
    fn two_channel_seam_continuity_across_chunk_boundary() {
        let mut left = Chunk::new_air();
        for y in 0..CHUNK_SIZE as u8 {
            for z in 0..CHUNK_SIZE as u8 {
                left.set(LocalPos::new(31, y, z), STONE);
            }
        }
        let mut right = Chunk::new_air();
        for y in 0..CHUNK_SIZE as u8 {
            for z in 0..CHUNK_SIZE as u8 {
                right.set_sky_light(LocalPos::new(0, y, z), 10);
                right.set_block_light(LocalPos::new(0, y, z), 7);
            }
        }
        let nb = ChunkNeighbors::NONE.with_pos_x(&right);
        let input = MeshInput::build(&left, &nb, cubes);
        let (sky, block) = corner_lights_2ch(&input, [31, 8, 8], 0, true, 1, 2);
        for (k, &s) in sky.iter().enumerate() {
            assert!((s - 10.0).abs() < 1e-6, "sky corner {k} = {s}, expected 10");
        }
        for (k, &b) in block.iter().enumerate() {
            assert!((b - 7.0).abs() < 1e-6, "block corner {k} = {b}, expected 7");
        }
    }

    #[test]
    fn choose_flip_picks_lower_contrast_diagonal() {
        assert!(choose_flip([1.0, 1.0, 0.0, 1.0]));
        assert!(!choose_flip([0.5, 0.5, 0.5, 0.5]));
        assert!(!choose_flip([1.0, 0.0, 1.0, 0.0]));
    }

    /// `corner_ao` truth table (M06 task 3). A +Y top face at (cx,10,cz):
    /// occluders live in the air-side plane y=11, and `occ(du,dv)` probes cell
    /// (cx+dv, 11, cz+du) since u_axis=2 (z), v_axis=0 (x). Corner emit order
    /// is (0,0),(1,0),(1,1),(0,1) with su=2cu-1, sv=2cv-1.
    #[test]
    fn corner_ao_darkens_tucked_corners() {
        let (cx, cz) = (8u8, 8u8);
        let cell = [cx as i32, 10, cz as i32];

        // One occluder on the +z side. It is `side1` (occ(su,0)) only for the
        // su=+1 corners: k=1 (1,0) and k=2 (1,1) -> one side occluded -> 2.
        // k=0 and k=3 face away -> fully lit (3).
        let mut a = Chunk::new_air();
        a.set(LocalPos::new(cx, 10, cz), STONE);
        a.set(LocalPos::new(cx, 11, cz + 1), STONE);
        let ia = MeshInput::build(&a, &ChunkNeighbors::NONE, cubes);
        assert_eq!(
            corner_ao(&ia, cell, 1, true, 2, 0),
            [3, 2, 2, 3],
            "single side occluder darkens that edge to level 2"
        );

        // Add the perpendicular occluder on the +x side (`side2` for cv=1).
        // Now k=2 (1,1) has BOTH sides occluded -> hard 0; k=1 and k=3 each
        // keep one occluded side -> 2; k=0 stays fully lit.
        let mut b = Chunk::new_air();
        b.set(LocalPos::new(cx, 10, cz), STONE);
        b.set(LocalPos::new(cx, 11, cz + 1), STONE);
        b.set(LocalPos::new(cx + 1, 11, cz), STONE);
        let ib = MeshInput::build(&b, &ChunkNeighbors::NONE, cubes);
        assert_eq!(
            corner_ao(&ib, cell, 1, true, 2, 0),
            [3, 2, 0, 2],
            "both sides occluded -> darkest corner (0)"
        );
    }

    /// End to end: the dedicated AO term must reach emitted vertex brightness
    /// through the real mesher. With NO sky light, `corner_lights` is uniform,
    /// so the emitted per-corner brightness varies ONLY by `ao_factor` — which
    /// isolates the AO term from the smooth-light contribution.
    #[test]
    fn ao_factor_reaches_vertex_brightness_through_mesher() {
        let (cx, cz) = (8u8, 8u8);
        let mut chunk = Chunk::new_air();
        chunk.set(LocalPos::new(cx, 10, cz), STONE);
        chunk.set(LocalPos::new(cx, 11, cz + 1), STONE);
        chunk.set(LocalPos::new(cx + 1, 11, cz), STONE);

        let input = MeshInput::build(&chunk, &ChunkNeighbors::NONE, cubes);
        let cell = [cx as i32, 10, cz as i32];
        let ao = corner_ao(&input, cell, 1, true, 2, 0);
        assert_eq!(ao, [3, 2, 0, 2]);

        // Uniform (zero) light -> brightness is base * ao_factor per corner.
        let base = face_brightness(1, true) * light_curve_f(0.0);
        let expected: Vec<f32> = ao.iter().map(|&l| base * ao_factor(l)).collect();

        let mesh = mesh_chunk_naive(&chunk, &ChunkNeighbors::NONE, WHITE, cubes);

        // Recover the +Y face over (cx,10,cz): all four corners at y==11,
        // spanning x in [cx,cx+1], z in [cz,cz+1].
        let mut got: Option<Vec<f32>> = None;
        for quad in mesh.indices.chunks_exact(6) {
            let (pos, bright) = quad_corners(&mesh, quad);
            let top = pos.iter().all(|p| (p[1] - 11.0).abs() < 1e-6);
            let xr = cx as f32 - 1e-6..=cx as f32 + 1.0 + 1e-6;
            let zr = cz as f32 - 1e-6..=cz as f32 + 1.0 + 1e-6;
            let inx = pos.iter().all(|p| xr.contains(&p[0]));
            let inz = pos.iter().all(|p| zr.contains(&p[2]));
            if top && inx && inz {
                got = Some(bright.to_vec());
            }
        }
        let got = got.expect("no +Y face emitted over the floor cell");

        // Diagonal flips may reorder corners, so match as a set within eps.
        for e in &expected {
            assert!(
                got.iter().any(|g| (g - e).abs() < 1e-4),
                "AO-scaled brightness {e} not emitted; got {got:?}, expected {expected:?}"
            );
        }
    }
}

/// Cells per side of a LOD heightfield node (matches `CHUNK_SIZE`).
pub const LOD_CELLS: usize = CHUNK_SIZE;

/// Mesh a coarse LOD node as a **heightfield** (Milestone 09).
///
/// This is how distant terrain is meant to be built, and why it replaced the
/// voxel-grid path: a voxel LOD node quantizes height to its cell size, so
/// distant terrain reads as stacked terraces of tall slabs. A heightfield
/// stores the *exact* surface height per coarse column and renders:
///
/// - a flat top quad at that exact height, and
/// - vertical walls down to each lower horizontal neighbour.
///
/// Horizontal detail is still quantized to `h_stride` (that is the point of
/// LOD), but **vertical detail is exact** — a hill 37 blocks high renders at
/// 37, not snapped to 32 or 40. That single change is most of the visual gap
/// between "rough estimate of the terrain" and terrain.
///
/// `heights[cz * LOD_CELLS + cx]` is the world Y of the column's surface (the
/// top solid block). `origin_y` is the node's Y origin, so emitted positions are
/// node-relative like every other mesh. Positions are already in BLOCK units —
/// unlike the voxel path, nothing needs scaling afterwards.
///
/// `skirt_depth_blocks` extends the node's outer border walls downward to hide
/// cracks against neighbouring nodes whose edge heights differ.
/// How many cells around a border cell its skirt looks for lower ground of
/// its own node to reach down to.
const SKIRT_REACH: i32 = 2;

/// Emit one LOD quad. Mirrors `emit_rect` but writes [`LodVertex`]: per-corner
/// morph targets instead of block light, and no diagonal flip (the heightfield
/// has uniform light per quad, so there is no gradient to make anisotropic).
#[allow(clippy::too_many_arguments)]
fn emit_lod_rect(
    mesh: &mut LodMeshData,
    base: [f32; 3],
    u_dir: [f32; 3],
    v_dir: [f32; 3],
    w: f32,
    h: f32,
    layer: u32,
    sky: f32,
    shade: f32,
    // Morph target Y per corner, in emit order (0,0)→(w,0)→(w,h)→(0,h).
    corner_morph_y: [f32; 4],
) {
    let corner = |du: f32, dv: f32, morph_y: f32| LodVertex {
        position: [
            base[0] + u_dir[0] * du + v_dir[0] * dv,
            base[1] + u_dir[1] * du + v_dir[1] * dv,
            base[2] + u_dir[2] * du + v_dir[2] * dv,
        ],
        uv: [du, dv],
        layer,
        sky,
        morph_y,
        shade,
    };
    let b = mesh.vertices.len() as u32;
    mesh.vertices.push(corner(0.0, 0.0, corner_morph_y[0]));
    mesh.vertices.push(corner(w, 0.0, corner_morph_y[1]));
    mesh.vertices.push(corner(w, h, corner_morph_y[2]));
    mesh.vertices.push(corner(0.0, h, corner_morph_y[3]));
    mesh.indices
        .extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
}

/// Emit a level rectangle `[x0, x1) × [z0, z1)` at height `y` as a fan from
/// its centre, with a vertex at every cell corner along its border (`step`
/// apart), so every neighbouring wall or cell meets it at a shared vertex —
/// no T-junctions, which rasterization does not promise to close (the white
/// specks of 2026-10-16). The centre and the border vertices are stored once
/// and shared by every triangle, three indices each — until M12 each triangle
/// was a quad with a repeated corner, whose zero-area half the GPU fetched,
/// transformed and discarded (a quarter of all submitted triangles). Winding
/// matches
/// `emit_lod_rect`'s tops (+Z first, then +X), so back-face culling keeps it.
/// Only for rectangles that do not move under morph: `morph_y` is `y`.
#[allow(clippy::too_many_arguments)]
fn emit_lod_fan(
    mesh: &mut LodMeshData,
    (x0, z0, x1, z1): (f32, f32, f32, f32),
    y: f32,
    step: f32,
    layer: u32,
    sky: f32,
    shade: f32,
) {
    let (nx, nz) = (((x1 - x0) / step) as i32, ((z1 - z0) / step) as i32);
    let mut border: Vec<(f32, f32)> = Vec::with_capacity(2 * (nx + nz) as usize);
    for k in 0..nz {
        border.push((x0, z0 + k as f32 * step));
    }
    for k in 0..nx {
        border.push((x0 + k as f32 * step, z1));
    }
    for k in 0..nz {
        border.push((x1, z1 - k as f32 * step));
    }
    for k in 0..nx {
        border.push((x1 - k as f32 * step, z0));
    }
    let vert = |(x, z): (f32, f32)| LodVertex {
        position: [x, y, z],
        uv: [z - z0, x - x0],
        layer,
        sky,
        morph_y: y,
        shade,
    };
    let c = mesh.vertices.len() as u32;
    mesh.vertices.push(vert(((x0 + x1) * 0.5, (z0 + z1) * 0.5)));
    mesh.vertices.extend(border.iter().map(|&p| vert(p)));
    let m = border.len() as u32;
    for i in 0..m {
        mesh.indices
            .extend_from_slice(&[c, c + 1 + i, c + 1 + (i + 1) % m]);
    }
}

/// Emit a wall like [`emit_lod_rect`], but with a vertex at every height in
/// `left` and `right` — the breakpoints strictly inside `(bottom, top)` on its
/// two vertical edges (horizontal parameter 0 and `width`). Two walls side by
/// side in one plane meet along a vertical corner line, and each stops at its
/// own cells' heights; without a vertex wherever the other has one, the line
/// is a T-junction and leaks single pixels of sky (the white specks,
/// 2026-10-17). Each edge's vertices are stored once and shared, three
/// indices per triangle, like [`emit_lod_fan`]. Morph targets interpolate linearly up the wall, so every
/// added vertex stays on its own wall's edge throughout the morph.
#[allow(clippy::too_many_arguments)]
fn emit_lod_wall(
    mesh: &mut LodMeshData,
    base: [f32; 3],
    u_dir: [f32; 3],
    v_dir: [f32; 3],
    width: f32,
    (bottom, top): (i32, i32),
    u_vertical: bool,
    (left, right): (&[i32], &[i32]),
    layer: u32,
    sky: f32,
    shade: f32,
    (morph_bottom, morph_top): (f32, f32),
) {
    let height = (top - bottom) as f32;
    if left.is_empty() && right.is_empty() {
        let (uw, uh) = if u_vertical {
            (height, width)
        } else {
            (width, height)
        };
        // Corners run (0,0)→(uw,0)→(uw,uh)→(0,uh).
        let corner_morph_y = if u_vertical {
            [morph_bottom, morph_top, morph_top, morph_bottom]
        } else {
            [morph_bottom, morph_bottom, morph_top, morph_top]
        };
        emit_lod_rect(
            mesh,
            base,
            u_dir,
            v_dir,
            uw,
            uh,
            layer,
            sky,
            shade,
            corner_morph_y,
        );
        return;
    }
    // (s, y): s across the wall, y up it, node-local.
    let vert = |s: f32, y: i32| {
        let t = (y - bottom) as f32;
        let (du, dv) = if u_vertical { (t, s) } else { (s, t) };
        LodVertex {
            position: [
                base[0] + u_dir[0] * du + v_dir[0] * dv,
                base[1] + u_dir[1] * du + v_dir[1] * dv,
                base[2] + u_dir[2] * du + v_dir[2] * dv,
            ],
            uv: [du, dv],
            layer,
            sky,
            morph_y: morph_bottom + (morph_top - morph_bottom) * t / height,
            shade,
        }
    };
    let chain = |inner: &[i32]| {
        let mut c = Vec::with_capacity(inner.len() + 2);
        c.push(bottom);
        c.extend_from_slice(inner);
        c.push(top);
        c
    };
    let (l, r) = (chain(left), chain(right));
    let lb = mesh.vertices.len() as u32;
    mesh.vertices.extend(l.iter().map(|&y| vert(0.0, y)));
    let rb = mesh.vertices.len() as u32;
    mesh.vertices.extend(r.iter().map(|&y| vert(width, y)));
    // Zip the two edges bottom to top. Each triangle is counter-clockwise in
    // (s, y); emit_lod_rect's quads are counter-clockwise in (u, v), which is
    // (s, y) mirrored when u runs up — so those triangles reverse.
    let (mut i, mut j) = (0, 0);
    while i + 1 < l.len() || j + 1 < r.len() {
        let up_left = j + 1 == r.len() || (i + 1 < l.len() && l[i + 1] <= r[j + 1]);
        let tri = if up_left {
            i += 1;
            [lb + i as u32 - 1, rb + j as u32, lb + i as u32]
        } else {
            j += 1;
            [lb + i as u32, rb + j as u32 - 1, rb + j as u32]
        };
        let [a, b, c] = if u_vertical {
            [tri[2], tri[1], tri[0]]
        } else {
            tri
        };
        mesh.indices.extend_from_slice(&[a, b, c]);
    }
}

pub fn mesh_lod_heightfield(
    heights: &[i32],
    h_stride: i32,
    origin_y: i32,
    layer_of: impl FnMut(BlockId, usize) -> u32,
    skirt_depth_blocks: i32,
) -> LodMeshData {
    mesh_lod_heightfield_with(
        heights,
        h_stride,
        origin_y,
        layer_of,
        skirt_depth_blocks,
        true,
    )
}

/// [`mesh_lod_heightfield`] with flat-cell merging switchable (`merge_flat`
/// false: one top quad per cell, as before M11 task 3) — for diagnosing
/// artifacts in play (vox-app's `J` key).
pub fn mesh_lod_heightfield_with(
    heights: &[i32],
    h_stride: i32,
    origin_y: i32,
    layer_of: impl FnMut(BlockId, usize) -> u32,
    skirt_depth_blocks: i32,
    merge_flat: bool,
) -> LodMeshData {
    let grass = [vox_core::registry::GRASS; LOD_CELLS * LOD_CELLS];
    mesh_lod_surface(
        heights,
        &grass,
        h_stride,
        origin_y,
        layer_of,
        skirt_depth_blocks,
        merge_flat,
    )
}

/// A cell with no standing water, in [`LodCells::water`].
pub const LOD_DRY: i32 = i32::MIN;

/// What full resolution's smooth light and ambient occlusion do to a slope,
/// on average, given to the LOD, which has neither (the owner's first
/// version 9 flight: near hillsides were a darker band against the LOD
/// beyond them, `docs/gallery/m16/flight1-6-lod-seam.jpg`). Measured from
/// the real meshers by `slope_brightness`, which also holds them together:
/// full resolution's tops darken by this much per block of rise per block
/// of run — every riser shades the tread at its foot — down to the floor;
/// its walls are this share of an unoccluded wall's brightness at every
/// slope (each riser's foot meets the ground).
const LOD_SLOPE_DARKEN: f32 = 0.4;
const LOD_SLOPE_FLOOR: f32 = 0.55;
const LOD_WALL_SHADE: f32 = 0.6;

/// The 32×32 cells of an LOD node: each one's ground height, top block, and
/// the top block of the water standing on it ([`LOD_DRY`] for none).
#[derive(Clone, Copy)]
pub struct LodCells<'a> {
    pub heights: &'a [i32],
    pub tops: &'a [BlockId],
    pub water: &'a [i32],
    /// Whether a cell's water is frozen at its top (ADR-0027): its surface
    /// is drawn with a translucent sheet of ice a block above it.
    pub frozen: &'a [bool],
    /// What a cell's walls show below its top, bed by bed (M16 task 5):
    /// a bare-rock cell's cliff is banded by the beds it cuts, as full
    /// resolution's is. `None`, or a cell whose first bed is air, takes its
    /// top block all the way down, as before.
    pub beds: Option<&'a [LodBeds]>,
}

/// How many beds an LOD cell's walls show ([`LodBeds`]).
pub const LOD_BEDS: usize = 8;

/// A cell's beds from its top down, as `(bottom, block)`: each bed is the
/// block from just above `bottom` up to the bed above it (the first up to
/// the cell's top); the last bed in use has bottom [`i32::MIN`] and goes
/// down for ever. Unused entries are `(i32::MIN, AIR)`.
pub type LodBeds = [(i32, BlockId); LOD_BEDS];

/// [`LodBeds`] for a cell that shows its top block all the way down.
pub const LOD_NO_BEDS: LodBeds = [(i32::MIN, BlockId::AIR); LOD_BEDS];

/// The sea's water for a heightfield: sea level over every cell below it.
pub fn lod_sea(heights: &[i32]) -> Vec<i32> {
    let sea = vox_core::SEA_LEVEL_BLOCKS as i32;
    heights
        .iter()
        .map(|&h| if h < sea { sea } else { LOD_DRY })
        .collect()
}

/// [`mesh_lod_cells`] with the sea as the only water (M13's form).
pub fn mesh_lod_surface(
    heights: &[i32],
    tops: &[BlockId],
    h_stride: i32,
    origin_y: i32,
    layer_of: impl FnMut(BlockId, usize) -> u32,
    skirt_depth_blocks: i32,
    merge_flat: bool,
) -> LodMeshData {
    let water = lod_sea(heights);
    mesh_lod_cells(
        LodCells {
            heights,
            tops,
            water: &water,
            frozen: &vec![false; heights.len()],
            beds: None,
        },
        h_stride,
        origin_y,
        layer_of,
        skirt_depth_blocks,
        merge_flat,
    )
}

/// The LOD mesh of a node's cells (M13, M14): a cell's top and the walls it
/// stands on take its top block's faces, so a distant desert reads as sand
/// and an ice cap as snow, as they do up close; flat cells merge only with
/// cells of the same block. Then the water: a translucent surface at each
/// cell's own water level — the sea's, a lake's, a river's — over every
/// cell with water standing on it.
pub fn mesh_lod_cells(
    cells: LodCells,
    h_stride: i32,
    origin_y: i32,
    mut layer_of: impl FnMut(BlockId, usize) -> u32,
    skirt_depth_blocks: i32,
    merge_flat: bool,
) -> LodMeshData {
    let LodCells {
        heights,
        tops,
        water,
        frozen,
        beds,
    } = cells;
    if let Some(beds) = beds {
        assert_eq!(beds.len(), heights.len(), "beds per cell");
    }
    assert_eq!(water.len(), heights.len(), "a water level per cell");
    assert_eq!(frozen.len(), heights.len(), "a frozen mark per cell");
    assert_eq!(
        heights.len(),
        LOD_CELLS * LOD_CELLS,
        "heightfield must be 32x32"
    );
    assert_eq!(tops.len(), heights.len(), "a top block per cell");
    let n = LOD_CELLS as i32;
    let mut mesh = LodMeshData::default();
    let top_of = |cx: i32, cz: i32| tops[(cz * n + cx) as usize];

    // Distant LOD is sky-lit surface only. Day/night dims it through the same
    // `sky_scale` uniform as the near field.
    let sky = 1.0f32;
    let top_shade = face_brightness(1, true);
    // A cell's rise per block of run, both ways summed: the risers full
    // resolution would have across it ([`LOD_SLOPE_DARKEN`]).
    let slope_shade = |cx: i32, cz: i32| -> f32 {
        let h = |x: i32, z: i32| heights[(z.clamp(0, n - 1) * n + x.clamp(0, n - 1)) as usize];
        let rise = |dx: i32, dz: i32| {
            let (a, b) = (h(cx - dx, cz - dz), h(cx + dx, cz + dz));
            let span = if (cx - dx).clamp(0, n - 1) == cx - dx
                && (cx + dx).clamp(0, n - 1) == cx + dx
                && (cz - dz).clamp(0, n - 1) == cz - dz
                && (cz + dz).clamp(0, n - 1) == cz + dz
            {
                2
            } else {
                1
            };
            (a - b).unsigned_abs() as f32 / (span * h_stride) as f32
        };
        (1.0 - LOD_SLOPE_DARKEN * (rise(1, 0) + rise(0, 1))).max(LOD_SLOPE_FLOOR)
    };

    // The ground, everywhere — seabed included. The sea is a separate,
    // translucent surface added after (ADR-0011 decision 1c), so a view
    // through near water past the edge of the loaded area, or through distant
    // water anywhere, ends on a seabed exactly as it does up close.
    let at = |cx: i32, cz: i32| -> i32 { heights[(cz * n + cx) as usize] };

    // The height this cell takes at the NEXT COARSER level (ADR-0009).
    //
    // Strides nest 2:1 and every level's cell is the MINIMUM real surface over
    // its footprint. Minimum is associative, so a coarse cell is exactly the
    // minimum of the four fine cells inside it — no extra sampling, no
    // neighbour data, no second generation pass. `LOD_CELLS` is even and node
    // origins are multiples of `LOD_CELLS * stride`, so the 2x2 grouping lines
    // up with the coarser grid exactly; `bx + 1` / `bz + 1` are always in
    // range.
    let coarse_at = |cx: i32, cz: i32| -> i32 {
        let (bx, bz) = (cx & !1, cz & !1);
        at(bx, bz)
            .min(at(bx + 1, bz))
            .min(at(bx, bz + 1))
            .min(at(bx + 1, bz + 1))
    };

    // Top faces, each at its column's exact height (M11 task 3: flat-cell
    // merging). A cell whose top does NOT move under morph — it already equals
    // its 2x2 group's minimum, so its morph target is itself — merges greedily
    // with equal-height neighbours of the same kind into one rectangle. Any
    // other cell keeps its own quad.
    //
    // Merging only unmoving cells is what ADR-0009 requires. The shader picks
    // each VERTEX's morph factor from its own distance to the camera, so a
    // merged quad whose cells morphed would tilt as one plane while the walls
    // along its edges follow their own corners — exactly the class of hole
    // geomorph once opened. A quad that never moves cannot tilt, and every
    // wall meeting it keeps its top edge where the quad is. Plains, plateaus
    // and open seabed are unmoving almost everywhere: an open-ocean node's
    // ground drops from 1 024 top quads to one.
    let still = |cx: i32, cz: i32| at(cx, cz) == coarse_at(cx, cz);
    // Daylight on a cell's ground (0..1): full, but under frozen water what
    // the flood leaves it (ADR-0027) — the ice takes its filter, and the
    // water a level a block below it, so a bed 12+ blocks under ice is dark,
    // as full resolution's is. Ground of different light never merges.
    let ground_sky = |cx: i32, cz: i32| -> f32 {
        let k = (cz * n + cx) as usize;
        if !frozen[k] || water[k] == LOD_DRY {
            return sky;
        }
        let under_ice = water[k] - heights[k]; // the ice's cell is 1
        let light = 16 - i32::from(vox_core::registry::ICE_FILTER) - under_ice;
        light.clamp(0, 15) as f32 / 15.0
    };
    let mut covered = vec![false; LOD_CELLS * LOD_CELLS];
    let idx = |cx: i32, cz: i32| (cz * n + cx) as usize;
    for cz in 0..n {
        for cx in 0..n {
            if covered[idx(cx, cz)] {
                continue;
            }
            let h = at(cx, cz);
            let block = top_of(cx, cz);
            // Cells along x, then whole rows along z.
            let (mut wx, mut wz) = (1, 1);
            if merge_flat && still(cx, cz) {
                let lit = ground_sky(cx, cz);
                let joins = |x: i32, z: i32| {
                    !covered[idx(x, z)]
                        && still(x, z)
                        && at(x, z) == h
                        && top_of(x, z) == block
                        && ground_sky(x, z) == lit
                };
                while cx + wx < n && joins(cx + wx, cz) {
                    wx += 1;
                }
                while cz + wz < n && (cx..cx + wx).all(|x| joins(x, cz + wz)) {
                    wz += 1;
                }
            }
            for z in cz..cz + wz {
                for x in cx..cx + wx {
                    covered[idx(x, z)] = true;
                }
            }
            let top = (h - origin_y + 1) as f32;
            let layer = layer_of(block, 2);
            let s = h_stride as f32;
            // A fan costs one triangle per cell of border; one quad per cell
            // costs one per cell of area. Whichever is fewer — and both are
            // free of T-junctions, unlike one quad stretched over the lot.
            if 2 * (wx + wz) < wx * wz {
                let (x0, z0) = (cx as f32 * s, cz as f32 * s);
                emit_lod_fan(
                    &mut mesh,
                    (x0, z0, x0 + wx as f32 * s, z0 + wz as f32 * s),
                    top,
                    s,
                    layer,
                    ground_sky(cx, cz),
                    top_shade,
                );
            } else {
                for z in cz..cz + wz {
                    for x in cx..cx + wx {
                        let coarse_top = (coarse_at(x, z) - origin_y + 1) as f32;
                        emit_lod_rect(
                            &mut mesh,
                            [x as f32 * s, top, z as f32 * s],
                            axis_unit(2),
                            axis_unit(0),
                            s,
                            s,
                            layer,
                            ground_sky(x, z),
                            top_shade * slope_shade(x, z),
                            [coarse_top; 4],
                        );
                    }
                }
            }
        }
    }

    // Walls are collected first, so every one can then carry a vertex at
    // every height where any wall on the same vertical corner line ends
    // (`emit_lod_wall`). Corners are indexed (cx, cz) on the cell-corner grid.
    struct Wall {
        base: [f32; 3],
        u_dir: [f32; 3],
        v_dir: [f32; 3],
        span: (i32, i32),
        u_vertical: bool,
        corners: [(i32, i32); 2],
        layer: u32,
        sky: f32,
        shade: f32,
        morph: (f32, f32),
    }
    let mut walls: Vec<Wall> = Vec::new();
    let corner_idx = |(x, z): (i32, i32)| (z * (n + 1) + x) as usize;
    let mut breaks: Vec<Vec<i32>> = vec![Vec::new(); ((n + 1) * (n + 1)) as usize];
    let w = h_stride as f32;
    for cz in 0..n {
        for cx in 0..n {
            let h = at(cx, cz) - origin_y;
            let coarse_h = coarse_at(cx, cz) - origin_y;
            let (x0, z0) = ((cx * h_stride) as f32, (cz * h_stride) as f32);
            let coarse_top = (coarse_h + 1) as f32;

            // Vertical walls down to each lower neighbour. Outside the node,
            // fall back to a skirt so borders are covered.
            for (axis, positive, face_index) in [
                (0usize, true, 0usize),
                (0, false, 1),
                (2, true, 4),
                (2, false, 5),
            ] {
                let (nx, nz) = match (axis, positive) {
                    (0, true) => (cx + 1, cz),
                    (0, false) => (cx - 1, cz),
                    (2, true) => (cx, cz + 1),
                    _ => (cx, cz - 1),
                };
                let inside = (0..n).contains(&nx) && (0..n).contains(&nz);
                let skirt = skirt_depth_blocks;
                // How low this node's own ground lies near a border cell:
                // the neighbouring node's ground beside a cliff is as low (a
                // coarser one, sampling the lowest of a wider span, lower
                // still), and a skirt a fixed depth below the cliff's top
                // left a slit of sky down distant mesa walls (the owner's
                // first look at version 22). Not for ice, whose skirt is
                // only the ice.
                // The lowest ground near, and below it twice the steepest
                // step between neighbouring cells near: the ground beyond the
                // border, which a coarser neighbour samples, may fall that
                // much further.
                let near_low = |height: &dyn Fn(i32, i32) -> i32| {
                    let (mut low, mut steep) = (i32::MAX, 0);
                    for dz in -SKIRT_REACH..=SKIRT_REACH {
                        for dx in -SKIRT_REACH..=SKIRT_REACH {
                            let (x, z) = (cx + dx, cz + dz);
                            if !((0..n).contains(&x) && (0..n).contains(&z)) {
                                continue;
                            }
                            let here = height(x, z);
                            low = low.min(here);
                            if x + 1 < n {
                                steep = steep.max((here - height(x + 1, z)).abs());
                            }
                            if z + 1 < n {
                                steep = steep.max((here - height(x, z + 1)).abs());
                            }
                        }
                    }
                    low - 2 * steep - origin_y
                };
                let foot = |top: i32, height: &dyn Fn(i32, i32) -> i32| {
                    // Only where skirts hang at all (0 is none, 1 is ice's).
                    if skirt <= 1 {
                        top
                    } else {
                        top.min(near_low(height))
                    }
                };
                let neighbour = if inside {
                    at(nx, nz) - origin_y
                } else {
                    // Border: drop a skirt instead of assuming a height.
                    foot(h, &at) - skirt
                };
                // Where this wall's bottom edge ends up at full morph. Inside
                // the node that is the neighbour's coarse height; on the border
                // the skirt hangs the same depth below the coarse top. When
                // both cells belong to the same 2x2 group these agree with
                // `coarse_top`, so the wall collapses to zero height — which is
                // exactly the coarser level having one cell where this level
                // has four.
                let coarse_neighbour = if inside {
                    coarse_at(nx, nz) - origin_y
                } else {
                    // Never above the skirt's own bottom: a morph only lowers.
                    (foot(coarse_h, &coarse_at) - skirt).min(neighbour)
                };
                // Emit if the two cells differ at EITHER end of the morph.
                //
                // Testing only `neighbour >= h` (the t = 0 heights) was wrong:
                // morphing lowers each cell to its own group's minimum, at
                // different rates, so a neighbour that starts level or higher
                // can finish well below — exposing a face that was never
                // emitted. Conversely a wall that exists at t = 0 must not
                // invert on the way to t = 1, or its winding flips and
                // back-face culling deletes it. Either way the result is a
                // see-through hole that widens with the morph band (ADR-0009).
                let flat_now = neighbour >= h;
                let flat_morphed = coarse_neighbour >= coarse_h;
                if flat_now && flat_morphed {
                    continue; // level at both ends: nothing is ever exposed
                }
                // Clamp the bottom to its own top at each end, so a wall that
                // is degenerate at one end has ZERO height there rather than
                // negative height (which would be an inverted quad). It opens
                // up smoothly as the morph carries it to the other end.
                let (bottom, top) = (neighbour.min(h) + 1, h + 1);
                let wall_bottom = bottom as f32;
                let shade = face_brightness(axis, positive) * LOD_WALL_SHADE;
                let layer = layer_of(top_of(cx, cz), face_index);
                let plane = if positive { w } else { 0.0 };
                // Winding follows FACE_DIRS so back-face culling keeps these.
                // `u_vertical` records which of the two quad axes runs UP, so
                // the morph targets land on the right corners. The horizontal
                // axis always runs +X or +Z from `corners[0]`.
                let (base, u_dir, v_dir, u_vertical) = match (axis, positive) {
                    (0, true) => (
                        [x0 + plane, wall_bottom, z0],
                        axis_unit(1),
                        axis_unit(2),
                        true,
                    ),
                    (0, false) => ([x0, wall_bottom, z0], axis_unit(2), axis_unit(1), false),
                    (2, true) => (
                        [x0, wall_bottom, z0 + plane],
                        axis_unit(0),
                        axis_unit(1),
                        false,
                    ),
                    _ => ([x0, wall_bottom, z0], axis_unit(1), axis_unit(0), true),
                };
                let corners = match (axis, positive) {
                    (0, true) => [(cx + 1, cz), (cx + 1, cz + 1)],
                    (0, false) => [(cx, cz), (cx, cz + 1)],
                    (2, true) => [(cx, cz + 1), (cx + 1, cz + 1)],
                    _ => [(cx, cz), (cx + 1, cz)],
                };
                let morph_bottom = (coarse_neighbour.min(coarse_h) + 1) as f32;
                // Where each height of the wall lands at full morph: the
                // whole wall's span maps linearly, so cutting it into beds
                // moves no vertex.
                let morph_at = |y: i32| -> f32 {
                    if y <= bottom {
                        morph_bottom
                    } else if y >= top {
                        coarse_top
                    } else {
                        morph_bottom
                            + (coarse_top - morph_bottom) * (y - bottom) as f32
                                / (top - bottom) as f32
                    }
                };
                // The wall, cut at the cell's bed boundaries (node-local),
                // top bed first; a cell without beds is one piece in its top
                // block.
                let cell_beds = beds
                    .map(|b| b[(cz * n + cx) as usize])
                    .filter(|b| !b[0].1.is_air());
                let mut pieces: Vec<(i32, i32, u32)> = Vec::new();
                match cell_beds {
                    // A wall of no height now opens only under the morph:
                    // one piece, as before.
                    _ if top == bottom => pieces.push((bottom, top, layer)),
                    None => pieces.push((bottom, top, layer)),
                    Some(cell_beds) => {
                        let mut upper = top;
                        for &(bed_bottom, block) in &cell_beds {
                            if upper <= bottom || block.is_air() {
                                break;
                            }
                            // Node-local: a bed's top block is at `bed_bottom + 1`,
                            // whose face starts at `bed_bottom + 1 - origin_y`.
                            let lower = if bed_bottom == i32::MIN {
                                bottom
                            } else {
                                (bed_bottom + 1 - origin_y).clamp(bottom, upper)
                            };
                            if lower < upper {
                                pieces.push((lower, upper, layer_of(block, face_index)));
                            }
                            upper = lower;
                        }
                        if upper > bottom {
                            // Beyond the last bed given: its block, on down.
                            let last = pieces.last().map_or(layer, |p| p.2);
                            pieces.push((bottom, upper, last));
                        }
                    }
                }
                for c in corners {
                    breaks[corner_idx(c)].extend([bottom, top]);
                }
                for &(lo, hi, piece_layer) in &pieces {
                    for c in corners {
                        breaks[corner_idx(c)].extend([lo, hi]);
                    }
                    let mut piece_base = base;
                    piece_base[1] = lo as f32;
                    walls.push(Wall {
                        base: piece_base,
                        u_dir,
                        v_dir,
                        span: (lo, hi),
                        u_vertical,
                        corners,
                        layer: piece_layer,
                        sky: ground_sky(cx, cz),
                        shade,
                        morph: if (lo, hi) == (bottom, top) {
                            (morph_bottom, coarse_top)
                        } else {
                            (morph_at(lo), morph_at(hi))
                        },
                    });
                }
            }
        }
    }
    for b in &mut breaks {
        b.sort_unstable();
        b.dedup();
    }
    for wall in &walls {
        let (bottom, top) = wall.span;
        let inside = |c: (i32, i32)| -> Vec<i32> {
            breaks[corner_idx(c)]
                .iter()
                .copied()
                .filter(|&y| bottom < y && y < top)
                .collect()
        };
        let (left, right) = (inside(wall.corners[0]), inside(wall.corners[1]));
        emit_lod_wall(
            &mut mesh,
            wall.base,
            wall.u_dir,
            wall.v_dir,
            w,
            wall.span,
            wall.u_vertical,
            (&left, &right),
            wall.layer,
            wall.sky,
            wall.shade,
            wall.morph,
        );
    }
    // The water surface (ADR-0011 decision 1c; M14 for rivers and lakes): a
    // translucent quad at each cell's water level over every cell with water
    // standing on it, after all the ground, so it lands in the transparent
    // index range. Runs along a row at one level merge into one quad — an
    // open-ocean node is 32 quads, not 1 024. It never rises above what full
    // resolution shows: a cell's ground is the MINIMUM of its columns, and
    // its water is the water standing on that lowest column.
    mesh.opaque_index_count = mesh.indices.len() as u32;
    let water_layer = layer_of(vox_core::registry::WATER, 2);
    let w = h_stride as f32;
    // Frozen water (ADR-0027) as full resolution draws it: one translucent
    // surface, the ice's top, over the bed — the shader absorbs under it by
    // the water's depth, as under the water's own surface.
    let ice_layer = layer_of(vox_core::registry::ICE, 2);
    let wet = |cx: i32, cz: i32| {
        let k = (cz * n + cx) as usize;
        let level = water[k];
        (level != LOD_DRY && level > at(cx, cz)).then_some((level, frozen[k]))
    };
    for cz in 0..n {
        let mut cx = 0;
        while cx < n {
            let Some((level, iced)) = wet(cx, cz) else {
                cx += 1;
                continue;
            };
            let run_start = cx;
            while cx < n && wet(cx, cz) == Some((level, iced)) {
                cx += 1;
            }
            let sea_top = (level + 1 - origin_y) as f32;
            emit_lod_rect(
                &mut mesh,
                [
                    (run_start * h_stride) as f32,
                    sea_top,
                    (cz * h_stride) as f32,
                ],
                axis_unit(2),
                axis_unit(0),
                w,
                (cx - run_start) as f32 * w,
                if iced { ice_layer } else { water_layer },
                sky,
                top_shade,
                // Flat, and the same at every level: nothing to morph.
                [sea_top; 4],
            );
        }
    }

    // Bounds over BOTH the resting position and the morph target: a vertex
    // sits somewhere between them at any moment, so an AABB built from
    // positions alone would clip geometry mid-morph.
    let mut lo = f32::MAX;
    let mut hi = f32::MIN;
    for v in &mesh.vertices {
        lo = lo.min(v.position[1]).min(v.morph_y);
        hi = hi.max(v.position[1]).max(v.morph_y);
    }
    if mesh.vertices.is_empty() {
        lo = 0.0;
        hi = 0.0;
    }
    mesh.y_min = lo;
    mesh.y_max = hi;

    mesh
}

#[cfg(test)]
mod heightfield_tests {
    use super::*;

    fn flat(h: i32) -> Vec<i32> {
        vec![h; LOD_CELLS * LOD_CELLS]
    }

    /// A distant cliff shows the beds it cuts (M16 task 5, criterion 9):
    /// the wall of a cell with beds is cut at each bed's boundary and each
    /// piece wears its bed's texture, every triangle within one bed; the
    /// morph moves no vertex off the whole wall's line, and cells without
    /// beds draw as before.
    #[test]
    fn lod_cliffs_show_their_beds() {
        use vox_core::registry::{LIMESTONE, SANDSTONE, SHALE};
        let n = LOD_CELLS;
        let layers = |b: BlockId, face: usize| u32::from(b.0) * 6 + face as u32;
        // A plateau at 140 over a plain at 20, stepping down at x = 16.
        let heights: Vec<i32> = (0..n * n)
            .map(|k| if k % n < 16 { 140 } else { 20 })
            .collect();
        let tops = vec![LIMESTONE; n * n];
        let water = vec![LOD_DRY; n * n];
        let frozen = vec![false; n * n];
        let mut beds = vec![LOD_NO_BEDS; n * n];
        for (k, b) in beds.iter_mut().enumerate() {
            if k % n < 16 {
                *b = [
                    (110, LIMESTONE),
                    (60, SHALE),
                    (i32::MIN, SANDSTONE),
                    (i32::MIN, BlockId::AIR),
                    (i32::MIN, BlockId::AIR),
                    (i32::MIN, BlockId::AIR),
                    (i32::MIN, BlockId::AIR),
                    (i32::MIN, BlockId::AIR),
                ];
            }
        }
        let cells = |beds: Option<&[LodBeds]>| {
            mesh_lod_cells(
                LodCells {
                    heights: &heights,
                    tops: &tops,
                    water: &water,
                    frozen: &frozen,
                    beds,
                },
                1,
                0,
                layers,
                0,
                true,
            )
        };
        let banded = cells(Some(&beds));
        let plain = cells(None);
        // The +X face (face 0) of the cliff, in the plain mesh, is all
        // limestone; in the banded one each triangle is one bed's, by its
        // height: limestone above 111, shale 61..111, sandstone below.
        let wall_tris = |m: &LodMeshData| -> Vec<(f32, f32, u32)> {
            m.indices[..m.opaque_index_count as usize]
                .chunks_exact(3)
                .filter_map(|t| {
                    let v: Vec<&LodVertex> = t.iter().map(|&i| &m.vertices[i as usize]).collect();
                    let x = v[0].position[0];
                    (v.iter().all(|p| p.position[0] == x) && x == 16.0).then(|| {
                        let ys = v.iter().map(|p| p.position[1]);
                        let lo = ys.clone().fold(f32::MAX, f32::min);
                        let hi = ys.fold(f32::MIN, f32::max);
                        (lo, hi, v[0].layer)
                    })
                })
                .collect()
        };
        let plain_walls = wall_tris(&plain);
        assert!(!plain_walls.is_empty());
        assert!(
            plain_walls
                .iter()
                .all(|&(_, _, l)| l == layers(LIMESTONE, 0))
        );
        let walls = wall_tris(&banded);
        let mut seen = std::collections::HashSet::new();
        for &(lo, hi, layer) in &walls {
            let want = if lo >= 111.0 {
                LIMESTONE
            } else if lo >= 61.0 {
                SHALE
            } else {
                SANDSTONE
            };
            assert_eq!(layer, layers(want, 0), "triangle {lo}..{hi}");
            assert!(
                hi <= match want {
                    SANDSTONE => 61.0,
                    SHALE => 111.0,
                    _ => 141.0,
                },
                "triangle {lo}..{hi} crosses a bed"
            );
            seen.insert(layer);
        }
        assert_eq!(seen.len(), 3, "all three beds show");
        // The same area of wall either way, and every vertex morphs to the
        // whole wall's line: the plateau's cells are still (min of their
        // group), so nothing moves.
        let area = |w: &[(f32, f32, u32)]| w.len();
        assert!(area(&walls) >= area(&plain_walls));
        for v in &banded.vertices {
            if v.position[0] == 16.0 && v.position[1] > 21.0 {
                assert_eq!(v.morph_y, v.position[1], "a still wall never moves");
            }
        }
    }

    // ---- Distant water (ADR-0011 decision 1c) ----

    /// Rivers and lakes far off (M14): water stands at each cell's own
    /// level, over its own cells only, and runs at different levels are
    /// separate surfaces.
    /// Distant frozen water is drawn as up close (ADR-0027): the ground
    /// under it is its bed, and its surface — the ice's top, a block above
    /// the last water — is one translucent sheet in the transparent range,
    /// seen from either side. Until 2026-12 the LOD raised a frozen cell to
    /// an opaque ice cap with a hand-made underside and nothing below it.
    #[test]
    fn lod_frozen_water_is_ice_over_water_over_its_bed() {
        let n = LOD_CELLS;
        let (ice, water_b) = (vox_core::registry::ICE, vox_core::registry::WATER);
        let heights = flat(10);
        let tops = vec![vox_core::registry::SILT; n * n];
        let water = vec![30; n * n];
        let mut frozen = vec![false; n * n];
        for z in 4..8 {
            for x in 2..30 {
                frozen[z * n + x] = true;
            }
        }
        let layer = |b: BlockId, _: usize| u32::from(b.0);
        let mesh = mesh_lod_cells(
            LodCells {
                heights: &heights,
                tops: &tops,
                water: &water,
                frozen: &frozen,
                beds: None,
            },
            4,
            0,
            layer,
            4,
            true,
        );
        let transparent = &mesh.indices[mesh.opaque_index_count as usize..];
        let mut area = std::collections::BTreeMap::<(u32, i32), f32>::new();
        for tri in transparent.chunks_exact(3) {
            let [a, b, c] = [0, 1, 2].map(|k| mesh.vertices[tri[k] as usize]);
            assert_eq!(a.position[1], c.position[1], "a sloped water surface");
            let cross = (b.position[0] - a.position[0]) * (c.position[2] - a.position[2])
                - (b.position[2] - a.position[2]) * (c.position[0] - a.position[0]);
            *area.entry((a.layer, a.position[1] as i32)).or_default() += cross.abs() / 2.0;
        }
        let cell = 16.0;
        let frozen_cells = (4 * 28) as f32;
        let all = (n * n) as f32;
        // Every cell's surface on top of its water (block 30, top 31): the
        // ice's over frozen cells, the water's elsewhere — one sheet each.
        assert_eq!(
            area.get(&(u32::from(ice.0), 31)),
            Some(&(frozen_cells * cell))
        );
        assert_eq!(
            area.get(&(u32::from(water_b.0), 31)),
            Some(&((all - frozen_cells) * cell))
        );
        assert_eq!(area.len(), 2, "{area:?}");
        // The bed is drawn under the ice like any seabed.
        let opaque = &mesh.indices[..mesh.opaque_index_count as usize];
        let bed: f32 = opaque
            .chunks_exact(3)
            .map(|tri| [0, 1, 2].map(|k| mesh.vertices[tri[k] as usize]))
            .filter(|v| v.iter().all(|v| v.position[1] == 11.0))
            .map(|[a, b, c]| {
                ((b.position[0] - a.position[0]) * (c.position[2] - a.position[2])
                    - (b.position[2] - a.position[2]) * (c.position[0] - a.position[0]))
                    .abs()
                    / 2.0
            })
            .sum();
        assert_eq!(bed, all * cell, "the bed under the ice");
        // And lit as the flood lights it (ADR-0027): 20 blocks under ice is
        // dark; under open water, daylight.
        for tri in opaque.chunks_exact(3) {
            let v = [0, 1, 2].map(|k| mesh.vertices[tri[k] as usize]);
            if !v.iter().all(|v| v.position[1] == 11.0) {
                continue;
            }
            let (x, z) = (
                (v.iter().map(|v| v.position[0]).sum::<f32>() / 12.0) as usize,
                (v.iter().map(|v| v.position[2]).sum::<f32>() / 12.0) as usize,
            );
            let want = if frozen[z * n + x] { 0.0 } else { 1.0 };
            assert!(v.iter().all(|v| v.sky == want), "bed at cell ({x}, {z})");
        }
        // A shallow frozen pond: the bed a block under the ice's own cell
        // holds what the water does there.
        let shallow = vec![28; n * n];
        let mesh = mesh_lod_cells(
            LodCells {
                heights: &shallow,
                tops: &tops,
                water: &water,
                frozen: &vec![true; n * n],
                beds: None,
            },
            4,
            0,
            layer,
            4,
            true,
        );
        let f = f32::from(vox_core::registry::ICE_FILTER);
        let want = (15.0 - f - 1.0) / 15.0; // ice at 30, water at 29, bed 28
        let opaque = &mesh.indices[..mesh.opaque_index_count as usize];
        assert!(
            opaque
                .iter()
                .all(|&i| mesh.vertices[i as usize].sky == want)
        );
    }

    #[test]
    fn lod_water_stands_at_each_cells_level() {
        let n = LOD_CELLS;
        let mut heights = flat(50);
        let mut water = vec![LOD_DRY; n * n];
        // A lake at 40 over ground at 30 in rows 0..4, a river at 20 over
        // ground at 15 in row 10, dry land elsewhere.
        for z in 0..4 {
            for x in 0..n {
                heights[z * n + x] = 30;
                water[z * n + x] = 40;
            }
        }
        for x in 0..n {
            heights[10 * n + x] = 15;
            water[10 * n + x] = 20;
        }
        let tops = vec![vox_core::registry::GRASS; n * n];
        let mesh = mesh_lod_cells(
            LodCells {
                heights: &heights,
                tops: &tops,
                water: &water,
                frozen: &[false; LOD_CELLS * LOD_CELLS],
                beds: None,
            },
            4,
            0,
            |_, _| 0,
            4,
            true,
        );
        let (_, wet) = lod_ranges(&mesh);
        let mut levels: Vec<i32> = wet.iter().map(|v| v.position[1] as i32).collect();
        levels.sort_unstable();
        levels.dedup();
        assert_eq!(levels, vec![21, 41], "water tops at level + 1");
        for v in &wet {
            let row = (v.position[2] / 4.0) as usize;
            let level = v.position[1] as i32;
            assert!(
                (level == 41 && row <= 4) || (level == 21 && (10..=11).contains(&row)),
                "water at {level} in row {row}"
            );
        }
    }

    /// Distinct layers so a test can tell sea from land by texture.
    fn sea_or_land(b: BlockId, _face: usize) -> u32 {
        if b == vox_core::registry::WATER { 7 } else { 1 }
    }

    /// Just one range of an LOD mesh, as vertices: `(opaque, transparent)`.
    fn lod_ranges(m: &LodMeshData) -> (Vec<LodVertex>, Vec<LodVertex>) {
        let pick = |ix: &[u32]| ix.iter().map(|&i| m.vertices[i as usize]).collect();
        (pick(m.opaque_indices()), pick(m.transparent_indices()))
    }

    /// THE point of 1c: over open ocean the LOD draws the real seabed AND a
    /// translucent sea surface above it, so a view through either — or
    /// through near water past the edge of the loaded area — ends on a
    /// seabed instead of an empty space under an opaque lid.
    #[test]
    fn open_ocean_draws_its_seabed_under_a_translucent_sea() {
        let sea = vox_core::SEA_LEVEL_BLOCKS as i32;
        let seabed = sea - 260;
        let mesh = mesh_lod_heightfield(&flat(seabed), 4, 0, sea_or_land, 0);
        let (ground, water) = lod_ranges(&mesh);
        assert!(!ground.is_empty() && !water.is_empty());
        for v in &ground {
            assert_eq!(
                v.position[1],
                (seabed + 1) as f32,
                "the seabed is not at the seabed"
            );
            assert_eq!(v.layer, 1, "the seabed is textured as water");
        }
        for v in &water {
            assert_eq!(
                v.position[1],
                (sea + 1) as f32,
                "the sea surface is off sea level"
            );
            assert_eq!(v.morph_y, (sea + 1) as f32, "the sea surface morphs");
            assert_eq!(v.layer, 7, "the sea surface is textured as ground");
        }
    }

    /// Coplanar sea cells merge along each row: an open-ocean node costs one
    /// quad per row of water, not one per cell.
    #[test]
    fn open_ocean_water_merges_by_row() {
        let sea = vox_core::SEA_LEVEL_BLOCKS as i32;
        let mesh = mesh_lod_heightfield(&flat(sea - 50), 4, 0, sea_or_land, 0);
        assert_eq!(mesh.transparent_indices().len() / 6, LOD_CELLS);
    }

    /// At a coast, only the sea cells carry water, and land is untouched —
    /// its walls drop to the real seabed like any other terrain.
    #[test]
    fn a_coast_has_water_only_over_the_sea() {
        let sea = vox_core::SEA_LEVEL_BLOCKS as i32;
        let n = LOD_CELLS as i32;
        let stride = 4;
        let mut heights = flat(sea - 120);
        for cz in 0..n {
            for cx in 0..n / 2 {
                heights[(cz * n + cx) as usize] = sea + 6; // land to the west
            }
        }
        let mesh = mesh_lod_heightfield(&heights, stride, 0, sea_or_land, 0);
        let (ground, water) = lod_ranges(&mesh);
        let land_edge = (n / 2 * stride) as f32;
        for v in &water {
            assert!(
                v.position[0] >= land_edge,
                "water over land at x = {}",
                v.position[0]
            );
        }
        assert!(
            ground
                .iter()
                .any(|v| v.position[1] == (sea - 120 + 1) as f32),
            "the seabed off the coast is missing"
        );
        assert!(ground.iter().all(|v| v.layer == 1));
    }

    /// Dry land has no transparent range at all.
    #[test]
    fn dry_land_has_no_sea() {
        let mesh = mesh_lod_heightfield(&flat(40), 4, 0, sea_or_land, 0);
        assert!(mesh.transparent_indices().is_empty());
        assert_eq!(mesh.opaque_index_count as usize, mesh.indices.len());
    }

    /// A flat field is one merged top — a fan, one triangle per border cell
    /// (M11 flat-cell merging, T-junction free) — and no interior walls,
    /// only the border skirts.
    #[test]
    fn flat_field_is_one_fan_plus_border_skirts() {
        let mesh = mesh_lod_heightfield(&flat(20), 4, 0, |_, _| 0, 8);
        // 4 x 32 fan triangles + 4 borders x 32 skirt walls of two, against
        // 2 x 32 x 32 tops unmerged.
        assert_eq!(mesh.triangle_count(), 4 * LOD_CELLS + 2 * 4 * LOD_CELLS);
        // The fan's centre and 128 border vertices, stored once each.
        assert_eq!(
            mesh.vertices.len(),
            1 + 4 * LOD_CELLS + 4 * 4 * LOD_CELLS,
            "fan vertices are shared"
        );
    }

    /// A skirt on a cliff reaches the cliff's foot: a border cell standing
    /// over lower cells of its own node near the border hangs its skirt
    /// below them, since the neighbouring node's ground there is as low.
    /// (Skirts a fixed 3 × stride deep left slits of sky in distant mesa
    /// walls where a neighbouring node, sampled at another stride, stood
    /// lower: the owner's first look at version 22; ten times deeper took
    /// the hole census at his view from 76 to 8.)
    #[test]
    fn skirts_reach_the_foot_of_a_cliff_at_the_border() {
        let n = LOD_CELLS as i32;
        // A cliff along the +x border: the two border columns stand at 200,
        // the ground two cells in at 100 — which a coarser neighbouring node,
        // sampling the lowest of a wider span, sees beyond the border too.
        let heights: Vec<i32> = (0..n * n)
            .map(|i| if i % n >= n - 2 { 200 } else { 100 })
            .collect();
        let stride = 4;
        let mesh = mesh_lod_heightfield(&heights, stride, 0, |_, _| 0, 3 * stride);
        let edge = (n * stride) as f32;
        // The lowest point on the +x border: only the skirt reaches it.
        let bottom = mesh
            .vertices
            .iter()
            .filter(|v| v.position[0] == edge)
            .map(|v| v.position[1])
            .fold(f32::INFINITY, f32::min);
        assert!(
            bottom <= 101.0 - (3 * stride) as f32,
            "the high cell's skirt stops at {bottom}, above the cliff's foot"
        );
    }

    // ---- Per-cell top blocks (M13 task 4) ----

    /// A flat field half sand, half grass: every cell's top is its own
    /// block's top layer — merging joins flat cells of one block only, so no
    /// merged rectangle or fan spans the boundary.
    #[test]
    fn lod_tops_keep_each_cells_block_across_merging() {
        use vox_core::registry::{GRASS, SAND};
        let n = LOD_CELLS as i32;
        let tops: Vec<BlockId> = (0..n * n)
            .map(|i| if (i % n) < 13 { SAND } else { GRASS })
            .collect();
        let layer = |b: BlockId, face: usize| u32::from(b.0) * 6 + face as u32;
        let mesh = mesh_lod_surface(&flat(30), &tops, 4, 0, layer, 4, true);
        let tri: Vec<[LodVertex; 3]> = mesh
            .opaque_indices()
            .chunks_exact(3)
            .map(|t| [0, 1, 2].map(|k| mesh.vertices[t[k] as usize]))
            .filter(|t| t[0].layer % 6 == 2)
            .collect();
        for cz in 0..n {
            for cx in 0..n {
                let (px, pz) = ((cx as f32 + 0.37) * 4.0, (cz as f32 + 0.61) * 4.0);
                let under: Vec<_> = tri.iter().filter(|t| contains_xz(t, px, pz)).collect();
                assert_eq!(under.len(), 1, "cell ({cx},{cz})");
                let want = layer(tops[(cz * n + cx) as usize], 2);
                assert_eq!(under[0][0].layer, want, "cell ({cx},{cz})");
            }
        }
    }

    /// A wall belongs to the cell standing above it: a sand mesa's cliff is
    /// sand, not the grass below.
    #[test]
    fn lod_walls_take_the_higher_cells_block() {
        use vox_core::registry::{GRASS, SAND};
        let n = LOD_CELLS as i32;
        let mut heights = flat(10);
        let mut tops = vec![GRASS; LOD_CELLS * LOD_CELLS];
        for cz in 10..20 {
            for cx in 10..20 {
                heights[(cz * n + cx) as usize] = 40;
                tops[(cz * n + cx) as usize] = SAND;
            }
        }
        let layer = |b: BlockId, face: usize| u32::from(b.0) * 6 + face as u32;
        let mesh = mesh_lod_surface(&heights, &tops, 4, 0, layer, 4, true);
        // Wall vertices above the low ground's top are the mesa's.
        let walls: Vec<&LodVertex> = mesh
            .vertices
            .iter()
            .filter(|v| v.layer % 6 != 2 && v.position[1] > 11.5)
            .collect();
        assert!(!walls.is_empty());
        assert!(walls.iter().all(|v| v.layer / 6 == u32::from(SAND.0)));
    }

    // ---- Triangles submitted vs drawn (M12 task 0) ----

    #[test]
    fn area_triangles_skips_only_the_collinear() {
        let p = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 1.0],
            [1.0, 0.0, 1.0], // a repeated corner
            [2.0, 0.0, 2.0], // collinear with 0 and 2
        ];
        let at = |i: u32| p[i as usize];
        assert_eq!(area_triangles(&[0, 1, 2], at), 1);
        assert_eq!(area_triangles(&[0, 2, 3], at), 0, "repeated corner");
        assert_eq!(area_triangles(&[0, 2, 4], at), 0, "collinear");
        assert_eq!(area_triangles(&[0, 1, 2, 0, 2, 3, 1, 2, 0], at), 2);
    }

    /// Criterion 4 (M12 task 2): LOD submits no zero-area triangles — fans
    /// and zipped walls are true triangles over shared vertices, not quads
    /// padded with a repeated corner. Land, sea, terraces and noise, every
    /// stride, both passes.
    #[test]
    fn lod_submits_only_triangles_with_area() {
        let sea = vox_core::SEA_LEVEL_BLOCKS as i32;
        for (label, heights) in [
            ("flat", flat(5)),
            ("plateaus", plateaus()),
            ("varied", varied()),
            ("seabed", flat(sea - 300)),
            ("coast", heights_where_the_neighbour_sinks_below()),
        ] {
            for stride in [1, 2, 4, 8, 64] {
                let mesh = mesh_lod_heightfield(&heights, stride, 0, sea_or_land, 4);
                for (pass, ix) in [
                    ("opaque", mesh.opaque_indices()),
                    ("sea", mesh.transparent_indices()),
                ] {
                    assert_eq!(
                        mesh.area_triangles(ix),
                        ix.len() / 3,
                        "{label}, stride {stride}, {pass}: zero-area triangles submitted"
                    );
                }
            }
        }
    }

    // ---- Flat-cell merging (M11 task 3) ----

    /// Mesh with `layer_of` reporting the face index, so tops (face 2) can be
    /// told from walls.
    fn faces_as_layers(heights: &[i32], stride: i32, origin_y: i32) -> LodMeshData {
        mesh_lod_heightfield(heights, stride, origin_y, |_, face| face as u32, 4)
    }

    /// Terraces whose steps fall both on and off the 2x2 grid, so merged
    /// (unmoving) and single (moving) cells meet along every kind of edge.
    fn plateaus() -> Vec<i32> {
        let n = LOD_CELLS as i32;
        let mut h = vec![0i32; LOD_CELLS * LOD_CELLS];
        for cz in 0..n {
            for cx in 0..n {
                h[(cz * n + cx) as usize] = 9 * ((cx / 5 + cz / 3) % 4) - 7;
            }
        }
        h
    }

    fn varied() -> Vec<i32> {
        let n = LOD_CELLS as i32;
        let mut h = vec![0i32; LOD_CELLS * LOD_CELLS];
        for cz in 0..n {
            for cx in 0..n {
                h[(cz * n + cx) as usize] = (cx * 7 + cz * 13) % 23 - 5;
            }
        }
        h
    }

    /// The triangles of an index range, as their three vertices.
    fn lod_triangles(mesh: &LodMeshData, ix: &[u32]) -> Vec<[LodVertex; 3]> {
        ix.chunks_exact(3)
            .map(|t| [0, 1, 2].map(|k| mesh.vertices[t[k] as usize]))
            .collect()
    }

    /// The opaque range's top triangles (face 2), each as its bounding box
    /// (x0, x1, z0, z1, y, morph_y) in node-local blocks.
    fn top_rects(mesh: &LodMeshData) -> Vec<(f32, f32, f32, f32, f32, f32)> {
        lod_triangles(mesh, mesh.opaque_indices())
            .into_iter()
            .filter(|q| q[0].layer == 2)
            .map(|q| {
                let xs = q.iter().map(|v| v.position[0]);
                let zs = q.iter().map(|v| v.position[2]);
                let y = q[0].position[1];
                assert!(
                    q.iter().all(|v| v.position[1] == y),
                    "a top triangle is not level"
                );
                assert!(
                    q.iter().all(|v| v.morph_y == q[0].morph_y),
                    "a top triangle morphs unevenly"
                );
                (
                    xs.clone().fold(f32::MAX, f32::min),
                    xs.fold(f32::MIN, f32::max),
                    zs.clone().fold(f32::MAX, f32::min),
                    zs.fold(f32::MIN, f32::max),
                    y,
                    q[0].morph_y,
                )
            })
            .collect()
    }

    /// Merging must change how many triangles draw the tops, never what
    /// they draw: a point in every cell (off-centre, so never on a fan's
    /// shared edge) lies under exactly one top triangle, at
    /// the cell's exact height and its exact morph target.
    #[test]
    fn merged_tops_cover_every_cell_once_at_its_height_and_morph() {
        let n = LOD_CELLS as i32;
        for (label, heights) in [
            ("flat", flat(12)),
            ("plateaus", plateaus()),
            ("varied", varied()),
            ("bumpy", bumpy_but_flat_when_coarse(3)),
        ] {
            for (stride, origin_y) in [(2, 0), (4, -40), (8, 7)] {
                let mesh = faces_as_layers(&heights, stride, origin_y);
                let tops: Vec<[LodVertex; 3]> = mesh
                    .opaque_indices()
                    .chunks_exact(3)
                    .map(|t| [0, 1, 2].map(|k| mesh.vertices[t[k] as usize]))
                    .filter(|t| t[0].layer == 2)
                    .collect();
                let s = stride as f32;
                for cz in 0..n {
                    for cx in 0..n {
                        let (px, pz) = ((cx as f32 + 0.37) * s, (cz as f32 + 0.61) * s);
                        let under: Vec<&[LodVertex; 3]> =
                            tops.iter().filter(|t| contains_xz(t, px, pz)).collect();
                        assert_eq!(under.len(), 1, "{label}, stride {stride}: cell ({cx},{cz})");
                        let at = |x: i32, z: i32| heights[(z * n + x) as usize];
                        let (bx, bz) = (cx & !1, cz & !1);
                        let coarse = at(bx, bz)
                            .min(at(bx + 1, bz))
                            .min(at(bx, bz + 1))
                            .min(at(bx + 1, bz + 1));
                        for v in under[0] {
                            assert_eq!(v.position[1], (at(cx, cz) - origin_y + 1) as f32);
                            assert_eq!(v.morph_y, (coarse - origin_y + 1) as f32);
                        }
                    }
                }
            }
        }
    }

    /// Whether `(px, pz)` lies strictly inside the triangle's XZ projection
    /// (zero-area triangles contain nothing).
    fn contains_xz(t: &[LodVertex; 3], px: f32, pz: f32) -> bool {
        let p = |i: usize| (t[i].position[0], t[i].position[2]);
        let cross =
            |a: (f32, f32), b: (f32, f32)| (b.0 - a.0) * (pz - a.1) - (b.1 - a.1) * (px - a.0);
        let d = [cross(p(0), p(1)), cross(p(1), p(2)), cross(p(2), p(0))];
        d.iter().all(|&v| v > 1e-4) || d.iter().all(|&v| v < -1e-4)
    }

    /// ADR-0009's condition on merging: a quad covering more than one cell
    /// never moves under morph, so per-vertex morph factors cannot tilt it.
    #[test]
    fn merged_tops_never_move_under_morph() {
        for heights in [plateaus(), varied(), flat(-30)] {
            let mesh = faces_as_layers(&heights, 4, 0);
            for (x0, x1, z0, z1, y, morph_y) in top_rects(&mesh) {
                if x1 - x0 > 4.0 || z1 - z0 > 4.0 {
                    assert_eq!(y, morph_y, "a merged top moves under morph");
                }
            }
        }
    }

    /// Every vertex position in the opaque range, quantised to 1/16 block.
    fn vertex_set(mesh: &LodMeshData) -> std::collections::HashSet<(i64, i64, i64)> {
        let q = |v: f32| (v * 16.0).round() as i64;
        mesh.opaque_indices()
            .iter()
            .map(|&i| {
                let p = mesh.vertices[i as usize].position;
                (q(p[0]), q(p[1]), q(p[2]))
            })
            .collect()
    }

    /// THE white specks (2026-10-16): no vertex may lie partway along a top
    /// face's edge. A T-junction like that is a crack rasterization does not
    /// promise to close — single pixels of sky, mostly far away where the
    /// triangles are thin. Merged top quads made one at every cell corner of
    /// every wall and single cell along their edges.
    #[test]
    fn top_faces_have_no_t_junctions() {
        for (label, heights) in [
            ("plateaus", plateaus()),
            ("flat", flat(9)),
            ("varied", varied()),
        ] {
            for stride in [2, 4] {
                let mesh = faces_as_layers(&heights, stride, 0);
                let verts = vertex_set(&mesh);
                let q = |v: f32| (v * 16.0).round() as i64;
                let ix = mesh.opaque_indices();
                for tri in ix.chunks_exact(3) {
                    let p: Vec<[f32; 3]> = tri
                        .iter()
                        .map(|&i| mesh.vertices[i as usize].position)
                        .collect();
                    if mesh.vertices[tri[0] as usize].layer != 2 {
                        continue; // walls: not what merging changed
                    }
                    for (a, b) in [(p[0], p[1]), (p[1], p[2]), (p[2], p[0])] {
                        // Walk the edge in cell steps; any vertex strictly
                        // between its ends is a T-junction.
                        let len = ((b[0] - a[0]).abs()).max((b[2] - a[2]).abs());
                        let steps = (len / stride as f32).round() as i64;
                        for k in 1..steps {
                            let f = k as f32 / steps as f32;
                            let pt = (
                                q(a[0] + (b[0] - a[0]) * f),
                                q(a[1]),
                                q(a[2] + (b[2] - a[2]) * f),
                            );
                            assert!(
                                !verts.contains(&pt),
                                "{label}, stride {stride}: vertex {pt:?}/16 inside top edge {a:?}-{b:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// THE white specks, still there after the fans (2026-10-17: the
    /// magenta-sky check showed them as holes; merging and skirts off changed
    /// nothing). No vertex of ANY opaque face — walls and skirts included —
    /// may lie partway along an axis-aligned edge of another. Two walls side
    /// by side in one plane meet along a vertical corner line, and each stops
    /// at its own cells' heights: the taller one's edge ran past the other's
    /// corners, a T-junction on every such line in rough terrain.
    #[test]
    fn no_opaque_face_has_a_t_junction() {
        use std::collections::HashMap;
        let q = |v: f32| (v * 16.0).round() as i64;
        let rough = {
            let mut s = 0x9e37_79b9u32;
            (0..LOD_CELLS * LOD_CELLS)
                .map(|_| {
                    s ^= s << 13;
                    s ^= s >> 17;
                    s ^= s << 5;
                    (s % 9) as i32 - 4
                })
                .collect::<Vec<i32>>()
        };
        for (label, heights) in [
            ("plateaus", plateaus()),
            ("varied", varied()),
            ("rough", rough),
            ("flat", flat(9)),
        ] {
            for stride in [2, 4] {
                for merge in [true, false] {
                    let mesh =
                        mesh_lod_heightfield_with(&heights, stride, 0, |_, f| f as u32, 4, merge);
                    // Every axis-aligned triangle edge, by the line it lies on:
                    // for axis a, the key is the other two coordinates and the
                    // value the edge's span along a. Diagonals are interior to
                    // a quad or fan and shared by construction.
                    let mut on_line: HashMap<(usize, i64, i64), Vec<(i64, i64)>> = HashMap::new();
                    for tri in mesh.opaque_indices().chunks_exact(3) {
                        let p: Vec<[i64; 3]> = tri
                            .iter()
                            .map(|&i| mesh.vertices[i as usize].position.map(q))
                            .collect();
                        for (a, b) in [(p[0], p[1]), (p[1], p[2]), (p[2], p[0])] {
                            let differ: Vec<usize> = (0..3).filter(|&k| a[k] != b[k]).collect();
                            let [axis] = differ[..] else { continue };
                            let key = match axis {
                                0 => (0, a[1], a[2]),
                                1 => (1, a[0], a[2]),
                                _ => (2, a[0], a[1]),
                            };
                            let span = (a[axis].min(b[axis]), a[axis].max(b[axis]));
                            on_line.entry(key).or_default().push(span);
                        }
                    }
                    // Two edges overlapping along one line must meet end to
                    // end: an end of one strictly inside the other is a
                    // T-junction — a crack rasterization need not close.
                    for (key, spans) in &on_line {
                        for &(lo, hi) in spans {
                            for &(a, b) in spans {
                                let overlap = a < hi && lo < b;
                                let inside = |v: i64| lo < v && v < hi;
                                assert!(
                                    !(overlap && (inside(a) || inside(b))),
                                    "{label}, stride {stride}, merge {merge}: edge {a}..{b} \
                                     ends inside edge {lo}..{hi} on line {key:?} (1/16 blocks)"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    /// Open seabed is where merging pays most: one fan, a triangle per
    /// border cell, where 1 024 quads drew it unmerged.
    #[test]
    fn open_seabed_is_one_ground_fan() {
        let sea = vox_core::SEA_LEVEL_BLOCKS as i32;
        let mesh = faces_as_layers(&flat(sea - 300), 8, 0);
        assert_eq!(top_rects(&mesh).len(), 4 * LOD_CELLS);
    }

    /// **Vertical detail is exact**: the top face sits at the column's true
    /// height, not snapped to a cell size. This is the whole reason the
    /// heightfield path exists.
    #[test]
    fn top_face_is_at_the_exact_height() {
        // Land heights. Below sea level the ground is drawn the same way, with
        // a sea surface added above it — see
        // `open_ocean_draws_its_seabed_under_a_translucent_sea`.
        for h in [0, 7, 37, 413] {
            let mesh = mesh_lod_heightfield(&flat(h), 4, 0, |_, _| 0, 0);
            let top = mesh
                .vertices
                .iter()
                .map(|v| v.position[1])
                .fold(f32::MIN, f32::max);
            assert!(
                (top - (h + 1) as f32).abs() < 1e-4,
                "height {h} rendered at {top}"
            );
        }
    }

    /// A step between neighbouring columns produces a wall exactly spanning the
    /// difference — no gap to see through, no overshoot.
    #[test]
    fn step_between_columns_emits_a_matching_wall() {
        let mut heights = flat(10);
        heights[0] = 20; // one raised column at (0,0)
        let mesh = mesh_lod_heightfield(&heights, 2, 0, |_, _| 0, 0);
        // Walls exposed by the step reach from the low top up to the high top.
        let low_top = 11.0f32;
        let high_top = 21.0f32;
        let spans = mesh
            .vertices
            .iter()
            .filter(|v| v.position[1] > low_top - 0.01 && v.position[1] < high_top + 0.01)
            .count();
        assert!(spans > 0, "no wall geometry emitted for the step");
        let max_y = mesh
            .vertices
            .iter()
            .map(|v| v.position[1])
            .fold(f32::MIN, f32::max);
        assert!((max_y - high_top).abs() < 1e-4);
    }

    /// Positions are already in block units — a wider stride makes a wider
    /// node, with no post-scaling.
    #[test]
    fn positions_are_in_block_units() {
        let mesh = mesh_lod_heightfield(&flat(0), 8, 0, |_, _| 0, 0);
        let max_x = mesh
            .vertices
            .iter()
            .map(|v| v.position[0])
            .fold(f32::MIN, f32::max);
        assert!(
            (max_x - (LOD_CELLS as f32 * 8.0)).abs() < 1e-4,
            "got {max_x}"
        );
    }

    /// Heights are node-relative via origin_y, like every other mesh.
    #[test]
    fn origin_y_offsets_the_field() {
        let mesh = mesh_lod_heightfield(&flat(100), 4, 128, |_, _| 0, 0);
        let top = mesh
            .vertices
            .iter()
            .map(|v| v.position[1])
            .fold(f32::MIN, f32::max);
        assert!((top - (100 - 128 + 1) as f32).abs() < 1e-4, "got {top}");
    }

    // --- Geomorph (ADR-0009) ---------------------------------------------

    /// Heights that vary WITHIN every 2x2 group but share a minimum of `base`,
    /// so the next coarser level is perfectly flat.
    fn bumpy_but_flat_when_coarse(base: i32) -> Vec<i32> {
        let n = LOD_CELLS as i32;
        let mut h = vec![0i32; LOD_CELLS * LOD_CELLS];
        for cz in 0..n {
            for cx in 0..n {
                h[(cz * n + cx) as usize] = base + (cx & 1) + (cz & 1);
            }
        }
        h
    }

    /// THE geomorph contract: at full morph the node is geometrically the
    /// coarser level. Here the coarse level is flat, so every vertex — tops
    /// and walls alike — must morph to the same Y, which means every interior
    /// wall collapses to zero height.
    #[test]
    fn at_full_morph_the_node_becomes_the_coarser_level() {
        let base = 20;
        let mesh = mesh_lod_heightfield(&bumpy_but_flat_when_coarse(base), 4, 0, |_, _| 0, 0);
        let expected = (base + 1) as f32;
        for v in &mesh.vertices {
            assert!(
                (v.morph_y - expected).abs() < 1e-4,
                "vertex at {:?} morphs to {}, expected the flat coarse top {expected}",
                v.position,
                v.morph_y
            );
        }
        // Every triangle is therefore zero-height once morphed: no wall
        // survives.
        for tri in lod_triangles(&mesh, &mesh.indices) {
            let lo = tri.iter().map(|v| v.morph_y).fold(f32::MAX, f32::min);
            let hi = tri.iter().map(|v| v.morph_y).fold(f32::MIN, f32::max);
            assert!((hi - lo).abs() < 1e-4, "a wall survived full morph");
        }
    }

    /// The morph target of a top quad is the MINIMUM of its 2x2 group — the
    /// property that makes a coarse cell computable locally (min is
    /// associative, so the coarse level's own sampling gives the same answer).
    #[test]
    fn morph_target_is_the_coarse_group_minimum() {
        let n = LOD_CELLS as i32;
        let mut heights = vec![0i32; LOD_CELLS * LOD_CELLS];
        for cz in 0..n {
            for cx in 0..n {
                // Deterministic, varied, and not symmetric under the 2x2
                // grouping — so a wrong group alignment would show. Kept
                // above sea level: this is about the ground's geometry.
                heights[(cz * n + cx) as usize] = (cx * 7 + cz * 13) % 23 + 5;
            }
        }
        let mesh = mesh_lod_heightfield(&heights, 2, 0, |_, _| 0, 0);
        for cz in 0..n {
            for cx in 0..n {
                let (bx, bz) = (cx & !1, cz & !1);
                let want = [(bx, bz), (bx + 1, bz), (bx, bz + 1), (bx + 1, bz + 1)]
                    .iter()
                    .map(|&(x, z)| heights[(z * n + x) as usize])
                    .min()
                    .expect("four cells");
                // Find this cell's top quad by its X/Z corner.
                let (x0, z0) = ((cx * 2) as f32, (cz * 2) as f32);
                // Several quads share this corner — the cell's top face, and
                // the bottom edge of any wall clamped up to it. Ask whether the
                // TOP FACE is among them rather than picking the first match.
                let found = mesh.vertices.iter().any(|v| {
                    v.position[0] == x0
                        && v.position[2] == z0
                        && (v.position[1] - (heights[(cz * n + cx) as usize] + 1) as f32).abs()
                            < 1e-4
                        && (v.morph_y - (want + 1) as f32).abs() < 1e-4
                });
                assert!(
                    found,
                    "cell ({cx},{cz}) has no top face morphing to its 2x2 minimum {want}"
                );
            }
        }
    }

    /// Morphing may only LOWER the surface. Coarse LOD that rises above real
    /// terrain pokes through the ground; the never-exceed contract has to
    /// survive the morph, not just the sampling.
    #[test]
    fn morph_never_raises_the_surface() {
        let n = LOD_CELLS as i32;
        let mut heights = vec![0i32; LOD_CELLS * LOD_CELLS];
        for cz in 0..n {
            for cx in 0..n {
                heights[(cz * n + cx) as usize] = (cx * 5 + cz * 11) % 31 - 12;
            }
        }
        for stride in [2, 4, 8] {
            let mesh = mesh_lod_heightfield(&heights, stride, 0, |_, _| 0, 3);
            for v in &mesh.vertices {
                assert!(
                    v.morph_y <= v.position[1] + 1e-4,
                    "morph raised a vertex from {} to {}",
                    v.position[1],
                    v.morph_y
                );
            }
        }
    }

    /// Flat ground is already its own coarse level, so morphing is a no-op —
    /// no ripple as the factor sweeps across a plain.
    #[test]
    fn flat_ground_does_not_move_under_morph() {
        let mesh = mesh_lod_heightfield(&flat(14), 4, 0, |_, _| 0, 6);
        for v in &mesh.vertices {
            assert!((v.morph_y - v.position[1]).abs() < 1e-4);
        }
    }

    /// The morph target respects `origin_y`, like `position` does — both are
    /// node-local, so the shader can lerp between them directly.
    #[test]
    fn morph_target_is_node_local_like_position() {
        let a = mesh_lod_heightfield(&bumpy_but_flat_when_coarse(20), 4, 0, |_, _| 0, 0);
        let b = mesh_lod_heightfield(&bumpy_but_flat_when_coarse(20), 4, -128, |_, _| 0, 0);
        for (va, vb) in a.vertices.iter().zip(&b.vertices) {
            assert!((vb.morph_y - va.morph_y - 128.0).abs() < 1e-4);
            assert!((vb.position[1] - va.position[1] - 128.0).abs() < 1e-4);
        }
    }

    /// A field where cell (1,0) is LOWER than its +x neighbour (2,0), but that
    /// neighbour's 2x2 group contains a much lower cell — so the neighbour
    /// DROPS BELOW cell (1,0) as the morph runs.
    fn heights_where_the_neighbour_sinks_below() -> Vec<i32> {
        let n = LOD_CELLS as i32;
        let mut h = vec![30i32; LOD_CELLS * LOD_CELLS];
        let set = |h: &mut Vec<i32>, x: i32, z: i32, v: i32| h[(z * n + x) as usize] = v;
        for z in 0..2 {
            set(&mut h, 0, z, 20);
            set(&mut h, 1, z, 20); // coarse group min = 20
            set(&mut h, 2, z, 22); // higher than cell 1 at t = 0 ...
            set(&mut h, 3, z, 10); // ... but its group min is 10
        }
        h
    }

    /// THE crack, as a universal invariant: **the morph must never turn a quad
    /// inside out.**
    ///
    /// If corner A sits below corner B on a quad, it must still sit at or below
    /// B at full morph. Morphing only ever lowers, but it lowers each cell to
    /// its OWN 2x2 group minimum — so a wall's top (this cell) and bottom (the
    /// neighbour) sink at different rates, and the top can end up beneath the
    /// bottom. That quad's winding flips, back-face culling deletes it, and
    /// what is left is a see-through hole showing sky through the terrain.
    ///
    /// It gets worse the wider the morph band, because more ground is
    /// mid-morph at any moment — which is exactly how it presented: white
    /// speckling across the LOD that intensified with the band slider.
    #[test]
    fn the_morph_never_inverts_a_quad() {
        for (label, heights) in [
            (
                "neighbour sinks below",
                heights_where_the_neighbour_sinks_below(),
            ),
            ("varied terrain", varied()),
            // Merged (unmoving) tops beside moving single cells (M11 task 3).
            ("plateaus", plateaus()),
        ] {
            for stride in [2, 4, 8] {
                let mesh = mesh_lod_heightfield(&heights, stride, 0, |_, _| 0, 4);
                let quads = lod_triangles(&mesh, &mesh.indices);
                for (q, quad) in quads.iter().enumerate() {
                    for a in 0..3 {
                        for b in 0..3 {
                            if quad[a].position[1] < quad[b].position[1] - 1e-4 {
                                assert!(
                                    quad[a].morph_y <= quad[b].morph_y + 1e-4,
                                    "{label}, stride {stride}, quad {q}: corner at y={} \
                                     morphs to {} while corner at y={} morphs to {} — \
                                     the quad turns inside out and culls away",
                                    quad[a].position[1],
                                    quad[a].morph_y,
                                    quad[b].position[1],
                                    quad[b].morph_y
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    /// The culling AABB must contain the mesh at EVERY point of the morph, not
    /// just at rest — a vertex sits between its position and its morph target
    /// at any given moment.
    #[test]
    fn reported_y_bounds_contain_positions_and_morph_targets() {
        let n = LOD_CELLS as i32;
        let mut heights = vec![0i32; LOD_CELLS * LOD_CELLS];
        for cz in 0..n {
            for cx in 0..n {
                heights[(cz * n + cx) as usize] = (cx * 7 + cz * 13) % 23 - 5;
            }
        }
        for stride in [2, 4, 8] {
            let mesh = mesh_lod_heightfield(&heights, stride, -11_264, |_, _| 0, 4);
            for v in &mesh.vertices {
                assert!(
                    v.position[1] >= mesh.y_min && v.position[1] <= mesh.y_max,
                    "stride {stride}: position {} outside reported bounds {}..{}",
                    v.position[1],
                    mesh.y_min,
                    mesh.y_max
                );
                assert!(
                    v.morph_y >= mesh.y_min && v.morph_y <= mesh.y_max,
                    "stride {stride}: morph target {} outside reported bounds",
                    v.morph_y
                );
            }
        }
    }

    /// The bounds must be TIGHT, not the whole world band — that is the point
    /// of reporting them once the world is ~20 000 blocks tall.
    #[test]
    fn reported_y_bounds_are_tight_not_the_world_band() {
        let mesh = mesh_lod_heightfield(&flat(14), 4, -11_264, |_, _| 0, 6);
        let span = mesh.y_max - mesh.y_min;
        assert!(
            span < 64.0,
            "flat terrain reported a {span}-block tall node; bounds are not tight"
        );
    }
}
