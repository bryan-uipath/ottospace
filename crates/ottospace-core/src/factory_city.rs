//! A factory as a city (`docs/ai/factories.md`): a building a station, belts between them, and its
//! repository's own code city where the work ends. Where each stands, what is under the pointer and how
//! the camera moves; the shell draws it. Nothing here runs a factory.

use serde::{Deserialize, Serialize};

use crate::factories::{Factory, Kind, MAX_STATIONS, Role};
use crate::factory_log::PacketId;
use crate::factory_work::{Moving, Work};
use crate::space::{Camera, Fit, Solid, View, WIDE};

/// All of these are in cells: a station stands in the middle of one.
pub(crate) const PAD: f32 = 0.34;
const BODY: f32 = 0.27;
const PAD_HIGH: f32 = 0.05;
/// Half a belt's width, and how high it lies: under a pad, so it goes into a station.
const BELT: f32 = 0.085;
const BELT_HIGH: f32 = 0.025;
/// The code's site, across and into the plan, and how far it is behind the last row.
const CODE: [f32; 2] = [2.4, 1.5];
const CODE_BEHIND: f32 = 0.8;
/// A floor for an item a station holds; more than `MOST` stand as that many, its name's count says them.
const FLOOR: f32 = 0.075;
pub const MOST: usize = 12;
/// Half an item's side on a belt.
const ITEM: f32 = 0.05;
/// Ground past the outermost station or site.
const EDGE: f32 = 0.45;
/// A picture from above keeps this of each height: a wall seen from its edge would hide a belt.
pub const FLAT: f32 = 0.1;
/// Shares of the picture's height kept clear: the names over the back row, and under the front one.
const ROOM: [f32; 2] = [0.06, 0.05];

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// A cell's side, in plan units.
    pub cell: f32,
    pub ground: Solid,
    /// One a station, in the file's order.
    pub sites: Vec<Site>,
    pub belts: Vec<Belt>,
    /// Where its repository's code city stands. None: it names no repository.
    pub code: Option<Solid>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Site {
    pub role: Role,
    pub pad: Solid,
    pub body: Solid,
    /// Layers over its own plain block, one for each item it holds (`holding`): nothing else is drawn as one.
    pub floors: usize,
    /// How high those are, all of them.
    pub held_high: f32,
}

/// Where work goes from one station to the next.
#[derive(Clone, Debug, PartialEq)]
pub struct Belt {
    pub from: usize,
    /// None: to the code.
    pub to: Option<usize>,
    /// Its turns, on the ground (x, z), from the middle of one station to the middle of the next.
    pub way: Vec<[f32; 2]>,
    /// A box a stretch.
    pub laid: Vec<Solid>,
}

