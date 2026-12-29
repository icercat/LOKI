//! The window decides when to walk. This module follows the work area
//! where the character was left, optionally crossing a shared side.

use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize};

use crate::{
    avatar::{self, Stand},
    place,
};

const STEP: Duration = Duration::from_millis(16);
/// Heights of itself, each second.
const PACE: f64 = 0.55;
/// In points for each second, each second.
const GRAVITY: f64 = 2_600.0;
/// The part of a walk spent on setting off, and again on coming to a stop.
const EASING: f64 = 0.15;
/// Whoever just moved it by hand may not be done.
const LEFT_ALONE: Duration = Duration::from_secs(3);
/// Closer than this it is not worth setting off, in points.
const SHORTEST: f64 = 40.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Gait {
    Walk,
    Fall,
}

/// What the window has to show, and for how long.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Outing {
    gait: Gait,
    /// -1 to the left, 1 to the right, 0 straight down.
    direction: i32,
    ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Course {
    gait: Gait,
    from: (i32, i32),
    to: (i32, i32),
    lasts: Duration,
}

/// The part of the screen that the foot may stand on.
#[derive(Debug, Clone, Copy)]
struct Ground {
    left: i32,
    right: i32,
    floor: i32,
    scale: f64,
}

/// Windows shares one physical desktop. macOS shares logical points, so
/// compare neighbouring displays in points and convert back for placement.
fn pixels_per_unit(scale: f64) -> f64 {
    if cfg!(target_os = "macos") {
        scale
    } else {
        1.0
    }
}

#[derive(Debug, Clone, Copy)]
struct Surface {
    left: i32,
    right: i32,
    top: i32,
    floor: i32,
    scale: f64,
}

impl Surface {
    fn of(monitor: &tauri::Monitor) -> Self {
        let area = monitor.work_area();
        let scale = monitor.scale_factor();
        let coord = |n: i32| (f64::from(n) / pixels_per_unit(scale)).round() as i32;
        Self {
            left: coord(area.position.x),
            right: coord(area.position.x.saturating_add_unsigned(area.size.width)),
            top: coord(area.position.y),
            floor: coord(area.position.y.saturating_add_unsigned(area.size.height)),
            scale,
        }
    }

