//! vox-render: the wgpu renderer.
//!
//! Milestone 00, tasks 3+4+6: GPU connection, depth-tested render pipeline
//! for chunk meshes, camera uniform, mesh upload, and the per-frame draw.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glam::{Mat4, Vec3, Vec4};
use vox_core::{CHUNK_SIZE, ChunkPos, WorldPos};
use vox_mesh::{LodMeshData, MeshData};
use wgpu::util::DeviceExt;
use winit::window::Window;

// ---------------------------------------------------------------------------
// Depth convention: REVERSED-Z (M10 A3).
//
// Near maps to depth 1, far to 0, the buffer clears to 0, and "nearer" is
// GREATER. With a float depth buffer this spends the float's precision where
// perspective needs it: a surface is resolved to ~0.0001 blocks at 2 km and
// ~0.0003 at 8 km. Standard-Z, where both sit bunched up against 1.0, resolved
// ~2.7 blocks at 2 km and ~20 at 4 km — enough that every LOD node's border
// skirt tied with its neighbour's top face and drew as a grid of lines across
// distant terrain. M11's horizon only makes the distances larger.
//
// Everything that encodes the convention lives here, so it cannot be half
// changed: the projection, the clear value, and the two compares. The sky
// pass and the frustum culler read depth too and are written for it.
// ---------------------------------------------------------------------------

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Depth the buffer clears to: the FAR end under reversed-Z.
const DEPTH_CLEAR: f32 = 0.0;

/// "Nearer than what is there" under reversed-Z.
const DEPTH_NEARER: wgpu::CompareFunction = wgpu::CompareFunction::Greater;

/// "Nearer than, or exactly at, what is there" under reversed-Z.
const DEPTH_NEARER_OR_EQUAL: wgpu::CompareFunction = wgpu::CompareFunction::GreaterEqual;

/// The terrain shaders, each with the ONE curvature function (curvature.wgsl,
/// ADR-0015) and the ONE atmosphere function (atmosphere.wgsl, ADR-0016)
/// appended: full resolution and LOD must curve identically or the boundary
/// between them cracks, and must see through the same air or it shows.
const TERRAIN_SHADER: &str = concat!(
    include_str!("shader.wgsl"),
    include_str!("curvature.wgsl"),
    include_str!("atmosphere.wgsl"),
    include_str!("climate.wgsl"),
    include_str!("flow.wgsl")
);
const LOD_SHADER: &str = concat!(
    include_str!("lod.wgsl"),
    include_str!("curvature.wgsl"),
    include_str!("atmosphere.wgsl"),
    include_str!("climate.wgsl"),
    include_str!("flow.wgsl")
);

/// The perspective projection for this renderer's depth convention.
///
/// Every view-projection the renderer is given MUST be built from this: a
/// standard projection against these compares draws the world inside out.
/// Right-handed, depth 0..1, with `near` mapped to 1 and `far` to 0 — glam's
/// `perspective_rh` with the planes swapped.
pub fn perspective(fov_y_radians: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    Mat4::perspective_rh(fov_y_radians, aspect, far, near)
}

/// A view frustum as six inward-facing planes, extracted from a
/// view-projection matrix (Gribb–Hartmann). Used to skip drawing chunks
/// the camera can't see.
struct Frustum {
    planes: [Vec4; 6],
}

impl Frustum {
    fn from_view_proj(vp: Mat4) -> Self {
        let r0 = vp.row(0);
        let r1 = vp.row(1);
        let r2 = vp.row(2);
        let r3 = vp.row(3);
        let raw = [
            r3 + r0, // left
            r3 - r0, // right
            r3 + r1, // bottom
            r3 - r1, // top
            // Depth: wgpu's clip range is 0 <= z <= w (not OpenGL's -w..w,
            // which the old `r3 + r2` assumed and which merely culled too
            // little). Under reversed-Z `z <= w` is the near plane and
            // `z >= 0` the far one; the pair bounds the frustum either way.
            r2,      // z >= 0
            r3 - r2, // z <= w
        ];
        let mut planes = [Vec4::ZERO; 6];
        for (i, p) in raw.iter().enumerate() {
            let len = Vec3::new(p.x, p.y, p.z).length();
            planes[i] = if len > 0.0 { *p / len } else { *p };
        }
        Self { planes }
    }

    /// Conservative AABB test: returns false only when the box is wholly
    /// outside the frustum (so no visible chunk is ever wrongly culled).
    fn intersects_aabb(&self, min: Vec3, max: Vec3) -> bool {
        for plane in &self.planes {
            let n = Vec3::new(plane.x, plane.y, plane.z);
            let positive_vertex = Vec3::new(
                if n.x >= 0.0 { max.x } else { min.x },
                if n.y >= 0.0 { max.y } else { min.y },
                if n.z >= 0.0 { max.z } else { min.z },
            );
            if n.dot(positive_vertex) + plane.w < 0.0 {
                return false;
            }
        }
        true
    }
}

/// Whether a LOD node can be skipped this frame (ADR-0015), judged where the
/// shaders draw it rather than where it sits on the flat world.
///
/// - **Frustum, curved.** Curvature only lowers terrain, by up to `d²k` at
///   the box's farthest horizontal corner, so the box is stretched down by
///   that much before the frustum test. Testing the flat box would cull
///   terrain that curves down into view.
/// - **Horizon.** A node wholly below the line of sight grazing the sea-level
///   surface is hidden by the curve itself ([`vox_core::below_horizon`]),
///   tested at its nearest point and highest top, which is conservative.
///   Only with curvature on: on a flat world nothing sinks.
///
/// `min`/`max`, `camera` and `sea_top` (the sea surface's Y) are all
/// render-relative; `curvature` is the shaders' coefficient (0 = flat).
fn lod_node_culled(
    frustum: &Frustum,
    min: Vec3,
    max: Vec3,
    camera: Vec3,
    curvature: f32,
    sea_top: f32,
) -> bool {
    let nearest = |lo: f32, hi: f32, c: f32| (lo - c).max(c - hi).max(0.0);
    let farthest = |lo: f32, hi: f32, c: f32| (c - lo).abs().max((hi - c).abs());
    let far_sq =
        farthest(min.x, max.x, camera.x).powi(2) + farthest(min.z, max.z, camera.z).powi(2);
    let lowered = Vec3::new(min.x, min.y - far_sq * curvature, min.z);
    if !frustum.intersects_aabb(lowered, max) {
        return true;
    }
    if curvature <= 0.0 {
        return false;
    }
    let near = nearest(min.x, max.x, camera.x).hypot(nearest(min.z, max.z, camera.z));
    vox_core::below_horizon(
        f64::from(camera.y - sea_top),
        f64::from(near),
        f64::from(max.y - sea_top),
    )
}

/// A mesh that has been uploaded to GPU buffers, with its world-space
/// bounding box for frustum culling and its per-chunk offset uniform for
/// floating-origin rendering (ADR-0002).
struct GpuMesh {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
    /// Indices `[0, opaque_index_count)` are drawn in the opaque pass, the
    /// rest in the transparent pass (ADR-0011). All of them for LOD nodes.
    opaque_index_count: u32,
    /// Triangles in each range that cover area — submitted minus these is
    /// zero-area padding the GPU discards (M12 criterion 4). Counted once at
    /// upload, so a frame's telemetry only sums them.
    opaque_area_tris: u32,
    transparent_area_tris: u32,
    /// Vertex + index bytes on the GPU, tracked so the renderer can report
    /// total buffer memory without walking every mesh each frame.
    bytes: u64,
    aabb_min: Vec3,
    aabb_max: Vec3,
    /// The AABB's offset from the mesh's own origin. Zero for chunks; for LOD
    /// nodes it is the mesh's `y_min`, so a render-origin move can reposition
    /// the box without flattening it back onto the node origin.
    aabb_offset: Vec3,
    /// Uniform holding `offset.xyz = (chunk_world_origin - render_origin)`,
    /// rewritten when the render origin moves.
    offset_buffer: wgpu::Buffer,
    offset_bind_group: wgpu::BindGroup,
    /// The uniform's `.w`, kept so a render-origin move can rewrite `.xyz`
    /// WITHOUT destroying it. LOD nodes carry their geomorph completion
    /// distance there (ADR-0009); full-res chunks carry 0.
    offset_w: f32,
}

/// Sky-pass uniform (M07 task 3b, ADR-0007). Must match `SkyUniform` in
/// sky.wgsl exactly (std140: mat4 then three vec4s). `inv_view_proj`
/// reconstructs per-pixel world ray directions; `sun`/`moon` carry direction +
/// (sky_scale / illumination) in `.w`; `params.x` is the star-intensity knob.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SkyUniformData {
    inv_view_proj: [[f32; 4]; 4],
    sun: [f32; 4],
    moon: [f32; 4],
    params: [f32; 4],
}

/// One frame of tessellated UI, handed to [`Renderer::render`].
///
/// The app owns the egui context (it needs winit events), so it runs egui and
/// passes the result here rather than the renderer driving the UI. This keeps
/// `vox-render` free of window-event concerns.
pub struct UiFrame<'a> {
    pub primitives: &'a [egui::ClippedPrimitive],
    pub textures_delta_set: &'a [(egui::TextureId, egui::epaint::ImageDelta)],
    pub textures_delta_free: Vec<egui::TextureId>,
    pub pixels_per_point: f32,
}

/// How terrain fades into the distance (M09 amendment A2).
///
/// Fog is what makes a LOD transition unreadable: contrast drops before the
/// change in detail becomes visible, so the eye never finds the seam. Colour
/// should track the sky near the horizon (and dim with it at night) so terrain
/// dissolves into the sky rather than into a grey band.
#[derive(Debug, Clone, Copy)]
pub struct FogParams {
    /// Linear RGB the terrain fades toward.
    pub color: [f32; 3],
    /// 0 disables fog; 1 is full strength at `end`.
    pub strength: f32,
    /// Distance (blocks) where fog begins.
    pub start: f32,
    /// Distance (blocks) where fog reaches full strength.
    pub end: f32,
    /// Air density multiplier for aerial perspective (ADR-0016): 1 is Earth's
    /// sea-level air, 0 turns it off. `color` is also what the air scatters
    /// in.
    pub density: f32,
    /// The eye's height above sea level, in blocks — air and haze thin with
    /// height, so the view from a summit is clearer.
    pub eye_height: f32,
}

/// Where this frame's terrain vertices go, beyond their mesh positions: the
/// geomorph band (M09 amendment A4, ADR-0009) and Earth curvature (ADR-0015).
///
/// Distant LOD lerps toward the next coarser level's silhouette as the camera
/// nears a ring boundary, so the handover swaps geometry for geometry that
/// already matches. Per-node data (where each level's morph completes) rides in
/// that node's offset uniform; these values are global to the frame.
#[derive(Debug, Clone, Copy)]
pub struct ShapeParams {
    /// Width in blocks of the band before each boundary over which the morph
    /// runs. 0 disables morphing.
    ///
    /// Distance is measured from the CAMERA (`cam_scale.xyz`, already in this
    /// uniform for fog) rather than the ring's snapped centre, because the
    /// snapped centre is frozen between ring updates — see lod.wgsl.
    pub morph_band: f32,
    /// Curvature coefficient `1/2R` (`vox_core::curvature_coefficient`), or
    /// 0 to draw the world flat. Both terrain shaders and the LOD culling use
    /// this one value (curvature.wgsl).
    pub curvature: f32,
}

pub struct Renderer {
    /// The window's surface; `None` for a headless renderer, which draws into
    /// `offscreen` instead (`Renderer::new_headless`).
    surface: Option<wgpu::Surface<'static>>,
    offscreen: Option<wgpu::Texture>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    depth_view: wgpu::TextureView,
    /// The depth buffer itself, and a copy of it taken after the opaque
    /// world is drawn: what the water shaders read to know how much water
    /// lies in front of the bed (flow.wgsl, `water_depth`).
    depth_texture: wgpu::Texture,
    depth_copy: wgpu::Texture,
    depth_copy_view: wgpu::TextureView,
    pipeline: wgpu::RenderPipeline,
    camera_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    /// Layout for each chunk's per-draw offset uniform (group 1).
    chunk_bgl: wgpu::BindGroupLayout,
    /// Block texture array + sampler bind group (group 2), bound once per
    /// frame (shared by all chunks).
    texture_bind_group: wgpu::BindGroup,
    /// One GPU mesh per chunk, keyed by chunk position. Empty/air chunks
    /// have no entry and cost nothing to "draw".
    meshes: HashMap<ChunkPos, GpuMesh>,
    /// The chunk position all rendering is currently relative to
    /// (ADR-0002). Updated when the camera crosses into a new chunk.
    render_origin: ChunkPos,
    /// Chunks drawn in the most recent frame (after frustum culling).
    drawn_last_frame: usize,
    /// Triangles submitted last frame (full-res + LOD), for telemetry: mesh
    /// count alone hides how much geometry the GPU is actually chewing.
    tris_last_frame: usize,
    /// Of those, the ones with area: what the GPU rasterises.
    area_tris_last_frame: usize,
    /// Draw calls last frame, every pass — on a weak CPU, the per-draw cost
    /// is what grows with view distance (M12 criterion 5).
    draws_last_frame: usize,
    /// CPU time last frame from after acquiring the target to after
    /// `submit`: culling, recording every pass, and handing the work to the
    /// driver. Excludes waiting for a swapchain image (vsync, a busy GPU),
    /// which is not CPU cost.
    encode_ms_last_frame: f32,
    /// Running total of vertex+index buffer bytes for all resident meshes
    /// (chunk + LOD) — the practical ceiling on render distance.
    buffer_bytes: u64,

    // --- Targeted-block highlight (M03 task 3) ---
    /// Line-list pipeline for the wireframe cube outline.
    highlight_pipeline: wgpu::RenderPipeline,
    /// 24 line vertices (12 cube edges) in local 0..1 space, uploaded once.
    highlight_vertices: wgpu::Buffer,
    /// Per-draw offset uniform (reuses `chunk_bgl`) placing the outline on
    /// the targeted voxel under floating origin.
    highlight_offset_buffer: wgpu::Buffer,
    highlight_bind_group: wgpu::BindGroup,
    /// The currently targeted block in world coords, or `None`.
    highlight_target: Option<WorldPos>,