impl Belt {
    /// The spot `gone` along it, on the ground (x, z).
    pub(crate) fn at(&self, gone: f32) -> Option<[f32; 2]> {
        let mut left = gone;
        for w in self.way.windows(2) {
            let long = (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
            if left <= long {
                return Some([0, 1].map(|i| w[0][i] + (w[1][i] - w[0][i]) * left / long.max(1e-6)));
            }
            left -= long;
        }
        self.way.last().copied()
    }
}

/// Each station's column (how many steps from a start) and row (0: the main line, in front).
fn cells(factory: &Factory) -> Vec<(usize, usize)> {
    let stations = &factory.stations;
    let at = |id: &str| stations.iter().position(|station| station.id == id);
    let next: Vec<Vec<usize>> =
        stations.iter().map(|station| station.to.iter().filter_map(|(_, to)| at(to)).collect()).collect();
    // A way back (`changes: fix`) moves nothing to the right: those found while their target is still open.
    let mut ahead: Vec<(usize, usize)> = Vec::new();
    let (mut open, mut done) = (vec![false; stations.len()], vec![false; stations.len()]);
    let starts = (0..stations.len()).filter(|i| matches!(stations[*i].kind, Kind::Routine { .. }));
    for start in starts.chain(0..stations.len()) {
        let mut walk = vec![(start, 0)];
        while let Some((i, seen)) = walk.pop() {
            if done[i] {
                continue;
            }
            open[i] = true;
            match next[i].get(seen) {
                Some(&to) => {
                    walk.push((i, seen + 1));
                    if !open[to] {
                        ahead.push((i, to));
                        walk.push((to, 0));
                    } else if done[to] {
                        ahead.push((i, to));
                    }
                }
                None => (open[i], done[i]) = (false, true),
            }
        }
    }
    let mut column = vec![0; stations.len()];
    for _ in 0..stations.len() {
        for &(from, to) in &ahead {
            column[to] = column[to].max(column[from] + 1);
        }
    }
    // The longest way from a start is the main line.
    let mut row: Vec<Option<usize>> = vec![None; stations.len()];
    let mut on = (0..stations.len()).rev().max_by_key(|i| column[*i]);
    while let Some(i) = on {
        row[i] = Some(0);
        on = ahead.iter().find(|(from, to)| *to == i && column[*from] + 1 == column[i]).map(|(from, _)| *from);
    }
    for i in 0..stations.len() {
        if row[i].is_none() {
            let taken = |r: usize| (0..stations.len()).any(|j| column[j] == column[i] && row[j] == Some(r));
            row[i] = (1..).find(|r| !taken(*r));
        }
    }
    column.into_iter().zip(row.into_iter().map(Option::unwrap_or_default)).collect()
}

/// The turns between two cells. Straight to the next; else between the rows and columns, so it crosses no
/// station: along the lane behind the row when it goes back in it or past others.
fn way((c0, r0): (usize, usize), (c1, r1): (usize, usize)) -> Vec<[f32; 2]> {
    let [ax, az, bx, bz] = [c0, r0, c1, r1].map(|v| v as f32);
    let between = match () {
        _ if c1 == c0 + 1 && r0 == r1 => Vec::new(),
        // To itself: round its corner.
        _ if (c0, r0) == (c1, r1) => vec![[ax + 0.5, az], [ax + 0.5, az + 0.5], [ax, az + 0.5]],
        _ if c1 < c0 && r0 == r1 => vec![[ax, az + 0.5], [bx, az + 0.5]],
        _ if c1 == c0 || c1 == c0 + 1 => vec![[ax + 0.5, az], [ax + 0.5, bz]],
        // Out at one side, in at the other, the way it goes.
        _ => {
            let side = if c1 > c0 { 0.5 } else { -0.5 };
            let lane = bz + if r0 < r1 { -0.5 } else { 0.5 };
            vec![[ax + side, az], [ax + side, lane], [bx - side, lane], [bx - side, bz]]
        }
    };
    std::iter::once([ax, az]).chain(between).chain([[bx, bz]]).collect()
}

impl Plan {
    /// None: no station of it reads, or more than a factory may have (laid out as it is drawn, so a file of
    /// thousands would hold the window).
    pub fn of(factory: &Factory) -> Option<Plan> {
        if factory.stations.len() > MAX_STATIONS {
            return None;
        }
        let cells = cells(factory);
        let last = cells.iter().map(|(column, _)| *column).max()? as f32;
        let site = factory.repo.is_some().then(|| {
            let right = last - 0.6;
            let left = right - CODE[0];
            let behind = |(column, _): &&(usize, usize)| (left - 0.5..=right + 0.5).contains(&(*column as f32));
            let back = cells.iter().filter(behind).map(|(_, row)| *row).max().unwrap_or_default() as f32;
            [left, back + CODE_BEHIND, right, back + CODE_BEHIND + CODE[1]]
        });
        let mut ways = Vec::new();
        for (from, station) in factory.stations.iter().enumerate() {
            for (_, to) in &station.to {
                let to = factory.stations.iter().position(|station| station.id == *to);
                ways.extend(to.map(|to| (from, Some(to), way(cells[from], cells[to]))));
            }
            if let (Kind::Gate { .. }, Some([left, front, right, back])) = (&station.kind, site) {
                let (x, z) = (cells[from].0 as f32, cells[from].1 as f32);
                // Past any station behind it, then into the code's front, or round to its side.
                let behind = cells.iter().any(|(column, row)| *column == cells[from].0 && *row > cells[from].1);
                let mut into = vec![[x, z]];
                into.extend(behind.then_some([x + 0.5, z]));
                let out = if behind { x + 0.5 } else { x };
                into.extend(match (left..=right).contains(&x) {
                    true if behind => vec![[out, front - 0.25], [x, front - 0.25], [x, front]],
                    true => vec![[x, front]],
                    false => vec![[out, (front + back) / 2.], [right, (front + back) / 2.]],
                });
                ways.push((from, None, into));
            }
        }
        // A belt out past the last station has ground under it too.
        let over = |i: usize| ways.iter().flat_map(|(.., way)| way).map(move |p| p[i] + BELT + 0.1);
        let (wide, far) = (over(0).fold(0., f32::max), over(1).fold(0., f32::max));
        // What all of it takes, in cells.
        let deep = cells.iter().map(|(_, row)| *row).max()? as f32;
        let [x0, z0, x1, z1] = match site {
            Some([left, _, _, back]) => {
                [left.min(0.) - EDGE, -EDGE, wide.max(last + EDGE), far.max(deep.max(back - EDGE / 2.) + EDGE)]
            }
            None => [-EDGE, -EDGE, wide.max(last + EDGE), far.max(deep + EDGE)],
        };
        let cell = (WIDE / (x1 - x0)).min(1.1 / (z1 - z0)).min(0.4);
        // The first column at the picture's left: across the plan, x runs the other way.
        let at = |x: f32, z: f32| [WIDE / 2. - (x - (x0 + x1) / 2.) * cell, 0.5 + (z - (z0 + z1) / 2.) * cell];
        let solid = |[x0, z0, x1, z1]: [f32; 4], low: f32, high: f32| {
            let (a, b) = (at(x1, z0), at(x0, z1));
            Solid { min: [a[0], low * cell, a[1]], max: [b[0], high * cell, b[1]] }
        };
        let sites = factory.stations.iter().zip(&cells).map(|(station, &(column, row))| {
            let (role, x, z) = (station.role(), column as f32, row as f32);
            // A queue is next to flat: what stands there is what waits.
            let high = match (&station.kind, role) {
                (Kind::Gate { .. }, _) => 0.3,
                (_, Role::Produce) => 0.36,
                (_, Role::Queue) => 0.04,
                (_, Role::Act | Role::Inspect) => 0.44,
            };
            let square = |half: f32| [x - half, z - half, x + half, z + half];
            let body = solid(square(BODY), PAD_HIGH, PAD_HIGH + high);
            Site { role, pad: solid(square(PAD), 0., PAD_HIGH), body, floors: 0, held_high: 0. }
        });
        let belts = ways.into_iter().enumerate().map(|(n, (from, to, way))| {
            // A hair apart, so where two cross neither flickers.
            let high = BELT_HIGH + n as f32 * 0.0004;
            let stretch = |ends: &[[f32; 2]]| {
                let ([ax, az], [bx, bz]) = (ends[0], ends[1]);
                solid([ax.min(bx) - BELT, az.min(bz) - BELT, ax.max(bx) + BELT, az.max(bz) + BELT], 0., high)
            };
            let laid = way.windows(2).map(stretch).collect();
            Belt { from, to, way: way.into_iter().map(|[x, z]| at(x, z)).collect(), laid }
        });
        Some(Plan {
            cell,
            ground: solid([x0, z0, x1, z1], -0.08, 0.),
            sites: sites.collect(),
            belts: belts.collect(),
            code: site.map(|site| solid(site, 0., PAD_HIGH)),
        })
    }

