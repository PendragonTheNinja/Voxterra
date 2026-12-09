# Milestone 19 — Caves and Groundwater: gallery

Every map, render and screenshot made during milestone 19, with what it
shows and the commit it shows (the commit after the one named, for
images made from uncommitted work, is the one that holds the change).

| File | Task | What it shows |
|---|---|---|
| `task1-water-table-world.png` | task 1 (after a88e2a3) | The water table over the whole default world (`water_table_map`, 205 blocks a pixel): its depth below the ground, pale near the surface and dark where it is deep, warm over aquifers and cool over aquitards; lakes and rivers blue, the sea dark; a contour every 25 blocks of the table's height. Deep under every mountain range, shallow on the lowlands. Depth quartiles over dry land 21 / 39 / 68 blocks, 95th percentile 239 |
| `task1-water-table-8km.png` | task 1 (after a88e2a3) | An 8 km window (`WIN=147200,37120,8000`, the glaciated limestone upland of M18's pavement): the table meets the ground along the river and the lakes, and its contours run smooth across rock changes (the rise is set per network cell and blended), while the tint shows the rock at the ground. Quartiles 19 / 32 / 49 |
| `task2-caves-4km.png` | task 2 (version 37) | The solution caves in plan over a 4 km window of the same upland (`cave_map`, `WIN=147200,37120,4000`): passages by level, the present water table's blue, then green, orange and red for the older levels above; chambers as discs, shafts white. 923 shapes; passage length by level 18.7, 16.5, 5.6 and 1.2 km, about 2.6 km a square kilometre. Systems branch along the limestone and stop where it does: the bare stretches are insoluble rock or too little rain |
| `task2-cave-section-1100m.png` | task 2 (version 37) | A section through them, true scale (`XS=147300,37500,148400,37500`, `XS_VX=1`): passages (black) and a water-filled one (blue) along the water table (cyan) and a level above it, in one soluble bed (pale grey) only, since a block is carved only in soluble rock |
| `task2-cave-section-300m.png` | task 2 (version 37) | Its east end close up (`XS=148050,37500,148350,37500`, cropped): an upper level's passages flattened where they reach the bed above, which is not soluble, so they follow the bedding plane as Earth's do |
