# ADR-0029: Metamorphism, intrusions and volcanoes as edits to the column

- **Status:** **Accepted (2026-12-16)** by the owner. Proposed (2026-12-08, milestone 17). To be accepted with the
  milestone's retrospective, after the owner's walk.
- **Context:** Milestone 16 gave every column a stack of units in age
  order, measured down from a structural datum (ADR-0028). Milestone 17
  adds what heat does to that stack (`docs/geology.md` §8 steps 5–7):
  metamorphism, which changes rock in place; intrusions, which cut across
  it; and volcanoes, which build on top of the ground. Each of these is,
  on Earth, a three-dimensional body or field, and none of them follows
  the column's bedding. The engine's constraints are ADR-0028's: every
  chunk generates alone, the LOD samples the same function,
  generation is deterministic and tiles with the torus, and underground
  chunks must stay cheap.

## Decision

### 1. Everything stays a function of the column

A column's rock remains a list of units from the top down
(`geology::Units`), and each process is a pass over that list. The list
is built in geological order (ADR-0028 §4), then edited in the order the
events happened:

1. **Regional metamorphism** changes units in place (§2).
2. **Intrusions** replace the units they cut, and bake those beside them
   (§3, §4). They are younger than the regional event they follow
   (post-tectonic granites), so they cut its zones unaltered.
3. **Volcanoes** add units above the ground they stand on (§5).

Every 3D body is described so that, at one column, it is one or two
intervals of height: a pluton's roof is a dome, so in each column the
pluton is "everything below the roof"; a dike is vertical, so in a column
it is "everything below its top"; a sill is a flat sheet, an interval. A
body is a pure function of the seed and its own site, so each column
works out the same body independently and the chunks agree at their
seams by construction.

### 2. Metamorphism: a grade field and a protolith

Every unit carries its **protolith** (the rock it was laid down or
crystallised as) and its **zone**. The rock is a lookup from the two.

- **Grade** is a temperature-like field in zone units:
  `T = lateral(column) + depth(column, y)`. The lateral part comes from
  the province's weights (ADR-0028 §1): highest on a collision's axis and
  falling across its core and fold belt; scaled by strength on an old
  orogen; moderate under an arc. The depth part rises with depth below
  the datum, one zone per ~300 blocks (the geothermal gradient of
  `docs/geology.md` §5), faded in with the lateral weight so that ground
  no orogen touched is never metamorphosed. Grade therefore never falls
  with depth in a column.
- **Zones** by `T`: unaltered, slate, phyllite, schist, gneiss,
  migmatite. A separate **high-pressure belt** — along sutures, beside
  their ophiolite, and in an arc's forearc — replaces the middle zones
  with blueschist, and the deepest with eclogite: the paired belts.
- **Protolith classes** and their rock by zone:

| Protolith | Slate | Phyllite | Schist | Gneiss | Migmatite | Blueschist belt |
|---|---|---|---|---|---|---|
| Pelite (shale, siltstone) | slate | phyllite | schist | gneiss | migmatite | schist (eclogite zone: schist) |
| Psammite (sandstone, conglomerate, chert) | unchanged | quartzite | quartzite | quartzite | quartzite | quartzite |
| Carbonate (limestone, dolostone, chalk) | unchanged | marble | marble | marble | marble | marble |
| Mafic (basalt, andesite, gabbro) | greenstone | greenstone | amphibolite | amphibolite | amphibolite | blueschist (deepest: eclogite) |
| Ultramafic (peridotite) | serpentinite | serpentinite | serpentinite | unchanged | unchanged | serpentinite |
| Felsic (granite and kin) | unchanged | unchanged | unchanged | gneiss | migmatite | unchanged |

  Fossils do not survive past the slate zone. Salt and coal are left as
  they are.
- **Only rock older than the event** is changed: units older than the
  event's age, the syn-orogenic deep-sea flysch of its own age, and the
  basement. Cover laid down later lies unaltered on top. On an old
  orogen that makes the unconformity a geologist looks for.
- A unit that crosses an isograd is **split at the isograd's height**,
  so the zones are surfaces in 3D and not a property of whole beds.
- An orogen's core is no longer one basement rock. It is a protolith
  (pelite, with psammite, carbonate and mafic bands along strike, and
  granite) passed through the field.

### 3. Plutons

A pluton is a site with a centre, a radius, a roof (a dome: highest at
the centre, falling to the edge, then a steep wall down to the floor),
an age and a rock by setting:

| Setting | Rock | Age |
|---|---|---|
| Arc (continental and island) | granodiorite, some diorite and granite | Orean |
| Collision core | granite (with pegmatite) | Orean |
| Old orogen | granite | its suture's age |
| Rift, plume, flood-basalt track | gabbro | Orean (rift), Rhexian (track), Nivean (plume) |
| Craton | granite | Eoan |