    /// The plan with what its stations hold: a layer higher for each item.
    pub fn holding(mut self, work: &Work) -> Plan {
        for (i, site) in self.sites.iter_mut().enumerate() {
            site.floors = work.held(i).count().min(MOST);
            site.held_high = site.floors as f32 * FLOOR * self.cell;
            site.body.max[1] += site.held_high;
        }
        self
    }

    /// Where an item on a belt is: a block on it.
    pub fn item(&self, moving: &Moving) -> Option<Solid> {
        let belt = self.belts.get(moving.belt)?;
        let at = belt.at(moving.gone)?;
        let (half, low) = (ITEM * self.cell, belt.laid.first()?.max[1]);
        Some(Solid { min: [at[0] - half, low, at[1] - half], max: [at[0] + half, low + 2. * half, at[1] + half] })
    }

    /// The plan as a picture from above draws it: next to no height.
    pub fn flat(mut self) -> Plan {
        self.sites.iter_mut().for_each(|site| site.held_high *= FLAT);
        let boxes = self.sites.iter_mut().flat_map(|site| [&mut site.pad, &mut site.body]);
        for solid in boxes.chain(self.belts.iter_mut().flat_map(|belt| &mut belt.laid)).chain(&mut self.code) {
            (solid.min[1], solid.max[1]) = (solid.min[1] * FLAT, solid.max[1] * FLAT);
        }
        self
    }

