# Voxterra benchmark

- GPU: llvmpipe (LLVM 20.1.2, 256 bits), 800×600
- Build: generator version 26, dev profile
- World: seed 0x7e22ac0de, 204 × 204 km; start (21504, 11008)
- Settings: defaults (full-res radius 8, curvature on, air density 1), spectator, noon, time frozen
- Flowing water: on

| Phase | Settle s | fps median | 1% low | Worst ms | Relight ms/s | Mesh ms/s | Dirty peak / end | LOD nodes | GPU MB | Tris M | Loaded |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 6 levels, land, standing | 23.4 | 6 | 4 | 307.7 | 0 | 0 | 0 / 0 | 1216 | 551 | 1.72 | 1621 |
| 6 levels, land, sprint | 1.2 | 5 | 3 | 291.3 | 23 | 5 | 850 / 676 | 1424 | 660 | 1.54 | 775 |
| 8 levels, land, standing | 26.1 | 4 | 3 | 324.1 | 0 | 0 | 0 / 0 | 1600 | 771 | 2.38 | 1621 |
| 8 levels, land, sprint | 1.3 | 4 | 3 | 397.7 | 14 | 2 | 568 / 197 | 2206 | 1051 | 2.11 | 216 |
| 6 levels, ocean, standing | 21.2 | 5 | 3 | 301.9 | 0 | 0 | 0 / 0 | 1216 | 457 | 1.70 | 1764 |
| 6 levels, ocean, sprint | 1.3 | 5 | 3 | 320.1 | 24 | 22 | 848 / 660 | 1424 | 628 | 1.60 | 708 |
| 8 levels, ocean, standing | 23.1 | 5 | 3 | 314.7 | 0 | 0 | 0 / 0 | 1600 | 678 | 2.20 | 1764 |
| 8 levels, ocean, sprint | 1.3 | 4 | 3 | 319.5 | 19 | 19 | 674 / 619 | 1792 | 840 | 2.05 | 672 |
| 8 levels, rivers, standing | 27.2 | 4 | 3 | 314.2 | 0 | 0 | 0 / 0 | 1767 | 832 | 2.08 | 1447 |
| 8 levels, rivers, sprint | 1.5 | 4 | 2 | 439.3 | 18 | 9 | 695 / 472 | 1888 | 813 | 1.89 | 616 |
| 8 levels, waterfall, standing | 47.8 | 4 | 3 | 340.9 | 0 | 0 | 0 / 0 | 1761 | 959 | 2.98 | 1535 |

| Phase | Meshed /s | Mesh µs/chunk (CPU) | Encode ms median / p99 | Draws | Tris submitted M | Tris drawn M | Zero-area % | Dirty end: ready / relight / neighbours | Relit /s | Relight µs/chunk (CPU) |
|---|---|---|---|---|---|---|---|---|---|---|
| 6 levels, land, standing | 0 | 0 | 170.83 / 241.08 | 475 | 1.72 | 1.72 | 0 | 0 / 0 / 0 | 0 | 0 |
| 6 levels, land, sprint | 273 | 12 | 161.68 / 256.61 | 341 | 1.54 | 1.54 | 0 | 8 / 668 / 0 | 405 | 90 |
| 8 levels, land, standing | 0 | 0 | 257.07 / 320.98 | 639 | 2.38 | 2.38 | 0 | 0 / 0 / 0 | 0 | 0 |
| 8 levels, land, sprint | 210 | 2 | 228.10 / 349.39 | 475 | 2.11 | 2.11 | 0 | 0 / 187 / 10 | 361 | 50 |
| 6 levels, ocean, standing | 0 | 0 | 202.59 / 294.91 | 646 | 1.70 | 1.70 | 0 | 0 / 0 / 0 | 0 | 0 |
| 6 levels, ocean, sprint | 211 | 101 | 172.84 / 272.96 | 490 | 1.60 | 1.60 | 0 | 17 / 643 / 0 | 308 | 133 |
| 8 levels, ocean, standing | 0 | 0 | 204.53 / 311.84 | 768 | 2.20 | 2.20 | 0 | 0 / 0 / 0 | 0 | 0 |
| 8 levels, ocean, sprint | 207 | 95 | 193.19 / 278.96 | 595 | 2.05 | 2.05 | 0 | 15 / 604 / 0 | 285 | 113 |
| 8 levels, rivers, standing | 0 | 0 | 228.70 / 309.19 | 614 | 2.08 | 2.08 | 0 | 0 / 0 / 0 | 0 | 0 |
| 8 levels, rivers, sprint | 157 | 55 | 228.78 / 358.27 | 530 | 1.89 | 1.89 | 0 | 11 / 461 / 0 | 237 | 90 |
| 8 levels, waterfall, standing | 0 | 0 | 224.39 / 337.46 | 734 | 2.98 | 2.98 | 0 | 0 / 0 / 0 | 0 | 0 |
