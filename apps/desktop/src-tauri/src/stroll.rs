//! Lets the character walk along the bottom of its screen, and fall down to it
//! when it was left somewhere above. The window decides when; this decides
//! where to, and moves it.

use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Manager, PhysicalPosition};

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
    let (foot, height) = stand.ready_to_go(LEFT_ALONE)?;
    let monitor = place::monitor_at(app, foot.0, foot.1 - 40)?;
    let (area, scale) = (monitor.work_area(), monitor.scale_factor());
    // With room for the bubble, or it would have to jump aside to speak.
    let margin = (avatar::widest(height) / 2.0 * scale).ceil() as i32;
    let ground = Ground {
        left: area.position.x + margin,
        right: area.position.x + area.size.width as i32 - margin,
        floor: area.position.y + area.size.height as i32,
        scale,
    };
    let course = plan(foot, ground, height, share)?;
    let size = window.outer_size().ok()?;
    let bounds = stand.bounded().then(|| avatar::Bounds::of(&monitor));
    let outing = stand.begin_outing();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let stand = app.state::<Stand>();
        let start = Instant::now();
        let mut steps = tokio::time::interval(STEP);
        loop {
            steps.tick().await;
            let elapsed = start.elapsed();
            let foot = course.at(elapsed);
            let at =
                PhysicalPosition::new(foot.0 - size.width as i32 / 2, foot.1 - size.height as i32);
            let at = bounds.map_or(at, |area| area.constrain(at, size));
            let foot = (at.x + size.width as i32 / 2, at.y + size.height as i32);
            // Somebody else has the say once the outing was called off.
            let is_on = stand.step(outing, foot, (at.x, at.y), || {
                place::shift(&window, at, scale)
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