    /// The camera of a picture `aspect` wide to 1 tall: all of it in view, then as the user moved it.
    pub fn camera(&self, canvas: &Canvas, aspect: f32) -> Option<Camera> {
        let tall = self.sites.iter().map(|site| site.body.max[1]).fold(0., f32::max);
        let all = Solid { max: [self.ground.max[0], tall, self.ground.max[2]], ..self.ground };
        if canvas.flat {
            // A hair off straight down: there "up" is no way.
            let view = View { yaw: 0., pitch: 89.9, ..canvas.view };
            return Some(Fit::above(all, aspect)?.camera(&view, aspect));
        }
        Some(Fit::around(all, aspect, 0.02, ROOM)?.camera(&canvas.view, aspect))
    }

    /// `belt`'s stretches in sight: it is laid on to the middle of its stations, under them.
    pub fn seen<'a>(&'a self, belt: &'a Belt) -> impl Iterator<Item = Solid> + 'a {
        // Off the edge by a hair, so that pointing at a station takes no belt.
        const HAIR: f32 = 0.01;
        let ends = [Some(belt.from), belt.to].into_iter().flatten().filter_map(|i| self.sites.get(i));
        let pads: Vec<Solid> = ends.map(|site| site.pad).collect();
        belt.laid.iter().filter_map(move |laid| {
            let mut left = *laid;
            for pad in &pads {
                if [0, 2].iter().any(|&i| left.max[i] <= pad.min[i] || left.min[i] >= pad.max[i]) {
                    continue;
                }
                // Out of it at one side; none: all of it is under.
                let i = [0, 2].into_iter().find(|&i| left.min[i] < pad.min[i] || left.max[i] > pad.max[i])?;
                match left.min[i] < pad.min[i] {
                    true => left.max[i] = pad.min[i] - HAIR,
                    false => left.min[i] = pad.max[i] + HAIR,
                }
            }
            [0, 2].iter().all(|&i| left.max[i] > left.min[i]).then_some(left)
        })
    }

    /// Whether another station than `but` stands before a point, seen from `camera`: a backlog's tower.
    pub fn covered(&self, camera: &Camera, p: [f32; 3], but: usize) -> bool {
        self.sites.iter().enumerate().any(|(i, site)| i != but && site.body.crossed(camera.eye, p).is_some())
    }

    /// The station at a point of the picture (shares of it), the nearest.
    pub fn under(&self, camera: &Camera, x: f32, y: f32) -> Option<usize> {
        let ray = camera.ray(x, y);
        let end = std::array::from_fn(|i| camera.eye[i] + ray[i] * camera.far);
        let near = |site: &Site| {
            let hit = [site.pad, site.body].into_iter().filter_map(|solid| solid.crossed(camera.eye, end));
            hit.map(|(near, _)| near).min_by(f32::total_cmp)
        };
        let hit = self.sites.iter().enumerate().filter_map(|(i, site)| Some((near(site)?, i)));
        hit.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, i)| i)
    }
}

/// How a pane shows a factory's file: as its city, or as its text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Canvas {
    /// The file it is of. Empty: nothing done there yet.
    pub file: String,
    pub view: View,
    /// Seen from straight above.
    pub flat: bool,
    /// The station whose card is open.
    pub picked: Option<String>,
    /// What its agent is always told shows too, under the station's own prompt.
    pub told: bool,
    /// Made-up work plays in it (`factory_work::Demo`).
    pub demo: bool,
    /// Its text shows instead.
    pub text: bool,
    /// Its work as it was, in place of now (`model::factory_past`).
    pub then: Option<std::sync::Arc<crate::factory_log::State>>,
    /// It goes on from there, entry by entry.
    pub plays: bool,
    /// The packet whose way through is shown.
    pub trail: Option<PacketId>,
    /// The packets done with are listed.
    pub done: bool,
}