Sites are drawn on a jittered lattice tiled with the world, kept by the
province's weights at the site's centre, and **computed once per world**
(lazily, like the datum lattice) into a grid. A column then reads only
the sites in its neighbouring cells. In each column the pluton replaces
every unit older than itself below the roof.

### 4. Aureoles, pegmatite, dikes and sills

- **Aureole:** a shell a few tens of blocks thick above the roof and
  beside the wall. Country rock older than the pluton that is unaltered
  or of low grade becomes **hornfels** (pelite, mafic), **marble**
  (carbonate) or **quartzite** (psammite). Younger beds lie on an eroded
  pluton unbaked.
- **Pegmatite:** sparse pods and veins in the pluton's outermost few
  blocks, a block-level choice as flint in chalk is (`geology::rock_at`).
- **Dikes:** vertical sheets 1–6 blocks wide, true size, a few hundred
  to a few thousand blocks long, in swarms: parallel to a rift's axis,
  radiating round a plume, along an arc. Each has an age and cuts the
  units older than itself from the floor up to its top (dolerite; andesite
  on arcs).
- **Sills:** flat sheets of dolerite 2–15 blocks thick, intruded between
  beds in a rift's and a flood-basalt province's sedimentary cover.

### 5. Volcanoes

Volcanoes are a **landform layer before the drainage network**, as M15's
inselbergs are (ADR-0026), so rivers flow round them, and the LOD,
which samples the same ground, shows them on the horizon. Sites are
computed once per world, like plutons, and kept by setting:

| Kind | Where | Size (blocks) | Rock |
|---|---|---|---|
| Stratovolcano | arcs, along the volcanic front | 150–420 high, 800–1 400 across | andesite flows and tuff (dacite on continents), a summit crater |
| Caldera | some arc volcanoes; continental hotspots | a rim round a basin 400–900 across, with a lake | tuff, rhyolite, obsidian at its domes |
| Shield volcano | over a plume; along its track, lower and worn | 120–350 high, 2 000–4 000 across | basalt flows |
| Cinder cone | rifts, flood-basalt fields, a shield's flanks | 20–70 high, 120–300 across | scoria, a crater |
| Lava dome | continental arcs and hotspots | 30–90 high, 150–400 across | dacite or rhyolite, obsidian on its flanks |

The scale is ADR-0010's: a volcano is shaped to be walked up, about a
seventh of Earth's height and steeper toward the summit, as real ones
are.

- **Inside**, a volcano's flows and ash layers lie parallel to its cone
  (dipping outward), the one place beds follow the ground, over a
  vertical conduit of its own rock down to the pluton or the floor below.
  In the column this is a few units added above the ground the volcano
  stands on.
- **Water:** the drainage network sees ~100 blocks a cell, too coarse for
  a crater. The volcano layer owns its crater and caldera lakes: it sets
  their level at the rim's lowest point less a margin, after the
  network has shaped the column, and a lake never stands above ground
  that would not hold it.
- **Surface:** young volcanic ground has thin, dark soil over ash; a
  volcanic island's beaches are black sand.

### 6. Hot springs and fumaroles

Sites where the crust is hot: near a volcano's summit and flanks, in
calderas and in rifts. A spring is a small pool with an apron of
travertine (where its column holds carbonate) or sinter (in volcanic
ground), terraced on a slope; a fumarole is a crust of sulphur. They are
surface materials and a pool, a few blocks across: true size.

### 7. Data and options

- `Unit` gains `protolith` and `zone`. `MAX_UNITS` grows as isograds and
  bodies split units; the cached `Strata` (rock only, neighbours merged)
  must stay small, and its size is measured.
- Every tunable is a field of `geology::Params` (ADR-0028 §7): the
  grade's depth gradient, pluton, dike and volcano densities.

## Consequences

- The checklist's cross-cutting, baked-contact and metamorphic-geography
  principles (`docs/geology.md` §2) become tests.
- Arcs and hotspots get their landmarks: volcanoes visible from tens of
  kilometres away.
- Underground chunks get more mixed: dikes cross stacks, isograds split
  beds. M16's shortcuts for fully opaque mixed chunks keep them cheap;
  the bench measures it.
- Milestone 20's ore deposits have their hosts: porphyry copper over arc
  plutons, skarn at carbonate contacts, tin in granite pegmatites,
  epithermal gold in calderas.
- Every terrain change bumps `GENERATOR_VERSION`. Worlds made on M16's
  versions are refused, as before.

## Alternatives considered

