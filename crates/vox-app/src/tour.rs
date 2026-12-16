//! Places to go (debug, the owner's walks): `--goto x,z` starts the game
//! there, and `--tour <file>` loads a list of places that the **N** and
//! **B** keys step through. A milestone's tour is its walk's sites, so a
//! check is a visit, not a search (owner, 2026-12-16).
//!
//! A place is written as the readout and the docs write positions,
//! canonical world coordinates `x,z` or `x,y,z`; a tour file holds one per
//! line, then what to look at there. Blank lines and `#` comments are
//! skipped:
//!
//! ```text
//! # M20: mineral systems
//! 31881,1394   a porphyry under its gossan, its rings round it
//! ```

use vox_core::WorldShape;

/// A place: canonical x and z, and a height if one was given (otherwise
/// the camera hovers over the ground there).
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub x: i64,
    pub y: Option<i64>,
    pub z: i64,
    /// What to look at there.
    pub note: String,
}

impl Place {
    /// `x,z` or `x,y,z`, spaces allowed after the commas.
    pub fn parse(s: &str) -> Result<Self, String> {
        let nums: Vec<i64> = s
            .split(',')
            .map(|v| v.trim().replace('_', ""))
            .map(|v| v.parse::<i64>().map_err(|_| format!("not a number: {v:?}")))
            .collect::<Result<_, _>>()?;
        match nums[..] {
            [x, z] => Ok(Self {
                x,
                y: None,
                z,
                note: String::new(),
            }),
            [x, y, z] => Ok(Self {
                x,
                y: Some(y),
                z,
                note: String::new(),
            }),
            _ => Err(format!("{s:?}: write a place as x,z or x,y,z")),
        }
    }

    /// The copy of this place on the lap nearest `(from_x, from_z)`: the
    /// player's frame never wraps (ADR-0012), so a jump to a canonical
    /// address lands beside wherever the camera is counting from — the
    /// one case `delta_x/z` exist for, positions on different laps.
    pub fn nearest_lap(&self, shape: WorldShape, from_x: i64, from_z: i64) -> (i64, i64) {
        (
            from_x + shape.delta_x(from_x, self.x),
            from_z + shape.delta_z(from_z, self.z),
        )
    }
}

/// A list of places, and the one the tour is at.
#[derive(Clone, Debug, PartialEq)]
pub struct Tour {
    pub stops: Vec<Place>,
    /// Index of the stop last visited; `None` before the first.
    at: Option<usize>,
}

impl Tour {
    /// A tour file's text: one place a line, then its note.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut stops = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            // The place runs to the first space not right after a comma.
            let mut end = line.len();
            let mut prev = ' ';
            for (i, c) in line.char_indices() {
                if c.is_whitespace() && prev != ',' {
                    end = i;
                    break;
                }
                if !c.is_whitespace() {
                    prev = c;
                }
            }
            let (place, note) = line.split_at(end);
            let mut p = Place::parse(place).map_err(|e| format!("line {}: {e}", n + 1))?;
            p.note = note.trim().to_string();
            stops.push(p);
        }
        if stops.is_empty() {
            return Err("the tour has no places".into());
        }
        Ok(Self { stops, at: None })
    }

    /// The next stop, wrapping to the first after the last.
    pub fn next(&mut self) -> (usize, &Place) {
        let i = self.at.map_or(0, |i| (i + 1) % self.stops.len());
        self.at = Some(i);
        (i, &self.stops[i])
    }

    /// The previous stop, wrapping to the last before the first.
    pub fn back(&mut self) -> (usize, &Place) {
        let n = self.stops.len();
        let i = self.at.map_or(n - 1, |i| (i + n - 1) % n);
        self.at = Some(i);
        (i, &self.stops[i])
    }

    pub fn len(&self) -> usize {
        self.stops.len()
    }
}

/// What the command line asks for besides `--bench`.
#[derive(Debug, Default)]
pub struct Launch {
    pub goto: Option<Place>,
    pub tour: Option<Tour>,
}