/// What the user did on a factory's city.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// A station clicked: its card opens, again: closes. None: the ground, it closes.
    Pick(Option<String>),
    /// The open card's agent's instructions unfolded, or folded.
    Told(bool),
    /// The open card's lines in the file, with the keyboard.
    Text,
    /// The open card's agent's file, beside the city.
    Agent,
    /// 2D, or 3D; all of it in view again.
    Flat(bool),
    Orbit {
        yaw: f32,
        pitch: f32,
    },
    /// Over the ground, and the picture slid `up`, a share of its height.
    Pan {
        dx: f32,
        dz: f32,
        up: f32,
    },
    Zoom {
        factor: f32,
        about: [f32; 3],
    },
    Reset,
    /// Made-up work played, or stopped.
    Demo(bool),
    /// The user writes a work packet for this queue (`factory_log`).
    Write(String),
    Urgent {
        packet: PacketId,
        on: bool,
    },
    Reject {
        packet: PacketId,
    },
    /// The factory turned on, its file and agents as they are now, or off (`factory_run`).
    Power(bool),
    /// This packet sent to the agent after its queue.
    Start(PacketId),
    Stop(PacketId),
    /// The user is done with it.
    Finish(PacketId),
    /// At its gate: to be merged.
    Land(PacketId),
    /// Not to be merged after all: it stays at its gate.
    Unland(PacketId),
    /// Back to be worked on again: the user types why.
    Return(PacketId),
    /// Its agent's conversation.
    Open(PacketId),
    /// That of one try at it.
    Try {
        packet: PacketId,
        attempt: u32,
    },
    /// The city as of this entry of its log. None: as it is now.
    Moment(Option<u64>),
    /// Played on from there, or held.
    Play(bool),
    /// This entry was played to its end. The shell's.
    Next(u64),
    /// How this packet came about, and what became of it.
    Trail(Option<PacketId>),
    /// The packets done with, listed.
    Past(bool),
}

impl Step {
    /// It is of the factory's work, not of how its city is seen.
    pub fn of_work(&self) -> bool {
        use Step::*;
        matches!(
            self,
            Write(_)
                | Urgent { .. }
                | Reject { .. }
                | Power(_)
                | Start(_)
                | Stop(_)
                | Finish(_)
                | Open(_)
                | Try { .. }
                | Land(_)
                | Unland(_)
                | Return(_)
        )
    }
}

impl Canvas {
    /// A card is open over it.
    pub fn card(&self) -> bool {
        self.picked.is_some() || self.trail.is_some() || self.done
    }

