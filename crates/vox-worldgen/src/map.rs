//! Headless world maps (M13 task 0): the whole planet as images, so climate
//! and biomes can be reviewed in one picture before anyone walks on them.
//!
//! `cargo test -p vox-worldgen --release world_map -- --ignored --nocapture`
//! writes PNGs to `target/world-map/` (or `$WORLD_MAP_DIR`). Env:
//! `WORLD_MAP_SEED` (hex or decimal), `WORLD_MAP_SIZE` (blocks, a multiple of
//! 8 192), `WORLD_MAP_PX` (pixels across, default 800).
//!
//! Test-only: nothing here ships in the game. The PNG writer is a few dozen
//! lines rather than a dependency — images are written uncompressed
//! ("stored" deflate blocks), which every viewer reads.

use std::io::Write;
use std::path::Path;

use crate::biome::Biome;

/// Write an 8-bit RGB image as a PNG.
pub(crate) fn write_png(path: &Path, w: u32, h: u32, rgb: &[u8]) -> std::io::Result<()> {
    assert_eq!(rgb.len(), (w * h * 3) as usize, "image size");
    let mut raw = Vec::with_capacity(((w * 3 + 1) * h) as usize);
    for row in rgb.chunks_exact((w * 3) as usize) {
        raw.push(0); // filter: none
        raw.extend_from_slice(row);
    }
    // zlib stream of stored (uncompressed) deflate blocks.
    let mut z = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65_535).peekable();
    while let Some(b) = blocks.next() {
        z.push(u8::from(blocks.peek().is_none()));
        let len = b.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(b);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit, truecolour, no interlace

    let mut f = std::fs::File::create(path)?;
    f.write_all(b"\x89PNG\r\n\x1a\n")?;
    for (kind, data) in [(b"IHDR", &ihdr), (b"IDAT", &z), (b"IEND", &Vec::new())] {
        f.write_all(&(data.len() as u32).to_be_bytes())?;
        let mut chunk = kind.to_vec();
        chunk.extend_from_slice(data);
        f.write_all(&chunk)?;
        f.write_all(&crc32(&chunk).to_be_bytes())?;
    }
    Ok(())
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &d in data {
        a = (a + u32::from(d)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &d in data {
        c ^= u32::from(d);
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

/// Linear blend between colour stops `(value, rgb)`, sorted by value.
pub(crate) fn ramp(stops: &[(f32, [u8; 3])], v: f32) -> [u8; 3] {
    let (first, last) = (stops[0], stops[stops.len() - 1]);
    if v <= first.0 {
        return first.1;
    }
    if v >= last.0 {
        return last.1;
    }
    let i = stops.iter().position(|s| s.0 > v).unwrap();
    let (a, b) = (stops[i - 1], stops[i]);
    let t = (v - a.0) / (b.0 - a.0);
    std::array::from_fn(|k| (f32::from(a.1[k]) + (f32::from(b.1[k]) - f32::from(a.1[k])) * t) as u8)
}

/// Elevation colours: deep blue to shelf cyan below sea level, lowland green
/// through brown to white above.
pub(crate) fn elevation_colour(h: i64) -> [u8; 3] {
    ramp(
        &[
            (-900.0, [8, 20, 60]),
            (-260.0, [20, 52, 120]),
            (-20.0, [60, 120, 190]),
            (-1.0, [110, 170, 215]),
            (0.0, [70, 140, 70]),
            (120.0, [120, 160, 80]),
            (350.0, [170, 150, 90]),
            (700.0, [140, 110, 80]),
            (1_000.0, [200, 200, 200]),
            (1_300.0, [255, 255, 255]),
        ],
        h as f32,
    )
}

/// Discharge from which the rivers map draws a river, m³/s.
const RIVER_FROM_M3S: f32 = 0.5;

/// A colour per biome, chosen to read like an atlas: greens for forest,
/// yellows and tans for grass and dry land, white for ice, blues for sea.
pub(crate) fn biome_colour(b: Biome) -> [u8; 3] {
    match b {
        Biome::TropicalRainforest => [18, 100, 32],
        Biome::TropicalDryForest => [92, 130, 40],
        Biome::Savanna => [190, 180, 80],
        Biome::HotDesert => [235, 205, 140],
        Biome::HotSteppe => [210, 175, 110],
        Biome::Mediterranean => [150, 160, 90],
        Biome::TemperateGrassland => [175, 200, 110],
        Biome::ColdDesert => [190, 180, 160],
        Biome::TemperateForest => [60, 140, 60],
        Biome::TemperateRainforest => [30, 110, 90],
        Biome::BorealForest => [40, 90, 70],
        Biome::Tundra => [150, 150, 120],
        Biome::IceSheet => [245, 250, 255],
        Biome::AlpineMeadow => [140, 170, 120],
        Biome::AlpineRock => [170, 165, 160],
        Biome::Badlands => [190, 100, 50],
        Biome::SandBeach => [245, 230, 170],
        Biome::ShingleBeach => [150, 145, 135],
        Biome::RockyCoast => [110, 105, 100],
        Biome::WarmShallowSea => [60, 170, 200],
        Biome::TemperateSea => [50, 110, 170],
        Biome::PolarSea => [170, 200, 225],
        Biome::DeepOcean => [20, 40, 100],
        Biome::River => [40, 90, 220],
        Biome::Lake => [90, 200, 230],
        Biome::SaltLake => [250, 245, 235],
        Biome::Floodplain => [140, 190, 70],
        Biome::Marsh => [110, 150, 110],
        Biome::Swamp => [70, 100, 60],
        Biome::Bog => [120, 95, 70],
        Biome::Delta => [200, 170, 120],
        Biome::MangroveCoast => [60, 120, 80],
    }
}

/// Mean annual temperature colours, °C: ice white through blue, green at
/// temperate, to red in the hot tropics.
pub(crate) fn temperature_colour(c: f32) -> [u8; 3] {
    ramp(
        &[
            (-30.0, [255, 255, 255]),
            (-10.0, [150, 180, 255]),
            (0.0, [60, 90, 220]),
            (8.0, [60, 170, 200]),
            (15.0, [90, 190, 90]),
            (21.0, [230, 210, 70]),
            (27.0, [220, 70, 40]),
        ],
        c,
    )
}

/// Annual precipitation colours, mm/yr: desert sand to forest green to deep
/// blue.
pub(crate) fn precipitation_colour(mm: f32) -> [u8; 3] {
    ramp(
        &[
            (0.0, [150, 90, 40]),
            (150.0, [230, 200, 120]),
            (400.0, [210, 220, 120]),
            (800.0, [100, 180, 80]),
            (1_500.0, [30, 120, 60]),
            (2_500.0, [30, 90, 160]),
            (5_000.0, [40, 20, 120]),
        ],
        mm,
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::Generator;
    use crate::climate::{ClimateMap, temperature_at};
    use crate::drainage::Cover;
    use vox_core::WorldShape;

    #[test]
    fn checksums_match_their_definitions() {
        // Standard check values for "123456789".
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(adler32(b"123456789"), 0x091E_01DE);
    }

    #[test]
    fn ramps_hit_their_stops_and_clamp() {
        let r = [(0.0, [0, 0, 0]), (10.0, [100, 200, 50])];
        assert_eq!(ramp(&r, -5.0), [0, 0, 0]);
        assert_eq!(ramp(&r, 5.0), [50, 100, 25]);
        assert_eq!(ramp(&r, 99.0), [100, 200, 50]);
    }

    /// Which world to map, from the environment.
    pub(crate) fn map_world() -> (Generator, u32, std::path::PathBuf) {
        let seed = std::env::var("WORLD_MAP_SEED")
            .ok()
            .and_then(|s| {
                let s = s.trim();
                match s.strip_prefix("0x") {
                    Some(hex) => u64::from_str_radix(hex, 16).ok(),
                    None => s.parse().ok(),
                }
            })
            .unwrap_or(0x7e22ac0de);
        let size = std::env::var("WORLD_MAP_SIZE")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(WorldShape::DEFAULT.size_x());
        let shape = WorldShape::new(size, size).expect("a legal world size");
        let px = std::env::var("WORLD_MAP_PX")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(800);
        let dir = std::env::var("WORLD_MAP_DIR").map_or_else(
            |_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/world-map"),
            Into::into,
        );
        std::fs::create_dir_all(&dir).unwrap();
        (Generator::new(seed, shape), px, dir)
    }

    /// The planet's elevation, one pixel per `size / px` blocks, with the
    /// equators, tropics and polar circles marked: the picture every later
    /// map is read against.
    #[test]
    #[ignore]
    fn world_map() {
        let (g, px, dir) = map_world();
        let shape = g.shape();
        let step = shape.size_x() as f64 / f64::from(px);
        let mut rgb = vec![0u8; (px * px * 3) as usize];
        for j in 0..px {
            let z = (f64::from(j) * step) as i64;
            let lat = shape.latitude_degrees(z).abs();
            // Equator, tropics (23.4°), polar circles (66.6°).
            let line = [0.0, 23.4, 66.6].iter().any(|&l| {
                let next = shape
                    .latitude_degrees(((f64::from(j) + 1.0) * step) as i64)
                    .abs();
                (lat - l) * (next - l) <= 0.0
            });
            for i in 0..px {
                let x = (f64::from(i) * step) as i64;
                let c = if line && i % 4 < 2 {
                    [0, 0, 0]
                } else {
                    elevation_colour(g.surface_height(x, z))
                };
                let at = ((j * px + i) * 3) as usize;
                rgb[at..at + 3].copy_from_slice(&c);
            }
        }
        let path = dir.join(format!("elevation-{:x}-{}.png", g.seed(), shape.size_x()));
        write_png(&path, px, px, &rgb).unwrap();
        println!("wrote {}", path.display());

        // Climate (stage 1), then per pixel: temperature at the column's own
        // height, and precipitation.
        let t = std::time::Instant::now();
        let climate = ClimateMap::build(g.elevation(), shape);
        println!(
            "climate map: {:?} cells of {:.0} blocks, built in {:.0} ms",
            climate.cells(),
            climate.cell_blocks().0,
            t.elapsed().as_secs_f64() * 1000.0
        );
        let (mut temp, mut rain) = (rgb.clone(), rgb.clone());
        for j in 0..px {
            let z = (f64::from(j) * step) as i64;
            for i in 0..px {
                let x = (f64::from(i) * step) as i64;
                let h = g.surface_height(x, z);
                let at = ((j * px + i) * 3) as usize;
                let sea = h <= 0;
                let tc = temperature_at(climate.sea_level_temperature(x, z), h);
                let mut c = temperature_colour(tc);
                let mut r = precipitation_colour(climate.precipitation(x, z));
                if sea {
                    // The sea, dimmed, so the land reads first.
                    c = c.map(|v| v / 2);
                    r = r.map(|v| v / 2);
                }
                if rgb[at..at + 3] == [0, 0, 0] {
                    (c, r) = ([0, 0, 0], [0, 0, 0]); // latitude lines
                }
                temp[at..at + 3].copy_from_slice(&c);
                rain[at..at + 3].copy_from_slice(&r);
            }
        }
        // Land shares by climate, beside Earth's (land excluding Antarctica
        // and Greenland's ice for the rain bins).
        let (mut n, mut p_bins, mut t_bins) = (0u32, [0u32; 5], [0u32; 5]);
        for j in 0..px {
            let z = (f64::from(j) * step) as i64;
            for i in 0..px {
                let x = (f64::from(i) * step) as i64;
                let h = g.surface_height(x, z);
                if h <= 0 {
                    continue;
                }
                n += 1;
                let p = climate.precipitation(x, z);
                p_bins[[250.0, 500.0, 1_000.0, 2_000.0]
                    .iter()
                    .filter(|&&b| p >= b)
                    .count()] += 1;
                let t = temperature_at(climate.sea_level_temperature(x, z), h);
                t_bins[[-3.0, 5.0, 15.0, 22.0].iter().filter(|&&b| t >= b).count()] += 1;
            }
        }
        // Mean land precipitation per 10° of latitude (both hemispheres).
        let mut bands = [(0.0f64, 0u32); 9];
        for j in 0..px {
            let z = (f64::from(j) * step) as i64;
            let b = ((shape.latitude_degrees(z).abs() / 10.0) as usize).min(8);
            for i in 0..px {
                let x = (f64::from(i) * step) as i64;
                if g.surface_height(x, z) > 0 {
                    bands[b].0 += f64::from(climate.precipitation(x, z));
                    bands[b].1 += 1;
                }
            }
        }
        let means: Vec<u32> = bands
            .iter()
            .map(|&(sum, k)| {
                if k > 0 {
                    (sum / f64::from(k)) as u32
                } else {
                    0
                }
            })
            .collect();
        println!("mean land mm/yr by 10° band from the equator: {means:?}");
        let pct = |b: &[u32; 5]| b.map(|v| (100.0 * v as f64 / n as f64).round() as u32);
        println!(
            "land precipitation % <250 / 250-500 / 500-1000 / 1000-2000 / >2000: {:?} (Earth ~19/16/27/23/15)",
            pct(&p_bins)
        );
        println!(
            "land temperature % <-3 / -3..5 / 5..15 / 15..22 / >22 C: {:?}",
            pct(&t_bins)
        );
        // Biomes, from the generator's own classification.
        let mut biomes = rgb.clone();
        let mut counts = [0u32; Biome::ALL.len()];
        let mut land = 0u32;
        for j in 0..px {
            let z = (f64::from(j) * step) as i64;
            for i in 0..px {
                let x = (f64::from(i) * step) as i64;
                let col = g.column(x, z);
                counts[col.biome as usize] += 1;
                land += u32::from(!col.biome.is_sea());
                let at = ((j * px + i) * 3) as usize;
                if rgb[at..at + 3] != [0, 0, 0] {
                    biomes[at..at + 3].copy_from_slice(&biome_colour(col.biome));
                }
            }
        }
        let total = px * px;
        for b in Biome::ALL {
            let n = counts[b as usize];
            let of = if b.is_sea() { total } else { land };
            println!(
                "  {:<22} {:>5.1}% of {}",
                b.name(),
                100.0 * f64::from(n) / f64::from(of),
                if b.is_sea() { "the world" } else { "land" }
            );
        }
        // Drainage (M14): rivers by discharge and lakes, at the network's
        // own resolution, over the elevation.
        let t = std::time::Instant::now();
        let _ = g.process_map();
        let drainage = crate::drainage::DrainageMap::build_on(
            g.elevation(),
            |x, z| {
                let p = g.processes(x, z);
                (g.landformed(x, z).1.height, p.flood, p.ice)
            },
            |x, z, top| g.erosion_rock(x, z, top),
            &climate,
            shape,
        );
        println!(
            "drainage: {:?}, built in {:.0} ms",
            drainage,
            t.elapsed().as_secs_f64() * 1000.0
        );
        let (dx, dz) = drainage.cells();
        let endorheic = drainage.endorheic();
        let mut rivers = vec![0u8; dx * dz * 3];
        let (mut land_cells, mut biggest) = (0u32, 0.0f32);
        let (mut lake_cells, mut salt_cells, mut closed_cells) = (0u32, 0u32, 0u32);
        for j in 0..dz {
            for i in 0..dx {
                let (h, _, q, _) = drainage.cell(i, j);
                let sea = drainage.is_sea(i, j);
                // Inland pits below sea level are land: draw them as lowland.
                let mut c = elevation_colour(i64::from(if sea { h } else { h.max(1) }));
                if !sea {
                    land_cells += 1;
                    biggest = biggest.max(q);
                    if endorheic[j * dx + i] {
                        // Land draining to a closed basin: tinted sand.
                        closed_cells += 1;
                        c = ramp(&[(0.0, c), (1.0, [220, 190, 120])], 0.45);
                    }
                    match drainage.cover(i, j) {
                        Cover::Lake => {
                            lake_cells += 1;
                            c = [90, 200, 230];
                        }
                        Cover::SaltLake => {
                            lake_cells += 1;
                            salt_cells += 1;
                            c = [60, 170, 160];
                        }
                        Cover::SaltFlat => {
                            salt_cells += 1;
                            c = [245, 240, 225];
                        }
                        _ if q >= RIVER_FROM_M3S => {
                            // Brighter and bluer with discharge, log scale.
                            let k = ((q / RIVER_FROM_M3S).log10() / 3.0).clamp(0.0, 1.0);
                            c = ramp(&[(0.0, [70, 120, 200]), (1.0, [10, 30, 140])], k);
                        }
                        _ => {}
                    }
                }
                let at = (j * dx + i) * 3;
                rivers[at..at + 3].copy_from_slice(&c);
            }
        }
        // Valleys (task 2): the eroded ground, hill-shaded so valleys read,
        // and how deep erosion cut.
        let mut valleys = vec![0u8; dx * dz * 3];
        let (mut deepest, mut cut10, mut cut50) = (0.0f32, 0u32, 0u32);
        for j in 0..dz {
            for i in 0..dx {
                let h = |di: isize, dj: isize| {
                    let ii = (i as isize + di).rem_euclid(dx as isize) as usize;
                    let jj = (j as isize + dj).rem_euclid(dz as isize) as usize;
                    drainage.cell(ii, jj).0 as f32
                };
                let (here, cut) = (drainage.cell(i, j).0, drainage.erosion(i, j));
                if !drainage.is_sea(i, j) {
                    deepest = deepest.min(cut);
                    cut10 += u32::from(cut <= -10.0);
                    cut50 += u32::from(cut <= -50.0);
                }
                let shade = (1.0 + (h(-1, -1) - h(1, 1)) / 60.0).clamp(0.45, 1.5);
                let c = elevation_colour(i64::from(if drainage.is_sea(i, j) {
                    here
                } else {
                    here.max(1)
                }));
                let at = (j * dx + i) * 3;
                for k in 0..3 {
                    valleys[at + k] = (f32::from(c[k]) * shade).min(255.0) as u8;
                }
            }
        }
        let path = dir.join(format!("valleys-{:x}-{}.png", g.seed(), shape.size_x()));
        write_png(&path, dx as u32, dz as u32, &valleys).unwrap();
        let share = |k: u32| 100.0 * f64::from(k) / f64::from(land_cells);
        println!(
            "erosion: deepest cut {:.0} blocks; {:.1}% of land cut 10+ blocks, {:.1}% 50+",
            -deepest,
            share(cut10),
            share(cut50)
        );
        println!(
            "lakes cover {:.1}% of land, salt lakes and flats {:.1}%; {:.1}% of land drains to closed basins; the largest discharge is {:.1} m³/s",
            share(lake_cells),
            share(salt_cells),
            share(closed_cells),
            biggest
        );
        let path = dir.join(format!("rivers-{:x}-{}.png", g.seed(), shape.size_x()));
        write_png(&path, dx as u32, dz as u32, &rivers).unwrap();
        println!("wrote {}", path.display());

        for (name, img) in [
            ("temperature", &temp),
            ("precipitation", &rain),
            ("biomes", &biomes),
        ] {
            let path = dir.join(format!("{name}-{:x}-{}.png", g.seed(), shape.size_x()));
            write_png(&path, px, px, img).unwrap();
            println!("wrote {}", path.display());
        }
        process_layers(&g, px, &dir);
    }

    /// Only the landform-process layers (M15 task 1):
    /// `cargo test -p vox-worldgen --release process_map -- --ignored
    /// --nocapture`, with the same environment as [`world_map`].
    #[test]
    #[ignore]
    fn process_map() {
        let (g, px, dir) = map_world();
        process_layers(&g, px, &dir);
    }

    /// The landform processes (M15, `docs/landforms.md`), as two images over
    /// the hill-shaded ground: `processes-*` the four climate processes
    /// (wind sand-yellow, flash flood rust, weathering violet, rain green,
    /// each by its weight), and `ice-age-*` where ice lay in the last ice
    /// age (cyan) against where it lies today (white: M13's ice sheet and
    /// permanent snow). Prints each process's share of land, and the
    /// glaciated share per 10° band.
    fn process_layers(g: &Generator, px: u32, dir: &Path) {
        let shape = g.shape();
        let step = shape.size_x() as f64 / f64::from(px);
        let _ = g.climate();
        let t = std::time::Instant::now();
        let _ = g.process_map();
        println!(
            "process map: built in {:.0} ms",
            t.elapsed().as_secs_f64() * 1000.0
        );
        const COLOURS: [[u8; 3]; 4] = [
            [240, 200, 80], // wind
            [205, 85, 40],  // flash flood
            [160, 80, 210], // weathering
            [40, 165, 60],  // rain
        ];
        let n = (px * px) as usize;
        let (mut procs, mut ice) = (vec![0u8; n * 3], vec![0u8; n * 3]);
        let (mut land, mut strong, mut mean) = (0u32, [0u32; 5], [0.0f64; 5]);
        let mut bands = [(0u32, 0u32); 9];
        let heights: Vec<i64> = (0..n)
            .map(|k| {
                let (i, j) = (k as u32 % px, k as u32 / px);
                g.surface_height((f64::from(i) * step) as i64, (f64::from(j) * step) as i64)
            })
            .collect();
        for j in 0..px {
            let z = (f64::from(j) * step) as i64;
            let band = ((shape.latitude_degrees(z).abs() / 10.0) as usize).min(8);
            for i in 0..px {
                let x = (f64::from(i) * step) as i64;
                let k = (j * px + i) as usize;
                let h = heights[k];
                // Hill shade from the pixel up-left, in grey.
                let up = heights[(j.saturating_sub(1) * px + i.saturating_sub(1)) as usize];
                let shade = (1.0 + (up - h) as f32 / 80.0).clamp(0.5, 1.4);
                let grey = if h > 0 { 150.0 } else { 60.0 };
                let base = [(grey * shade).min(255.0) as u8; 3];
                let p = g.processes(x, z);
                let mut c = base;
                for (w, col) in [p.wind, p.flood, p.weathering, p.rain].iter().zip(COLOURS) {
                    c = ramp(&[(0.0, c), (1.0, col)], 0.9 * w);
                }
                procs[k * 3..k * 3 + 3].copy_from_slice(&c);
                // Ice: today's (the column's own temperature below the snow
                // line, or an ice-sheet biome) white, the ice age's cyan.
                let (sea_c, _) = g.climate().sample(x, z);
                let today = temperature_at(sea_c, h) < crate::climate::SNOW_LINE_C;
                let c = if h <= 0 {
                    base
                } else if today {
                    [250, 250, 250]
                } else {
                    ramp(&[(0.0, base), (1.0, [60, 200, 240])], 0.85 * p.ice)
                };
                ice[k * 3..k * 3 + 3].copy_from_slice(&c);
                if h > 0 {
                    land += 1;
                    for (s, (_, w)) in p.named().iter().enumerate() {
                        strong[s] += u32::from(*w >= 0.5);
                        mean[s] += f64::from(*w);
                    }
                    bands[band].0 += 1;
                    bands[band].1 += u32::from(p.ice >= 0.5);
                }
            }
        }
        let names = crate::landform::Processes::default().named();
        for (s, (name, _)) in names.iter().enumerate() {
            println!(
                "  {:<12} weight ≥ 0.5 on {:>5.1}% of land, mean {:.3}",
                name,
                100.0 * f64::from(strong[s]) / f64::from(land),
                mean[s] / f64::from(land)
            );
        }
        let glaciated: Vec<u32> = bands
            .iter()
            .map(|&(l, g)| (100 * g).checked_div(l).unwrap_or(0))
            .collect();
        println!(
            "ice-age glaciated % of land by 10° band from the equator: {glaciated:?} \
             (Earth's last glacial maximum: ~25–30% of all land)"
        );
        for (name, img) in [("processes", &procs), ("ice-age", &ice)] {
            let path = dir.join(format!("{name}-{:x}-{}.png", g.seed(), shape.size_x()));
            write_png(&path, px, px, img).unwrap();
            println!("wrote {}", path.display());
        }
    }
}

/// The drainage network over many worlds (M14 criterion 4), against Earth:
/// closed basins, lakes by ground, the longest river, Hack's law, drainage
/// density by climate.
///
/// `cargo test -p vox-worldgen --release drainage_survey -- --ignored
/// --nocapture`; env `SURVEY_SEEDS` (default 6) and `SURVEY_SIZES`.
#[cfg(test)]
mod drainage_survey {
    use crate::Generator;
    use vox_core::WorldShape;

    #[test]
    #[ignore]
    fn drainage_survey() {
        let seeds: u64 = std::env::var("SURVEY_SEEDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(6);
        let sizes: Vec<i64> = std::env::var("SURVEY_SIZES").ok().map_or_else(
            || vec![WorldShape::DEFAULT.size_x()],
            |s| s.split(',').filter_map(|v| v.trim().parse().ok()).collect(),
        );
        for size in sizes {
            let shape = WorldShape::new(size, size).expect("a legal size");
            println!("world {} km:", size / 1000);
            println!(
                "  seed           closed  lakes ice/other  longest  Hack  streams arid/sub/humid  largest"
            );
            for seed in 0..seeds {
                let g = Generator::new(seed.wrapping_mul(0x9E37_79B9) ^ 0x7e22ac0de, shape);
                let s = g.drainage().stats(g.climate());
                let d = g.drainage();
                let (dnx, dnz) = d.cells();
                let mut kinds = [0u32; 4];
                for j in 0..dnz {
                    for i in 0..dnx {
                        if let Some(k) = d.river_kind_at(i, j) {
                            kinds[k as usize] += 1;
                        }
                    }
                }
                println!(
                    "  {:#013x}  {:5.1}%  {:5.1}% / {:4.1}%  {:5.0} km  {:.2}  {:4.1}% / {:4.1}% / {:4.1}%  {:5.1} m³/s",
                    g.seed(),
                    100.0 * s.endorheic,
                    100.0 * s.lakes_cold,
                    100.0 * s.lakes_warm,
                    s.longest_km,
                    s.hack,
                    100.0 * s.density[0],
                    100.0 * s.density[1],
                    100.0 * s.density[2],
                    s.largest
                );
                println!(
                    "      river cells: torrent {} braided {} meandering {} wadi {}",
                    kinds[0], kinds[1], kinds[2], kinds[3]
                );
            }
        }
    }
}

/// Biome shares over many worlds (M13 criteria 3 and 5): every biome in
/// every world, in Earth-like proportions.
///
/// `cargo test -p vox-worldgen --release biome_survey -- --ignored
/// --nocapture`; env `SURVEY_SEEDS` (default 8) and `SURVEY_SIZES`
/// (comma-separated blocks, default the default size).
#[cfg(test)]
mod survey {
    use crate::Generator;
    use crate::biome::Biome;
    use vox_core::WorldShape;

    /// Per-biome share of a world: land biomes of its land, sea biomes of
    /// the world. Sampled on a grid, plus a finer pass along the shores,
    /// where coasts are narrower than any coarse grid.
    pub(crate) fn shares(g: &Generator, px: i64) -> ([f64; Biome::ALL.len()], Vec<i64>, Vec<i64>) {
        let shape = g.shape();
        let step = shape.size_x() / px;
        let (mut counts, mut land, mut total) = ([0u64; Biome::ALL.len()], 0u64, 0u64);
        for j in 0..px {
            for i in 0..px {
                let b = g.column(i * step, j * step).biome;
                counts[b as usize] += 1;
                total += 1;
                land += u64::from(!b.is_sea());
            }
        }
        let mut out = [0.0; Biome::ALL.len()];
        for b in Biome::ALL {
            let of = if b.is_sea() { total } else { land.max(1) };
            out[b as usize] = counts[b as usize] as f64 / of as f64;
        }
        // Coasts are narrower than any coarse grid: measure them exactly,
        // on a few whole rows walked block by block.
        let (mut coast, mut row_land) = ([0u64; Biome::ALL.len()], 0u64);
        // Lengths of unbroken land-biome stretches along those rows (coasts
        // left out: they are shore, not a place to cross).
        let mut runs = Vec::new();
        // As many rows as ~6 M columns allow, at most 64.
        let rows = (6_000_000 / shape.size_x()).clamp(4, 64);
        for j in (0..px).step_by((px / rows).max(1) as usize) {
            let z = j * step;
            let (mut current, mut len) = (None, 0i64);
            for x in 0..shape.size_x() {
                let b = g.column(x, z).biome;
                if !b.is_sea() {
                    row_land += 1;
                    coast[b as usize] += u64::from(b.is_coast());
                }
                let place = (!b.is_sea() && !b.is_coast()).then_some(b);
                if place == current {
                    len += 1;
                } else {
                    if current.is_some() {
                        runs.push(len);
                    }
                    (current, len) = (place, 1);
                }
            }
        }
        for b in Biome::ALL.into_iter().filter(|b| b.is_coast()) {
            out[b as usize] = coast[b as usize] as f64 / row_land.max(1) as f64;
        }
        // River mouths (M14): deltas and mangrove coasts are narrower still,
        // and where they are is known — beside the reaches that reach the
        // sea. Looked for there, finely; found ones count as present.
        let d = g.drainage();
        let (dnx, dnz) = d.cells();
        let (cw, ch) = d.cell_blocks();
        // The 400 largest mouths, whatever the world's size.
        let mut mouths = Vec::new();
        for j in 0..dnz {
            for i in 0..dnx {
                let (_, _, q, (ri, rj)) = d.cell(i, j);
                if !d.is_sea(i, j) && d.is_sea(ri, rj) && q > 0.0 {
                    mouths.push((q, i, j));
                }
            }
        }
        mouths.sort_by(|a, b| b.0.total_cmp(&a.0));
        for &(_, i, j) in mouths.iter().take(400) {
            let (x0, z0) = ((i as f64 * cw) as i64, (j as f64 * ch) as i64);
            for dz in (-64..192).step_by(8) {
                for dx in (-64..192).step_by(8) {
                    let b = g.column(x0 + dx, z0 + dz).biome;
                    if matches!(b, Biome::Delta | Biome::MangroveCoast) && out[b as usize] == 0.0 {
                        out[b as usize] = 1e-6;
                    }
                }
            }
        }
        // And north–south, across the climate belts rather than along them.
        let mut ns_runs = Vec::new();
        for i in (0..px).step_by((px / rows).max(1) as usize) {
            let x = i * step;
            let (mut current, mut len) = (None, 0i64);
            for z in 0..shape.size_z() {
                let b = g.column(x, z).biome;
                let place = (!b.is_sea() && !b.is_coast()).then_some(b);
                if place == current {
                    len += 1;
                } else {
                    if current.is_some() {
                        ns_runs.push(len);
                    }
                    (current, len) = (place, 1);
                }
            }
        }
        (out, runs, ns_runs)
    }

    /// M13 criterion 3: every biome in the catalogue, in every world, for
    /// every seed tried, at every size from the smallest. Minutes in a
    /// release build:
    /// `cargo test -p vox-worldgen --release every_biome -- --ignored`.
    #[test]
    #[ignore]
    fn every_biome_in_every_world() {
        for size in [32_768, 65_536, 204_800, 524_288] {
            let shape = WorldShape::new(size, size).unwrap();
            for seed in 0..8u64 {
                let g = Generator::new(seed.wrapping_mul(0x0051_7CC1_B727) ^ 0x000B_103E, shape);
                let (s, _, _) = shares(&g, 300);
                let missing: Vec<&str> = Biome::ALL
                    .iter()
                    .filter(|b| s[**b as usize] == 0.0)
                    .map(|b| b.name())
                    .collect();
                assert!(
                    missing.is_empty(),
                    "size {size}, seed {:#x}: no {missing:?}",
                    g.seed()
                );
            }
        }
    }

    /// M15's criterion 7: every landform in every legal world size whose
    /// climates allow it. Each named landform of the readout must turn up
    /// somewhere on a sample grid of each world from the default size up,
    /// and every family below it; the glacial cuts (troughs,
    /// cirques) are the erosion stage's and are counted by their own tests.
    /// Release, ignored: it builds each world's drainage network.
    #[test]
    #[ignore]
    fn every_landform_in_every_world() {
        const NAMES: [&str; 11] = [
            "transverse dunes",
            "linear dunes",
            "star dunes",
            "barchans",
            "mesa top",
            "talus slope",
            "end moraine",
            "drumlins",
            "inselberg",
            "tor",
            "dissected hills",
        ];
        const GRID: i64 = 400;
        // Every kind of every landform from this size (the default) up.
        const WHOLE_FROM: i64 = 204_800;
        let mut report = Vec::new();
        for size in [32_768, 65_536, 204_800, 524_288] {
            let shape = WorldShape::new(size, size).unwrap();
            for seed in 0..2u64 {
                let g = Generator::new(seed.wrapping_mul(0x0051_7CC1_B727) ^ 0x000B_103E, shape);
                let step = size / GRID;
                let mut hits = [0u32; NAMES.len()];
                for i in 0..GRID {
                    for k in 0..GRID {
                        if let Some(name) = g.landform(i * step + step / 2, k * step + step / 2)
                            && let Some(n) = NAMES.iter().position(|m| *m == name)
                        {
                            hits[n] += 1;
                        }
                    }
                }
                // Below the default size a desert is too small for a whole
                // dune sea (the 32 km world has barchans at its deserts'
                // edges and no erg, 2026-12-07): there, any one kind of
                // dune stands for the family.
                let dunes = hits[..4].iter().sum::<u32>();
                let missing: Vec<&str> = NAMES
                    .iter()
                    .zip(hits)
                    .enumerate()
                    .filter(|(i, (_, h))| *h == 0 && (size >= WHOLE_FROM || *i >= 4 || dunes == 0))
                    .map(|(_, (n, _))| *n)
                    .collect();
                eprintln!(
                    "size {size}, seed {:#x}: {hits:?} missing {missing:?}",
                    g.seed()
                );
                report.push((size, g.seed(), missing));
            }
        }
        let failed: Vec<_> = report.iter().filter(|r| !r.2.is_empty()).collect();
        assert!(failed.is_empty(), "{failed:?}");
    }

    #[test]
    #[ignore]
    fn biome_survey() {
        let seeds: u64 = std::env::var("SURVEY_SEEDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(8);
        let sizes: Vec<i64> = std::env::var("SURVEY_SIZES").ok().map_or_else(
            || vec![WorldShape::DEFAULT.size_x()],
            |s| s.split(',').filter_map(|v| v.trim().parse().ok()).collect(),
        );
        for size in sizes {
            let shape = WorldShape::new(size, size).expect("a legal size");
            let mut sum = [0.0f64; Biome::ALL.len()];
            let mut min = [f64::MAX; Biome::ALL.len()];
            let mut missing = [0u32; Biome::ALL.len()];
            let (mut runs, mut ns_runs) = (Vec::new(), Vec::new());
            for seed in 0..seeds {
                let g = Generator::new(seed.wrapping_mul(0x9E37_79B9) ^ 0x7e22ac0de, shape);
                let (s, r, ns) = shares(&g, 300);
                runs.extend(r);
                ns_runs.extend(ns);
                for k in 0..Biome::ALL.len() {
                    sum[k] += s[k];
                    min[k] = min[k].min(s[k]);
                    missing[k] += u32::from(s[k] == 0.0);
                }
            }
            // Walking scale (criterion 6): stretches weighted by length — the
            // stretch a walker is standing in — at ground sprint.
            for (dir, mut runs) in [("east-west", runs), ("north-south", ns_runs)] {
                let total: i64 = runs.iter().sum();
                runs.sort_unstable();
                let (mut acc, mut median) = (0i64, 0i64);
                for &r in &runs {
                    acc += r;
                    if acc * 2 >= total {
                        median = r;
                        break;
                    }
                }
                const SPRINT: f64 = 5.612;
                println!(
                    "size {size}, walking {dir}: the biome stretch a walker stands in is {median} blocks \
                     (median by length), {:.1} min at sprint; {:.1}% of land lies in stretches under 100 blocks",
                    median as f64 / SPRINT / 60.0,
                    100.0 * runs.iter().filter(|&&r| r < 100).sum::<i64>() as f64 / total as f64
                );
            }
            println!("size {size}, {seeds} seeds: mean% (min%) [seeds without it]");
            for b in Biome::ALL {
                let k = b as usize;
                println!(
                    "  {:<22} {:>5.1} ({:>4.2}) [{}]",
                    b.name(),
                    100.0 * sum[k] / seeds as f64,
                    100.0 * min[k],
                    missing[k]
                );
            }
        }
    }
}

/// Dune seas (M15 task 2) over many worlds, against the catalogue: how
/// much of hot and cold desert they cover, ridge heights, walkable slopes,
/// and hill-shaded close-ups at one block per pixel — the tallest sand in
/// each of three latitude bands (trades, the belts' meeting, westerlies).
///
/// `cargo test -p vox-worldgen --release dune_survey -- --ignored
/// --nocapture`; env `SURVEY_SEEDS` (default 4), `WORLD_MAP_DIR`.
#[cfg(test)]
mod dune_survey {
    use super::{ramp, write_png};
    use crate::Generator;
    use crate::biome::Biome;
    use vox_core::WorldShape;

    #[test]
    #[ignore]
    fn dune_survey() {
        let seeds: u64 = std::env::var("SURVEY_SEEDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(4);
        let dir: std::path::PathBuf = std::env::var("WORLD_MAP_DIR").map_or_else(
            |_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/world-map"),
            Into::into,
        );
        std::fs::create_dir_all(&dir).unwrap();
        let shape = WorldShape::DEFAULT;
        let step = 200;
        let n = shape.size_x() / step;
        for seed in [0x7e22ac0de].into_iter().chain(1..seeds) {
            let g = Generator::new(seed, shape);
            let (mut hot, mut hot_dune, mut cold, mut cold_dune) = (0u32, 0u32, 0u32, 0u32);
            let mut best = [(0i64, 0i64, 0i64); 3];
            let mut heights = Vec::new();
            for j in 0..n {
                for i in 0..n {
                    let (x, z) = (i * step + 7, j * step + 3);
                    let col = g.column(x, z);
                    let dune = col.surface.sand >= 3;
                    match col.biome {
                        Biome::HotDesert => {
                            hot += 1;
                            hot_dune += u32::from(dune);
                        }
                        Biome::ColdDesert => {
                            cold += 1;
                            cold_dune += u32::from(dune);
                        }
                        _ => {}
                    }
                    if col.surface.sand > 0 {
                        heights.push(col.surface.sand);
                    }
                    let lat = shape.latitude_degrees(z).abs();
                    let band = usize::from(lat >= 24.0) + usize::from(lat >= 36.0);
                    if col.surface.sand > best[band].2 {
                        best[band] = (x, z, col.surface.sand);
                    }
                }
            }
            heights.sort_unstable();
            let q = |f: f64| heights.get((heights.len() as f64 * f) as usize).copied();
            println!(
                "seed {seed:#x}: dunes (3+ blocks) on {:.0}% of hot desert ({hot} samples), {:.0}% of cold desert ({cold}); sand height p50 {:?} p90 {:?} max {:?}",
                100.0 * f64::from(hot_dune) / f64::from(hot.max(1)),
                100.0 * f64::from(cold_dune) / f64::from(cold.max(1)),
                q(0.5),
                q(0.9),
                heights.last()
            );
            if seed != 0x7e22ac0de && seed != 1 {
                continue; // close-ups of two worlds are enough
            }
            for (band, &(cx, cz, top)) in best.iter().enumerate() {
                if top == 0 {
                    continue;
                }
                closeup(&g, &dir, &format!("dunes-{seed:x}-{band}"), cx, cz);
            }
        }
    }

    /// 1 024 blocks square at one block per pixel, sand yellow, other
    /// ground brown, water blue, lit from the north-west over 2 blocks so
    /// single-block steps do not draw contour lines.
    pub(super) fn closeup(g: &Generator, dir: &std::path::Path, name: &str, cx: i64, cz: i64) {
        let px = 1024i64;
        let cols: Vec<_> = (0..px * px)
            .map(|k| g.ground(cx - px / 2 + k % px, cz - px / 2 + k / px))
            .collect();
        let h = |i: i64, j: i64| {
            cols[(j.clamp(0, px - 1) * px + i.clamp(0, px - 1)) as usize]
                .0
                .height
        };
        let mut rgb = vec![0u8; (px * px * 3) as usize];
        let (mut steps, mut steep) = (0u64, 0u64);
        for j in 0..px {
            for i in 0..px {
                let k = (j * px + i) as usize;
                let (s, w) = cols[k];
                if s.sand > 0 && i > 0 {
                    steps += 1;
                    steep += u64::from((h(i, j) - h(i - 1, j)).abs() > 1);
                }
                let gx = (h(i + 2, j) - h(i - 2, j)) as f32 / 4.0;
                let gz = (h(i, j + 2) - h(i, j - 2)) as f32 / 4.0;
                let light = (0.75 - 1.4 * (gx + gz)).clamp(0.15, 1.3);
                let part = g.landformed(cx - px / 2 + i, cz - px / 2 + j).2;
                let base = if !matches!(w.body, crate::drainage::Body::Dry) {
                    [60, 120, 200]
                } else if s.sand > 0 {
                    [230, 205, 145]
                } else {
                    match part {
                        Some(crate::landform::MesaPart::Top) => [205, 120, 70],
                        Some(crate::landform::MesaPart::Talus) => [150, 105, 85],
                        Some(crate::landform::MesaPart::Floor) => [195, 165, 125],
                        None => [165, 140, 110],
                    }
                };
                let c = if light <= 1.0 {
                    ramp(&[(0.0, [20, 15, 10]), (1.0, base)], light)
                } else {
                    ramp(&[(0.0, base), (1.0, [255, 255, 255])], light - 1.0)
                };
                rgb[k * 3..k * 3 + 3].copy_from_slice(&c);
            }
        }
        let shape = g.shape();
        println!(
            "  close-up {name} at ({cx}, {cz}), {:.1}°: steps over one block between dune columns {:.2}%",
            shape.latitude_degrees(cz),
            100.0 * steep as f64 / steps.max(1) as f64
        );
        let path = dir.join(format!("{name}.png"));
        write_png(&path, px as u32, px as u32, &rgb).unwrap();
        println!("  wrote {}", path.display());
    }
}

/// Benches, mesas and buttes (M15 task 2b) over many worlds: how much land
/// the layer shapes, its walls, what share of land drains to closed
/// basins (M15 criterion 6; the stripped ground must not add pits), and
/// close-ups at the highest-weighted mesa top.
///
/// `cargo test -p vox-worldgen --release mesa_survey -- --ignored
/// --nocapture`; env `SURVEY_SEEDS` (default 3), `WORLD_MAP_DIR`.
#[cfg(test)]
mod mesa_survey {
    use crate::Generator;
    use crate::landform::MesaPart;
    use vox_core::WorldShape;

    #[test]
    #[ignore]
    fn mesa_survey() {
        let seeds: u64 = std::env::var("SURVEY_SEEDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(3);
        let dir: std::path::PathBuf = std::env::var("WORLD_MAP_DIR").map_or_else(
            |_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/world-map"),
            Into::into,
        );
        std::fs::create_dir_all(&dir).unwrap();
        let shape = WorldShape::DEFAULT;
        let step = 200;
        let n = shape.size_x() / step;
        for seed in [0x7e22ac0de].into_iter().chain(1..seeds) {
            let g = Generator::new(seed, shape);
            let (mut land, mut parts, mut best) = (0u32, [0u32; 3], (0i64, 0i64, 0.0f32));
            let mut cut = Vec::new();
            for j in 0..n {
                for i in 0..n {
                    let (x, z) = (i * step + 7, j * step + 3);
                    let (base, formed, part) = g.landformed(x, z);
                    if base.height <= 0 {
                        continue;
                    }
                    land += 1;
                    if let Some(p) = part {
                        parts[p as usize] += 1;
                        cut.push((formed.height - base.height).abs());
                        let w = g.processes(x, z).flood;
                        if p == MesaPart::Top && w > best.2 {
                            best = (x, z, w);
                        }
                    }
                }
            }
            cut.sort_unstable();
            let q = |f: f64| cut.get((cut.len() as f64 * f) as usize).copied();
            let d = g.drainage();
            let (dx, dz) = d.cells();
            let endo = d.endorheic();
            let (mut lc, mut closed) = (0u32, 0u32);
            for jj in 0..dz {
                for ii in 0..dx {
                    if !d.is_sea(ii, jj) {
                        lc += 1;
                        closed += u32::from(endo[jj * dx + ii]);
                    }
                }
            }
            // Canyons: how deep erosion cut under rivers of 0.1+ m³/s, on
            // flash-flood ground and elsewhere.
            let (cw, ch) = d.cell_blocks();
            let (mut on, mut off) = (Vec::new(), Vec::new());
            for jj in (0..dz).step_by(2) {
                for ii in (0..dx).step_by(2) {
                    let (_, _, q, _) = d.cell(ii, jj);
                    if q < 0.1 || d.is_sea(ii, jj) || d.is_lake(ii, jj) {
                        continue;
                    }
                    let (x, z) = (
                        ((ii as f64 + 0.5) * cw) as i64,
                        ((jj as f64 + 0.5) * ch) as i64,
                    );
                    let cut = -d.erosion(ii, jj);
                    if g.processes(x, z).flood > 0.3 {
                        on.push(cut);
                    } else {
                        off.push(cut);
                    }
                }
            }
            let med = |v: &mut Vec<f32>| {
                v.sort_by(f32::total_cmp);
                (
                    v.get(v.len() / 2).copied(),
                    v.get(v.len() * 9 / 10).copied(),
                    v.len(),
                )
            };
            println!(
                "  rivers of 0.1+ m³/s cut (p50, p90, cells): on flash-flood ground {:?}, elsewhere {:?}",
                med(&mut on),
                med(&mut off)
            );
            let pct = |k: u32| 100.0 * f64::from(k) / f64::from(land.max(1));
            println!(
                "seed {seed:#x}: mesa layer on {:.1}% of land (tops {:.1}%, talus {:.1}%, floors {:.1}%); changed by p50 {:?} p90 {:?} max {:?}; {:.1}% of land drains to closed basins",
                pct(parts.iter().sum()),
                pct(parts[0]),
                pct(parts[1]),
                pct(parts[2]),
                q(0.5),
                q(0.9),
                cut.last(),
                100.0 * f64::from(closed) / f64::from(lc.max(1))
            );
            if best.2 > 0.0 && (seed == 0x7e22ac0de || seed == 1) {
                super::dune_survey::closeup(&g, &dir, &format!("mesas-{seed:x}"), best.0, best.1);
            }
        }
    }
}

/// Glacial troughs and fjords (M15 task 3): close-ups of the deepest
/// glacial cut inland and of the deepest glaciated cut reaching the sea,
/// and a cross-section through each (heights across the trough).
///
/// `cargo test -p vox-worldgen --release ice_survey -- --ignored
/// --nocapture`; env `WORLD_MAP_SEED`, `WORLD_MAP_DIR`.
#[cfg(test)]
mod ice_survey {
    #[test]
    #[ignore]
    fn ice_survey() {
        let (g, _, dir) = super::tests::map_world();
        let d = g.drainage();
        let (nx, nz) = d.cells();
        let (cw, ch) = d.cell_blocks();
        let (mut inland, mut coast) = ((0i64, 0i64, 0.0f32), (0i64, 0i64, 0.0f32));
        for j in 0..nz {
            for i in 0..nx {
                if d.is_sea(i, j) {
                    continue;
                }
                let (x, z) = (
                    ((i as f64 + 0.5) * cw) as i64,
                    ((j as f64 + 0.5) * ch) as i64,
                );
                let cut = (g.landformed(x, z).1.height - g.eroded_surface(x, z).height) as f32;
                let by_sea =
                    (0..9).any(|k| d.is_sea((i + nx + k % 3 - 1) % nx, (j + nz + k / 3 - 1) % nz));
                let best = if by_sea { &mut coast } else { &mut inland };
                if cut > best.2 && g.processes(x, z).ice >= 0.9 {
                    *best = (x, z, cut);
                }
            }
        }
        // The deepest cirque.
        let heads = d.glacier_heads();
        let cirques = heads.iter().filter(|h| h.2 >= 8.0).count();
        let deepest = heads.iter().copied().max_by(|a, b| a.2.total_cmp(&b.2));
        println!("glacier heads {}, cirques {cirques}", heads.len());
        let cirque = deepest.map_or((0, 0, 0.0), |(x, z, c)| (x as i64, z as i64, c));
        // Moraines and drumlins, by the readout's names, every 4th cell.
        let (mut land, mut moraine, mut drumlins) = (0u32, None, None);
        let (mut on_moraine, mut on_drumlins) = (0u32, 0u32);
        for j in (0..nz).step_by(4) {
            for i in (0..nx).step_by(4) {
                if d.is_sea(i, j) {
                    continue;
                }
                land += 1;
                let (x, z) = (
                    ((i as f64 + 0.5) * cw) as i64,
                    ((j as f64 + 0.5) * ch) as i64,
                );
                match g.landform(x, z) {
                    Some("end moraine") => {
                        on_moraine += 1;
                        moraine.get_or_insert((x, z, 1.0));
                    }
                    Some("drumlins") => {
                        on_drumlins += 1;
                        drumlins.get_or_insert((x, z, 1.0));
                    }
                    _ => {}
                }
            }
        }
        println!(
            "end moraines on {:.2}% of land, drumlins on {:.2}%",
            100.0 * f64::from(on_moraine) / f64::from(land),
            100.0 * f64::from(on_drumlins) / f64::from(land)
        );
        let moraine = moraine.unwrap_or((0, 0, 0.0));
        let drumlins = drumlins.unwrap_or((0, 0, 0.0));
        for (name, (x, z, cut)) in [
            ("trough", inland),
            ("fjord", coast),
            ("cirque", cirque),
            ("moraine", moraine),
            ("drumlins", drumlins),
        ] {
            if cut == 0.0 {
                continue;
            }
            println!(
                "{name}: cut {cut:.0} at ({x}, {z}), {:.1}°",
                g.shape().latitude_degrees(z)
            );
            let line: Vec<String> = (-300..=300)
                .step_by(25)
                .map(|k| {
                    let (s, w) = g.ground(x + k, z);
                    let wet = if matches!(w.body, crate::drainage::Body::Dry) {
                        ""
                    } else {
                        "~"
                    };
                    format!("{}{wet}", s.height)
                })
                .collect();
            println!("  across x every 25: {}", line.join(" "));
            let line: Vec<String> = (-300..=300)
                .step_by(25)
                .map(|k| g.ground(x, z + k).0.height.to_string())
                .collect();
            println!("  across z every 25: {}", line.join(" "));
            super::dune_survey::closeup(&g, &dir, &format!("ice-{name}-{:x}", g.seed()), x, z);
        }
    }
}

/// Inselbergs and tors (M15 task 4): their share of land and close-ups of
/// one of each. `cargo test -p vox-worldgen --release rock_survey --
/// --ignored --nocapture`; env as `world_map`.
#[cfg(test)]
mod rock_survey {
    #[test]
    #[ignore]
    fn rock_survey() {
        let (g, _, dir) = super::tests::map_world();
        let shape = g.shape();
        let (mut land, mut domes, mut tors, mut hills) = (0u32, 0u32, 0u32, 0u32);
        let (mut dome_at, mut tor_at, mut hills_at) = (None, None, None);
        let step = 40;
        let n = shape.size_x() / step;
        for j in 0..n {
            for i in 0..n {
                let (x, z) = (i * step + 3, j * step + 1);
                if g.surface_height(x, z) <= 0 {
                    continue;
                }
                land += 1;
                match g.landform(x, z) {
                    Some("inselberg") => {
                        domes += 1;
                        dome_at.get_or_insert((x, z));
                    }
                    Some("tor") => {
                        tors += 1;
                        tor_at.get_or_insert((x, z));
                    }
                    Some("dissected hills") => {
                        hills += 1;
                        if hills == 2_000 {
                            hills_at = Some((x, z));
                        }
                    }
                    _ => {}
                }
            }
        }
        println!(
            "inselbergs on {:.3}% of land, tors on {:.3}%, dissected hills on {:.1}%",
            100.0 * f64::from(domes) / f64::from(land),
            100.0 * f64::from(tors) / f64::from(land),
            100.0 * f64::from(hills) / f64::from(land)
        );
        for (name, at) in [("inselberg", dome_at), ("tor", tor_at), ("hills", hills_at)] {
            if let Some((x, z)) = at {
                println!("{name} at ({x}, {z}), {:.1}°", shape.latitude_degrees(z));
                super::dune_survey::closeup(&g, &dir, &format!("{name}-{:x}", g.seed()), x, z);
            }
        }
    }
}

/// River valleys (M15 task 5): close-ups of the largest river's valley on
/// land, and of a 1–10 m³/s river's among hills, with a cross-section
/// through each (heights every 16 blocks across the valley, east–west).
/// `cargo test -p vox-worldgen --release valley_closeups -- --ignored
/// --nocapture`; env `WORLD_MAP_SEED`, `WORLD_MAP_DIR`.
#[cfg(test)]
mod valley_closeups {
    use super::dune_survey::closeup;
    use crate::Generator;
    use vox_core::WorldShape;

    #[test]
    #[ignore]
    fn valley_closeups() {
        let seed = std::env::var("WORLD_MAP_SEED")
            .ok()
            .and_then(|s| u64::from_str_radix(s.trim_start_matches("0x"), 16).ok())
            .unwrap_or(0x7e22ac0de);
        let dir: std::path::PathBuf = std::env::var("WORLD_MAP_DIR").map_or_else(
            |_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/world-map"),
            Into::into,
        );
        std::fs::create_dir_all(&dir).unwrap();
        let g = Generator::new(seed, WorldShape::DEFAULT);
        let d = g.drainage();
        let (nx, nz) = d.cells();
        // The largest river on land, well up from its mouth (its ground 20+
        // above the sea), and the 1–10 m³/s river with the most relief
        // within 384 blocks.
        let (mut largest, mut hilly) = ((0.0f32, 0usize, 0usize), (0i32, 0usize, 0usize));
        for j in (0..nz).step_by(2) {
            for i in (0..nx).step_by(2) {
                let (h, _, q, _) = d.cell(i, j);
                if d.is_sea(i, j) || d.is_lake(i, j) || h < 20 {
                    continue;
                }
                if q > largest.0 {
                    largest = (q, i, j);
                }
                if (1.0..10.0).contains(&q) {
                    let mut rim = h;
                    for (di, dj) in [(3isize, 0isize), (-3, 0), (0, 3), (0, -3)] {
                        let ii = (i as isize + di).rem_euclid(nx as isize) as usize;
                        let jj = (j as isize + dj).rem_euclid(nz as isize) as usize;
                        rim = rim.max(d.cell(ii, jj).0);
                    }
                    if rim - h > hilly.0 {
                        hilly = (rim - h, i, j);
                    }
                }
            }
        }
        for (name, i, j) in [
            ("valley-large", largest.1, largest.2),
            ("valley-hills", hilly.1, hilly.2),
        ] {
            let (x, z) = d.node(i as i64, j as i64);
            let (x, z) = (x.round() as i64, z.round() as i64);
            let across: Vec<String> = (-12..=12)
                .map(|k| {
                    let (s, w) = g.ground(x + 16 * k, z);
                    if w.level > s.height {
                        format!("{}~", w.level)
                    } else {
                        s.height.to_string()
                    }
                })
                .collect();
            println!(
                "{name} at ({x}, {z}), {:.2} m³/s: across x every 16: {}",
                d.cell(i, j).2,
                across.join(" ")
            );
            closeup(&g, &dir, &format!("{name}-{seed:x}"), x, z);
        }
    }
}

/// Geology's instruments (milestone 16 task 3, criterion 2): the
/// provinces, the bedrock at the ground, and a cross-section along any
/// line, as a geologist draws one.
///
/// `cargo test -p vox-worldgen --release geology_map -- --ignored
/// --nocapture` (env as `world_map`), and `cross_section` with
/// `XS="x0,z0,x1,z1"` and optional `XS_Y="bottom,top"`,
/// `XS_PX` (pixels along), `XS_VX` (vertical exaggeration, default 4).
#[cfg(test)]
mod geology_map {
    use super::tests::map_world;
    use super::write_png;
    use crate::geology::{Province, RockClass, Zone, rock_class};
    use std::collections::BTreeMap;
    use vox_core::registry::BlockRegistry;
    use vox_core::{BlockId, SEA_LEVEL_BLOCKS};

    pub(crate) fn province_rgb(p: Province) -> [u8; 3] {
        match p {
            Province::Shield => [214, 120, 150],
            Province::Platform => [236, 220, 150],
            Province::IntracratonicBasin => [200, 230, 120],
            Province::PassiveMargin => [150, 210, 220],
            Province::Rift => [240, 140, 40],
            Province::ForelandBasin => [196, 170, 100],
            Province::FoldThrustBelt => [140, 110, 70],
            Province::OrogenCore => [150, 60, 60],
            Province::Suture => [20, 120, 60],
            Province::ContinentalArc => [200, 50, 120],
            Province::IslandArc => [230, 80, 200],
            Province::OceanFloor => [40, 70, 130],
            Province::FloodBasalt => [70, 60, 70],
            Province::HotspotChain => [255, 230, 0],
            Province::OldOrogen => [170, 140, 200],
        }
    }

    /// The metamorphic zones as a geological map shows them: pale for
    /// unaltered rock, warming through the Barrovian zones, blue for the
    /// high-pressure belt.
    pub(crate) fn zone_rgb(z: Zone) -> [u8; 3] {
        match z {
            Zone::Unaltered => [225, 222, 210],
            Zone::Slate => [190, 210, 150],
            Zone::Phyllite => [150, 190, 90],
            Zone::Schist => [230, 180, 40],
            Zone::Gneiss => [220, 100, 30],
            Zone::Migmatite => [160, 20, 30],
            Zone::Blueschist => [60, 90, 200],
            Zone::Eclogite => [30, 140, 120],
            Zone::Contact => [120, 60, 110],
        }
    }

    pub(crate) fn rock_rgb(reg: &BlockRegistry, rock: BlockId) -> [u8; 3] {
        reg.color(rock).map(|c| (c * 255.0).round() as u8)
    }

    /// Every volcano in the world over its provinces (M17 task 3): a dot
    /// a kind's colour, sized to the volcano; counts by kind and setting,
    /// and one of each kind's site, to fly to.
    #[test]
    #[ignore]
    fn volcano_map() {
        use crate::geology::VolcanoKind as K;
        let (g, px, dir) = map_world();
        let shape = g.shape();
        let step = shape.size_x() / px as i64;
        let n = px as usize;
        let mut img = vec![0u8; n * n * 3];
        for j in 0..n {
            for i in 0..n {
                let (x, z) = (i as i64 * step, j as i64 * step);
                let land = g.elevation().surface(x, z).height > SEA_LEVEL_BLOCKS;
                let c = province_rgb(g.units(x, z).province);
                let k = (j * n + i) * 3;
                let fade = if land { 0.45 } else { 0.2 };
                img[k..k + 3]
                    .copy_from_slice(&c.map(|v| (v as f32 * fade + 120.0 * (1.0 - fade)) as u8));
            }
        }
        let geo = g.geology();
        let all = geo.all_volcanoes(g.elevation());
        let mut counts: BTreeMap<String, u32> = BTreeMap::new();
        let mut first: BTreeMap<String, (i64, i64, f32, f32)> = BTreeMap::new();
        for v in &all {
            *counts
                .entry(format!("{:<15} {:?}", v.kind.name(), v.setting))
                .or_default() += 1;
            first
                .entry(format!("{} ({:?})", v.kind.name(), v.setting))
                .or_insert((v.x, v.z, v.height, v.foot));
            let c = match v.kind {
                K::Stratovolcano => [230, 40, 30],
                K::Caldera => [250, 160, 0],
                K::Shield => [120, 20, 120],
                K::CinderCone => [20, 20, 20],
                K::LavaDome => [255, 255, 255],
            };
            let rpx = (v.radius as i64 / step).max(1);
            let (ci, cj) = (v.x / step, v.z / step);
            for dj in -rpx..=rpx {
                for di in -rpx..=rpx {
                    if di * di + dj * dj > rpx * rpx {
                        continue;
                    }
                    let (pi, pj) = (
                        (ci + di).rem_euclid(n as i64),
                        (cj + dj).rem_euclid(n as i64),
                    );
                    let k = (pj as usize * n + pi as usize) * 3;
                    img[k..k + 3].copy_from_slice(&c);
                }
            }
        }
        let path = dir.join(format!("volcanoes-{:x}-{}.png", g.seed(), shape.size_x()));
        write_png(&path, px, px, &img).unwrap();
        println!("{}: {} volcanoes", path.display(), all.len());
        for (k, v) in &counts {
            println!("  {k:<32} {v}");
        }
        for (k, (x, z, h, foot)) in &first {
            println!("  a {k} at ({x}, {z}), {h:.0} high on ground at {foot:.0}");
        }
    }

    /// The bedrock at the ground over a window, close enough to see the
    /// plutons, their aureoles and dikes (M17 task 2), and a hot spring's
    /// or fumarole's crust on it (task 4):
    /// `WIN=x,z,size` (centre and side in blocks; by default an arc's
    /// batholith on land), `WIN_PX` pixels a side.
    #[test]
    #[ignore]
    fn bedrock_window() {
        let (g, _, dir) = map_world();
        let reg = BlockRegistry::default_set();
        let px: usize = std::env::var("WIN_PX")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(800);
        let (cx, cz, size) = match std::env::var("WIN") {
            Ok(s) => {
                let v: Vec<i64> = s.split(',').map(|v| v.trim().parse().unwrap()).collect();
                (v[0], v[1], v[2])
            }
            Err(_) => {
                let step = g.shape().size_x() / 40;
                let geo = g.geology();
                let site = (0..40 * 40)
                    .flat_map(|k| geo.plutons_near(g.elevation(), (k % 40) * step, (k / 40) * step))
                    .find(|p| {
                        p.rock == vox_core::registry::GRANODIORITE
                            && g.surface_height(p.x, p.z) > SEA_LEVEL_BLOCKS + 40
                    })
                    .expect("an arc pluton on land");
                (site.x, site.z, 20_000)
            }
        };
        let per = size as f64 / px as f64;
        let mut img = vec![0u8; px * px * 3];
        let mut legend: BTreeMap<&'static str, u32> = BTreeMap::new();
        let grounds: Vec<_> = (0..px * px)
            .map(|k| {
                let x = cx - size / 2 + ((k % px) as f64 * per) as i64;
                let z = cz - size / 2 + ((k / px) as f64 * per) as i64;
                g.ground(x, z)
            })
            .collect();
        let heights: Vec<i64> = grounds.iter().map(|(s, _)| s.height).collect();
        for k in 0..px * px {
            let x = cx - size / 2 + ((k % px) as f64 * per) as i64;
            let z = cz - size / 2 + ((k / px) as f64 * per) as i64;
            let h = heights[k];
            // A hot spring's or fumarole's crust over the bedrock (task 4).
            let s = &grounds[k].0;
            let rock = if s.crust_depth > 0 {
                s.crust
            } else {
                g.units(x, z).at(h).rock
            };
            *legend.entry(reg.get(rock).name).or_default() += 1;
            // Light from the north-west, so the relief reads.
            let (i, j) = (k % px, k / px);
            let up = heights[j.saturating_sub(1) * px + i.saturating_sub(1)];
            let shade = (1.0 + (up - h) as f64 / per * 0.8).clamp(0.55, 1.3);
            let c = rock_rgb(&reg, rock);
            let wet = grounds[k].1.level > h
                && matches!(
                    grounds[k].1.body,
                    crate::drainage::Body::Lake
                        | crate::drainage::Body::River(_)
                        | crate::drainage::Body::SaltLake
                        | crate::drainage::Body::Spring
                );
            let c = if wet && grounds[k].1.body == crate::drainage::Body::Spring {
                // A hot spring's water: milky turquoise over its deposit.
                [90, 175, 200]
            } else if wet {
                [70, 120, 190]
            } else if h <= SEA_LEVEL_BLOCKS {
                c.map(|v| (v as f64 * 0.5) as u8)
            } else {
                c.map(|v| (v as f64 * shade).min(255.0) as u8)
            };
            img[k * 3..k * 3 + 3].copy_from_slice(&c);
        }
        let path = dir.join(format!("window-{:x}-{cx}-{cz}-{size}.png", g.seed()));
        write_png(&path, px as u32, px as u32, &img).unwrap();
        println!("{} ({cx}, {cz}), {size} blocks a side", path.display());
        let mut rocks: Vec<_> = legend.into_iter().collect();
        rocks.sort_by_key(|(_, v)| std::cmp::Reverse(*v));
        for (name, v) in rocks {
            println!("  {name:<26} {:5.1}%", 100.0 * v as f64 / (px * px) as f64);
        }
    }

    /// How rock changed the erosion stage's cut (M18 task 1): against a
    /// twin network on the same ground with every rock alike, each
    /// drainage cell red where rock let the rivers cut deeper, blue where
    /// it held them up, grey land and dark sea; and the land's mean cut in
    /// soft and hard rock.
    #[test]
    #[ignore]
    fn erosion_rock_map() {
        let (g, _, dir) = map_world();
        let d = g.drainage();
        let _ = (g.climate(), g.process_map());
        let twin = crate::drainage::DrainageMap::build_on(
            g.elevation(),
            |x, z| {
                let (base, s, _, flood) = g.landformed_flood(x, z);
                (s.height, flood, g.ice_weight(x, z, base))
            },
            |_, _, _| crate::drainage::Hardness::uniform(),
            g.climate(),
            g.shape(),
        );
        let (nx, nz) = d.cells();
        let mut img = vec![0u8; nx * nz * 3];
        for j in 0..nz {
            for i in 0..nx {
                let k = (j * nx + i) * 3;
                let c = if d.is_sea(i, j) {
                    [40, 50, 70]
                } else {
                    let more = f64::from(twin.erosion(i, j) - d.erosion(i, j));
                    let t = (more.abs() / 40.0).min(1.0);
                    let mix =
                        |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * t) as u8;
                    if more > 0.0 {
                        [mix(170, 220), mix(170, 40), mix(170, 30)]
                    } else {
                        [mix(170, 30), mix(170, 80), mix(170, 220)]
                    }
                };
                img[k..k + 3].copy_from_slice(&c);
            }
        }
        let path = dir.join(format!("erosion-rock-{:x}.png", g.seed()));
        write_png(&path, nx as u32, nz as u32, &img).unwrap();
        println!("{} ({nx}×{nz} drainage cells)", path.display());
    }

    /// The rock-relief map (M18 task 2, criterion 2): where the stripping
    /// layer lowered the ground and by how much, over `WIN=x,z,size` (the
    /// whole world by default), `WIN_PX` pixels a side. Grey where it left
    /// the ground, through orange to red at 40 blocks lowered; the bared
    /// beds the readout names in green (cuestas), teal (structural benches)
    /// and purple (hogbacks); sea dark. Lit from the north-west.
    #[test]
    #[ignore]
    fn strip_map() {
        let (g, _, dir) = map_world();
        let _ = (g.climate(), g.process_map());
        let px: usize = std::env::var("WIN_PX")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(1000);
        let (cx, cz, size) = match std::env::var("WIN") {
            Ok(s) => {
                let v: Vec<i64> = s.split(',').map(|v| v.trim().parse().unwrap()).collect();
                (v[0], v[1], v[2])
            }
            Err(_) => {
                let w = g.shape().size_x();
                (w / 2, g.shape().size_z() / 2, w)
            }
        };
        let per = size as f64 / px as f64;
        let at = |k: usize| {
            let x = cx - size / 2 + ((k % px) as f64 * per) as i64;
            let z = cz - size / 2 + ((k / px) as f64 * per) as i64;
            (x, z)
        };
        let cells: Vec<(i64, i64, Option<&'static str>)> = (0..px * px)
            .map(|k| {
                let (x, z) = at(k);
                let base = g.elevation().surface(x, z);
                let (_, f, part) = g.landformed(x, z);
                let named = part
                    .is_none()
                    .then(|| g.bared_bed(x, z, f.height))
                    .flatten();
                let _ = base;
                (f.height, g.strip_cut(x, z), named)
            })
            .collect();
        let mut img = vec![0u8; px * px * 3];
        let (mut land, mut lowered_sum, mut lowered_n) = (0u64, 0i64, 0u64);
        let mut names: BTreeMap<&'static str, u32> = BTreeMap::new();
        for k in 0..px * px {
            let (h, lowered, named) = cells[k];
            let (i, j) = (k % px, k / px);
            let up = cells[j.saturating_sub(1) * px + i.saturating_sub(1)].0;
            let shade = (1.0 + (up - h) as f64 / per * 0.8).clamp(0.55, 1.3);
            let c: [u8; 3] = if h <= SEA_LEVEL_BLOCKS {
                [35, 45, 65]
            } else {
                land += 1;
                if lowered > 0 {
                    lowered_sum += lowered;
                    lowered_n += 1;
                }
                if let Some(n) = named {
                    *names.entry(n).or_default() += 1;
                }
                let t = (lowered as f64 / 40.0).min(1.0);
                let mix = |a: f64, b: f64| a + (b - a) * t;
                let c = match named {
                    Some("cuesta") => [60.0, 150.0, 70.0],
                    Some("structural bench") => [50.0, 160.0, 160.0],
                    Some(_) => [140.0, 80.0, 170.0],
                    None => [mix(170.0, 215.0), mix(170.0, 70.0), mix(170.0, 30.0)],
                };
                c.map(|v| (v * shade).min(255.0) as u8)
            };
            img[k * 3..k * 3 + 3].copy_from_slice(&c);
        }
        let path = dir.join(format!("strip-{:x}-{cx}-{cz}-{size}.png", g.seed()));
        write_png(&path, px as u32, px as u32, &img).unwrap();
        println!("{} ({cx}, {cz}), {size} blocks a side", path.display());
        println!(
            "  lowered {:.1}% of land, by {:.1} blocks on average",
            100.0 * lowered_n as f64 / land.max(1) as f64,
            lowered_sum as f64 / lowered_n.max(1) as f64
        );
        for (name, n) in names {
            println!(
                "  {name:<18} {:5.1}% of land",
                100.0 * f64::from(n) / land as f64
            );
        }
    }

    /// The karst map (M18 task 4): what karst made of the land over
    /// `WIN=x,z,size` (the whole world by default), `WIN_PX` pixels a
    /// side, on shaded ground. Dolines orange, uvalas red, limestone
    /// pavement white, tower karst dark green, cone karst light green;
    /// other land grey, sea dark. Lit from the north-west. Prints each
    /// form's share of the land, and the first few places of each.
    #[test]
    #[ignore]
    fn karst_map() {
        use crate::landform::KarstForm as K;
        use rayon::prelude::*;
        let (g, _, dir) = map_world();
        let _ = (g.climate(), g.process_map(), g.drainage());
        let px: usize = std::env::var("WIN_PX")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(1000);
        let (cx, cz, size) = match std::env::var("WIN") {
            Ok(s) => {
                let v: Vec<i64> = s.split(',').map(|v| v.trim().parse().unwrap()).collect();
                (v[0], v[1], v[2])
            }
            Err(_) => {
                let w = g.shape().size_x();
                (w / 2, g.shape().size_z() / 2, w)
            }
        };
        let per = size as f64 / px as f64;
        let at = |k: usize| {
            let x = cx - size / 2 + ((k % px) as f64 * per) as i64;
            let z = cz - size / 2 + ((k / px) as f64 * per) as i64;
            (x, z)
        };
        let cells: Vec<(i64, Option<K>)> = (0..px * px)
            .into_par_iter()
            .map(|k| {
                let (x, z) = at(k);
                (g.surface(x, z).height, g.karst_form(x, z))
            })
            .collect();
        let mut img = vec![0u8; px * px * 3];
        let mut land = 0u64;
        /// Columns of a karst form, and a few places to find one.
        type Tally = (u32, Vec<(i64, i64)>);
        let mut forms: BTreeMap<&'static str, Tally> = BTreeMap::new();
        for k in 0..px * px {
            let (h, form) = cells[k];
            let (i, j) = (k % px, k / px);
            let up = cells[j.saturating_sub(1) * px + i.saturating_sub(1)].0;
            let shade = (1.0 + (up - h) as f64 / per * 0.8).clamp(0.55, 1.3);
            let land_here = h > SEA_LEVEL_BLOCKS || form.is_some();
            let c: [f64; 3] = match form {
                Some(K::Doline) => [225.0, 140.0, 40.0],
                Some(K::Uvala) => [200.0, 50.0, 40.0],
                Some(K::Pavement) => [235.0, 235.0, 225.0],
                Some(K::Tower) => [30.0, 110.0, 50.0],
                Some(K::Cone) => [110.0, 190.0, 90.0],
                None if land_here => [150.0, 150.0, 140.0],
                None => [35.0, 45.0, 65.0],
            };
            if land_here {
                land += 1;
            }
            if let Some(f) = form {
                let e = forms.entry(f.name()).or_default();
                e.0 += 1;
                if e.1.len() < 4 && (e.0 % 97 == 1) {
                    e.1.push(at(k));
                }
            }
            let c = if land_here { c.map(|v| v * shade) } else { c };
            img[k * 3..k * 3 + 3].copy_from_slice(&c.map(|v| v.min(255.0) as u8));
        }
        let path = dir.join(format!("karst-{:x}-{cx}-{cz}-{size}.png", g.seed()));
        write_png(&path, px as u32, px as u32, &img).unwrap();
        println!("{} ({cx}, {cz}), {size} blocks a side", path.display());
        for (name, (n, places)) in forms {
            println!(
                "  {name:<18} {:5.2}% of land, e.g. {places:?}",
                100.0 * f64::from(n) / land.max(1) as f64
            );
        }
    }

    /// Tool: the water table (M19 task 1, `cargo test -p vox-worldgen
    /// --release water_table_map -- --ignored --nocapture`; `WIN=x,z,size`
    /// and `WIN_PX` as `karst_map`'s). Its depth below the ground, pale
    /// where it is near the surface and dark where it is deep, warm over
    /// aquifers and cool over aquitards; standing water blue, the sea
    /// darker; contour lines every 25 blocks of the table's own height.
    #[test]
    #[ignore]
    fn water_table_map() {
        use rayon::prelude::*;
        let (g, _, dir) = map_world();
        let _ = (g.climate(), g.process_map(), g.drainage(), g.groundwater());
        let px: usize = std::env::var("WIN_PX")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(1000);
        let (cx, cz, size) = match std::env::var("WIN") {
            Ok(s) => {
                let v: Vec<i64> = s.split(',').map(|v| v.trim().parse().unwrap()).collect();
                (v[0], v[1], v[2])
            }
            Err(_) => {
                let w = g.shape().size_x();
                (w / 2, g.shape().size_z() / 2, w)
            }
        };
        let per = size as f64 / px as f64;
        let cells: Vec<(i64, i64, bool, bool)> = (0..px * px)
            .into_par_iter()
            .map(|k| {
                let x = cx - size / 2 + ((k % px) as f64 * per) as i64;
                let z = cz - size / 2 + ((k / px) as f64 * per) as i64;
                let (s, water) = g.ground(x, z);
                let t = g.water_table(x, z);
                let open = crate::groundwater::permeable(g.units(x, z).at(s.height).rock);
                (s.height, t, open, crate::wet_top(&water) != i64::MIN)
            })
            .collect();
        let mut img = vec![0u8; px * px * 3];
        let mut depths: Vec<i64> = Vec::new();
        for k in 0..px * px {
            let (h, t, open, wet) = cells[k];
            let (i, j) = (k % px, k / px);
            let rgb = if h <= SEA_LEVEL_BLOCKS && !wet {
                [30, 50, 90]
            } else if wet {
                [60, 110, 200]
            } else {
                depths.push(h - t);
                let d = ((h - t) as f32 / 200.0).clamp(0.0, 1.0).sqrt();
                let (hi, lo) = if open {
                    ([250.0, 225.0, 170.0], [120.0, 60.0, 20.0])
                } else {
                    ([200.0, 225.0, 235.0], [30.0, 60.0, 90.0])
                };
                let c = |a: usize| (hi[a] + (lo[a] - hi[a]) * d) as u8;
                let mut c = [c(0), c(1), c(2)];
                // A contour where the table crosses a multiple of 25.
                let left = cells[j * px + i.saturating_sub(1)].1.div_euclid(25);
                let up = cells[j.saturating_sub(1) * px + i].1.div_euclid(25);
                if left != t.div_euclid(25) || up != t.div_euclid(25) {
                    c = c.map(|v| v / 2);
                }
                c
            };
            img[k * 3..k * 3 + 3].copy_from_slice(&rgb);
        }
        depths.sort_unstable();
        let q = |f: f64| depths[((depths.len() - 1) as f64 * f) as usize];
        println!(
            "dry land {} pixels; table depth quartiles {} / {} / {}, 95th {}",
            depths.len(),
            q(0.25),
            q(0.5),
            q(0.75),
            q(0.95)
        );
        let path = dir.join(format!("water-table-{:x}-{cx}-{cz}-{size}.png", g.seed()));
        write_png(&path, px as u32, px as u32, &img).unwrap();
        println!("wrote {}", path.display());
    }

    /// Tool: solution caves in plan (M19 task 2, `cargo test -p
    /// vox-worldgen --release cave_map -- --ignored --nocapture`;
    /// `WIN=x,z,size`, `WIN_PX`). Over the ground's hillshade, each
    /// passage, chamber and shaft by its level: the present water table's
    /// blue, the older levels above it green, amber and red; shafts white;
    /// spring passages cyan, lava tubes dark red, rock shelters yellow.
    /// Shapes, not carved blocks: a shape carves only its own rock.
    #[test]
    #[ignore]
    fn cave_map() {
        use crate::caves::Part;
        use rayon::prelude::*;
        let (g, _, dir) = map_world();
        let _ = (g.climate(), g.process_map(), g.drainage(), g.groundwater());
        let px: usize = std::env::var("WIN_PX")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(1000);
        let (cx, cz, size) = match std::env::var("WIN") {
            Ok(s) => {
                let v: Vec<i64> = s.split(',').map(|v| v.trim().parse().unwrap()).collect();
                (v[0], v[1], v[2])
            }
            Err(_) => (147_200, 37_120, 4_000),
        };
        let (x0, z0) = (cx - size / 2, cz - size / 2);
        let per = size as f64 / px as f64;
        let started = std::time::Instant::now();
        let mut shapes = g.caves.shapes_near(&g, x0, z0, x0 + size, z0 + size);
        shapes.extend(g.caves.tubes_near(&g, x0, z0, x0 + size, z0 + size));
        shapes.extend(g.caves.shelters_near(&g, x0, z0, x0 + size, z0 + size));
        let heights: Vec<i64> = (0..px * px)
            .into_par_iter()
            .map(|k| {
                let x = x0 + ((k % px) as f64 * per) as i64;
                let z = z0 + ((k / px) as f64 * per) as i64;
                g.surface_height(x, z)
            })
            .collect();
        let mut img = vec![0u8; px * px * 3];
        for k in 0..px * px {
            let (i, j) = (k % px, k / px);
            let h = heights[k];
            let left = heights[j * px + i.saturating_sub(1)];
            let up = heights[j.saturating_sub(1) * px + i];
            let shade =
                (150.0 + 12.0 * ((h - left) + (h - up)) as f64 / per).clamp(60.0, 230.0) as u8;
            img[k * 3..k * 3 + 3].copy_from_slice(&if h <= SEA_LEVEL_BLOCKS {
                [40, 60, 100]
            } else {
                [shade; 3]
            });
        }
        let colour = |level: u8, part: Part| -> [u8; 3] {
            match (part, level) {
                (Part::Shaft, _) => [255, 255, 255],
                (Part::Spring, _) => [0, 235, 235],
                (Part::LavaTube, _) => [160, 0, 0],
                (Part::RockShelter, _) => [255, 230, 0],
                (Part::Collapse, _) => [255, 255, 255],
                (Part::Breakdown, _) => [120, 110, 100],
                (_, 0) => [40, 120, 255],
                (_, 1) => [40, 200, 80],
                (_, 2) => [250, 180, 30],
                _ => [230, 50, 40],
            }
        };
        // Lowest level first, so the higher ones show over them.
        let mut order: Vec<&crate::caves::Shape> = shapes.iter().collect();
        order.sort_by_key(|s| (s.part == Part::Spring, s.part == Part::Shaft, s.level));
        let mut counts = [0usize; 4];
        let mut length = [0.0f64; 4];
        for s in &order {
            if s.part == Part::Passage {
                let d = ((s.b[0] - s.a[0]).powi(2) + (s.b[2] - s.a[2]).powi(2)).sqrt();
                length[s.level as usize] += d;
            }
            counts[s.level as usize] += 1;
            let (lo, hi) = s.bounds();
            let (i0, i1) = (
                ((lo[0] - x0 as f64) / per).floor().max(0.0) as usize,
                (((hi[0] - x0 as f64) / per).ceil() as usize).min(px),
            );
            let (j0, j1) = (
                ((lo[2] - z0 as f64) / per).floor().max(0.0) as usize,
                (((hi[2] - z0 as f64) / per).ceil() as usize).min(px),
            );
            for j in j0..j1 {
                for i in i0..i1 {
                    let (x, z) = (
                        x0 as f64 + (i as f64 + 0.5) * per,
                        z0 as f64 + (j as f64 + 0.5) * per,
                    );
                    // In plan: within its half-width of the segment.
                    let (dx, dz) = (s.b[0] - s.a[0], s.b[2] - s.a[2]);
                    let dd = dx * dx + dz * dz;
                    let t = if dd > 0.0 {
                        (((x - s.a[0]) * dx + (z - s.a[2]) * dz) / dd).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let (ex, ez) = (x - s.a[0] - t * dx, z - s.a[2] - t * dz);
                    if ex * ex + ez * ez <= (s.rh.max(per * 0.7)).powi(2) {
                        img[(j * px + i) * 3..(j * px + i) * 3 + 3]
                            .copy_from_slice(&colour(s.level, s.part));
                    }
                }
            }
        }
        // Contact springs (task 3): magenta squares.
        let seeps: Vec<_> = g
            .seeps
            .sites_in(x0, z0, x0 + size, z0 + size)
            .into_iter()
            .filter(|s| g.seep_level(*s).is_some())
            .collect();
        for s in &seeps {
            let (i, j) = (
                ((s.x - x0) as f64 / per) as i64,
                ((s.z - z0) as f64 / per) as i64,
            );
            for dj in -3..=3 {
                for di in -3..=3 {
                    let (i, j) = (i + di, j + dj);
                    if i >= 0 && j >= 0 && (i as usize) < px && (j as usize) < px {
                        let k = j as usize * px + i as usize;
                        img[k * 3..k * 3 + 3].copy_from_slice(&[230, 40, 230]);
                    }
                }
            }
        }
        let springs = shapes.iter().filter(|s| s.part == Part::Spring).count() / 2;
        let shelters = shapes
            .iter()
            .filter(|s| s.part == Part::RockShelter)
            .count();
        println!(
            "{springs} karst spring passages, {} contact springs, {shelters} rock shelters",
            seeps.len()
        );
        println!(
            "{} shapes in {:.1} s; by level {counts:?}; passage length by level {:?} blocks",
            shapes.len(),
            started.elapsed().as_secs_f64(),
            length.map(|l| l.round() as i64)
        );
        let path = dir.join(format!("caves-{:x}-{cx}-{cz}-{size}.png", g.seed()));
        write_png(&path, px as u32, px as u32, &img).unwrap();
        println!("wrote {}", path.display());
    }

    /// Tool: the ore deposits in plan (M20 criterion 2; `cargo test -p
    /// vox-worldgen --release ore_map -- --ignored --nocapture`, `WIN=x,z,size`
    /// for the window): each deposit's body over the hillshade, in its
    /// mineral's colour, with how many of each type.
    #[test]
    #[ignore]
    fn ore_map() {
        use crate::ore::Kind;
        use rayon::prelude::*;
        let (g, _, dir) = map_world();
        let reg = BlockRegistry::default_set();
        let px: usize = std::env::var("WIN_PX")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(1000);
        let (cx, cz, size) = match std::env::var("WIN") {
            Ok(s) => {
                let v: Vec<i64> = s.split(',').map(|v| v.trim().parse().unwrap()).collect();
                (v[0], v[1], v[2])
            }
            Err(_) => (40_000, 4_000, 16_000),
        };
        let (x0, z0) = (cx - size / 2, cz - size / 2);
        let per = size as f64 / px as f64;
        let started = std::time::Instant::now();
        let deposits = g.ores.near(&g, x0, z0, x0 + size, z0 + size);
        let heights: Vec<i64> = (0..px * px)
            .into_par_iter()
            .map(|k| {
                let x = x0 + ((k % px) as f64 * per) as i64;
                let z = z0 + ((k / px) as f64 * per) as i64;
                g.surface_height(x, z)
            })
            .collect();
        let mut img = vec![0u8; px * px * 3];
        for k in 0..px * px {
            let (i, j) = (k % px, k / px);
            let h = heights[k];
            let left = heights[j * px + i.saturating_sub(1)];
            let up = heights[j.saturating_sub(1) * px + i];
            let shade =
                (150.0 + 12.0 * ((h - left) + (h - up)) as f64 / per).clamp(60.0, 230.0) as u8;
            img[k * 3..k * 3 + 3].copy_from_slice(&if h <= SEA_LEVEL_BLOCKS {
                [40, 60, 100]
            } else {
                [shade; 3]
            });
        }
        // Placer trains (task 5): each cell's richest grain, brighter the
        // richer, under the deposits.
        let placers = g.placers();
        let mut trains = 0;
        for k in 0..px * px {
            let x = x0 + ((k % px) as f64 * per) as i64;
            let z = z0 + ((k / px) as f64 * per) as i64;
            let Some(load) = placers.at(g.drainage(), x, z) else {
                continue;
            };
            let (n, &most) = load
                .grains
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .expect("four grains");
            if most <= 0.0 {
                continue;
            }
            trains += 1;
            let grain = crate::placer::Grain::ALL[n];
            let c = match grain {
                // Placer colours a map can tell apart.
                crate::placer::Grain::Gold => [250, 200, 40],
                crate::placer::Grain::Tin => [120, 70, 200],
                crate::placer::Grain::Garnet => [220, 40, 60],
                crate::placer::Grain::Black => [20, 20, 20],
            };
            let t = (0.35 + most.min(2.0) / 2.0 * 0.65) as f64;
            for (q, &cq) in c.iter().enumerate() {
                let v = &mut img[k * 3 + q];
                *v = (*v as f64 * (1.0 - t) + cq as f64 * t) as u8;
            }
        }
        println!(
            "  placer train pixels {trains} (gold yellow, tin violet, garnet red, black sand black)"
        );
        // Largest first, so small bodies show over the big ones.
        let mut order: Vec<&crate::ore::Deposit> = deposits.iter().collect();
        order.sort_by(|a, b| b.r.total_cmp(&a.r));
        for d in &order {
            let c = rock_rgb(&reg, crate::ore::mineral(d.kind));
            // At least a few pixels, so a bog's iron shows at 16 km.
            let r = d.r.max(per * 3.0);
            let (i0, i1) = (
                (((d.x - r) - x0 as f64) / per).floor().max(0.0) as usize,
                ((((d.x + r) - x0 as f64) / per).ceil() as usize).min(px),
            );
            let (j0, j1) = (
                (((d.z - r) - z0 as f64) / per).floor().max(0.0) as usize,
                ((((d.z + r) - z0 as f64) / per).ceil() as usize).min(px),
            );
            for j in j0..j1 {
                for i in i0..i1 {
                    let (x, z) = (
                        x0 as f64 + (i as f64 + 0.5) * per,
                        z0 as f64 + (j as f64 + 0.5) * per,
                    );
                    let inside = if d.r >= per * 3.0 {
                        d.reach(x, z) < 1.0
                    } else {
                        (x - d.x).powi(2) + (z - d.z).powi(2) <= r * r
                    };
                    if inside {
                        img[(j * px + i) * 3..(j * px + i) * 3 + 3].copy_from_slice(&c);
                    }
                }
            }
        }
        for k in Kind::ALL {
            let n = deposits.iter().filter(|d| d.kind == k).count();
            let c = rock_rgb(&reg, crate::ore::mineral(k));
            println!("  {:<36} {n:>5}  {c:?}", k.name());
        }
        println!(
            "{} deposits in {:.1} s",
            deposits.len(),
            started.elapsed().as_secs_f64()
        );
        let path = dir.join(format!("ore-{:x}-{cx}-{cz}-{size}.png", g.seed()));
        write_png(&path, px as u32, px as u32, &img).unwrap();
        println!("wrote {}", path.display());
    }

    /// Tool: a place to walk for every landform the readout names (`cargo
    /// test -p vox-worldgen --release walk_sites -- --ignored --nocapture`):
    /// a 1 024² grid over the world, the first few sites of each name, at
    /// least 4 km apart, and how much land each covers.
    #[test]
    #[ignore]
    fn walk_sites() {
        use rayon::prelude::*;
        let (g, _, _) = map_world();
        let _ = (g.climate(), g.process_map(), g.drainage());
        let n = 1024i64;
        let step = g.shape().size_x() / n;
        let found: Vec<(i64, i64, &'static str)> = (0..n * n)
            .into_par_iter()
            .filter_map(|k| {
                let (x, z) = ((k % n) * step + 17, (k / n) * step + 29);
                g.landform(x, z).map(|l| (x, z, l))
            })
            .collect();
        let mut by: BTreeMap<&'static str, Vec<(i64, i64)>> = BTreeMap::new();
        for (x, z, l) in found {
            by.entry(l).or_default().push((x, z));
        }
        for (name, places) in &by {
            let mut picked: Vec<(i64, i64)> = Vec::new();
            for &(x, z) in places {
                if picked.len() < 3
                    && picked
                        .iter()
                        .all(|&(a, b)| (a - x).abs() + (b - z).abs() > 4_000)
                {
                    picked.push((x, z));
                }
            }
            println!("{name:<22} {:6} samples  {picked:?}", places.len());
        }
    }

    #[test]
    #[ignore]
    fn geology_map() {
        let (g, px, dir) = map_world();
        let reg = BlockRegistry::default_set();
        let shape = g.shape();
        let step = shape.size_x() / px as i64;
        let n = px as usize;
        let mut prov = vec![0u8; n * n * 3];
        let mut rock = vec![0u8; n * n * 3];
        let mut grade = vec![0u8; n * n * 3];
        let mut zones: BTreeMap<Zone, u32> = BTreeMap::new();
        let mut provinces: BTreeMap<Province, u32> = BTreeMap::new();
        let mut outcrop: BTreeMap<&'static str, u32> = BTreeMap::new();
        let mut classes: BTreeMap<String, u32> = BTreeMap::new();
        let started = std::time::Instant::now();
        for j in 0..n {
            for i in 0..n {
                let (x, z) = (i as i64 * step, j as i64 * step);
                let units = g.units(x, z);
                let h = g.surface_height(x, z);
                let at = units.at(h).rock;
                let k = (j * n + i) * 3;
                let land = h > SEA_LEVEL_BLOCKS;
                let shade = |c: [u8; 3]| -> [u8; 3] {
                    if land {
                        c
                    } else {
                        c.map(|v| (v as u32 * 3 / 5) as u8)
                    }
                };
                prov[k..k + 3].copy_from_slice(&shade(province_rgb(units.province)));
                rock[k..k + 3].copy_from_slice(&shade(rock_rgb(&reg, at)));
                let zone = units.at(h).zone;
                grade[k..k + 3].copy_from_slice(&shade(zone_rgb(zone)));
                if land {
                    *zones.entry(zone).or_default() += 1;
                }
                *provinces.entry(units.province).or_default() += 1;
                if land {
                    *outcrop.entry(reg.get(at).name).or_default() += 1;
                    *classes.entry(format!("{:?}", rock_class(at))).or_default() += 1;
                }
            }
        }
        let total = (n * n) as f64;
        println!(
            "seed {:x}, {} blocks, {:.1} s",
            g.seed(),
            shape.size_x(),
            started.elapsed().as_secs_f64()
        );
        println!("provinces (share of the world):");
        for (p, c) in &provinces {
            println!("  {:<22} {:5.1}%", p.name(), 100.0 * *c as f64 / total);
        }
        let land: u32 = classes.values().sum();
        println!("outcrop on land, by class:");
        for (c, v) in &classes {
            println!("  {c:<12} {:5.1}%", 100.0 * *v as f64 / land as f64);
        }
        let mut rocks: Vec<_> = outcrop.into_iter().collect();
        rocks.sort_by_key(|(_, v)| std::cmp::Reverse(*v));
        println!("outcrop on land, by rock:");
        for (name, v) in rocks {
            println!("  {name:<26} {:5.1}%", 100.0 * v as f64 / land as f64);
        }
        println!("metamorphic zone at the surface, on land:");
        for (z, v) in &zones {
            println!(
                "  {:<16} {:5.1}%",
                z.name(),
                100.0 * *v as f64 / land as f64
            );
        }
        let _ = RockClass::Other;
        let t = g.tectonics();
        let (mut cont, mut crat) = (0u32, 0u32);
        let mut on_craton: BTreeMap<Province, u32> = BTreeMap::new();
        for j in 0..n {
            for i in 0..n {
                let site = t.site(i as i64 * step, j as i64 * step);
                let tr = t.terranes()[site.terrane as usize];
                if tr.crust == crate::tectonics::Crust::Continental {
                    cont += 1;
                    crat += u32::from(tr.craton);
                    if tr.craton {
                        *on_craton
                            .entry(g.province(i as i64 * step, j as i64 * step))
                            .or_insert(0u32) += 1;
                    }
                }
            }
        }
        println!(
            "continental crust {:.1}% of the world, craton {:.1}% of it",
            100.0 * cont as f64 / total,
            100.0 * crat as f64 / cont.max(1) as f64
        );
        for (p, c) in &on_craton {
            println!(
                "  on cratons: {:<22} {:5.1}%",
                p.name(),
                100.0 * *c as f64 / crat.max(1) as f64
            );
        }
        for (name, img) in [("provinces", &prov), ("bedrock", &rock), ("grade", &grade)] {
            let path = dir.join(format!("{name}-{:x}-{}.png", g.seed(), shape.size_x()));
            write_png(&path, px, px, img).unwrap();
            println!("wrote {}", path.display());
        }
    }

    #[test]
    #[ignore]
    fn cross_section() {
        let (g, _, dir) = map_world();
        let reg = BlockRegistry::default_set();
        let env = |k: &str| std::env::var(k).ok();
        let nums =
            |s: String| -> Vec<i64> { s.split(',').map(|v| v.trim().parse().unwrap()).collect() };
        let line = nums(env("XS").expect("XS=x0,z0,x1,z1"));
        let (x0, z0, x1, z1) = (line[0], line[1], line[2], line[3]);
        let px: usize = env("XS_PX").and_then(|s| s.parse().ok()).unwrap_or(1200);
        let vx: f64 = env("XS_VX").and_then(|s| s.parse().ok()).unwrap_or(4.0);
        let len = (((x1 - x0) as f64).powi(2) + ((z1 - z0) as f64).powi(2)).sqrt();
        let per_px = len / px as f64;
        let samples: Vec<(i64, i64)> = (0..px)
            .map(|i| {
                let t = (i as f64 + 0.5) / px as f64;
                (
                    x0 + ((x1 - x0) as f64 * t).round() as i64,
                    z0 + ((z1 - z0) as f64 * t).round() as i64,
                )
            })
            .collect();
        let ground: Vec<i64> = samples
            .iter()
            .map(|&(x, z)| g.surface_height(x, z))
            .collect();
        let (lo, hi) = env("XS_Y").map(nums).map_or_else(
            || {
                let top = *ground.iter().max().unwrap();
                let bottom = *ground.iter().min().unwrap();
                (bottom - 400, top.max(SEA_LEVEL_BLOCKS) + 40)
            },
            |v| (v[0], v[1]),
        );
        let per_row = per_px / vx;
        let rows = (((hi - lo) as f64) / per_row).ceil() as usize;
        let mut img = vec![0u8; px * rows * 3];
        let mut legend: BTreeMap<&'static str, [u8; 3]> = BTreeMap::new();
        // Caves (M19): the shapes along the line, and the water table.
        let (bx0, bz0, bx1, bz1) = (x0.min(x1), z0.min(z1), x0.max(x1), z0.max(z1));
        let mut caves = g.caves.shapes_near(&g, bx0, bz0, bx1, bz1);
        caves.extend(g.caves.tubes_near(&g, bx0, bz0, bx1, bz1));
        caves.extend(g.caves.shelters_near(&g, bx0, bz0, bx1, bz1));
        // Ore (M20): each deposit's body in its host, in its mineral's colour.
        let ores = g.ores.near(&g, bx0, bz0, bx1, bz1);
        for (i, &(x, z)) in samples.iter().enumerate() {
            let units = g.units(x, z);
            let strata = g.geology().strata(g.elevation(), x, z);
            let (surf, water) = g.ground(x, z);
            let (body, bare) = (water.body, surf.rock || surf.crust_depth > 0);
            let prov = super::geology_map::province_rgb(units.province);
            let table = g.water_table(x, z);
            let (px_, pz_) = (x as f64 + 0.5, z as f64 + 0.5);
            let here: Vec<&crate::caves::Shape> = caves
                .iter()
                .filter(|s| {
                    let (lo, hi) = s.bounds();
                    px_ >= lo[0] && px_ <= hi[0] && pz_ >= lo[2] && pz_ <= hi[2]
                })
                .collect();
            for row in 0..rows {
                let y = hi as f64 - (row as f64 + 0.5) * per_row;
                let wy = y.floor() as i64;
                let rock = units.at(wy).rock;
                let cave =
                    crate::caves::carved(here.iter().copied(), [px_, wy as f64 + 0.5, pz_], rock);
                let c = if wy > ground[i] {
                    if wy <= SEA_LEVEL_BLOCKS {
                        [60, 100, 170]
                    } else {
                        [210, 225, 240]
                    }
                } else if cave {
                    if wy <= table {
                        [40, 90, 210]
                    } else {
                        [20, 20, 24]
                    }
                } else if wy == table && wy < ground[i] {
                    [0, 210, 255]
                } else if let Some(mineral) = {
                    // The block as laid: rings, caps and veins show; a
                    // sparse ore is drawn over its whole host, but a
                    // porphyry's host is its rings, drawn as laid.
                    let here = crate::ore::Here {
                        x,
                        y: wy,
                        z,
                        base: units.at(wy).rock,
                        strata: &strata,
                        caves: &caves,
                        ground: ground[i],
                        body,
                        bare,
                    };
                    let params = g.ores.params();
                    crate::ore::ore_block(&ores, params, &here).or_else(|| {
                        crate::ore::deposit_of(&ores, params, &here)
                            .filter(|(k, _)| {
                                !matches!(
                                    k,
                                    crate::ore::Kind::Porphyry
                                        | crate::ore::Kind::Vms
                                        | crate::ore::Kind::Chromite
                                        | crate::ore::Kind::Mvt
                                )
                            })
                            .map(|(k, _)| crate::ore::mineral(k))
                    })
                } {
                    legend.insert(reg.get(mineral).name, rock_rgb(&reg, mineral));
                    rock_rgb(&reg, mineral)
                } else {
                    let rock = units.at(wy).rock;
                    legend.insert(reg.get(rock).name, rock_rgb(&reg, rock));
                    rock_rgb(&reg, rock)
                };
                let k = (row * px + i) * 3;
                img[k..k + 3].copy_from_slice(&c);
            }
            // The province as a strip along the top.
            for row in 0..rows.min(6) {
                let k = (row * px + i) * 3;
                img[k..k + 3].copy_from_slice(&prov);
            }
        }
        println!(
            "section ({x0},{z0}) to ({x1},{z1}), {len:.0} blocks, y {lo}..{hi}, {vx}x vertical"
        );
        for (name, c) in &legend {
            println!("  {name:<26} {c:?}");
        }
        let path = dir.join(format!("section-{x0}-{z0}-{x1}-{z1}.png"));
        write_png(&path, px as u32, rows as u32, &img).unwrap();
        println!("wrote {}", path.display());
    }

    /// The blocks as generated (`block_at`) along a line of X, each block
    /// `BS_PX` pixels square in its own colour: what `cross_section`'s
    /// units leave out — soils, nodules, cobbles, ore as laid. M20 task 6:
    /// `BS=x0,x1,z,y0,y1 cargo test -p vox-worldgen --release block_section -- --ignored`.
    #[test]
    #[ignore]
    fn block_section() {
        let (g, _, dir) = map_world();
        let reg = BlockRegistry::default_set();
        let v: Vec<i64> = std::env::var("BS")
            .expect("BS=x0,x1,z,y0,y1")
            .split(',')
            .map(|s| s.trim().parse().unwrap())
            .collect();
        let (x0, x1, z, y0, y1) = (v[0], v[1], v[2], v[3], v[4]);
        let s: usize = std::env::var("BS_PX")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(6);
        let (w, h) = ((x1 - x0 + 1) as usize, (y1 - y0 + 1) as usize);
        let mut img = vec![0u8; w * s * h * s * 3];
        for i in 0..w {
            for j in 0..h {
                let b = g.block_at(x0 + i as i64, y1 - j as i64, z);
                let c = if b.is_air() {
                    [215, 228, 240]
                } else {
                    rock_rgb(&reg, b)
                };
                for dy in 0..s {
                    for dx in 0..s {
                        let k = ((j * s + dy) * w * s + i * s + dx) * 3;
                        img[k..k + 3].copy_from_slice(&c);
                    }
                }
            }
        }
        let path = dir.join(format!("blocks-{x0}-{x1}-{z}.png"));
        write_png(&path, (w * s) as u32, (h * s) as u32, &img).unwrap();
        println!("wrote {}", path.display());
    }
}