- **A true 3D field per block** (grade and bodies evaluated at every
  block). The same result for every body this milestone has, at a cost
  per block instead of per column. The 3D pass belongs to caves
  (milestone 19), where shapes do not reduce to intervals.
- **Noise for granite** (M16's interim basement suite). It cannot have
  an age, an aureole or a contact, which are what a geologist checks.
- **Volcanoes after the drainage network.** Rivers would have to be
  carved through them or would vanish under them. Before it, rivers flow
  round them, as round inselbergs.

## As built: task 1 (2026-12-08, generator version 28)

As decided, with these values and corrections (the milestone spec's
*Task 1 as built* has the numbers):

- Heat at the datum: 5.4 on a collision's axis, 2.4 at the core's edge,
  falling across the fold belt; 4.4 on an old orogen's axis; 1.8 under
  an arc; 1.6 at most in a suture's ophiolite. A zone per 300 blocks of
  depth.
- **Ocean floor is never metamorphosed.** It is younger than the events,
  and outside the crust they heated.
- **The high-pressure belt is only Thalassian and younger.** Blueschist
  is almost unknown on Earth before ~800 Ma; the Eoan and Ferrian
  sutures have none. Eclogite is the belt from grade 4.5, so it lies
  deep in it.
- The arcs' forearcs are not given a high-pressure belt: they lie
  offshore in almost every world, and their basement is the continent's
  gneiss, which blueschist does not overprint. The paired belts are the
  sutures'.
- Foreland molasse no longer lies on the orogen core that shed it.

## As built: task 2 (2026-12-08, generator version 29)

As decided, with these values and corrections (the spec's *Task 2 as
built* has the numbers):

- **Shields have plutons of their own:** Eoan granite, as the table's
  craton row says, two tries a cell, roofs up to 150 blocks above the
  envelope. So a shield is granite in gneiss and greenstone, and some of
  its columns are granite to the floor.
- **Arc plutons are elongated along the arc** (1.6–3 times longer than
  wide), and every pluton's outline is lobed, ±30%. Discs had read as
  circles on the map.
- **Roofs are shallower than first set.** An arc's lie 0–260 blocks
  under the terrain's envelope, a core's from 60 above to 220 below, an
  old orogen's from 120 above. The first values put the batholiths out of
  reach of all but the deepest valleys; real ones are exposed because
  arcs are lifted and worn as they grow.
- **Aureoles skip gneiss, granite and salt**, which have no contact rock
  in the table. An arc's plutons, in its gneiss basement, show none.
- **A shield's dike swarm** has one strike per continent and is Ferrian.
  Dikes run from the floor to the ground, through everything older: the
  erosion that bared them is the same that bared the plutons.
- **Edits never overflow a column:** an edit that would is dropped, and
  over the test grid none was. The stack's most is still 33 units.

## As built: task 3 (2026-12-08, generator version 30)

As decided, with these values and corrections (the spec's *Task 3 as
built* has the numbers):

- **The network sees a crater filled to its rim**, not as it is. The
  decision gave the volcano its crater's water, but the network still
  found a caldera's basin at its own scale and made a lake whose cells
  reached past the rim onto the outer flank. Filled, it makes none, and
  the volcano's own lake is the only water inside the rim. Its cutting
  and its channels are held off round the rim.
- **A caldera sinks below the ground round it.** It is the one landform
  layer that lowers ground; a collapse is what a caldera is.
- **Arc volcanoes are moved onto the front** before they are kept: a
  site climbs the arc's weight, so every arc's front has its volcanoes,
  and **every plume has its volcano** at the hotspot itself rather than
  wherever a lattice site falls.
- **Island volcanoes rise from the sea floor**: an island arc's
  stratovolcano or caldera, and a shield, are as high as the water is
  deep and more, so they make islands, not seamounts; along a track some
  are seamounts.
- **A cone is built on the higher of the ground and its foot** from the
  rim inward, so its rim stands at its height or above all the way
  round, which is what keeps its lake.

## As built: task 4 (2026-12-08, generator version 31)

As decided, with these values and one addition (the spec's *Task 4 as
built* has the numbers):

- **A spring's water is its own body** (`Body::Spring`), not a lake or a
  wetland pool: it never freezes, lays no silt or mud, and leaves the
  column's biome as it was.
- **A pool asks its neighbours.** The terraces' pools are held by the
  next tread's lip, but where the apron's thickness is capped on a steep
  slope a neighbour can stop short of its tread. A column is a pool only
  where its four neighbours, judged by the same rules without asking
  their own pools, will hold it; otherwise it is deposit to the tread's
  level.
- **Travertine needs carbonate within 160 blocks below** the spring's
  ground; the decision said only "where its column holds carbonate".

