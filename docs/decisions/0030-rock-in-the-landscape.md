# ADR-0030: Rock in the landscape — erodibility, stripping and karst

- **Status:** **Accepted (2026-12-16)** by the owner. Proposed (2026-12-08, milestone 18). To be accepted with the
  milestone's retrospective, after the owner's walk.
- **Context:** The land is shaped in three stages (ADR-0017, ADR-0019,
  ADR-0026): the elevation field, the landform layers before the drainage
  network (M15: mesas, deposits, inselbergs; M17: volcanoes), and the
  network's erosion and rivers. None of them reads rock: the erosion
  stage's stream-power law has one constant for the whole world, and
  M15's layers are placed by climate and noise. Since M16 every column
  has a stack of units (`geology::Units`, ADR-0028) whose geometry is a
  function of the column alone. `docs/geology.md` §10 asks for three
  couplings: differential erosion, M15's layers anchored to their rocks,
  and the rock landforms (karst, fault scarps, salt domes; volcanoes were
  M17's). The constraints are the usual ones: every chunk generates alone,
  the LOD samples the same `ground()`, everything is deterministic and
  tiles with the torus, and the cost is measured.

## Decision

### 1. Every rock has an erodibility

A table, `geology::erodibility(rock, aridity) -> f32`, relative to
sandstone (1.0). Higher wears faster. From Earth's relative rates
(stream-power K and weathering studies), rounded to make the classes
plain:

| Class | Rocks | Erodibility |
|---|---|---|
| Loose | till, loess, sand, gravel, volcanic ash, pumice, scoria | 4.0 |
| Weak | shale, siltstone, coal, chalk, tuff, serpentinite | 2.0 |
| Evaporites | rock salt, gypsum | 3.0 (humid) to 1.0 (arid) |
| Carbonates | limestone, dolostone, marble | 1.6 (humid) to 0.5 (arid) |
| Ordinary | sandstone, red sandstone, conglomerate, phyllite, slate | 1.0 |
| Strong | basalt, andesite, dacite, rhyolite, obsidian, schist | 0.6 |
| Hard | granite, granodiorite, diorite, gabbro, pegmatite, gneiss, amphibolite, blueschist, eclogite, banded iron, chert | 0.4 |
| Hardest | quartzite, hornfels | 0.25 |

Carbonates and evaporites are the two that dissolve: they are weak where
it rains and among the hardest where it does not (the limestone of the
Grand Canyon's rim; the Kaibab against the humid Appalachian valleys).
`aridity` is the column's precipitation over Köppen's threshold (M13),
blended between the two values over 0.5–1.5. A rock is **resistant**
at 0.6 or less.

### 2. The erosion stage reads the rock it cuts

The stream-power incision of ADR-0019 is multiplied by the erodibility
of the rock at each erosion cell's current height, re-read on every pass
as the cell is lowered. Each erosion cell keeps its column's units, from
its centre, built once when the stage starts. So a river cuts fast
through shale until it reaches a hard bed, which holds it up; the
knickpoint is where the bed is. The steepest wall erosion leaves
(`MAX_WALL_SLOPE`, 0.6) is multiplied by `1 / √erodibility`, clamped to
0.35–1.5, so valleys open wide in soft rock and stand as gorges in hard.
The canyon weight (M15, flash-flood uplands) applies only where the
column has a resistant bed within 120 blocks of its surface over a weaker
one (a caprock); a dry upland of shale is worn to badlands, not cut into
canyons.

### 3. Stripping to resistant beds

A block-scale landform layer, after the volcanoes and before the
drainage network (so rivers find the valleys it opens): soft rock is
stripped down to the next resistant bed below the ground, at most a
depth `A`:

`h' = max(h − A, top of the highest resistant bed at or below h)`,
where a column whose surface rock is resistant keeps `h`.

`A` is `STRIP_MAX` (40 blocks) times a smoothstep of the column's relief
and a smoothstep of its height over the first 80 blocks above the sea, so
plains and coasts keep their ground; it is the column's own and needs no
neighbour. It only lowers ground, and never into a hard bed, so:

- where beds dip gently, the hard bed's top is laid bare as a cuesta's
  back and its edge stands as a scarp `A` high over the soft rock beyond;
- where they stand steep, the hard bed's outcrop is a hogback;
- where they are flat, each hard bed is a bench on every slope that
  crosses it;
- dykes, sills and plutons stand proud of softer rock round them, and a
  pluton's hornfels aureole as a rim (Dartmoor, the Henry Mountains).

The layer needs the column's strata at the ground. The chunk generator
builds them for its chunk column already; `ground()` shares them rather
than building them twice. The LOD sampler builds them for its cells
already.

The readout names **cuesta**, **hogback** or **structural bench** from
the resistant bed's dip where the layer stripped to it.

### 4. M15's landforms on their rock

- **Mesas and benches:** a tread is the top of a resistant bed in the
  column, the nearest to the height M15's layer would have chosen;
  where there is no resistant bed within reach there is no step.
- **Inselbergs and tors** keep their lattice but stand only where the
  rock at the ground is plutonic or high-grade metamorphic (the
  bornhardts of granite shields; Dartmoor's granite tors).
- **Canyons** need a caprock (§2).

### 5. Karst

On carbonate (and gypsum) outcrop, where rain at least meets the aridity
threshold, by a lattice of sites as M15's inselbergs and M17's vents are:

- **Dolines:** bowls 10–60 blocks across and a quarter to a third as
  deep, dense where the rock is pure and the rain heavy; where several
  merge, an **uvala**. A doline is dry: its water goes underground. It is
  laid after the network, as M17's springs are, so the network makes no
  lake of it.
- **Pavement:** where the last ice age's ice lay (M15's glaciation) on
  carbonate, the ground is bare rock (no soil), cut by grikes a block
  wide and one to three deep.
- **Cones and towers** (fengcong, fenglin): in the wet tropics on
  carbonate at least 150 blocks thick, steep-sided hills 40–200 high on a
  lattice, round-topped cones where they crowd, sheer towers rising from
  a plain where they stand apart. Built as M15's inselbergs are, before
  the network, so rivers wind between them; where the plain is below the
  sea they are islands (Ha Long).

Disappearing streams, dry valleys and resurgences need water to go
underground and come out again: milestone 19's, with the caves.

### 6. Fault scarps and salt domes

- **Fault scarps:** the elevation field's rift walls (a smooth ramp from
  the floor to the shoulder) become two to four normal-fault steps, each
  a steep scarp and a back-tilted block, from a hash along the rift.
- **Salt domes:** a lattice of sites kept where a column has a salt bed
  more than 300 blocks down. A dome is a cylinder of rock salt 300–1 500
  blocks across rising from the bed, with gypsum caprock, piercing what
  lies above it (younger only: its units are edited as an intrusion's
  are, ADR-0029 §3) and bending the beds round it upward. At the surface
  it is a low hill in arid climates and a hollow (often a lake) in humid
  ones, where the salt has dissolved.

### 7. Options

Every tunable is a field of `geology::Params`: the erodibility table's
scale, `STRIP_MAX`, karst and dome densities. Nothing is written to
`world.meta` until world options are (ADR-0028 §7).

## Consequences

- The land changes everywhere rock varies: this milestone's tasks 1 and
  2 change most of the world's terrain, and each bumps
  `GENERATOR_VERSION`.
- *Landscape reflects rock* (`docs/geology.md` §2) becomes tests.
- Rivers' knickpoints sit on hard beds, so M14's waterfalls (drawn at
  steps) appear where Earth has them.
- `ground()` needs the column's strata. Where it did not have them (the
  drainage network's sampling, `landform()`), it builds them: a cost,
  measured against criterion 9's budget.
- Karst hollows are where milestone 19's caves will open to the surface.

## Alternatives considered

- **Raise hard beds rather than lower soft ones.** The rock above a
  raised surface is the unit above it, which is soft, so a ridge would be
  made of the wrong rock. Lowering keeps every surface on its own bed.
- **Stripping on the erosion grid only.** Its 256-block cells cannot
  draw a hogback 40 blocks wide; the grid gives the valley-and-ridge
  pattern at kilometres, the layer gives the beds' edges at blocks. Both
  are used.
- **A neighbourhood mean of resistance per column** (relief from the
  difference). Needs dozens of columns' strata per column; the stripping
  rule needs only the column's own.

## As built: task 1 (2026-12-08)

The erodibility table is applied with the land's mean normalised to 1,
which this ADR did not say: without it the total erosion roughly doubled
and lakes lost their shores. Hardness therefore moves erosion between
rocks rather than adding to it. The table's scale is a constant, not yet
a `geology::Params` field; it becomes one with the other tunables when
world options are built (ADR-0028 §7).

## As built: task 2 (2026-12-08)

As §3 says, with these specifics: the relief fade is 0.08–0.3; the
layer does not act under a mesa, an inselberg or tor, or a volcano
(task 3 puts those on their rock); and it acts under moraines and drumlins,
which lie on the stripped ground. The readout's names come from the
structural datum's slope (bench under 0.05, cuesta under 0.47, hogback
above) on a resistant bed with softer rock above it in the stack. The
layer's cost lands on world creation (+21%, the network's seating), not on
chunk generation, where the strata are shared.

