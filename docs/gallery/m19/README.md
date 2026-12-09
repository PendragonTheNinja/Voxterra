# Milestone 19 — Caves and Groundwater: gallery

Every map, render and screenshot made during milestone 19, with what it
shows and the commit it shows (the commit after the one named, for
images made from uncommitted work, is the one that holds the change).

| File | Task | What it shows |
|---|---|---|
| `task1-water-table-world.png` | task 1 (after a88e2a3) | The water table over the whole default world (`water_table_map`, 205 blocks a pixel): its depth below the ground, pale near the surface and dark where it is deep, warm over aquifers and cool over aquitards; lakes and rivers blue, the sea dark; a contour every 25 blocks of the table's height. Deep under every mountain range, shallow on the lowlands. Depth quartiles over dry land 21 / 39 / 68 blocks, 95th percentile 239 |
| `task1-water-table-8km.png` | task 1 (after a88e2a3) | An 8 km window (`WIN=147200,37120,8000`, the glaciated limestone upland of M18's pavement): the table meets the ground along the river and the lakes, and its contours run smooth across rock changes (the rise is set per network cell and blended), while the tint shows the rock at the ground. Quartiles 19 / 32 / 49 |