    fn ground(self, height: f64) -> Ground {
        let scale = self.scale / pixels_per_unit(self.scale);
        // Reserve room for a bubble at rest, but not at an internal seam.
        let margin = (avatar::widest(height) * scale / 2.0).ceil() as i32;
        Ground {
            left: self.left + margin,
            right: self.right - margin,
            floor: self.floor,
            scale,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Crossing {
    edge: i32,
    destination: Surface,
}

/// One horizontal neighbour at most. A gap, a taskbar along the shared
/// edge or a corner contact is not a place for the character to walk.
fn route(
    foot: (i32, i32),
    here: Surface,
    others: impl Iterator<Item = Surface>,
    start: &avatar::WalkStart,
    share: f64,
) -> Option<(Course, Option<Crossing>)> {
    let height = start.height;
    let ground = here.ground(height);
    if !start.single_screen && foot.1 == ground.floor && share != 0.0 {
        let right = share > 0.0;
        let edge = if right { here.right } else { here.left };
        let neighbour = others
            .filter(|other| {
                let near = if right { other.left } else { other.right };
                let headroom = here.floor.min(other.floor) - here.top.max(other.top);
                let other_scale = other.scale / pixels_per_unit(other.scale);
                near == edge && f64::from(headroom) >= height * ground.scale.max(other_scale)
            })
            .min_by_key(|other| other.floor.abs_diff(here.floor));
        if let Some(destination) = neighbour {
            let next = destination.ground(height);
            let mut span = ground;
            if right {
                span.right = next.right;
            } else {
                span.left = next.left;
            }
            // Leave enough distance to step up. At a flush edge there is
            // no room to do so without jumping on the very first frame.
            let can_step = here.floor <= destination.floor
                || f64::from(foot.0.abs_diff(edge)) > (height * ground.scale / 2.0).ceil();
            if can_step
                && let Some(course) = plan(foot, span, height, share)
                && (next.left..=next.right).contains(&course.to.0)
            {
                return Some((course, Some(Crossing { edge, destination })));
            }
        }
    }
    plan(foot, ground, height, share).map(|course| (course, None))
}

impl Crossing {
    /// Step up before the leading edge crosses, and descend only after the
    /// trailing edge clears it. This also handles unequal taskbar heights.
    fn position(self, course: Course, x: i32, source_scale: f64, height: f64) -> (i32, f64) {
        let arrived = if course.to.0 > course.from.0 {
            x >= self.edge
        } else {
            x < self.edge
        };
        let (end, floor, scale) = if arrived {
            (course.to.0, self.destination.floor, self.destination.scale)
        } else {
            (course.from.0, course.from.1, source_scale)
        };
        let shared = course.from.1.min(self.destination.floor);
        let half = (height * scale / pixels_per_unit(scale) / 2.0).ceil() as i32;
        let distance = |at: i32| at.abs_diff(self.edge).saturating_sub(half as u32);
        let fraction = f64::from(distance(x)) / f64::from(distance(end).max(1));
        (
            shared + (f64::from(floor - shared) * fraction).round() as i32,
            scale,
        )
    }
}

fn plan(foot: (i32, i32), ground: Ground, height: f64, share: f64) -> Option<Course> {
    let (x, y) = foot;
    let points = |pixels: i32| f64::from(pixels) / ground.scale;
    if y < ground.floor {
        let seconds = (2.0 * points(ground.floor - y) / GRAVITY).sqrt();
        return Some(Course {
            gait: Gait::Fall,
            from: foot,
            to: (x, ground.floor),
            lasts: Duration::from_secs_f64(seconds),
        });
    }
    // Towards the side it wants to go to, as far as there is room.
    let share = share.clamp(-1.0, 1.0);
    let room = if share < 0.0 {
        x - ground.left
    } else {
        ground.right - x
    };
    let distance = (f64::from(room.max(0)) * share).round() as i32;
    if points(distance.abs()) < SHORTEST {
        return None;
    }
    let seconds = points(distance.abs()) / (height * PACE) / (1.0 - EASING);
    Some(Course {
        gait: Gait::Walk,
        from: foot,
        to: (x + distance, y),
        lasts: Duration::from_secs_f64(seconds),
    })
}

/// How much of the way is behind after this share of the time.
fn progress(gait: Gait, time: f64) -> f64 {
    let time = time.clamp(0.0, 1.0);
    if gait == Gait::Fall {
        return time * time;
    }
    let speed = 1.0 / (1.0 - EASING);
    let start = |time: f64| speed * time * time / (2.0 * EASING);
    if time < EASING {
        start(time)
    } else if time > 1.0 - EASING {
        1.0 - start(1.0 - time)
    } else {
        speed * (time - EASING / 2.0)
    }
}

impl Course {
    fn at(&self, elapsed: Duration) -> (i32, i32) {
        let time = elapsed.as_secs_f64() / self.lasts.as_secs_f64().max(f64::EPSILON);
        let done = progress(self.gait, time);
        let between = |from: i32, to: i32| from + (f64::from(to - from) * done).round() as i32;
        (
            between(self.from.0, self.to.0),
            between(self.from.1, self.to.1),
        )
    }
}

/// Sets off, unless there is nowhere to go. `share` is how much of the room on
/// one side to use: from -1, all the way to the left, to 1.
pub fn set_off(app: &AppHandle, share: f64) -> Option<Outing> {
    let window = avatar::window(app)?;
    let stand = app.state::<Stand>();
    let size = window.outer_size().ok()?;
    let walk = stand.begin_outing(LEFT_ALONE)?;
    let outing = walk.id;
    let Some(monitor) = place::monitor_for_window(&window, walk.foot) else {
        stand.end_outing(outing);
        return None;
    };
    let here = Surface::of(&monitor);
    let unit = pixels_per_unit(here.scale);
    let foot = (
        (f64::from(walk.foot.0) / unit).round() as i32,
        (f64::from(walk.foot.1) / unit).round() as i32,
    );
    let neighbours = if walk.single_screen {
        Vec::new()
    } else {
        app.available_monitors().unwrap_or_default()
    };
    let others = neighbours.iter().map(Surface::of);
    let Some((course, crossing)) = route(foot, here, others, &walk, share) else {
        stand.end_outing(outing);
        return None;
    };
    let bounds = (crossing.is_none() && (walk.single_screen || walk.bounded))
        .then(|| avatar::Bounds::of(&monitor));
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let stand = app.state::<Stand>();
        let start = Instant::now();
        let mut steps = tokio::time::interval(STEP);
        let mut last_scale = here.scale;
        loop {
            steps.tick().await;
            let elapsed = start.elapsed();
            let (x, y) = course.at(elapsed);
            let (y, scale) = crossing.map_or((y, here.scale), |path| {
                path.position(course, x, here.scale, walk.height)
            });
            let unit = pixels_per_unit(scale);
            let size: PhysicalSize<u32> = if scale == here.scale {
                size
            } else {
                size.to_logical::<f64>(here.scale).to_physical(scale)
            };
            let at = PhysicalPosition::new(
                (f64::from(x) * unit).round() as i32 - size.width as i32 / 2,
                (f64::from(y) * unit).round() as i32 - size.height as i32,
            );
            let at = bounds.map_or(at, |area| area.constrain(at, size));
            let foot = (at.x + size.width as i32 / 2, at.y + size.height as i32);
            // Somebody else has the say once the outing was called off.
            let is_on = stand.step(outing, foot, (at.x, at.y), || {
                if last_scale != scale {
                    last_scale = scale;
                    place::put(&window, at, size, scale)
                } else {
                    place::shift(&window, at, scale)
                }
            });
            if !is_on {
                return;
            }
            if elapsed >= course.lasts {
                return stand.end_outing(outing);
            }
        }
    });
    Some(Outing {
        gait: course.gait,
        direction: (course.to.0 - course.from.0).signum(),
        ms: course.lasts.as_millis() as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROUND: Ground = Ground {
        left: 260,
        right: 3_580,
        floor: 2_080,
        scale: 2.0,
    };

    const MAIN: Surface = Surface {
        left: 0,
        right: 1920,
        top: 0,
        floor: 1040,
        scale: 1.0,
    };
    const LEFT: Surface = Surface {
        left: -1920,
        right: 0,
        top: -40,
        floor: 1000,
        scale: 1.5,
    };

    fn walk(foot: (i32, i32), single_screen: bool) -> avatar::WalkStart {
        avatar::WalkStart {
            id: 1,
            foot,
            height: 150.0,
            bounded: true,
            single_screen,
        }
    }

    #[test]
    fn locked_walk_follows_the_pet_after_a_manual_move() {
        for (here, foot, share) in [(MAIN, (420, 1040), -0.75), (LEFT, (-420, 1000), 0.75)] {
            let start = walk(foot, true);
            let (course, crossing) =
                route(foot, here, [MAIN, LEFT].into_iter(), &start, share).unwrap();
            assert!(crossing.is_none());
            let room = here.ground(start.height);
            assert!((room.left..=room.right).contains(&course.to.0));
            assert_eq!(course.to.1, here.floor);
        }
    }

    #[test]
    fn unlocked_walk_crosses_connected_displays_in_both_directions() {
        for (here, next, foot, share) in [
            (MAIN, LEFT, (420, 1040), -0.75),
            (LEFT, MAIN, (-420, 1000), 0.75),
        ] {
            let start = walk(foot, false);
            let (course, crossing) = route(foot, here, [next].into_iter(), &start, share).unwrap();
            let crossing = crossing.unwrap();
            let position = |x| crossing.position(course, x, here.scale, start.height);
            let room = next.ground(start.height);
            assert!((room.left..=room.right).contains(&course.to.0));
            assert_eq!(position(foot.0), (here.floor, here.scale));
            assert_eq!(position(0).0, 1000);
            assert_eq!(position(course.to.0), (next.floor, next.scale));
        }
    }

    #[test]
    fn walking_does_not_cross_a_gap_a_corner_or_a_stacked_screen() {
        let start = walk((420, 1040), false);
        for other in [
            Surface { right: -20, ..LEFT },
            Surface {
                top: 1000,
                floor: 2000,
                ..LEFT
            },
            Surface {
                top: -1080,
                floor: 0,
                ..MAIN
            },
        ] {
            let (course, crossing) =
                route(start.foot, MAIN, [other].into_iter(), &start, -0.75).unwrap();
            assert!(crossing.is_none());
            assert!(course.to.0 > 0);
        }
        let (drop, crossing) = route((420, 500), MAIN, [LEFT].into_iter(), &start, -0.75).unwrap();
        assert!(crossing.is_none());
        assert_eq!(drop.to, (420, MAIN.floor));
    }

    #[test]
    fn walks_within_its_room_and_arrives() {
        for share in [-9.0, -1.0, -0.4, 0.4, 1.0, 9.0] {
            let course = plan((1_000, 2_080), GROUND, 150.0, share).unwrap();
            assert_eq!(course.gait, Gait::Walk);
            assert!((GROUND.left..=GROUND.right).contains(&course.to.0));
            assert_eq!((course.to.0 - 1_000).signum() as f64, share.signum());
            assert_eq!(course.at(Duration::ZERO), course.from);
            assert_eq!(course.at(course.lasts), course.to);
            assert_eq!(course.at(course.lasts * 2), course.to);
        }
    }

    #[test]
    fn stays_when_there_is_no_room() {
        assert_eq!(plan((260, 2_080), GROUND, 150.0, -1.0), None);
        assert_eq!(plan((1_000, 2_080), GROUND, 150.0, 0.0), None);
        let narrow = Ground {
            right: 200,
            ..GROUND
        };
        assert_eq!(plan((260, 2_080), narrow, 150.0, 1.0), None);
    }

    #[test]
    fn falls_straight_down_and_faster_and_faster() {
        let course = plan((500, 80), GROUND, 150.0, 1.0).unwrap();
        assert_eq!((course.gait, course.to), (Gait::Fall, (500, 2_080)));
        let half = course.at(course.lasts / 2);
        assert_eq!(half, (500, 580));
    }

    #[test]
    fn a_walk_has_no_jumps() {
        let mut last = 0.0;
        for step in 1..=1_000 {
            let now = progress(Gait::Walk, f64::from(step) / 1_000.0);
            assert!((0.0..0.0013).contains(&(now - last)), "{step}");
            last = now;
        }
        assert!((last - 1.0).abs() < 1e-9);
    }
}