    // --- Day/night (M07 task 3, ADR-0007) ---
    /// Sky uniform (group 3): currently a single `sky_scale` in `.x`, padded to
    /// 16 bytes. The fragment shader multiplies the SKY light channel by it so
    /// night dims sky-lit surfaces without touching block light. Room in .yzw
    /// for the sky-pass additions (sun direction, moon) in task 3b.
    sky_buffer: wgpu::Buffer,
    sky_bind_group: wgpu::BindGroup,
    /// Kept to rebuild `sky_bind_group` when a world's climate map arrives.
    sky_bgl: wgpu::BindGroupLayout,
    fullres_mask_view: wgpu::TextureView,
    climate_sampler: wgpu::Sampler,
    /// The world's climate map placement, once set (`set_climate`): world
    /// size in blocks and the lapse rate; `None` leaves grass untinted.
    climate: Option<ClimatePlacement>,
    /// The climate and flow maps as bound, kept so setting either rebuilds
    /// the bind group with the other.
    climate_view: wgpu::TextureView,
    flow_view: wgpu::TextureView,
    /// Whether a flow map is set (M14): until then water is still.
    has_flow: bool,
    /// The water clock (flow.wgsl): real time since the renderer started,
    /// not world time — rivers keep flowing when the day stands still — or a
    /// fixed time for headless renders (`set_water_time`).
    water_clock: std::time::Instant,
    water_time: Option<f32>,
    /// Which chunk columns around the render origin full resolution draws:
    /// 1 = drawn, so the LOD shader discards there (see `set_fullres_columns`).
    fullres_mask: wgpu::Texture,
    /// The same columns, CPU-side, with the centre they were laid out
    /// around: the transparent pass draws near water only in them.
    fullres_texels: Vec<u8>,
    fullres_center: ChunkPos,
    /// Most recent sky_scale, also used to dim the background clear color until
    /// the procedural sky pass replaces it (task 3b).
    sky_scale: f32,
    /// The adapter's name, for reports (the benchmark's header).
    gpu_name: String,
    /// This frame's camera position (render-relative) and curvature
    /// coefficient, as the shaders have them — the LOD culling must judge
    /// the terrain where the shaders draw it (ADR-0015).
    camera_rel: Vec3,
    curvature: f32,
    /// Debug: draw the sky flat magenta so holes in the terrain stand out
    /// (`set_debug_holes`).
    debug_holes: bool,

    // --- Procedural sky pass (M07 task 3b) ---
    /// Fullscreen sky pipeline (gradient + sun + moon + stars), drawn first.
    sky_pipeline: wgpu::RenderPipeline,
    sky_pass_buffer: wgpu::Buffer,
    sky_pass_bind_group: wgpu::BindGroup,

    // --- UI overlay (M09 amendment A3) ---
    /// egui's wgpu backend. The settings menu draws last, over everything.
    egui_renderer: egui_wgpu::Renderer,

    // --- LOD (M08) ---
    /// LOD nodes the app has asked us not to draw this frame: their ground is
    /// fully covered by resident full-resolution chunks.
    ///
    /// LOD underlaps the full-res region, so without this ANY hole the player
    /// digs shows coarse terrain behind it — the neighbouring coarse cells'
    /// walls, visible through the gap. Suppressing covered nodes is what makes
    /// a dug hole show sky/cave instead of a "ghost block".
    suppressed_lod: HashSet<(ChunkPos, u32)>,

    /// Coarse LOD node meshes, keyed by (origin chunk, level). The level is
    /// part of the key because different levels can share an origin chunk
    /// (their node grids nest), and both may be resident briefly during
    /// handover. Drawn with the depth-biased `lod_pipeline` so full-res
    /// occludes them where they overlap.
    lod_meshes: HashMap<(ChunkPos, u32), GpuMesh>,
    lod_pipeline: wgpu::RenderPipeline,
    /// `lod_pipeline` without its depth bias, for `hole_census`.
    lod_pipeline_unbiased: wgpu::RenderPipeline,
    /// What `render` draws; anything but the default only during
    /// `hole_census`.
    variant: DrawVariant,
    /// Render into `offscreen` even with a window (`hole_census`).
    force_offscreen: bool,
    /// The LOD's sea surface (ADR-0011 decision 1c).
    lod_transparent_pipeline: wgpu::RenderPipeline,
    /// Chunk faces of non-opaque blocks (water), drawn after everything
    /// opaque (ADR-0011).
    transparent_pipeline: wgpu::RenderPipeline,
}

impl Renderer {
    pub fn new(window: Arc<Window>) -> Self {
        let size = window.inner_size();

        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());

        let surface = instance
            .create_surface(window.clone())
            .expect("failed to create surface");

        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .expect("no suitable GPU adapter found");
        let (device, queue) = request_device(&adapter);

        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .expect("surface not supported by adapter");

