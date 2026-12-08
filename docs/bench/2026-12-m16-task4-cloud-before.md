# Voxterra benchmark

- GPU: llvmpipe (LLVM 20.1.2, 256 bits), 800×600
- Build: generator version 25, dev profile
- World: seed 0x7e22ac0de, 204 × 204 km; start (21504, 11008)
- Settings: defaults (full-res radius 8, curvature on, air density 1), spectator, noon, time frozen
- Flowing water: on

| Phase | Settle s | fps median | 1% low | Worst ms | Relight ms/s | Mesh ms/s | Dirty peak / end | LOD nodes | GPU MB | Tris M | Loaded |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 6 levels, land, standing | 22.7 | 6 | 5 | 219.1 | 0 | 0 | 0 / 0 | 1216 | 551 | 1.71 | 1621 |
| 6 levels, land, sprint | 1.3 | 5 | 3 | 327.9 | 20 | 6 | 863 / 671 | 1424 | 660 | 1.54 | 767 |
| 8 levels, land, standing | 26.4 | 4 | 4 | 284.4 | 0 | 0 | 0 / 0 | 1600 | 771 | 2.38 | 1621 |
| 8 levels, land, sprint | 1.3 | 4 | 3 | 386.6 | 14 | 2 | 509 / 252 | 2174 | 1037 | 2.10 | 273 |
| 6 levels, ocean, standing | 23.7 | 6 | 4 | 235.1 | 0 | 0 | 0 / 0 | 1216 | 457 | 1.70 | 1764 |
| 6 levels, ocean, sprint | 1.2 | 5 | 3 | 324.5 | 22 | 21 | 726 / 606 | 1424 | 628 | 1.59 | 669 |
| 8 levels, ocean, standing | 28.4 | 4 | 3 | 366.6 | 0 | 0 | 0 / 0 | 1600 | 678 | 2.20 | 1764 |
| 8 levels, ocean, sprint | 1.4 | 4 | 3 | 391.4 | 16 | 16 | 591 / 384 | 1792 | 839 | 2.05 | 486 |
| 8 levels, rivers, standing | 32.8 | 4 | 3 | 303.7 | 0 | 0 | 0 / 0 | 1812 | 848 | 2.08 | 1447 |
| 8 levels, rivers, sprint | 1.5 | 4 | 3 | 403.9 | 19 | 10 | 624 / 451 | 1888 | 814 | 1.88 | 670 |
| 8 levels, waterfall, standing | 46.4 | 4 | 3 | 286.4 | 0 | 0 | 0 / 0 | 1761 | 959 | 2.98 | 1535 |

| Phase | Meshed /s | Mesh µs/chunk (CPU) | Encode ms median / p99 | Draws | Tris submitted M | Tris drawn M | Zero-area % | Dirty end: ready / relight / neighbours | Relit /s | Relight µs/chunk (CPU) |
|---|---|---|---|---|---|---|---|---|---|---|
| 6 levels, land, standing | 0 | 0 | 164.40 / 213.15 | 475 | 1.71 | 1.71 | 0 | 0 / 0 / 0 | 0 | 0 |
| 6 levels, land, sprint | 262 | 11 | 170.58 / 251.42 | 340 | 1.54 | 1.54 | 0 | 8 / 663 / 0 | 415 | 69 |
| 8 levels, land, standing | 0 | 0 | 220.49 / 280.57 | 639 | 2.38 | 2.38 | 0 | 0 / 0 / 0 | 0 | 0 |
| 8 levels, land, sprint | 198 | 3 | 230.49 / 335.01 | 474 | 2.10 | 2.10 | 0 | 0 / 231 / 21 | 347 | 52 |
| 6 levels, ocean, standing | 0 | 0 | 172.07 / 224.41 | 646 | 1.70 | 1.70 | 0 | 0 / 0 / 0 | 0 | 0 |
| 6 levels, ocean, sprint | 200 | 112 | 169.25 / 280.83 | 490 | 1.59 | 1.59 | 0 | 2 / 604 / 0 | 294 | 132 |
| 8 levels, ocean, standing | 0 | 0 | 222.14 / 363.14 | 768 | 2.20 | 2.20 | 0 | 0 / 0 / 0 | 0 | 0 |
| 8 levels, ocean, sprint | 185 | 88 | 219.36 / 348.28 | 594 | 2.05 | 2.05 | 0 | 43 / 341 / 0 | 255 | 91 |
| 8 levels, rivers, standing | 0 | 0 | 230.75 / 299.18 | 614 | 2.08 | 2.08 | 0 | 0 / 0 / 0 | 0 | 0 |
| 8 levels, rivers, sprint | 173 | 47 | 224.49 / 330.07 | 533 | 1.88 | 1.88 | 0 | 32 / 419 / 0 | 260 | 92 |
| 8 levels, waterfall, standing | 0 | 0 | 232.60 / 281.56 | 734 | 2.98 | 2.98 | 0 | 0 / 0 / 0 | 0 | 0 |