## As built: task 3 (2026-12-08), amending §4

- **Caprock is relative, not only resistant.** §4 said a mesa's or
  bench's tread is the top of a *resistant* bed. Monument Valley's caprock
  is De Chelly sandstone (erodibility 1.0) over Organ Rock shale (2.0):
  neither is resistant, yet one caps the other. A caprock is therefore a
  bed at least 3 blocks thick that is resistant, or at most half as
  erodible as the bed under it. Wetness for the dissolving rocks is read
  once per column, at its base ground, so the same bed is not a caprock at
  one height and not at the next.
- **Mesa tops** are the caprock top nearest the height M15's noise asks
  for, at least 12 blocks over the base and within 45 of that height;
  with none, the column is mesa country's floor. A top is that bed's top
  exactly.
- **Benches** have a tread on the caprock below the ground and a riser
  climbing to the next caprock above it, beds closer than 18 making one
  step and gaps over 60 none (a bench cuts at most one step, as M15's). M15's step noise is gone: steps follow the
  beds, so treads dip with them.
- **Inselbergs and tors** keep their lattice and stand only where the
  rock at the base ground is plutonic, gneiss, migmatite or amphibolite.


## As built: task 4 (2026-12-09)

As §5 says, with these specifics:

- **Towers and cones** stand on a 200-block lattice where the site's
  centre is at least 2 °C over the weathering threshold and its wetness
  (rain over the aridity threshold) is 1.5–2.5 or more; how crowded they
  are follows the site's height (30–150 blocks: lone towers on the plain
  near base level, crowded cones on uplands), and with it their width,
  density and profile (`h = H·(1 − rᵖ)`, p 6 for a tower's walls, 1.6 for
  a cone), each drawn out along an axis (the short way 0.6–1 of the long)
  with a 40-block wobble in its outline. They rise from the stripped
  plain. The site's centre decides whether a tower stands: a run of
  carbonate at least 150 thick at its foot. Deciding column by column cut
  towers off in straight walls wherever the rock under one edge changed,
  which Earth does not do. Each column stops at its own carbonate's top
  (the site's where its foot is out of it), so a tower is its own rock.
  A plain down to 30 blocks under the sea carries them as islands.
- **Dolines** stand on a 64-block lattice, 5–30 in radius, a quarter to a
  third as deep as wide, kept by the wetness at the site (1–2); at full
  weight a site has up to two lesser bowls, and a column in more than one
  is an uvala. They need carbonate or gypsum at the ground and no volcano.
- **Pavement** needs carbonate at the ground, an ice-age ice weight of at
  least 0.5, no moraine or drumlin, relief of at least 0.12 (the ice
  scoured uplands and left till on lowlands), and the surface-patch noise
  over 0.2: bare among the grass, not every glaciated limestone. A first
  version without the last two covered 3.5% of all sampled columns.
  Grikes are two joint sets, 4 and 8 blocks apart, stepping aside every
  16, 1–3 deep. The rock is the bed's own: bare rock with no dome is the
  strata.
- **Held off water.** A hollow never sinks below sea level or below the
  water of a neighbour, and none is cut beside a hot spring. Asking the
  neighbours costs four full column shapes, so it is done only within 40
  blocks of a river's bank or beside a lake cell; elsewhere no water but
  the sea's can stand beside it.

## As built: task 5 (2026-12-09)

As §6 says, with these specifics:

- **Fault scarps.** Four normal faults cross each rift wall, each at its
  share of the way across, moved by up to 0.08 of the wall's width by
  the along-strike noise read at an offset point, so the steps wander
  along the rift. Each throw is that noise plus 0.35, at least nothing,
  so where it is small its step fades out and two to four show. Each
  scarp is 0.04 of the wall wide (about 17 blocks); the block behind it
  is tilted back by 0.3 of its throw toward the next fault. The noise is
  §6's "hash along the rift": a hash would break a fault into pieces at
  each cell.
- **The beds follow.** The geology's datum used to break a rift's beds
  into blocks of its own, 520 wide and hashed, which matched no step at
  the surface; and its envelope stands at the highest ground within a
  kilometre, the shoulders, so the floor's ground cut straight down
  through beds left at the shoulders' height. Now the elevation gives
  the geology the rift's whole drop at a column, by the same staircase
  and from the same measure across the rift: the floor's beds are the
  shoulders' beds dropped as far as the ground, and each scarp breaks
  them. The geology's own measure across the rift had used a different
  wander, so it put the faults tens of blocks off the surface's.
- **Salt domes** stand on a 4 096-block lattice, seven cells in ten
  keeping one where a rock-salt bed at least 10 thick lies 300 or more
  below the site's ground. A dome is 150–750 in radius, its roof 3–160
  under the ground, its outline rounded by 0.08; its rock salt rises
  from the bed to the roof under a gypsum cap 6–18 thick, replacing
  only units as young as its salt or younger; the beds round it are
  bent up by at most 0.12 of its radius at its wall, fading out half a
  radius beyond. Where its roof is within 80 of the ground it shows: a
  hill up to 22 high where the site's wetness is under 0.6 (fading out by
  1.0), a hollow up to 16 deep from 1.0 (full by 1.5), never below the
  sea. It is cut before the network, so a hollow fills as a lake.