        // Present mode: UNCAPPED by default (Immediate → no vsync), so the
        // frame rate shows the engine's real ceiling instead of being pinned to
        // the display. Trade-offs are tearing and a GPU running past what the
        // monitor shows — neither harmful. Set VOXTERRA_VSYNC=1 to force Fifo.
        // Falls back Immediate → Mailbox → Fifo depending on adapter support.
        if std::env::var("VOXTERRA_VSYNC").is_ok_and(|v| v != "0") {
            log::info!("VOXTERRA_VSYNC set: present mode Fifo (vsync on)");
        } else {
            let caps = surface.get_capabilities(&adapter);
            match [wgpu::PresentMode::Immediate, wgpu::PresentMode::Mailbox]
                .into_iter()
                .find(|m| caps.present_modes.contains(m))
            {
                Some(mode) => {
                    log::info!("present mode {mode:?} (uncapped; VOXTERRA_VSYNC=1 to cap)");
                    config.present_mode = mode;
                }
                None => log::warn!("adapter supports only Fifo (vsync); frame rate is capped"),
            }
        }
        surface.configure(&device, &config);
        Self::build(device, queue, config, Some(surface), &adapter)
    }

    /// A renderer with no window, drawing `width × height` frames into a
    /// texture that `read_frame` returns — so the real pipelines, shaders and
    /// draw loop can be checked without a display (on any adapter wgpu finds,
    /// a software one included). Panics if there is none.
    pub fn new_headless(width: u32, height: u32) -> Self {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .expect("no suitable GPU adapter found");
        let (device, queue) = request_device(&adapter);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            width: width.max(1),
            height: height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Opaque,
            view_formats: vec![],
        };
        Self::build(device, queue, config, None, &adapter)
    }

    /// The headless frame last rendered, as tightly packed RGBA8 rows
    /// (sRGB-encoded, as a window would show it). Panics on a windowed
    /// renderer.
    pub fn read_frame(&self) -> Vec<u8> {
        let texture = self
            .offscreen
            .as_ref()
            .expect("read_frame needs an offscreen frame");
        let (w, h) = (self.config.width, self.config.height);
        let row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame readback"),
            size: u64::from(row * h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame readback"),
            });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(encoder.finish()));
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |r| r.expect("frame readback failed"));
        self.device.poll(wgpu::Maintain::Wait).panic_on_timeout();
        let data = slice.get_mapped_range();
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let start = (y * row) as usize;
            out.extend_from_slice(&data[start..start + (w * 4) as usize]);
        }
        // A window's surface is often BGRA; callers get RGBA either way.
        if matches!(
            texture.format(),
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        ) {
            for px in out.chunks_exact_mut(4) {
                px.swap(0, 2);
            }
        }
        out
    }

    /// Debug (the speck hunt): render this frame offscreen several times
    /// with the sky magenta, each time leaving one thing out, and count the
    /// pinholes (`count_pinholes`) in each. Whatever removes the holes when
    /// left out is what makes them — measured on the player's own GPU, which
    /// a screenshot cannot carry: lossy compression smears single pixels
    /// away. Returns each variant's name, pinhole count and first few
    /// positions. Call after the frame's `set_sky` and `set_fullres_columns`.
    pub fn hole_census(&mut self, view_proj: [[f32; 4]; 4]) -> Vec<CensusRow> {
        let windowed_target = self.offscreen.is_none();
        if windowed_target {
            self.offscreen = Some(create_offscreen(
                &self.device,
                &wgpu::SurfaceConfiguration {
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                    ..self.config.clone()
                },
            ));
        }
        // params.w of the sky-pass uniform: magenta sky (see `set_debug_holes`).
        const SKY_MAGENTA_OFFSET: wgpu::BufferAddress = 64 + 16 + 16 + 12;
        let magenta = |r: &Self, on: bool| {
            r.queue.write_buffer(
                &r.sky_pass_buffer,
                SKY_MAGENTA_OFFSET,
                bytemuck::bytes_of(&if on { 1.0f32 } else { 0.0 }),
            );
        };
        let mask = |r: &Self, on: bool| {
            let placement = if on {
                fullres_mask_placement(r.fullres_center, r.render_origin)
            } else {
                [0.0; 4]
            };
            r.queue.write_buffer(
                &r.sky_buffer,
                FULLRES_MASK_UNIFORM_OFFSET,
                bytemuck::cast_slice(&placement),
            );
        };
        let variants = [
            ("as drawn", DrawVariant::ALL, true),
            (
                "no full-res chunks",
                DrawVariant {
                    chunks: false,
                    ..DrawVariant::ALL
                },
                true,
            ),
            ("no full-res mask", DrawVariant::ALL, false),
            (
                "no LOD depth bias",
                DrawVariant {
                    lod_bias: false,
                    ..DrawVariant::ALL
                },
                true,
            ),
            (
                "no LOD culling",
                DrawVariant {
                    lod_cull: false,
                    ..DrawVariant::ALL
                },
                true,
            ),
            (
                "LOD alone, unculled, unmasked",
                DrawVariant {
                    chunks: false,
                    lod_bias: true,
                    lod_cull: false,
                },
                false,
            ),
        ];
        self.force_offscreen = true;
        magenta(self, true);
        let mut out = Vec::new();
        for (name, variant, mask_on) in variants {
            self.variant = variant;
            mask(self, mask_on);
            self.render(view_proj, None);
            let px = self.read_frame();
            let holes = pinholes(&px, self.config.width, self.config.height);
            out.push((name, holes.len(), holes.into_iter().take(8).collect()));
        }
        self.variant = DrawVariant::ALL;
        self.force_offscreen = false;
        mask(self, true);
        magenta(self, self.debug_holes);
        if windowed_target {
            self.offscreen = None;
        }
        out
    }

    fn build(
        device: wgpu::Device,
        queue: wgpu::Queue,
        config: wgpu::SurfaceConfiguration,
        surface: Option<wgpu::Surface<'static>>,
        adapter: &wgpu::Adapter,
    ) -> Self {
        log::info!("GPU: {:?}", adapter.get_info().name);
        let gpu_name = adapter.get_info().name;
        let offscreen = surface
            .is_none()
            .then(|| create_offscreen(&device, &config));

        let (depth_texture, depth_view, depth_copy, depth_copy_view) =
            create_depth_targets(&device, &config);

        // --- Camera uniform: one mat4, rewritten every frame. ---
        let camera_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("camera uniform"),
            size: std::mem::size_of::<[[f32; 4]; 4]>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let camera_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("camera bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("camera bind group"),
            layout: &camera_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });

        // --- Sky / day-night / fog / morph uniform (group 3, M07 task 3).
        // Starts zeroed; the first `set_sky` fills it before anything draws.
        //
        // VERTEX_FRAGMENT, not FRAGMENT: lighting and fog read it per-fragment,
        // but geomorph reads the snapped LOD centre and band width in lod.wgsl's
        // VERTEX stage to place each vertex (ADR-0009). A stage missing from
        // these flags is a pipeline-creation panic, not a compile error. ---
        let sky_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sky uniform"),
            // 7 vec4s: camera+sky_scale, fog colour, fog range, morph params
            // (ADR-0009), full-res mask placement, and the climate map's
            // placement (two, M13). Must match `SkyChunk` in both shader.wgsl
            // and lod.wgsl. Three writers, disjoint ranges: `set_sky` owns
            // vec4s 0-3, `set_fullres_columns` vec4 4, `write_climate_placement`
            // vec4s 5-6.
            // An eighth, the depth range (near, far), is `set_sky`'s too.
            size: std::mem::size_of::<[f32; 32]>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // Binding 1 is the full-resolution column mask (see
        // `set_fullres_columns`). It lives in group 3 because the default
        // limit is four bind groups and 0-3 are taken; the chunk shaders
        // ignore it.
        let fullres_mask = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("full-res column mask"),
            size: wgpu::Extent3d {
                width: FULLRES_MASK_SIDE,
                height: FULLRES_MASK_SIDE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let fullres_mask_view = fullres_mask.create_view(&wgpu::TextureViewDescriptor::default());
        let sky_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sky bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        // Read with textureLoad: exact texels, no sampler.
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                // The climate map and its sampler (M13, ADR-0018): biome
                // colour, interpolated between cells as the generator
                // interpolates, wrapping as the world does.
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                // The flow map (M14, flow.wgsl): read with the climate
                // map's sampler, as it covers the same lap of the world.
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                // The opaque world's depth, copied after it is drawn: how far
                // behind a water surface its bed lies (flow.wgsl).
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let climate_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("climate sampler"),
            // The torus: the map repeats exactly as the world does.
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        // A 1x1 placeholder until a world's map arrives (`set_climate`);
        // the shader leaves grass untinted until then.
        let climate_texture_view = climate_texture(&device, &queue, 1, 1, &[128, 128, 0, 255]);
        // Still water until a world's flow map arrives (`set_flow`).
        let flow_view = flow_texture(&device, &queue, 1, 1, &[128, 128]);
        let sky_bind_group = sky_bind_group(
            &device,
            &sky_bgl,
            &sky_buffer,
            &fullres_mask_view,
            (&climate_texture_view, &flow_view),
            &climate_sampler,
            &depth_copy_view,
        );

        // --- Per-chunk offset uniform layout (group 1), for floating
        // origin. One small uniform per chunk, rebound per draw. ---
        let chunk_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("chunk offset bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        // --- Block texture array (group 2), ADR-0003. One layer per tile;
        // Repeat sampler tiles a layer across greedy-merged faces, nearest
        // filtering keeps voxel pixels crisp. ---
        let texture_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("block texture bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let texture_bind_group = create_block_texture(&device, &queue, &texture_bgl);

        // --- Pipeline. Vertex layout must match vox_mesh::Vertex exactly:
        // position [f32;3], uv [f32;2], layer u32, sky f32, block f32,
        // shade f32 (M07/ADR-0007). ---
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("chunk shader"),
            source: wgpu::ShaderSource::Wgsl(TERRAIN_SHADER.into()),
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("chunk pipeline layout"),
            bind_group_layouts: &[&camera_bgl, &chunk_bgl, &texture_bgl, &sky_bgl],
            push_constant_ranges: &[],
        });

        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<vox_mesh::Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            // Matches vox_mesh::Vertex: position [f32;3], uv [f32;2],
            // layer u32, then the M07 light channels sky f32, block f32,
            // shade f32 (ADR-0007). The shader combines sky/block with the
            // per-frame sky_scale, applies the light curve, then × shade.
            attributes: &wgpu::vertex_attr_array![
                0 => Float32x3,
                1 => Float32x2,
                2 => Uint32,
                3 => Float32,
                4 => Float32,
                5 => Float32
            ],
        };

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("chunk pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: std::slice::from_ref(&vertex_layout),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: config.format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: true,
                depth_compare: DEPTH_NEARER,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });

        // --- Transparent pipeline (ADR-0011): the chunk pipeline's vertex
        // stage and layout, drawn AFTER every opaque surface (chunks and LOD).
        //
        // - Alpha blended, from the texture's own alpha (`fs_transparent`).
        // - Depth TESTED, so terrain in front hides water, but NOT WRITTEN, so
        //   overlapping transparent surfaces do not occlude each other.
        // - Unsorted, per the ADR: one near-planar water surface rarely
        //   overlaps itself, and the blend is nearly idempotent where it does.
        // - Not culled: the sea surface is seen from beneath too, looking up
        //   from the seabed.
        let transparent_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("transparent chunk pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[vertex_layout],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_transparent"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: config.format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: false,
                depth_compare: DEPTH_NEARER,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });

        // --- LOD pipeline (M08): identical to the chunk pipeline but with a
        // small depth bias that pushes coarse LOD terrain slightly back, so
        // where a near LOD ring overlaps full-res chunks the full-res surface
        // wins the depth test (no z-fighting, no double terrain). LOD node
        // meshes carry the same vertex format and use the same bind groups. ---
        // Coarse LOD gets its OWN shader (ADR-0009): its vertices carry a
        // geomorph target where full-res carries block light, and it is
        // skylight-only by design. Same bind groups, same uniforms.
        let lod_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("lod shader"),
            source: wgpu::ShaderSource::Wgsl(LOD_SHADER.into()),
        });
        // Matches vox_mesh::LodVertex: position, uv, layer, sky, morph_y,
        // shade. Slot 4 is the MORPH TARGET here, where the full-res layout
        // has block light. Shared by both LOD pipelines.
        let lod_vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<vox_mesh::LodVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![
                0 => Float32x3, 1 => Float32x2, 2 => Uint32,
                3 => Float32, 4 => Float32, 5 => Float32
            ],
        };
        let make_lod_pipeline = |bias: wgpu::DepthBiasState| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("lod pipeline"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &lod_shader,
                    entry_point: Some("vs_lod"),
                    compilation_options: Default::default(),
                    buffers: std::slice::from_ref(&lod_vertex_layout),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &lod_shader,
                    entry_point: Some("fs_lod"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: config.format,
                        blend: Some(wgpu::BlendState::REPLACE),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: Some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: true,
                    depth_compare: DEPTH_NEARER,
                    stencil: Default::default(),
                    bias,
                }),
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        // Push LOD back so full-res occludes it in the overlap band.
        //
        // NEGATIVE under reversed-Z: back is toward 0. For a float
        // buffer the constant term scales with the depth's own
        // exponent, so 16 units is a push of ~2e-6 of the distance —
        // 0.0005 blocks at the full-res edge. That is all it has to
        // be: LOD never rises above real terrain, so the only contest
        // is an exact tie where the two surfaces coincide, and 2e-6 is
        // ~30x the float noise of computing the same point twice.
        //
        // NO slope-scaled term. It pushes each triangle back by its own
        // screen-space depth slope, which is not uniform: a top face
        // seen at a grazing angle is pushed about one pixel's worth of
        // depth, a skirt facing the camera almost not at all. So along
        // every node border the top face was pushed level with the
        // skirt hidden behind it, and the skirt's top pixel row showed
        // through — a line on every border (M10 A3, the "grid lines").
        // The surfaces it exists to separate from full-res are
        // coplanar with it, where the constant term is exact.
        let lod_pipeline = make_lod_pipeline(wgpu::DepthBiasState {
            constant: -16,
            slope_scale: 0.0,
            clamp: 0.0,
        });
        // The same without the bias, for `hole_census` only.
        let lod_pipeline_unbiased = make_lod_pipeline(wgpu::DepthBiasState::default());

        // --- LOD sea surface (ADR-0011 decision 1c): the LOD's own
        // translucent water over its own seabed, drawn in the transparent
        // pass beside near water, with the same blend, depth state, culling
        // and Fresnel. The two never overlap: near water draws only in
        // full-res columns, and this discards in them.
        let lod_transparent_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("lod transparent pipeline"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &lod_shader,
                    entry_point: Some("vs_lod"),
                    compilation_options: Default::default(),
                    buffers: &[lod_vertex_layout],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &lod_shader,
                    entry_point: Some("fs_lod_transparent"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: config.format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: false,
                    depth_compare: DEPTH_NEARER,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview: None,
                cache: None,
            });
        let highlight_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("highlight shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("highlight.wgsl").into()),
        });
        let highlight_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("highlight pipeline layout"),
            bind_group_layouts: &[&camera_bgl, &chunk_bgl],
            push_constant_ranges: &[],
        });
        let highlight_vertex_layout = wgpu::VertexBufferLayout {
            array_stride: (3 * std::mem::size_of::<f32>()) as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3],
        };
        let highlight_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("highlight pipeline"),
            layout: Some(&highlight_layout),
            vertex: wgpu::VertexState {
                module: &highlight_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[highlight_vertex_layout],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: false,
                depth_compare: DEPTH_NEARER_OR_EQUAL,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            fragment: Some(wgpu::FragmentState {
                module: &highlight_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: config.format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });

        let highlight_vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("highlight vertices"),
            contents: bytemuck::cast_slice(&cube_edge_vertices()),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let highlight_offset_buffer =
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("highlight offset"),
                contents: bytemuck::cast_slice(&[0.0f32, 0.0, 0.0, 0.0]),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
        let highlight_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("highlight offset bind group"),
            layout: &chunk_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: highlight_offset_buffer.as_entire_binding(),
            }],
        });

        // --- Procedural sky pass (M07 task 3b). Fullscreen triangle (no vertex
        // buffer); its own uniform (inv view-proj + sun/moon + star knob). Drawn
        // first, writes no depth, always passes depth so terrain overdraws it. ---
        let sky_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sky shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("sky.wgsl").into()),
        });
        let sky_pass_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sky pass uniform"),
            size: std::mem::size_of::<SkyUniformData>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sky_pass_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sky pass bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let sky_pass_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sky pass bind group"),
            layout: &sky_pass_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: sky_pass_buffer.as_entire_binding(),
            }],
        });
        let sky_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sky pipeline layout"),
            bind_group_layouts: &[&sky_pass_bgl],
            push_constant_ranges: &[],
        });
        let sky_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sky pipeline"),
            layout: Some(&sky_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &sky_shader,
                entry_point: Some("vs_sky"),
                compilation_options: Default::default(),
                buffers: &[], // fullscreen triangle generated from vertex_index
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            // No depth write; always pass. Drawn before terrain, which then
            // overdraws it wherever geometry exists.
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::Always,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            fragment: Some(wgpu::FragmentState {
                module: &sky_shader,
                entry_point: Some("fs_sky"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: config.format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });

        // Build the UI renderer BEFORE the struct literal: `device` and
        // `config` are moved into Self there, so borrowing them inside it
        // would be a use-after-move. No depth attachment — the settings menu
        // draws over the finished frame.
        let egui_renderer = egui_wgpu::Renderer::new(&device, config.format, None, 1, false);
        Self {
            surface,
            offscreen,
            device,
            queue,
            config,
            depth_view,
            depth_texture,
            depth_copy,
            depth_copy_view,
            pipeline,
            camera_buffer,
            camera_bind_group,
            chunk_bgl,
            texture_bind_group,
            meshes: HashMap::new(),
            render_origin: ChunkPos::new(0, 0, 0),
            drawn_last_frame: 0,
            tris_last_frame: 0,
            area_tris_last_frame: 0,
            draws_last_frame: 0,
            encode_ms_last_frame: 0.0,
            buffer_bytes: 0,
            highlight_pipeline,
            highlight_vertices,
            highlight_offset_buffer,
            highlight_bind_group,
            highlight_target: None,
            sky_buffer,
            sky_bind_group,
            sky_bgl,
            fullres_mask_view,
            climate_sampler,
            climate: None,
            climate_view: climate_texture_view,
            flow_view,
            has_flow: false,
            water_clock: std::time::Instant::now(),
            water_time: None,
            fullres_mask,
            fullres_texels: Vec::new(),
            fullres_center: ChunkPos::new(0, 0, 0),
            sky_scale: 1.0,
            gpu_name,
            camera_rel: Vec3::ZERO,
            curvature: 0.0,
            debug_holes: false,
            sky_pipeline,
            sky_pass_buffer,
            sky_pass_bind_group,
            lod_meshes: HashMap::new(),
            suppressed_lod: HashSet::new(),
            lod_pipeline,
            lod_pipeline_unbiased,
            variant: DrawVariant::ALL,
            force_offscreen: false,
            lod_transparent_pipeline,
            transparent_pipeline,
            egui_renderer,
        }
    }

    /// Upload (or replace) the mesh for one chunk. An empty mesh removes
    /// the chunk's entry entirely. Build once, draw many — call this when a
    /// chunk's geometry changes, NOT every frame. Meshes are in LOCAL chunk
    /// space (0..32); world placement happens via the per-chunk offset
    /// (floating origin, ADR-0002).
    pub fn set_chunk_mesh(&mut self, pos: ChunkPos, mesh: &MeshData) {
        if mesh.is_empty() {
            if let Some(old) = self.meshes.remove(&pos) {
                self.buffer_bytes -= old.bytes;
            }
            return;
        }
        let offset = chunk_offset(pos, self.render_origin);
        let mut gpu = self.build_gpu_mesh(
            offset,
            Vec3::splat(CHUNK_SIZE as f32),
            0.0,
            &mesh.vertices,
            &mesh.indices,
        );
        gpu.opaque_index_count = mesh.opaque_index_count;
        gpu.opaque_area_tris = mesh.area_triangles(mesh.opaque_indices()) as u32;
        gpu.transparent_area_tris = mesh.area_triangles(mesh.transparent_indices()) as u32;
        self.buffer_bytes += gpu.bytes;
        if let Some(old) = self.meshes.insert(pos, gpu) {
            self.buffer_bytes -= old.bytes;
        }
    }

    /// Build GPU buffers + offset uniform for a mesh whose vertices are in block
    /// units relative to `offset` (render-relative), with an AABB of the given
    /// `extent` in blocks. Shared by chunk and LOD uploads.
    ///
    /// The extent must be the geometry's TRUE bounds on all three axes. A LOD
    /// node is not a cube — it is `span` wide horizontally but spans the whole
    /// world Y band — and using the horizontal span for height makes the box
    /// far too short, so frustum culling drops nodes that are plainly on
    /// screen (visible as terrain vanishing below you when flying high).
    /// Upload one mesh. Generic over the vertex type so the full-resolution
    /// and LOD formats (`vox_mesh::Vertex` / `LodVertex`) share it — they
    /// differ only in what slot 4 means (ADR-0009).
    ///
    /// `extra` rides in the offset uniform's unused `.w`: the LOD path puts
    /// the node's geomorph completion distance there; full-res passes 0.
    fn build_gpu_mesh<V: bytemuck::Pod>(
        &self,
        offset: Vec3,
        extent: Vec3,
        extra: f32,
        vertices: &[V],
        indices: &[u32],
    ) -> GpuMesh {
        self.build_gpu_mesh_at(offset, Vec3::ZERO, extent, extra, vertices, indices)
    }

    /// As [`Self::build_gpu_mesh`], but with the culling AABB offset from the
    /// mesh's own origin — LOD nodes are wide and (relative to a 20 000-block
    /// world) short, and sit at whatever height their terrain does.
    fn build_gpu_mesh_at<V: bytemuck::Pod>(
        &self,
        offset: Vec3,
        aabb_offset: Vec3,
        extent: Vec3,
        extra: f32,
        vertices: &[V],
        indices: &[u32],
    ) -> GpuMesh {
        let vertex_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("mesh vertices"),
                contents: bytemuck::cast_slice(vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let index_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("mesh indices"),
                contents: bytemuck::cast_slice(indices),
                usage: wgpu::BufferUsages::INDEX,
            });
        let offset_data = [offset.x, offset.y, offset.z, extra];
        let offset_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("mesh offset uniform"),
                contents: bytemuck::cast_slice(&offset_data),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
        let offset_bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mesh offset bind group"),
            layout: &self.chunk_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: offset_buffer.as_entire_binding(),
            }],
        });
        let bytes = (std::mem::size_of_val(vertices) + std::mem::size_of_val(indices)) as u64;
        GpuMesh {
            offset_w: extra,
            vertex_buffer,
            index_buffer,
            index_count: indices.len() as u32,
            opaque_index_count: indices.len() as u32,
            opaque_area_tris: 0,
            transparent_area_tris: 0,
            bytes,
            aabb_min: offset + aabb_offset,
            aabb_max: offset + aabb_offset + extent,
            aabb_offset,
            offset_buffer,
            offset_bind_group,
        }
    }

    /// Upload (or replace) a coarse LOD node mesh (M08). `origin` is the node's
    /// origin chunk; `span_blocks` is the node's horizontal size per side and
    /// `height_blocks` its vertical extent (the world Y band, NOT the span)
    /// (`CHUNK_SIZE × stride`). The mesh's vertices are already scaled to block
    /// units (baked by `mesh_lod_heightfield`), so this reuses the chunk offset
    /// path unchanged.
    pub fn set_lod_mesh(
        &mut self,
        origin: ChunkPos,
        level: u32,
        span_blocks: f32,
        morph_end_blocks: f32,
        mesh: &LodMeshData,
    ) {
        let key = (origin, level);
        if mesh.is_empty() {
            if let Some(old) = self.lod_meshes.remove(&key) {
                self.buffer_bytes -= old.bytes;
            }
            return;
        }
        let offset = chunk_offset(origin, self.render_origin);
        // Vertical extent comes from the MESH, not the world's Y band. With
        // M10's ~20 000-block world a band-height AABB would span everything
        // and vertical frustum culling would stop rejecting anything.
        let mut gpu = self.build_gpu_mesh_at(
            offset,
            Vec3::new(0.0, mesh.y_min, 0.0),
            Vec3::new(span_blocks, mesh.y_max - mesh.y_min, span_blocks),
            morph_end_blocks,
            &mesh.vertices,
            &mesh.indices,
        );
        gpu.opaque_index_count = mesh.opaque_index_count;
        gpu.opaque_area_tris = mesh.area_triangles(mesh.opaque_indices()) as u32;
        gpu.transparent_area_tris = mesh.area_triangles(mesh.transparent_indices()) as u32;
        self.buffer_bytes += gpu.bytes;
        if let Some(old) = self.lod_meshes.insert(key, gpu) {
            self.buffer_bytes -= old.bytes;
        }
    }

    /// Set the LOD nodes to skip drawing (fully covered by full-res).
    /// Tell the renderer which chunk columns full resolution draws (M10 A1).
    /// Two consequences, which together mean LOD and full resolution never
    /// overlap, whatever either is made of:
    ///
    /// - the LOD shader discards its fragments in those columns. Whole-node
    ///   suppression (`set_suppressed_lod`) cannot do this alone: a node
    ///   straddling the edge of the loaded area stays drawn, and under
    ///   TRANSLUCENT near water it cannot hide behind the real terrain — its
    ///   opaque sea tied with the near water's surface, and its skirts showed
    ///   through as a dark wall;
    /// - the transparent pass draws near water ONLY in those columns. A
    ///   column still streaming in — sea surface without its seabed — shows
    ///   LOD water instead of near water over nothing.
    ///
    /// `center` must be the render origin's chunk (the camera's): the mask is
    /// placed relative to it, and reaches as far as any chunk can be
    /// resident.
    pub fn set_fullres_columns(&mut self, center: ChunkPos, covered: impl Fn(i64, i64) -> bool) {
        let texels = fullres_mask_texels(center, covered);
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.fullres_mask,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &texels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(FULLRES_MASK_SIDE),
                rows_per_image: Some(FULLRES_MASK_SIDE),
            },
            wgpu::Extent3d {
                width: FULLRES_MASK_SIDE,
                height: FULLRES_MASK_SIDE,
                depth_or_array_layers: 1,
            },
        );
        let placement = fullres_mask_placement(center, self.render_origin);
        self.queue.write_buffer(
            &self.sky_buffer,
            FULLRES_MASK_UNIFORM_OFFSET,
            bytemuck::cast_slice(&placement),
        );
        self.fullres_texels = texels;
        self.fullres_center = center;
    }

    pub fn set_suppressed_lod(&mut self, set: HashSet<(ChunkPos, u32)>) {
        self.suppressed_lod = set;
    }

    /// Remove a LOD node mesh.
    pub fn remove_lod_mesh(&mut self, origin: ChunkPos, level: u32) {
        if let Some(old) = self.lod_meshes.remove(&(origin, level)) {
            self.buffer_bytes -= old.bytes;
        }
    }

    /// Drop all LOD meshes (e.g. when toggling LOD off).
    pub fn clear_lod(&mut self) {
        for (_, m) in self.lod_meshes.drain() {
            self.buffer_bytes -= m.bytes;
        }
    }

    /// Number of LOD node meshes currently uploaded.
    pub fn lod_count(&self) -> usize {
        self.lod_meshes.len()
    }

    /// Chunks drawn in the most recent frame, after frustum culling.
    pub fn drawn_last_frame(&self) -> usize {
        self.drawn_last_frame
    }

    /// Triangles submitted last frame (full-res + LOD).
    pub fn tris_last_frame(&self) -> usize {
        self.tris_last_frame
    }

    /// Triangles drawn last frame: those submitted that cover area.
    pub fn area_tris_last_frame(&self) -> usize {
        self.area_tris_last_frame
    }

    /// Draw calls issued last frame, all passes.
    pub fn draws_last_frame(&self) -> usize {
        self.draws_last_frame
    }

    /// CPU milliseconds last frame spent culling, encoding and submitting
    /// (see the field for what is excluded).
    pub fn encode_ms_last_frame(&self) -> f32 {
        self.encode_ms_last_frame
    }

    /// Total GPU vertex+index buffer bytes across all resident meshes.
    pub fn buffer_bytes(&self) -> u64 {
        self.buffer_bytes
    }

    /// Give the renderer a world's climate map (M13, ADR-0018): `texels` is
    /// `nx × nz` RGBA8 from [`encode_climate`], cell `(i, j)` at row `j`,
    /// covering one lap of a world `size_x × size_z` blocks; `lapse` is the
    /// generator's °C per block. Grass is tinted by it near and far from the
    /// next frame. Call once per world.
    pub fn set_climate(
        &mut self,
        texels: &[u8],
        (nx, nz): (u32, u32),
        (size_x, size_z): (i64, i64),
        lapse: f32,
    ) {
        self.climate_view = climate_texture(&self.device, &self.queue, nx, nz, texels);
        self.rebuild_sky_bind_group();
        self.climate = Some(ClimatePlacement {
            size_x,
            size_z,
            lapse,
        });
        self.write_climate_placement();
    }

    /// Give the renderer a world's flow map (M14, flow.wgsl): `texels` is
    /// `nx × nz` RG8 from [`encode_flow`], cell `(i, j)` at row `j`, over the
    /// same lap of the world as the climate map (`set_climate` places both).
    /// River water drifts with it from the next frame. Call once per world.
    pub fn set_flow(&mut self, texels: &[u8], (nx, nz): (u32, u32)) {
        self.flow_view = flow_texture(&self.device, &self.queue, nx, nz, texels);
        self.has_flow = true;
        self.rebuild_sky_bind_group();
        self.write_climate_placement();
    }

    /// Fix the water clock (flow.wgsl) at `seconds`, for headless renders;
    /// `None` runs it in real time again.
    pub fn set_water_time(&mut self, seconds: Option<f32>) {
        self.water_time = seconds;
    }

    fn rebuild_sky_bind_group(&mut self) {
        self.sky_bind_group = sky_bind_group(
            &self.device,
            &self.sky_bgl,
            &self.sky_buffer,
            &self.fullres_mask_view,
            (&self.climate_view, &self.flow_view),
            &self.climate_sampler,
            &self.depth_copy_view,
        );
    }

    /// Where the render origin sits on the climate map. The map's
    /// coordinates are the world's content address, wrapped to one lap —
    /// the climate map is terrain generation's content, read here (ADR-0018
    /// on why this is not a fourth place the seam lives). Computed in f64
    /// and narrowed to f32 only as a fraction of the world, so it stays
    /// exact however far the unwrapped origin has travelled.
    fn write_climate_placement(&mut self) {
        let data: [f32; 8] = match self.climate {
            Some(c) => {
                let s = CHUNK_SIZE as f64;
                let u = (self.render_origin.x as f64 * s / c.size_x as f64).rem_euclid(1.0);
                let v = (self.render_origin.z as f64 * s / c.size_z as f64).rem_euclid(1.0);
                [
                    u as f32,
                    v as f32,
                    (1.0 / c.size_x as f64) as f32,
                    (1.0 / c.size_z as f64) as f32,
                    (self.render_origin.y as f64 * s) as f32,
                    1.0,
                    c.lapse,
                    if self.has_flow { 1.0 } else { 0.0 },
                ]
            }
            None => [0.0; 8],
        };
        self.queue.write_buffer(
            &self.sky_buffer,
            CLIMATE_UNIFORM_OFFSET,
            bytemuck::cast_slice(&data),
        );
    }

    /// Move the render origin (ADR-0002) and recompute every chunk's offset
    /// uniform and render-relative AABB. Call when the camera crosses into a
    /// new chunk; cheap relative to how often that happens. No-op if the
    /// origin is unchanged.
    pub fn set_render_origin(&mut self, origin: ChunkPos) {
        if origin == self.render_origin {
            return;
        }
        self.render_origin = origin;
        self.write_climate_placement();
        for (&pos, mesh) in self.meshes.iter_mut() {
            let offset = chunk_offset(pos, origin);
            mesh.aabb_min = offset;
            mesh.aabb_max = offset + Vec3::splat(CHUNK_SIZE as f32);
            let data = [offset.x, offset.y, offset.z, mesh.offset_w];
            self.queue
                .write_buffer(&mesh.offset_buffer, 0, bytemuck::cast_slice(&data));
        }
        // LOD meshes: same reposition, but preserve each node's (larger) span
        // AND its vertical offset — the AABB hugs the node's terrain, which is
        // rarely at the node's own origin in a 20 000-block-tall world.
        //
        // `.w` MUST be carried through, not re-zeroed. It holds the node's
        // geomorph completion distance, and the render origin moves every time
        // the camera crosses a chunk — every 32 blocks. Zeroing it here silently
        // switched morphing off for the entire world a few steps into any walk,
        // which is exactly when morphing is the thing you would notice.
        for (&(pos, _level), mesh) in self.lod_meshes.iter_mut() {
            let extent = mesh.aabb_max - mesh.aabb_min;
            let offset = chunk_offset(pos, origin);
            mesh.aabb_min = offset + mesh.aabb_offset;
            mesh.aabb_max = mesh.aabb_min + extent;
            let data = [offset.x, offset.y, offset.z, mesh.offset_w];
            self.queue
                .write_buffer(&mesh.offset_buffer, 0, bytemuck::cast_slice(&data));
        }
    }

    /// The current render origin.
    pub fn render_origin(&self) -> ChunkPos {
        self.render_origin
    }

    /// Set (or clear) the targeted-block highlight. Updates the outline's
    /// floating-origin offset so it sits exactly on the targeted voxel.
    pub fn set_highlight(&mut self, target: Option<WorldPos>) {
        self.highlight_target = target;
        if let Some(pos) = target {
            let origin = self.render_origin.origin();
            let offset = [
                (pos.x - origin.x) as f32,
                (pos.y - origin.y) as f32,
                (pos.z - origin.z) as f32,
                0.0,
            ];
            self.queue.write_buffer(
                &self.highlight_offset_buffer,
                0,
                bytemuck::cast_slice(&offset),
            );
        }
    }

    /// Number of chunk meshes currently uploaded (for debug/telemetry).
    pub fn mesh_count(&self) -> usize {
        self.meshes.len()
    }

    /// Update everything day/night for this frame from the world time and the
    /// camera's inverse view-projection (for the sky pass's per-pixel ray
    /// reconstruction). Writes both the chunk-shader sky uniform (sky_scale) and
    /// the sky-pass uniform (sun/moon directions, star knob), and stores
    /// sky_scale for the fallback clear color.
    /// The water clock's reading, seconds: wrapped at a whole number of flow
    /// cycles, so an f32 keeps its precision and the drift never jumps.
    fn water_seconds(&self) -> f32 {
        let t = self
            .water_time
            .map_or_else(|| self.water_clock.elapsed().as_secs_f64(), f64::from);
        (t % 4_000.0) as f32
    }

    pub fn set_sky(
        &mut self,
        time: vox_core::WorldTime,
        inv_view_proj: [[f32; 4]; 4],
        camera_rel: [f32; 3],
        fog: FogParams,
        star_intensity: f32,
        shape: ShapeParams,
    ) {
        let sky_scale = time.sky_scale().clamp(0.0, 1.0);
        self.sky_scale = sky_scale;
        self.camera_rel = Vec3::from(camera_rel);
        self.curvature = shape.curvature;

        // Chunk-shader uniform (group 3). This writes vec4s 0-3; vec4 4 (the
        // full-res mask placement) belongs to `set_fullres_columns`:
        //   0: camera position (render-relative) + sky_scale
        //   1: fog colour rgb + strength
        //   2: fog start, fog end, curvature coefficient 1/2R (0 = flat;
        //      curvature.wgsl, ADR-0015), air density (atmosphere.wgsl,
        //      ADR-0016)
        //   3: geomorph band width, eye height above sea level, the water
        //      clock (flow.wgsl, M14), reserved
        // The camera position is needed per-fragment to measure view distance
        // for fog; it is render-relative so it matches vertex positions under
        // the floating origin (ADR-0002). Geomorph reuses it in the VERTEX
        // stage (ADR-0009), which is why `sky_bgl` is VERTEX_FRAGMENT.
        //
        // The reserved slots are written as 0 here. If one ever gains a
        // meaning, check every writer of the whole uniform first — see the
        // "unused padding is a promise that expires" note in
        // docs/notes/clippy-lints.md.
        let chunk_uniform: [f32; 16] = [
            camera_rel[0],
            camera_rel[1],
            camera_rel[2],
            sky_scale,
            fog.color[0],
            fog.color[1],
            fog.color[2],
            fog.strength,
            fog.start,
            fog.end,
            shape.curvature,
            fog.density,
            shape.morph_band,
            fog.eye_height,
            self.water_seconds(),
            0.0,
        ];
        self.queue
            .write_buffer(&self.sky_buffer, 0, bytemuck::cast_slice(&chunk_uniform));
        // vec4 7: the depth range, near and far, for the water shaders to
        // turn depth back into distance (flow.wgsl, `water_depth`). Read
        // off the projection itself — reversed-Z (ADR-0013) puts the near
        // plane at depth 1 and the far at 0 — so it is always the one in
        // use.
        let inv = Mat4::from_cols_array_2d(&inv_view_proj);
        let at = |depth: f32| {
            let p = inv * Vec4::new(0.0, 0.0, depth, 1.0);
            (p.truncate() / p.w - Vec3::from(camera_rel)).length()
        };
        let depth_range: [f32; 4] = [at(1.0), at(0.0), 0.0, 0.0];
        self.queue.write_buffer(
            &self.sky_buffer,
            (28 * std::mem::size_of::<f32>()) as u64,
            bytemuck::cast_slice(&depth_range),
        );

        // Sky-pass uniform.
        let sun = time.sun_direction();
        let moon = time.moon_direction();
        let sky_uniform = SkyUniformData {
            inv_view_proj,
            sun: [sun[0], sun[1], sun[2], sky_scale],
            moon: [moon[0], moon[1], moon[2], time.moon_illumination()],
            // params.x = star intensity knob, driven by the settings slider
            // (it was a hardcoded 1.0, so the slider did nothing); yzw reserved.
            params: [
                star_intensity,
                0.0,
                0.0,
                if self.debug_holes { 1.0 } else { 0.0 },
            ],
        };
        self.queue
            .write_buffer(&self.sky_pass_buffer, 0, bytemuck::bytes_of(&sky_uniform));
    }

    /// The GPU in use, as the driver names it.
    pub fn gpu_name(&self) -> &str {
        &self.gpu_name
    }

    /// The surface's size in pixels.
    pub fn surface_size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// Debug: paint the sky flat magenta, so every pixel where it shows
    /// through the terrain — a crack, a missing face — is unmistakable.
    pub fn set_debug_holes(&mut self, on: bool) {
        self.debug_holes = on;
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        match &self.surface {
            Some(surface) => surface.configure(&self.device, &self.config),
            None => self.offscreen = Some(create_offscreen(&self.device, &self.config)),
        }
        // Depth buffer dimensions must always match the surface, and the
        // water shaders' copy of it with them.
        (
            self.depth_texture,
            self.depth_view,
            self.depth_copy,
            self.depth_copy_view,
        ) = create_depth_targets(&self.device, &self.config);
        self.rebuild_sky_bind_group();
    }

    /// Width/height ratio, for the projection matrix.
    pub fn aspect(&self) -> f32 {
        self.config.width as f32 / self.config.height.max(1) as f32
    }

    /// Render one frame with the given view-projection matrix
    /// (column-major, as produced by `glam::Mat4::to_cols_array_2d`).
    /// Draw a frame. `ui` carries the settings menu's tessellated output when
    /// the menu is open (M09 amendment A3); pass `None` to draw the world
    /// alone. The UI is drawn last, over the finished frame, with no depth
    /// attachment.
    pub fn render(&mut self, view_proj: [[f32; 4]; 4], ui: Option<UiFrame<'_>>) {
        let frame = match self.surface.as_ref().filter(|_| !self.force_offscreen) {
            Some(surface) => match surface.get_current_texture() {
                Ok(frame) => Some(frame),
                Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                    surface.configure(&self.device, &self.config);
                    return;
                }
                Err(e) => {
                    log::error!("surface error: {e:?}");
                    return;
                }
            },
            None => None,
        };
        let encode_start = std::time::Instant::now();

        self.queue
            .write_buffer(&self.camera_buffer, 0, bytemuck::cast_slice(&view_proj));

        // Build the view frustum once per frame for culling.
        let frustum = Frustum::from_view_proj(Mat4::from_cols_array_2d(&view_proj));
        // LOD nodes are culled where the shaders draw them: curved, and not
        // at all beyond the horizon (ADR-0015).
        let sea_top =
            (vox_core::SEA_LEVEL_BLOCKS + 1 - self.render_origin.y * CHUNK_SIZE as i64) as f32;
        let (camera_rel, curvature) = (self.camera_rel, self.curvature);
        let lod_culled = |mesh: &GpuMesh| {
            lod_node_culled(
                &frustum,
                mesh.aabb_min,
                mesh.aabb_max,
                camera_rel,
                curvature,
                sea_top,
            )
        };
        let mut drawn = 0usize;
        let mut tris = 0usize;
        let mut area_tris = 0usize;
        let mut draws = 0usize;

        let target = match &frame {
            Some(frame) => &frame.texture,
            None => self
                .offscreen
                .as_ref()
                .expect("a headless renderer has a target"),
        };
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame encoder"),
            });

        {
            // Daytime sky-blue, dimmed toward near-black by sky_scale so the
            // background tracks day/night until the procedural sky pass (task
            // 3b) replaces this flat clear with a real gradient + sun/moon.
            let s = self.sky_scale as f64;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.45 * s + 0.02 * (1.0 - s),
                            g: 0.70 * s + 0.02 * (1.0 - s),
                            b: 0.95 * s + 0.05 * (1.0 - s),
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(DEPTH_CLEAR),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            // Procedural sky first (fullscreen). Writes no depth and always
            // passes, so terrain below overdraws it wherever geometry exists.
            pass.set_pipeline(&self.sky_pipeline);
            pass.set_bind_group(0, &self.sky_pass_bind_group, &[]);
            pass.draw(0..3, 0..1);
            draws += 1;

            if !self.meshes.is_empty() || !self.lod_meshes.is_empty() {
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &self.camera_bind_group, &[]);
                // Group 2 (block textures) is shared by all chunks — bind once.
                pass.set_bind_group(2, &self.texture_bind_group, &[]);
                // Group 3 (sky/day-night) — shared by all chunks, bind once.
                pass.set_bind_group(3, &self.sky_bind_group, &[]);
                // Chunk world offset is baked into vertex positions at mesh
                // time, so all chunks share one pipeline and bind group and
                // differ only by their vertex/index buffers.
                for mesh in self.meshes.values().filter(|_| self.variant.chunks) {
                    // Frustum culling: skip chunks the camera can't see.
                    if !frustum.intersects_aabb(mesh.aabb_min, mesh.aabb_max) {
                        continue;
                    }
                    // A chunk of open water has no opaque faces at all.
                    if mesh.opaque_index_count == 0 {
                        continue;
                    }
                    pass.set_bind_group(1, &mesh.offset_bind_group, &[]);
                    pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                    pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..mesh.opaque_index_count, 0, 0..1);
                    drawn += 1;
                    draws += 1;
                    tris += (mesh.opaque_index_count / 3) as usize;
                    area_tris += mesh.opaque_area_tris as usize;
                }

                // Coarse LOD nodes (M08): same camera/texture/sky bind groups,
                // but the depth-biased LOD pipeline so full-res occludes them
                // where they overlap. Drawn after full-res.
                if !self.lod_meshes.is_empty() {
                    pass.set_pipeline(if self.variant.lod_bias {
                        &self.lod_pipeline
                    } else {
                        &self.lod_pipeline_unbiased
                    });
                    for (key, mesh) in self.lod_meshes.iter() {
                        // Skip nodes whose ground full-res already covers.
                        if self.variant.lod_cull && self.suppressed_lod.contains(key) {
                            continue;
                        }
                        if self.variant.lod_cull && lod_culled(mesh) {
                            continue;
                        }
                        pass.set_bind_group(1, &mesh.offset_bind_group, &[]);
                        pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                        pass.set_index_buffer(
                            mesh.index_buffer.slice(..),
                            wgpu::IndexFormat::Uint32,
                        );
                        pass.draw_indexed(0..mesh.opaque_index_count, 0, 0..1);
                        drawn += 1;
                        draws += 1;
                        tris += (mesh.opaque_index_count / 3) as usize;
                        area_tris += mesh.opaque_area_tris as usize;
                    }
                }
            }
        }
        // The opaque world is drawn; its depth is what the water shaders
        // read to know how much water lies in front of the bed (flow.wgsl).
        // A copy, because a texture cannot be read while it is the pass's
        // depth attachment.
        encoder.copy_texture_to_texture(
            self.depth_texture.as_image_copy(),
            self.depth_copy.as_image_copy(),
            wgpu::Extent3d {
                width: self.config.width,
                height: self.config.height,
                depth_or_array_layers: 1,
            },
        );
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("water pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            if !self.meshes.is_empty() || !self.lod_meshes.is_empty() {
                pass.set_bind_group(0, &self.camera_bind_group, &[]);
                pass.set_bind_group(2, &self.texture_bind_group, &[]);
                pass.set_bind_group(3, &self.sky_bind_group, &[]);
                // Transparent chunk faces (ADR-0011), last of the world so they
                // blend over everything opaque — full-res and LOD alike.
                pass.set_pipeline(&self.transparent_pipeline);
                for (pos, mesh) in self.meshes.iter().filter(|_| self.variant.chunks) {
                    if mesh.index_count == mesh.opaque_index_count {
                        continue;
                    }
                    // Only where full resolution draws the whole column; LOD
                    // water stands in everywhere else (see
                    // `set_fullres_columns`).
                    if !fullres_mask_covers(&self.fullres_texels, self.fullres_center, pos.x, pos.z)
                    {
                        continue;
                    }
                    if !frustum.intersects_aabb(mesh.aabb_min, mesh.aabb_max) {
                        continue;
                    }
                    pass.set_bind_group(1, &mesh.offset_bind_group, &[]);
                    pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                    pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(mesh.opaque_index_count..mesh.index_count, 0, 0..1);
                    draws += 1;
                    tris += ((mesh.index_count - mesh.opaque_index_count) / 3) as usize;
                    area_tris += mesh.transparent_area_tris as usize;
                }

                // The LOD's sea surface (ADR-0011 decision 1c), over the LOD
                // seabed drawn above. Never overlapping near water: the shader
                // discards in full-res columns, where near water draws.
                pass.set_pipeline(&self.lod_transparent_pipeline);
                for (key, mesh) in self.lod_meshes.iter() {
                    if mesh.index_count == mesh.opaque_index_count
                        || (self.variant.lod_cull
                            && (self.suppressed_lod.contains(key) || lod_culled(mesh)))
                    {
                        continue;
                    }
                    pass.set_bind_group(1, &mesh.offset_bind_group, &[]);
                    pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                    pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(mesh.opaque_index_count..mesh.index_count, 0, 0..1);
                    draws += 1;
                    tris += ((mesh.index_count - mesh.opaque_index_count) / 3) as usize;
                    area_tris += mesh.transparent_area_tris as usize;
                }

                // Targeted-block highlight (M03 task 3): wireframe cube on
                // the looked-at block, after chunks, sharing the depth pass.
                if self.highlight_target.is_some() {
                    pass.set_pipeline(&self.highlight_pipeline);
                    pass.set_bind_group(0, &self.camera_bind_group, &[]);
                    pass.set_bind_group(1, &self.highlight_bind_group, &[]);
                    pass.set_vertex_buffer(0, self.highlight_vertices.slice(..));
                    pass.draw(0..24, 0..1);
                    draws += 1;
                }
            }
        }

        self.drawn_last_frame = drawn;
        self.tris_last_frame = tris;
        self.area_tris_last_frame = area_tris;

        // --- UI overlay (M09 amendment A3), last so it sits over the world ---
        if let Some(ui) = ui {
            let desc = egui_wgpu::ScreenDescriptor {
                size_in_pixels: [self.config.width, self.config.height],
                pixels_per_point: ui.pixels_per_point,
            };
            for (id, delta) in ui.textures_delta_set {
                self.egui_renderer
                    .update_texture(&self.device, &self.queue, *id, delta);
            }
            self.egui_renderer.update_buffers(
                &self.device,
                &self.queue,
                &mut encoder,
                ui.primitives,
                &desc,
            );
            {
                let mut pass = encoder
                    .begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("ui pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                // Keep the rendered world; the UI blends on top.
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                    })
                    .forget_lifetime();
                self.egui_renderer.render(&mut pass, ui.primitives, &desc);
            }
            for id in ui.textures_delta_free {
                self.egui_renderer.free_texture(&id);
            }
        }

        self.queue.submit(Some(encoder.finish()));
        // The time includes the UI when it is open (its draws are egui's and
        // not counted); the benchmark never opens it.
        self.draws_last_frame = draws;
        self.encode_ms_last_frame = encode_start.elapsed().as_secs_f32() * 1000.0;
        if let Some(frame) = frame {
            frame.present();
        }
    }
}