    pub fn step(&mut self, step: Step) {
        match step {
            Step::Pick(station) => {
                (self.picked, self.told) = (station.filter(|id| self.picked.as_ref() != Some(id)), false);
                (self.trail, self.done) = (None, false);
            }
            Step::Told(on) => self.told = on,
            Step::Flat(flat) => (self.flat, self.view) = (flat, View::default()),
            // From above there is no other side.
            Step::Orbit { .. } if self.flat => {}
            Step::Orbit { yaw, pitch } => self.view = self.view.orbited(yaw, pitch),
            Step::Pan { dx, dz, up } => self.view = self.view.panned(dx, dz, up),
            Step::Zoom { factor, about } => self.view = self.view.zoomed(factor, about),
            Step::Reset => self.view = View::default(),
            Step::Demo(on) => (self.demo, self.then, self.plays) = (on, None, false),
            Step::Trail(packet) => (self.trail, self.picked, self.done) = (packet, None, false),
            Step::Past(on) => (self.done, self.picked, self.trail) = (on, None, None),
            // The log's and the panes', not the view's.
            Step::Text | Step::Agent | Step::Moment(_) | Step::Play(_) | Step::Next(_) => {}
            of_work => debug_assert!(of_work.of_work()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::factories::{Agent, Station, Worktree};
    use crate::factory_work::{Held, Tone};

    fn agent(read: bool) -> Kind {
        Kind::Agent(Agent {
            name: Some("a".into()),
            model: None,
            read,
            worktree: Worktree::New,
            machine: None,
            unasked: false,
            timeout_ms: None,
            attempts: None,
            rounds: None,
        })
    }

    fn station(id: &str, kind: Kind, to: &[&str]) -> Station {
        Station {
            id: id.into(),
            kind,
            to: to.iter().map(|to| (None, to.to_string())).collect(),
            prompt: None,
            output: Vec::new(),
            lines: None,
        }
    }

    /// Two sources, one queue, a fix its review sends back, and a gate.
    fn app() -> Factory {
        let routine = || Kind::Routine { name: "n".into(), external: false };
        Factory {
            repo: Some("/code/app".into()),
            stations: vec![
                station("e2e", routine(), &["backlog"]),
                station("logs", routine(), &["backlog"]),
                station("backlog", Kind::Queue { auto: false }, &["fix"]),
                station("fix", agent(false), &["review"]),
                station("review", agent(true), &["land", "fix"]),
                station("land", Kind::Gate { auto: false }, &[]),
            ],
            ..Factory::default()
        }
    }

    #[test]
    fn work_goes_across_the_front_row_and_a_second_source_stands_behind() {
        assert_eq!(cells(&app()), [(0, 0), (0, 1), (1, 0), (2, 0), (3, 0), (4, 0)]);
    }

    #[test]
    fn the_next_station_is_to_the_right_in_the_picture() {
        let plan = Plan::of(&app()).unwrap();
        for flat in [false, true] {
            let camera = plan.camera(&Canvas { flat, ..Canvas::default() }, 1.6).unwrap();
            let x = |i: usize| camera.project(plan.sites[i].body.top()).unwrap().0;
            assert!(x(0) < x(2) && x(2) < x(3) && x(3) < x(4) && x(4) < x(5), "flat {flat}");
        }
    }

    #[test]
    fn all_of_it_is_in_the_picture_at_any_shape() {
        for flat in [false, true] {
            for aspect in [0.4, 1., 2.5] {
                let plan = Plan::of(&app()).unwrap();
                let camera = plan.camera(&Canvas { flat, ..Canvas::default() }, aspect).unwrap();
                for (x, y) in plan.ground.corners().filter_map(|p| camera.project(p)) {
                    assert!((0. ..=1.).contains(&x) && (0. ..=1.).contains(&y), "{flat} {aspect}: {x} {y}");
                }
            }
        }
    }

    #[test]
    fn nothing_stands_in_another_and_the_code_is_clear_of_all() {
        let plan = Plan::of(&app()).unwrap();
        let apart = |a: &Solid, b: &Solid| [0, 2].iter().any(|&i| a.max[i] <= b.min[i] || b.max[i] <= a.min[i]);
        let code = plan.code.unwrap();
        for (i, site) in plan.sites.iter().enumerate() {
            assert!(apart(&site.pad, &code), "{i} in the code");
            assert!(plan.sites[i + 1..].iter().all(|other| apart(&site.pad, &other.pad)), "{i}");
        }
        assert!(Plan::of(&Factory { repo: None, ..app() }).unwrap().code.is_none());
    }

    #[test]
    fn a_belt_ends_at_its_stations_and_the_gates_at_the_code() {
        let plan = Plan::of(&app()).unwrap();
        let ends: Vec<_> = plan.belts.iter().map(|belt| (belt.from, belt.to)).collect();
        let (a, b, c) = ((0, Some(2)), (1, Some(2)), (2, Some(3)));
        assert_eq!(ends, [a, b, c, (3, Some(4)), (4, Some(5)), (4, Some(3)), (5, None)]);
        let middle = |i: usize| [plan.sites[i].pad.top()[0], plan.sites[i].pad.top()[2]];
        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-4;
        for belt in &plan.belts {
            assert!(near(belt.way[0], middle(belt.from)));
            assert!(belt.to.is_none_or(|to| near(*belt.way.last().unwrap(), middle(to))));
        }
    }

    #[test]
    fn a_belt_crosses_only_the_stations_it_joins_and_has_ground_under_it() {
        let gate = || Kind::Gate { auto: false };
        let routine = || Kind::Routine { name: "n".into(), external: false };
        // Two gates in the last column; ways back to every row and past two columns; one to itself.
        let mut stations = vec![
            station("a", routine(), &["d"]),
            station("b", routine(), &["d", "e"]),
            station("c", routine(), &["e"]),
            station("d", agent(false), &["e", "d"]),
            station("e", agent(true), &["f", "g", "d"]),
            station("f", gate(), &[]),
            station("g", gate(), &[]),
        ];
        for repo in [Some("/code/app".to_string()), None] {
            for back in ["a", "b", "c", "d"] {
                stations[4].to[2].1 = back.into();
                let plan = Plan::of(&Factory { repo: repo.clone(), stations: stations.clone(), ..Factory::default() });
                let plan = plan.unwrap();
                let over = |a: &Solid, b: &Solid| [0, 2].iter().all(|&i| a.max[i] > b.min[i] && b.max[i] > a.min[i]);
                for belt in &plan.belts {
                    let seen: Vec<_> = plan.seen(belt).collect();
                    let clear = |s: &Solid| !plan.sites.iter().any(|site| over(s, &site.pad));
                    assert!(!seen.is_empty() && seen.iter().all(clear), "{belt:?} seen under a station");
                    for (i, site) in plan.sites.iter().enumerate() {
                        let joins = i == belt.from || Some(i) == belt.to;
                        assert!(joins || !belt.laid.iter().any(|laid| over(laid, &site.pad)), "{belt:?} over {i}");
                    }
                    let on = |s: &Solid| {
                        [0, 2].iter().all(|&i| s.min[i] >= plan.ground.min[i] && s.max[i] <= plan.ground.max[i])
                    };
                    assert!(belt.laid.iter().all(on), "{belt:?} off the ground");
                }
            }
        }
    }

    #[test]
    fn a_station_grows_a_floor_an_item_and_an_item_rides_its_belt() {
        let plan = Plan::of(&app()).unwrap();
        let held = |waiting| Held { waiting, ..Held::default() };
        let work = Work { held: vec![held(0), held(3), held(99)], ..Work::default() };
        let grown = plan.clone().holding(&work);
        let high = |i: usize| (grown.sites[i].body.max[1] - plan.sites[i].body.max[1]) / (FLOOR * plan.cell);
        assert!(high(0) == 0. && (high(1) - 3.).abs() < 0.01 && (high(2) - MOST as f32).abs() < 0.01);
        let belt = &plan.belts[0];
        let on = |gone| plan.item(&Moving { belt: 0, gone, tone: Tone::Onward }).unwrap().top();
        for (gone, end) in [(0., belt.way[0]), (99., belt.way[belt.way.len() - 1])] {
            assert!((on(gone)[0] - end[0]).abs() < 1e-4 && (on(gone)[2] - end[1]).abs() < 1e-4);
        }
    }

    #[test]
    fn the_pointer_finds_the_station_it_is_on() {
        for flat in [false, true] {
            let plan = Plan::of(&app()).unwrap();
            let plan = if flat { plan.flat() } else { plan };
            let camera = plan.camera(&Canvas { flat, ..Canvas::default() }, 1.5).unwrap();
            for (i, site) in plan.sites.iter().enumerate() {
                let (x, y) = camera.project(site.body.top()).unwrap();
                assert_eq!(plan.under(&camera, x, y), Some(i), "flat {flat}");
            }
            assert_eq!(plan.under(&camera, 0.001, 0.001), None);
        }
    }

    #[test]
    fn any_graph_has_a_plan() {
        assert_eq!(Plan::of(&Factory::default()), None);
        let many = |n: usize| {
            let stations = (0..n).map(|i| station(&i.to_string(), Kind::Queue { auto: false }, &[])).collect();
            Plan::of(&Factory { stations, ..Factory::default() })
        };
        assert!(many(MAX_STATIONS).is_some() && many(MAX_STATIONS + 1).is_none());
        // To itself, round in a ring, to nowhere: a broken file is drawn as far as it reads.
        let queue = || Kind::Queue { auto: false };
        let stations = vec![
            station("a", queue(), &["a", "b", "none"]),
            station("b", queue(), &["c"]),
            station("c", queue(), &["a"]),
        ];
        let plan = Plan::of(&Factory { stations, ..Factory::default() }).unwrap();
        assert_eq!(
            plan.belts.iter().map(|belt| (belt.from, belt.to)).collect::<Vec<_>>(),
            [(0, Some(0)), (0, Some(1)), (1, Some(2)), (2, Some(0))]
        );
    }

    #[test]
    fn a_click_opens_a_card_a_second_closes_it_and_a_turn_from_above_is_none() {
        let mut canvas = Canvas::default();
        canvas.step(Step::Pick(Some("fix".into())));
        assert_eq!(canvas.picked.as_deref(), Some("fix"));
        canvas.step(Step::Pick(Some("fix".into())));
        assert_eq!(canvas.picked, None);
        canvas.step(Step::Orbit { yaw: 20., pitch: 0. });
        assert_ne!(canvas.view, View::default());
        canvas.step(Step::Flat(true));
        canvas.step(Step::Orbit { yaw: 20., pitch: 0. });
        assert_eq!(canvas.view, View::default());
    }
}
