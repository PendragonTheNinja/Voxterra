# M18 gallery — Rock Shapes the Land

Seed `0x7e22ac0de`, default size (204.8 km) unless a row says otherwise.
Every image made during the milestone is kept here, with the commit it
shows.

| Image | Commit | What |
|---|---|---|
| `task1-erosion-by-rock-7e22ac0de.png` | task 1 | What rock does to the erosion stage (`erosion_rock_map`, one pixel per drainage cell): each land cell's cut against a twin network on the same ground with every rock alike. Red where rock let rivers cut deeper (soft rock), blue where it held them up (hard rock), grey where it changed little; sea dark. The orogens' hard cores and the batholiths along the arcs are blue belts; the basins' shale and the coastal plains faintly red. Because the mean is normalised, the total cut is unchanged and only moves |
| `task2-strip-world-7e22ac0de.png` | task 2 | The rock-relief map over the whole world (`strip_map`, 205 blocks a pixel): grey where the stripping layer left the ground, orange to red where it lowered soft rock, up to 40 blocks; the bared resistant beds the readout names in green (cuestas), teal (structural benches) and purple (hogbacks). The red follows the relief field: soft hill country lowered whole, which changes nothing in its shape. The forms are where hard beds come to the surface. 58% of land lowered, by 23 blocks on average; cuestas 5.3% of land, benches 2.7%, hogbacks 1.3% |
| `task2-strip-fold-belt-10km.png` | task 2 | A 10 km window over the north-east continent's folds (`WIN=128000,40000,10000`): bottom right, a fold belt's hard beds left standing as thin strike-parallel ridges (cuestas and hogbacks) with the soft rock between them lowered; in the north, broad cuesta backs on a bed dipping gently toward the sea; two volcanoes, untouched |