impl Launch {
    /// `--goto x,z` (or `--goto=x,z`) and `--tour <file>`. A bad argument
    /// is an error, not ignored: a mistyped place should not quietly start
    /// the game at the spawn.
    pub fn from_args(args: &[String]) -> Result<Self, String> {
        let mut launch = Self::default();
        let mut i = 0;
        while i < args.len() {
            let a = &args[i];
            let (flag, inline) = match a.split_once('=') {
                Some((f, v)) => (f, Some(v.to_string())),
                None => (a.as_str(), None),
            };
            let mut value = || -> Result<String, String> {
                if let Some(v) = &inline {
                    return Ok(v.clone());
                }
                i += 1;
                args.get(i)
                    .cloned()
                    .ok_or_else(|| format!("{flag} needs a value"))
            };
            match flag {
                "--goto" => launch.goto = Some(Place::parse(&value()?)?),
                "--tour" => {
                    let path = value()?;
                    let text = std::fs::read_to_string(&path)
                        .map_err(|e| format!("cannot read the tour {path:?}: {e}"))?;
                    launch.tour = Some(Tour::parse(&text).map_err(|e| format!("{path}: {e}"))?);
                }
                _ => {}
            }
            i += 1;
        }
        Ok(launch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every tour in `docs/tours/` reads, and each place is a canonical
    /// address in the default world: a typo there is found here, not on
    /// the owner's walk.
    #[test]
    fn every_tour_in_the_docs_reads_and_stays_in_the_world() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/tours");
        let size = vox_core::DEFAULT_WORLD_SIZE_BLOCKS;
        let mut tours = 0;
        for entry in std::fs::read_dir(dir).expect("docs/tours exists") {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "txt") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let tour = Tour::parse(&text).unwrap_or_else(|e| panic!("{path:?}: {e}"));
            for p in &tour.stops {
                assert!(
                    (0..size).contains(&p.x) && (0..size).contains(&p.z),
                    "{path:?}: ({}, {}) is outside the default world",
                    p.x,
                    p.z
                );
                assert!(
                    !p.note.is_empty(),
                    "{path:?}: ({}, {}) says nothing",
                    p.x,
                    p.z
                );
            }
            tours += 1;
        }
        assert!(tours >= 5, "only {tours} tours");
    }

    #[test]
    fn places_parse_with_or_without_a_height() {
        let p = Place::parse("31881,1394").unwrap();
        assert_eq!((p.x, p.y, p.z), (31_881, None, 1_394));
        let p = Place::parse("147827, 13, 35946").unwrap();
        assert_eq!((p.x, p.y, p.z), (147_827, Some(13), 35_946));
        let p = Place::parse("-5,40_000").unwrap();
        assert_eq!((p.x, p.z), (-5, 40_000));
        assert!(Place::parse("31881").is_err());
        assert!(Place::parse("a,b").is_err());
    }

    /// A jump lands on the lap nearest the camera, whichever lap that is,
    /// and across the seam where that is nearer.
    #[test]
    fn a_place_is_reached_on_the_nearest_lap() {
        let shape = WorldShape::new(32_768, 32_768).unwrap();
        let p = Place::parse("1000,2000").unwrap();
        assert_eq!(p.nearest_lap(shape, 0, 0), (1_000, 2_000));
        // Three laps east: the same place, three laps east.
        assert_eq!(
            p.nearest_lap(shape, 3 * 32_768 + 500, 0),
            (3 * 32_768 + 1_000, 2_000)
        );
        // Just short of the seam: the place lies across it.
        assert_eq!(p.nearest_lap(shape, 32_000, 0), (32_768 + 1_000, 2_000));
        // West of the origin, likewise.
        assert_eq!(p.nearest_lap(shape, -200, -100), (1_000, 2_000));
        let far = Place::parse("32000,0").unwrap();
        assert_eq!(far.nearest_lap(shape, 100, 0), (-768, 0));
    }

    #[test]
    fn a_tour_reads_its_places_and_notes_and_steps_round() {
        let text = "# M20\n\n31881,1394   a porphyry under its gossan\n147827, 13, 35946 down a shaft\n  38367,3062\n";
        let mut t = Tour::parse(text).unwrap();
        assert_eq!(t.len(), 3);
        assert_eq!(t.stops[0].note, "a porphyry under its gossan");
        assert_eq!(t.stops[1].y, Some(13));
        assert_eq!(t.stops[1].note, "down a shaft");
        assert_eq!(t.stops[2].note, "");
        assert_eq!(t.next().0, 0);
        assert_eq!(t.next().0, 1);
        assert_eq!(t.next().0, 2);
        assert_eq!(t.next().0, 0, "round to the first");
        assert_eq!(t.back().0, 2, "and back round to the last");
        let mut fresh = Tour::parse(text).unwrap();
        assert_eq!(fresh.back().0, 2, "back first goes to the last");
        assert!(Tour::parse("# nothing\n").is_err());
        assert!(Tour::parse("1,2,3,4 too many\n").is_err());
    }

    #[test]
    fn the_command_line_takes_goto_and_rejects_a_bad_place() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let l = Launch::from_args(&args(&["vox-app", "--goto", "31881,1394"])).unwrap();
        assert_eq!(l.goto.map(|p| (p.x, p.z)), Some((31_881, 1_394)));
        let l = Launch::from_args(&args(&["vox-app", "--goto=1,2,3"])).unwrap();
        assert_eq!(l.goto.and_then(|p| p.y), Some(2));
        assert!(Launch::from_args(&args(&["vox-app", "--goto", "nowhere"])).is_err());
        assert!(Launch::from_args(&args(&["vox-app", "--goto"])).is_err());
        assert!(Launch::from_args(&args(&["vox-app", "--tour", "no/such/file.txt"])).is_err());
        let l = Launch::from_args(&args(&["vox-app", "--bench"])).unwrap();
        assert!(l.goto.is_none() && l.tour.is_none());
    }
}