/// Render-relative offset (in blocks) of a chunk's min corner from the
/// render origin. Computed in i64 and narrowed to f32 while small, so it
/// stays exact regardless of absolute distance (ADR-0002).
fn chunk_offset(pos: ChunkPos, render_origin: ChunkPos) -> Vec3 {
    let d = CHUNK_SIZE as i64;
    Vec3::new(
        ((pos.x - render_origin.x) * d) as f32,
        ((pos.y - render_origin.y) * d) as f32,
        ((pos.z - render_origin.z) * d) as f32,
    )
}

/// The 24 vertices (12 edges, 2 verts each) of a unit cube outline, slightly
/// inflated so the wireframe hugs the block faces without z-fighting. Local
/// space; the highlight offset uniform places it on the targeted voxel.
fn cube_edge_vertices() -> [[f32; 3]; 24] {
    const E: f32 = 0.002; // small inflation
    let lo = -E;
    let hi = 1.0 + E;
    // 8 corners.
    let c = [
        [lo, lo, lo],
        [hi, lo, lo],
        [hi, hi, lo],
        [lo, hi, lo],
        [lo, lo, hi],
        [hi, lo, hi],
        [hi, hi, hi],
        [lo, hi, hi],
    ];
    // 12 edges as corner-index pairs.
    let edges = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 0), // bottom face
        (4, 5),
        (5, 6),
        (6, 7),
        (7, 4), // top face
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7), // verticals
    ];
    let mut out = [[0.0f32; 3]; 24];
    let mut i = 0;
    for (a, b) in edges {
        out[i] = c[a];
        out[i + 1] = c[b];
        i += 2;
    }
    out
}

/// Build the block texture array (ADR-0003): one 16×16 RGBA layer per tile,
/// generated procedurally so the engine ships no image assets yet. Layer
/// indices match the block registry's assignment (`vox_core::registry::L_*`).
/// Real PNG tiles can replace `tile_pixels` later with no format change.
///
/// Returns the bind group (texture view + Repeat/nearest sampler) for group 2.
fn create_block_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
) -> wgpu::BindGroup {
    const TILE: u32 = 16;
    // The registry's count, not a copy of it: a layer the registry names but
    // the array lacks samples out of range.
    const LAYERS: u32 = vox_core::registry::DEFAULT_LAYER_COUNT;

    // Generate all layers back-to-back (the upload expects layers contiguous).
    let mut data = Vec::with_capacity((TILE * TILE * 4 * LAYERS) as usize);
    for layer in 0..LAYERS {
        data.extend_from_slice(&tile_pixels(layer, TILE));
    }

    let size = wgpu::Extent3d {
        width: TILE,
        height: TILE,
        depth_or_array_layers: LAYERS,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("block texture array"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * TILE),
            rows_per_image: Some(TILE),
        },
        size,
    );

    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("block sampler"),
        // Repeat so a layer tiles across greedy-merged faces (ADR-0003).
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        address_mode_w: wgpu::AddressMode::Repeat,
        // Nearest for crisp voxel pixels.
        mag_filter: wgpu::FilterMode::Nearest,
        min_filter: wgpu::FilterMode::Nearest,
        mipmap_filter: wgpu::FilterMode::Nearest,
        ..Default::default()
    });

    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("block texture bind group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
        ],
    })
}

/// How a tile's texels vary around its base colour — enough that each
/// material reads as itself at a glance. Placeholder until real art drops
/// in; deterministic per texel.
#[derive(Clone, Copy)]
enum Grain {
    /// Even speckle of this amplitude (the original dither at 16).
    Fine(i32),
    /// 2×2 clumps of strong variation: pebbles.
    Clumped(i32),
    /// Horizontal bands (rows vary together) plus a light speckle: strata.
    Banded(i32),
}

/// Procedural RGBA pixels for one tile layer: a base colour and a grain.
fn tile_pixels(layer: u32, tile: u32) -> Vec<u8> {
    use vox_core::registry as r;
    let (base, grain): ([u8; 3], Grain) = match layer {
        0 => ([128, 128, 134], Grain::Fine(16)),    // stone
        1 => ([134, 96, 64], Grain::Fine(16)),      // dirt
        2 => ([80, 150, 64], Grain::Fine(16)),      // grass top
        3 => ([96, 132, 70], Grain::Fine(16)),      // grass side
        4 => ([206, 192, 138], Grain::Fine(10)),    // sand
        5 => ([120, 120, 126], Grain::Clumped(22)), // cobblestone
        6 => ([156, 116, 70], Grain::Banded(10)),   // planks
        7 => ([255, 236, 170], Grain::Fine(16)),    // lamp (warm, bright)
        r::L_WATER => (WATER_RGB, Grain::Fine(16)),
        r::L_SNOW => ([236, 242, 250], Grain::Fine(5)),
        r::L_ICE => ([168, 200, 232], Grain::Banded(8)),
        r::L_GRAVEL => ([128, 124, 120], Grain::Clumped(34)),
        r::L_RED_SAND => ([190, 108, 58], Grain::Fine(12)),
        r::L_SANDSTONE => ([214, 196, 148], Grain::Banded(10)),
        r::L_RED_SANDSTONE => ([172, 92, 52], Grain::Banded(12)),
        r::L_BADLANDS_ORANGE => ([198, 122, 66], Grain::Banded(8)),
        r::L_BADLANDS_RED => ([148, 70, 52], Grain::Banded(8)),
        r::L_BADLANDS_TAN => ([204, 170, 132], Grain::Banded(8)),
        r::L_COARSE_DIRT => ([128, 98, 70], Grain::Clumped(24)),
        r::L_PODZOL => ([106, 80, 52], Grain::Clumped(18)),
        r::L_CLAY => ([158, 162, 176], Grain::Fine(6)),
        r::L_MUD => ([82, 70, 62], Grain::Fine(8)),
        r::L_SILT => ([140, 128, 106], Grain::Fine(7)),
        r::L_SALT => ([236, 234, 226], Grain::Fine(6)),
        r::L_RIVER_GRAVEL => ([122, 118, 112], Grain::Clumped(26)),
        r::L_PEAT => ([62, 46, 32], Grain::Clumped(14)),
        r::L_CONGLOMERATE => ([150, 130, 110], Grain::Clumped(30)),
        r::L_SILTSTONE => ([150, 138, 118], Grain::Banded(8)),
        r::L_SHALE => ([92, 92, 98], Grain::Banded(10)),
        r::L_FOSSIL_SHALE => ([100, 98, 100], Grain::Clumped(22)),
        r::L_LIMESTONE => ([176, 172, 158], Grain::Fine(10)),
        r::L_FOSSIL_LIMESTONE => ([168, 162, 144], Grain::Clumped(24)),
        r::L_DOLOSTONE => ([184, 168, 150], Grain::Fine(12)),
        r::L_STROMATOLITE => ([176, 158, 138], Grain::Banded(18)),
        r::L_CHALK => ([232, 230, 220], Grain::Fine(6)),
        r::L_FOSSIL_CHALK => ([224, 220, 206], Grain::Clumped(16)),
        r::L_FLINT => ([58, 58, 66], Grain::Fine(10)),
        r::L_COAL => ([34, 32, 32], Grain::Fine(12)),
        r::L_FOSSIL_COAL => ([46, 42, 36], Grain::Clumped(18)),
        r::L_ROCK_SALT => ([220, 206, 206], Grain::Fine(10)),
        r::L_GYPSUM => ([226, 222, 212], Grain::Banded(6)),
        r::L_BANDED_IRON => ([140, 70, 60], Grain::Banded(40)),
        r::L_GRANITE => ([196, 180, 172], Grain::Clumped(26)),
        r::L_GNEISS => ([140, 136, 134], Grain::Banded(30)),
        r::L_SCHIST => ([120, 124, 118], Grain::Banded(18)),
        r::L_SLATE => ([72, 78, 88], Grain::Banded(6)),
        r::L_QUARTZITE => ([214, 206, 198], Grain::Fine(8)),
        r::L_MARBLE => ([228, 228, 226], Grain::Fine(8)),
        r::L_GREENSTONE => ([86, 110, 90], Grain::Fine(14)),
        r::L_BASALT => ([58, 58, 62], Grain::Fine(10)),
        r::L_GABBRO => ([66, 70, 66], Grain::Clumped(18)),
        r::L_PERIDOTITE => ([110, 120, 74], Grain::Clumped(20)),
        r::L_SERPENTINITE => ([70, 110, 84], Grain::Banded(16)),
        r::L_CHERT => ([150, 96, 82], Grain::Fine(10)),
        r::L_ANDESITE => ([110, 108, 110], Grain::Fine(14)),
        r::L_TILL => ([128, 118, 104], Grain::Clumped(30)),
        r::L_LOESS => ([196, 174, 134], Grain::Fine(8)),
        r::L_PLASTIC_ROCK => ([120, 52, 36], Grain::Fine(18)),
        r::L_PHYLLITE => ([106, 112, 106], Grain::Banded(10)),
        r::L_MIGMATITE => ([152, 140, 138], Grain::Banded(44)),
        r::L_AMPHIBOLITE => ([54, 64, 56], Grain::Clumped(16)),
        r::L_BLUESCHIST => ([80, 96, 124], Grain::Banded(14)),
        r::L_ECLOGITE => ([98, 116, 84], Grain::Clumped(30)),
        r::L_HORNFELS => ([58, 56, 60], Grain::Fine(8)),
        r::L_GRANODIORITE => ([168, 164, 158], Grain::Clumped(30)),
        r::L_DIORITE => ([132, 132, 132], Grain::Clumped(36)),
        r::L_PEGMATITE => ([222, 202, 186], Grain::Clumped(48)),
        r::L_DOLERITE => ([66, 70, 70], Grain::Clumped(12)),
        r::L_DACITE => ([158, 152, 148], Grain::Fine(14)),
        r::L_RHYOLITE => ([198, 168, 158], Grain::Banded(16)),
        r::L_OBSIDIAN => ([22, 18, 28], Grain::Fine(6)),
        r::L_TUFF => ([194, 178, 148], Grain::Clumped(24)),
        r::L_PUMICE => ([216, 214, 204], Grain::Fine(12)),
        r::L_SCORIA => ([102, 46, 36], Grain::Clumped(34)),
        r::L_VOLCANIC_ASH => ([114, 112, 110], Grain::Fine(8)),
        r::L_BLACK_SAND => ([52, 52, 54], Grain::Fine(12)),
        r::L_TRAVERTINE => ([220, 204, 168], Grain::Banded(12)),
        r::L_SINTER => ([224, 222, 212], Grain::Banded(10)),
        r::L_SULPHUR => ([230, 208, 64], Grain::Clumped(28)),
        r::L_CHALCOPYRITE => ([181, 153, 69], Grain::Clumped(14)),
        r::L_NATIVE_COPPER => ([184, 115, 51], Grain::Clumped(10)),
        r::L_MALACHITE => ([51, 140, 97], Grain::Banded(10)),
        r::L_CASSITERITE => ([69, 51, 41], Grain::Clumped(16)),
        r::L_WOLFRAMITE => ([51, 48, 46], Grain::Banded(14)),
        r::L_GOLD_QUARTZ => ([230, 219, 178], Grain::Clumped(12)),
        r::L_GALENA => ([120, 125, 135], Grain::Clumped(20)),
        r::L_SPHALERITE => ([115, 82, 46], Grain::Clumped(18)),
        r::L_MAGNETITE => ([38, 38, 43], Grain::Fine(10)),
        r::L_LIMONITE => ([168, 102, 41], Grain::Clumped(20)),
        r::L_CHROMITE => ([31, 31, 33], Grain::Clumped(12)),
        r::L_BAUXITE => ([179, 97, 61], Grain::Clumped(26)),
        r::L_GARNIERITE => ([107, 158, 107], Grain::Clumped(18)),
        r::L_KIMBERLITE => ([77, 92, 82], Grain::Clumped(30)),
        r::L_MOLYBDENITE => ([133, 138, 148], Grain::Banded(8)),
        r::L_SYLVITE => ([219, 158, 148], Grain::Fine(12)),
        r::L_QUARTZ_VEIN => ([240, 237, 230], Grain::Fine(8)),
        r::L_GOSSAN => ([148, 64, 31], Grain::Clumped(28)),
        r::L_ARGILLIC_ROCK => ([214, 204, 178], Grain::Fine(10)),
        r::L_PROPYLITIC_ROCK => ([115, 135, 107], Grain::Fine(14)),
        r::L_CLINKER => ([158, 77, 51], Grain::Clumped(22)),
        r::L_GOLD_GRAVEL => ([158, 140, 97], Grain::Clumped(6)),
        r::L_TIN_GRAVEL => ([102, 84, 74], Grain::Clumped(8)),
        r::L_GARNET_SAND => ([140, 56, 64], Grain::Fine(10)),
        _ => ([255, 0, 255], Grain::Fine(0)), // magenta = missing
    };
    // Only water and ice are see-through (ADR-0027).
    let alpha = match layer {
        r::L_WATER => WATER_ALPHA,
        r::L_ICE => ICE_ALPHA,
        _ => 255,
    };
    // Cheap deterministic hash of a texel (or a clump, or a row) in -1..1.
    let hash = |x: u32, y: u32| {
        let h = x
            .wrapping_mul(73)
            .wrapping_add(y.wrapping_mul(151))
            .wrapping_add(layer.wrapping_mul(977));
        let h = (h ^ (h >> 7)).wrapping_mul(0x2C1B_3C6D) ^ (h >> 3);
        ((h >> 8) & 0x3F) as i32 - 32
    };
    let mut px = Vec::with_capacity((tile * tile * 4) as usize);
    for y in 0..tile {
        for x in 0..tile {
            let jitter = match grain {
                Grain::Fine(a) => hash(x, y) * a / 32,
                Grain::Clumped(a) => (hash(x / 2, y / 2) * a + hash(x, y) * 6) / 32,
                Grain::Banded(a) => (hash(0, y / 2) * a + hash(x, y) * 4) / 32,
            };
            let shade = |c: u8| -> u8 { (c as i32 + jitter).clamp(0, 255) as u8 };
            px.push(shade(base[0]));
            px.push(shade(base[1]));
            px.push(shade(base[2]));
            px.push(alpha);
        }
    }
    px
}

/// Water's colour and opacity (ADR-0011): about 60% opaque, so the seabed
/// shows through at every depth — one surface, one blend, near and far.
const WATER_RGB: [u8; 3] = [52, 96, 158];
const WATER_ALPHA: u8 = 150;

/// Ice's opacity (ADR-0027): a sheet you can see the water and the bed
/// through, but less clear than the water itself.
const ICE_ALPHA: u8 = 190;

/// Columns either side of the centre the full-res mask covers: as far as any
/// chunk can be resident, unload band included — the band is exactly where a
/// mask sized to the load radius missed overlap (M10 A1).
/// How far, in blocks, the LOD shader moves a point away from the camera
/// before asking whether full resolution draws its column (lod.wgsl's
/// `FULLRES_NUDGE`; a test keeps the two equal). Every LOD wall the camera
/// sees belongs to the cell behind it, so this puts a wall lying exactly on
/// the edge of full resolution in its own cell instead of leaving it to float
/// error — which discarded fragments of terrace steps there, showing sky
/// (2026-10-16). Large against interpolation error, small enough that at most
/// a sixteenth of a block of LOD draws inside full res, under its terrain.
/// Test-only: the shader carries the value; this copy exists to check it.
#[cfg(test)]
const FULLRES_NUDGE: f32 = 1.0 / 16.0;

const FULLRES_MASK_RADIUS: i64 = vox_core::MAX_RESIDENT_RADIUS;
// Checked at compile time: a mask short of the largest unload radius misses
// the band, and nothing else would notice.
const _: () = assert!(
    FULLRES_MASK_RADIUS
        >= vox_core::settings::ranges::LOAD_RADIUS.1 + vox_core::UNLOAD_MARGIN_CHUNKS
);
const FULLRES_MASK_SIDE: u32 = (2 * FULLRES_MASK_RADIUS + 1) as u32;
/// Byte offset of the mask placement (vec4 4) in the chunk uniform.
const FULLRES_MASK_UNIFORM_OFFSET: wgpu::BufferAddress = 4 * 16;
/// Where the climate map's placement starts in the sky uniform (vec4s 5-6).
const CLIMATE_UNIFORM_OFFSET: wgpu::BufferAddress = 5 * 16;

/// A world's climate map, as the renderer places it (`set_climate`).
#[derive(Clone, Copy, Debug)]
struct ClimatePlacement {
    size_x: i64,
    size_z: i64,
    lapse: f32,
}

/// One climate-map cell as a texel (M13, ADR-0018): sea-level temperature
/// linear over -50..50 °C in red, precipitation as the square root of its
/// share of 9 000 mm in green — fine where rain is scarce, where grass colour
/// changes fastest. climate.wgsl decodes it.
pub fn encode_climate(sea_level_c: f32, precip_mm: f32) -> [u8; 4] {
    let t = ((sea_level_c + 50.0) / 100.0).clamp(0.0, 1.0);
    let p = (precip_mm / 9_000.0).clamp(0.0, 1.0).sqrt();
    [(t * 255.0).round() as u8, (p * 255.0).round() as u8, 0, 255]
}

/// The climate map as a filterable texture, uploaded once.
fn climate_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    nx: u32,
    nz: u32,
    texels: &[u8],
) -> wgpu::TextureView {
    assert_eq!(texels.len(), (nx * nz * 4) as usize, "climate texels");
    let texture = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("climate map"),
            size: wgpu::Extent3d {
                width: nx,
                height: nz,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        texels,
    );
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

/// The group-3 bind group: sky uniform, full-res mask, climate and flow maps.
fn sky_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
    fullres_mask: &wgpu::TextureView,
    (climate, flow): (&wgpu::TextureView, &wgpu::TextureView),
    climate_sampler: &wgpu::Sampler,
    opaque_depth: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("sky bind group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(fullres_mask),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(climate),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(climate_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(flow),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(opaque_depth),
            },
        ],
    })
}

/// The fastest flow the map encodes, blocks per second (flow.wgsl's
/// `FLOW_MAX`, pinned by a test).
pub const FLOW_MAX: f32 = 4.0;

/// One flow-map cell as a texel (M14): the water's velocity, blocks per
/// second along x and z, each centred on 128 with ±127 for ±[`FLOW_MAX`].
/// flow.wgsl decodes it.
pub fn encode_flow(vx: f32, vz: f32) -> [u8; 2] {
    let e = |v: f32| (128.0 + (v / FLOW_MAX).clamp(-1.0, 1.0) * 127.0).round() as u8;
    [e(vx), e(vz)]
}

/// The flow map as a filterable texture, uploaded once.
fn flow_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    nx: u32,
    nz: u32,
    texels: &[u8],
) -> wgpu::TextureView {
    assert_eq!(texels.len(), (nx * nz * 2) as usize, "flow texels");
    let texture = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("flow map"),
            size: wgpu::Extent3d {
                width: nx,
                height: nz,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rg8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        texels,
    );
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

/// The mask's texels: 255 where `covered(cx, cz)`, row-major from the
/// corner column `(center.x - R, center.z - R)`.
fn fullres_mask_texels(center: ChunkPos, covered: impl Fn(i64, i64) -> bool) -> Vec<u8> {
    let r = FULLRES_MASK_RADIUS;
    let side = FULLRES_MASK_SIDE as usize;
    let mut texels = vec![0u8; side * side];
    for iz in 0..side {
        for ix in 0..side {
            if covered(center.x - r + ix as i64, center.z - r + iz as i64) {
                texels[ix + iz * side] = 255;
            }
        }
    }
    texels
}

/// Whether the mask built around `center` marks column `(cx, cz)` as drawn
/// at full resolution. False outside the mask, and before the first mask.
fn fullres_mask_covers(texels: &[u8], center: ChunkPos, cx: i64, cz: i64) -> bool {
    let (r, side) = (FULLRES_MASK_RADIUS, FULLRES_MASK_SIDE as i64);
    let (ix, iz) = (cx - center.x + r, cz - center.z + r);
    if !(0..side).contains(&ix) || !(0..side).contains(&iz) {
        return false;
    }
    texels
        .get((ix + iz * side) as usize)
        .is_some_and(|&t| t > 127)
}

/// Vec4 4 of the chunk uniform: the mask's corner relative to the render
/// origin, in blocks; the column size; the side in columns. Exact in f32 —
/// the corner is a few thousand blocks from the origin at most.
fn fullres_mask_placement(center: ChunkPos, render_origin: ChunkPos) -> [f32; 4] {
    let (r, s) = (FULLRES_MASK_RADIUS, CHUNK_SIZE as i64);
    [
        ((center.x - r - render_origin.x) * s) as f32,
        ((center.z - r - render_origin.z) * s) as f32,
        s as f32,
        FULLRES_MASK_SIDE as f32,
    ]
}

/// One `hole_census` variant: its name, its pinhole count and the first
/// few pinholes' pixel positions.
pub type CensusRow = (&'static str, usize, Vec<(u32, u32)>);

/// Which parts of the scene `render` draws — all of them, except while
/// `hole_census` leaves one out.
#[derive(Clone, Copy)]
struct DrawVariant {
    chunks: bool,
    lod_bias: bool,
    lod_cull: bool,
}

impl DrawVariant {
    const ALL: Self = Self {
        chunks: true,
        lod_bias: true,
        lod_cull: true,
    };
}

/// Pixels of the magenta debug sky (`set_debug_holes`) with at most one
/// magenta neighbour of four: holes a pixel or so wide, not the sky itself
/// or its edge. `rgba` is tightly packed rows.
pub fn pinholes(rgba: &[u8], width: u32, height: u32) -> Vec<(u32, u32)> {
    let (w, h) = (width as usize, height as usize);
    let magenta = |x: usize, y: usize| {
        let p = &rgba[(y * w + x) * 4..][..3];
        p[0] > 200 && p[1] < 60 && p[2] > 200
    };
    let mut out = Vec::new();
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            if magenta(x, y) {
                let near = [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
                    .iter()
                    .filter(|&&(a, b)| magenta(a, b))
                    .count();
                if near <= 1 {
                    out.push((x as u32, y as u32));
                }
            }
        }
    }
    out
}

fn request_device(adapter: &wgpu::Adapter) -> (wgpu::Device, wgpu::Queue) {
    pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            label: Some("main device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            memory_hints: wgpu::MemoryHints::Performance,
        },
        None,
    ))
    .expect("failed to acquire device")
}

/// The colour target of a headless renderer, sized and formatted like the
/// surface it stands in for.
fn create_offscreen(device: &wgpu::Device, config: &wgpu::SurfaceConfiguration) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("offscreen frame"),
        size: wgpu::Extent3d {
            width: config.width,
            height: config.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: config.format,
        usage: config.usage,
        view_formats: &[],
    })
}

/// The depth buffer, and the copy of it the water shaders read: each a
/// texture and its view.
fn create_depth_targets(
    device: &wgpu::Device,
    config: &wgpu::SurfaceConfiguration,
) -> (
    wgpu::Texture,
    wgpu::TextureView,
    wgpu::Texture,
    wgpu::TextureView,
) {
    let make = |label, usage| {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: config.width,
                height: config.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        (texture, view)
    };
    let (depth, depth_view) = make(
        "depth texture",
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
    );
    let (copy, copy_view) = make(
        "opaque depth copy",
        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
    );
    (depth, depth_view, copy, copy_view)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The census counts holes a pixel or so wide, never the sky: a lone
    /// magenta pixel and a two-pixel crack count, a 3x3 patch and the
    /// sky's edge do not.
    #[test]
    fn pinholes_are_lone_magenta_pixels() {
        let (w, h) = (12u32, 8u32);
        let mut px = vec![0u8; (w * h * 4) as usize];
        let mut paint = |x: u32, y: u32| {
            let i = ((y * w + x) * 4) as usize;
            px[i..i + 4].copy_from_slice(&[255, 0, 255, 255]);
        };
        for x in 0..w {
            paint(x, 0); // the sky along the top edge
            paint(x, 1);
        }
        paint(2, 5); // a pinhole
        paint(5, 4); // a two-pixel crack
        paint(5, 5);
        for y in 4..7 {
            for x in 8..11 {
                paint(x, y); // a 3x3 hole: not a speck
            }
        }
        let holes = pinholes(&px, w, h);
        assert_eq!(holes, vec![(5, 4), (2, 5), (5, 5)]);
    }

    const FOV: f32 = 1.2;
    const ASPECT: f32 = 16.0 / 9.0;
    const NEAR: f32 = 0.1;
    const FAR: f32 = 9000.0;

    /// Depth of a point `d` blocks straight ahead (camera at origin, looking
    /// down -Z, the right-handed convention).
    fn depth_at(d: f32) -> f32 {
        let c = perspective(FOV, ASPECT, NEAR, FAR) * Vec4::new(0.0, 0.0, -d, 1.0);
        c.z / c.w
    }

    #[test]
    fn projection_is_reversed_z() {
        assert!(
            (depth_at(NEAR) - 1.0).abs() < 1e-6,
            "near {}",
            depth_at(NEAR)
        );
        assert!(depth_at(FAR).abs() < 1e-6, "far {}", depth_at(FAR));
        // Nearer is GREATER, all the way out — what DEPTH_NEARER assumes.
        let mut previous = depth_at(NEAR);
        for d in [1.0, 10.0, 100.0, 1_000.0, 5_000.0, FAR] {
            let z = depth_at(d);
            assert!(z < previous, "depth not decreasing at {d}");
            previous = z;
        }
    }

    /// THE bug: standard-Z could not tell apart surfaces several blocks apart
    /// at the distances LOD draws, so skirts tied with the terrain beside them.
    /// Reversed-Z must separate a hundredth of a block at 8 km, and order it.
    #[test]
    fn distant_surfaces_are_resolved() {
        for d in [256.0f32, 1_000.0, 2_000.0, 4_000.0, 8_000.0] {
            let (a, b) = (depth_at(d), depth_at(d + 0.01));
            assert!(
                a > b,
                "at {d} blocks, 0.01 blocks of depth is lost ({a} vs {b})"
            );
        }
    }

    /// The same check against the old projection, to show what was lost —
    /// and that the test above would have caught it.
    #[test]
    fn standard_z_could_not_resolve_them() {
        let standard = Mat4::perspective_rh(FOV, ASPECT, NEAR, FAR);
        let z = |d: f32| {
            let c = standard * Vec4::new(0.0, 0.0, -d, 1.0);
            c.z / c.w
        };
        assert_eq!(
            z(4_000.0),
            z(4_001.0),
            "standard-Z separated 1 block at 4 km"
        );
    }

    // ---- Texture layers (ADR-0011) ----

    /// Every layer the registry names has a real tile — not the magenta
    /// placeholder, which is what a layer missing from `tile_pixels` gets.
    #[test]
    fn every_registry_layer_has_a_tile() {
        for layer in 0..vox_core::registry::DEFAULT_LAYER_COUNT {
            let px = tile_pixels(layer, 4);
            let magenta = px[0] > 200 && px[1] < 40 && px[2] > 200;
            assert!(!magenta, "layer {layer} has no tile");
        }
    }

    /// Only water and ice are see-through (ADR-0027): every other layer is
    /// drawn in an opaque pass, where a translucent texel would show the
    /// clear colour. Ice is less clear than water.
    #[test]
    fn only_water_and_ice_are_translucent() {
        use vox_core::registry::{DEFAULT_LAYER_COUNT, L_ICE, L_WATER};
        for layer in 0..DEFAULT_LAYER_COUNT {
            let alpha = tile_pixels(layer, 4)[3];
            if layer == L_WATER || layer == L_ICE {
                assert!(alpha < 255, "layer {layer} is opaque");
            } else {
                assert_eq!(alpha, 255, "layer {layer} is translucent");
            }
        }
        assert!(tile_pixels(L_ICE, 4)[3] > tile_pixels(L_WATER, 4)[3]);
    }

    // ---- Full-resolution column mask (M10 A1) ----

    /// `under_fullres` from lod.wgsl, transcribed: the column a render-relative
    /// point falls in, looked up in the texels. The Rust side and the shader
    /// must agree to the column, or LOD vanishes one column off from where
    /// full resolution actually is.
    fn shader_lookup(texels: &[u8], placement: [f32; 4], x: f32, z: f32) -> bool {
        lookup_column(texels, placement, x, z)
    }

    /// lod.wgsl's `under_fullres` as the LOD passes call it, with the camera:
    /// the point is first moved FULLRES_NUDGE blocks horizontally away from
    /// the camera, into the cell that owns a camera-facing wall.
    fn shader_lookup_from(
        texels: &[u8],
        placement: [f32; 4],
        x: f32,
        z: f32,
        camera: (f32, f32),
    ) -> bool {
        let (hx, hz) = (x - camera.0, z - camera.1);
        let len = hx.hypot(hz);
        let (nx, nz) = if len > 1e-3 {
            (x + hx / len * FULLRES_NUDGE, z + hz / len * FULLRES_NUDGE)
        } else {
            (x, z)
        };
        lookup_column(texels, placement, nx, nz)
    }

    fn lookup_column(texels: &[u8], placement: [f32; 4], x: f32, z: f32) -> bool {
        let side = placement[3] as i32;
        let cx = ((x - placement[0]) / placement[2]).floor() as i32;
        let cz = ((z - placement[1]) / placement[2]).floor() as i32;
        if !(0..side).contains(&cx) || !(0..side).contains(&cz) {
            return false;
        }
        texels[(cx + cz * side) as usize] > 127
    }

    /// The shader's nudge is the one the tests check.
    #[test]
    fn the_shader_nudges_by_fullres_nudge() {
        let line = format!("const FULLRES_NUDGE: f32 = {};", FULLRES_NUDGE);
        assert!(LOD_SHADER.contains(&line), "lod.wgsl lacks `{line}`");
    }

    /// THE white boxes (2026-10-16): where a terrace step rises outward
    /// across the edge of full resolution, the step's face exists only as an
    /// LOD wall — full res draws no face toward a chunk that will never load
    /// — and that wall lies exactly on the edge of the masked column. Judged
    /// at the fragment's own position, float error sends some fragments into
    /// the masked column; they are discarded, nothing is behind them, and the
    /// sky shows through the step. Judged in the cell that owns the wall —
    /// the one behind it, away from the camera — none is.
    #[test]
    fn a_wall_on_the_full_res_edge_is_judged_by_the_cell_behind_it() {
        let s = CHUNK_SIZE as f32;
        let center = ChunkPos::new(0, 0, 0);
        // Full resolution draws column (0, 0); the step rises at its +X edge.
        let texels = fullres_mask_texels(center, |cx, cz| (cx, cz) == (0, 0));
        let placement = fullres_mask_placement(center, center);
        let camera = (10.0, 16.0); // inside the full-res column, facing +X
        for err in [-1e-4f32, -1e-3, 0.0, 1e-4] {
            let x = s + err; // on the boundary plane, give or take rounding
            for z in [1.0, 16.0, 31.0] {
                assert!(
                    !shader_lookup_from(&texels, placement, x, z, camera),
                    "a wall fragment at x = {x} on the edge was discarded"
                );
            }
        }
        // The nudge must not let LOD into the column it guards: anything more
        // than the nudge inside is still masked.
        for x in [s - 2.0 * FULLRES_NUDGE, 16.0, 1.0] {
            assert!(shader_lookup_from(&texels, placement, x, 16.0, camera));
        }
    }

    /// Every point of a covered column is found covered, and every point of
    /// its neighbours is not — including negative columns and a mask centre
    /// away from the render origin.
    #[test]
    fn the_mask_and_the_shader_agree_on_every_column() {
        let s = CHUNK_SIZE as i64;
        for (center, origin) in [
            (ChunkPos::new(0, 0, 0), ChunkPos::new(0, 0, 0)),
            (ChunkPos::new(-7, 3, 12), ChunkPos::new(-7, 3, 12)),
            (ChunkPos::new(5, 0, -2), ChunkPos::new(4, 0, -3)),
        ] {
            let target = (center.x + 2, center.z - 3);
            let texels = fullres_mask_texels(center, |cx, cz| (cx, cz) == target);
            let placement = fullres_mask_placement(center, origin);
            for cz in center.z - 4..=center.z + 4 {
                for cx in center.x - 4..=center.x + 4 {
                    // Corners and middle of the column, render-relative.
                    for (ox, oz) in [
                        (0.01, 0.01),
                        (s as f32 - 0.01, 16.0),
                        (16.0, s as f32 - 0.01),
                    ] {
                        let x = ((cx - origin.x) * s) as f32 + ox;
                        let z = ((cz - origin.z) * s) as f32 + oz;
                        assert_eq!(
                            shader_lookup(&texels, placement, x, z),
                            (cx, cz) == target,
                            "column ({cx}, {cz}), centre {center:?}, origin {origin:?}"
                        );
                    }
                }
            }
        }
    }

    /// The transparent pass's lookup agrees with the texels: exactly the
    /// covered columns, nothing outside the mask, nothing before the first.
    #[test]
    fn the_transparent_pass_sees_exactly_the_covered_columns() {
        let center = ChunkPos::new(-3, 0, 9);
        let covered = |cx: i64, cz: i64| (cx + cz).rem_euclid(3) == 0;
        let texels = fullres_mask_texels(center, covered);
        let r = FULLRES_MASK_RADIUS;
        for cz in center.z - r - 2..=center.z + r + 2 {
            for cx in center.x - r - 2..=center.x + r + 2 {
                let inside = (cx - center.x).abs() <= r && (cz - center.z).abs() <= r;
                assert_eq!(
                    fullres_mask_covers(&texels, center, cx, cz),
                    inside && covered(cx, cz),
                    "column ({cx}, {cz})"
                );
            }
        }
        assert!(!fullres_mask_covers(&[], center, center.x, center.z));
    }

    /// Outside the mask nothing is covered: the shader must not wrap or clamp
    /// into it.
    #[test]
    fn beyond_the_mask_nothing_is_covered() {
        let texels = fullres_mask_texels(ChunkPos::new(0, 0, 0), |_, _| true);
        let placement = fullres_mask_placement(ChunkPos::new(0, 0, 0), ChunkPos::new(0, 0, 0));
        let edge = ((FULLRES_MASK_RADIUS + 1) * CHUNK_SIZE as i64) as f32;
        assert!(shader_lookup(&texels, placement, 0.0, 0.0));
        assert!(!shader_lookup(&texels, placement, edge + 1.0, 0.0));
        assert!(!shader_lookup(&texels, placement, 0.0, -edge - 1.0));
    }

    fn frustum() -> Frustum {
        let view = Mat4::look_to_rh(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y);
        Frustum::from_view_proj(perspective(FOV, ASPECT, NEAR, FAR) * view)
    }

    fn cube(center: Vec3) -> (Vec3, Vec3) {
        (center - Vec3::splat(0.5), center + Vec3::splat(0.5))
    }

    // ---- Curvature (ADR-0015) ----

    /// Every shader the renderer creates parses and validates — the composed
    /// terrain shaders above all, since curvature.wgsl is only valid once
    /// appended. A WGSL error otherwise surfaces as a panic at startup on the
    /// owner's machine (docs/notes/clippy-lints.md).
    #[test]
    fn every_shader_validates() {
        use wgpu::naga;
        for (name, src) in [
            ("terrain", TERRAIN_SHADER),
            ("lod", LOD_SHADER),
            ("sky", include_str!("sky.wgsl")),
            ("highlight", include_str!("highlight.wgsl")),
        ] {
            let module = naga::front::wgsl::parse_str(src)
                .unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(src)));
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        }
    }

    /// The climate map's texels read back, through climate.wgsl's decoding,
    /// as the climate they encode (M13, ADR-0018).
    #[test]
    fn climate_texels_round_trip_as_the_shader_decodes_them() {
        for (t, p) in [
            (-45.0f32, 0.0f32),
            (-3.0, 120.0),
            (12.0, 900.0),
            (27.0, 2_500.0),
            (30.0, 8_800.0),
        ] {
            let [r, g, _, _] = encode_climate(t, p);
            // climate.wgsl: r * 100 - 50, g² * 9000.
            let (rt, rp) = (
                f32::from(r) / 255.0 * 100.0 - 50.0,
                (f32::from(g) / 255.0).powi(2) * 9_000.0,
            );
            assert!((rt - t).abs() < 0.25, "{t} °C read back as {rt}");
            assert!((rp - p).abs() < 0.02 * p + 40.0, "{p} mm read back as {rp}");
        }
    }

    /// climate.wgsl's constants are copies; pin them to their sources. The
    /// grass layers are the registry's, and the tint is relative to the
    /// grass tile's own colour — so mild, wet grass looks as it did before
    /// biomes, and only climate moves it.
    #[test]
    fn climate_shader_constants_match_their_sources() {
        use vox_core::registry::{L_GRASS_SIDE, L_GRASS_TOP};
        let shader = include_str!("climate.wgsl");
        assert!(shader.contains(&format!("const GRASS_TOP_LAYER: u32 = {L_GRASS_TOP}u;")));
        assert!(shader.contains(&format!("const GRASS_SIDE_LAYER: u32 = {L_GRASS_SIDE}u;")));
        let tile = tile_pixels(L_GRASS_TOP, 1);
        // The tile's base colour, before its per-texel grain: average a
        // large tile so the grain cancels.
        let big = tile_pixels(L_GRASS_TOP, 64);
        let mean: Vec<f32> = (0..3)
            .map(|c| {
                big.chunks_exact(4).map(|px| f32::from(px[c])).sum::<f32>() / (64.0 * 64.0) / 255.0
            })
            .collect();
        let reference = [0.3137f32, 0.5882, 0.2510];
        assert!(shader.contains("vec3<f32>(0.3137, 0.5882, 0.2510)"));
        for c in 0..3 {
            assert!(
                (mean[c] - reference[c]).abs() < 0.02,
                "grass tile {mean:?} vs {reference:?}"
            );
        }
        assert_eq!(tile.len(), 4);
    }

    /// flow.wgsl's mirrored constants (M14), pinned to their sources, and
    /// both water shaders drift their water through it: a river must move
    /// the same near and far.
    #[test]
    fn flow_shader_matches_its_sources_and_both_passes_use_it() {
        let shader = include_str!("flow.wgsl");
        assert!(shader.contains(&format!(
            "const WATER_LAYER: u32 = {}u;",
            vox_core::registry::L_WATER
        )));
        assert!(shader.contains(&format!("const FLOW_MAX: f32 = {FLOW_MAX:.1};")));
        for (name, src) in [("shader.wgsl", TERRAIN_SHADER), ("lod.wgsl", LOD_SHADER)] {
            assert_eq!(src.matches("fn water_sample(").count(), 1, "{name}");
            assert_eq!(src.matches("water_sample(in.layer").count(), 1, "{name}");
            // Ice's top absorbs by the water under it, near and far alike
            // (ADR-0027): it is the only surface drawn over frozen water.
            assert_eq!(src.matches("fn looks_into_water(").count(), 1, "{name}");
            assert_eq!(
                src.matches("looks_into_water(in.layer").count(),
                1,
                "{name}"
            );
            assert_eq!(
                src.matches("seen_into_water(c, in.layer").count(),
                1,
                "{name}"
            );
        }
        assert!(shader.contains(&format!(
            "const ICE_LAYER: u32 = {}u;",
            vox_core::registry::L_ICE
        )));
    }

    /// The flow map's texels decode, as flow.wgsl decodes them, to the
    /// velocity they encode, within a texel's step; still water is exactly
    /// still.
    #[test]
    fn flow_texels_round_trip_as_the_shader_decodes_them() {
        let decode = |b: u8| (f32::from(b) - 128.0) / 127.0 * FLOW_MAX;
        assert_eq!(encode_flow(0.0, 0.0), [128, 128]);
        assert_eq!(decode(128), 0.0);
        for v in [-4.0f32, -2.5, -0.3, 0.05, 1.0, 3.9] {
            let [x, z] = encode_flow(v, -v);
            assert!((decode(x) - v).abs() <= FLOW_MAX / 127.0, "{v}");
            assert!((decode(z) + v).abs() <= FLOW_MAX / 127.0, "{v}");
        }
        assert_eq!(encode_flow(99.0, -99.0), [255, 1], "clamped");
    }

    /// Full resolution and LOD must curve identically and see through the
    /// same air, or the boundary between them shows: both carry the one
    /// appended curvature and atmosphere, neither has its own, and both use
    /// them.
    #[test]
    fn both_terrain_shaders_share_curvature_and_atmosphere() {
        // And biome colour (climate.wgsl, M13): grass the same near and far;
        // and flowing water (flow.wgsl, M14).
        let shared = format!(
            "{}{}{}{}",
            include_str!("curvature.wgsl"),
            include_str!("atmosphere.wgsl"),
            include_str!("climate.wgsl"),
            include_str!("flow.wgsl")
        );
        for (name, own, composed) in [
            ("terrain", include_str!("shader.wgsl"), TERRAIN_SHADER),
            ("lod", include_str!("lod.wgsl"), LOD_SHADER),
        ] {
            assert!(composed.ends_with(&shared), "{name}");
            assert!(!own.contains("fn curve("), "{name} defines its own curve");
            assert!(
                !own.contains("fn atmosphere("),
                "{name} defines its own air"
            );
            assert!(
                !own.contains("fog_range.x"),
                "{name} still fogs on its own instead of through atmosphere()"
            );
            assert!(
                own.contains("camera.view_proj * vec4<f32>(curve(world_rel), 1.0)"),
                "{name} does not draw through curve()"
            );
            assert!(
                own.contains("return atmosphere(color, in.world_rel);"),
                "{name} does not light through atmosphere()"
            );
        }
    }

    /// A camera at `eye` looking along -Z, pitched down by `pitch` radians,
    /// seeing out to 100 km.
    fn far_frustum(eye: Vec3, pitch: f32) -> Frustum {
        let dir = Vec3::new(0.0, -pitch.sin(), -pitch.cos());
        let view = Mat4::look_to_rh(eye, dir, Vec3::Y);
        Frustum::from_view_proj(perspective(FOV, ASPECT, NEAR, 100_000.0) * view)
    }

    fn k() -> f32 {
        vox_core::curvature_coefficient() as f32
    }

    /// Looking down from altitude, terrain 60 km out lies above the frustum's
    /// top plane on the flat world but curves down into view. Culling the
    /// flat box would delete what the shader draws.
    #[test]
    fn terrain_that_curves_into_view_is_kept() {
        let eye = Vec3::new(0.0, 2000.0, 0.0);
        let f = far_frustum(eye, 0.8);
        let (lo, hi) = (
            Vec3::new(-100.0, -10_000.0, -60_100.0),
            Vec3::new(100.0, -9_950.0, -59_900.0),
        );
        assert!(
            lod_node_culled(&f, lo, hi, eye, 0.0, 0.0),
            "flat: above the view"
        );
        assert!(
            !lod_node_culled(&f, lo, hi, eye, k(), 0.0),
            "curved: in view"
        );
    }

    /// From standing height, low ground 20 km out is below the horizon with
    /// curvature on, and drawn without it.
    #[test]
    fn low_ground_beyond_the_horizon_is_culled() {
        let eye = Vec3::new(0.0, 1.62, 0.0);
        let f = far_frustum(eye, 0.0);
        let (lo, hi) = (
            Vec3::new(-50.0, 0.0, -20_050.0),
            Vec3::new(50.0, 5.0, -19_950.0),
        );
        assert!(lod_node_culled(&f, lo, hi, eye, k(), 0.0));
        assert!(!lod_node_culled(&f, lo, hi, eye, 0.0, 0.0));
        // A mountain at the same distance stands above the horizon.
        let peak = Vec3::new(50.0, 600.0, -19_950.0);
        assert!(!lod_node_culled(&f, lo, peak, eye, k(), 0.0));
    }

    #[test]
    fn frustum_keeps_what_is_in_front() {
        let f = frustum();
        for d in [1.0, 100.0, 5_000.0, FAR - 10.0] {
            let (lo, hi) = cube(Vec3::new(0.0, 0.0, -d));
            assert!(f.intersects_aabb(lo, hi), "culled a box {d} ahead");
        }
    }

    /// Both depth planes bound the frustum. The old extraction used OpenGL's
    /// -w..w range, so its "near" plane sat behind the camera and culled too
    /// little; under reversed-Z it would also have lost the far plane.
    #[test]
    fn frustum_culls_behind_and_beyond() {
        let f = frustum();
        let (lo, hi) = cube(Vec3::new(0.0, 0.0, 5.0));
        assert!(!f.intersects_aabb(lo, hi), "kept a box behind the camera");
        let (lo, hi) = cube(Vec3::new(0.0, 0.0, -(FAR + 100.0)));
        assert!(
            !f.intersects_aabb(lo, hi),
            "kept a box beyond the far plane"
        );
        let (lo, hi) = cube(Vec3::new(5_000.0, 0.0, -10.0));
        assert!(!f.intersects_aabb(lo, hi), "kept a box far off to the side");
    }
}
