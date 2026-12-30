//! Small motions over a live layer (`live_layer`), under the window's own content: Core Animation
//! plays them in the window server, so a mark that breathes for as long as an agent works asks the
//! app for no frame. The caller says what is there; a motion that only moved keeps its beat.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use objc2::rc::Retained;
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGColor, CGMutablePath};
use objc2_foundation::{NSArray, NSNumber, NSString};
use objc2_quartz_core::{
    CAAnimation, CAFrameRateRange, CAKeyframeAnimation, CALayer, CAMediaTiming, CAMediaTimingFunction, CAShapeLayer,
    CATransaction, kCALineCapRound, kCALineJoinRound,
};

/// Red, green, blue and alpha, 0 to 1.
pub type Colour = [f32; 4];

/// What of a mark a track moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Of {
    Opacity,
    /// About its middle (`Mark::at`).
    Scale,
    /// Points down from where it is (negative: up).
    Drop,
    /// Where its line starts and ends, shares of its length.
    Start,
    End,
}

/// One property over a cycle: `(when, value)`, `when` from 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Track(pub Of, pub Vec<(f32, f32)>);

/// A drawn mark: `points` round `at` (points from the live layer's top left, y down), a line or filled,
/// and how it moves (`tracks`, over `secs`, again and again, or once from when it is first said).
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub key: String,
    pub at: [f32; 2],
    pub points: Vec<[f32; 2]>,
    pub closed: bool,
    pub line: Option<(Colour, f32)>,
    pub fill: Option<Colour>,
    /// Its opacity where no track says.
    pub opacity: f32,
    pub tracks: Vec<Track>,
    pub secs: f32,
    pub once: bool,
}

/// The marks shown, each on a layer of its own, by key.
pub(crate) struct Motions {
    host: Retained<CALayer>,
    marks: RefCell<HashMap<String, (Retained<CAShapeLayer>, Mark)>>,
    scale: Cell<CGFloat>,
}

impl Motions {
    /// Over `under`, clipped to it.
    pub(crate) fn over(under: &CALayer) -> Self {
        let host = CALayer::new();
        host.setGeometryFlipped(true);
        host.setMasksToBounds(true);
        under.addSublayer(&host);
        Self { host, marks: RefCell::default(), scale: Cell::new(1.) }
    }

    pub(crate) fn resize(&self, w: CGFloat, h: CGFloat) {
        let to = CGRect { origin: CGPoint { x: 0., y: 0. }, size: CGSize { width: w, height: h } };
        if self.host.frame() != to {
            at_once(|| self.host.setFrame(to));
        }
    }

    /// Shows `marks` and no other. One said before with the same tracks goes on where it is in them.
    pub(crate) fn show(&self, marks: &[Mark], scale: CGFloat) {
        let mut held = self.marks.borrow_mut();
        if held.is_empty() && marks.is_empty() {
            return;
        }
        at_once(|| {
            held.retain(|key, (layer, _)| {
                let stays = marks.iter().any(|mark| mark.key == *key);
                if !stays {
                    layer.removeFromSuperlayer();
                }
                stays
            });
            // Another display's scale: every mark is drawn sharp there, moving on where it is.
            if self.scale.replace(scale) != scale {
                held.values().for_each(|(layer, _)| layer.setContentsScale(scale));
            }
            for mark in marks {
                let was = held.get(&mark.key);
                if was.is_some_and(|(_, was)| was == mark) {
                    continue;
                }
                let plays = was
                    .is_some_and(|(_, was)| (&was.tracks, was.secs, was.once) == (&mark.tracks, mark.secs, mark.once));
                let layer = was.map_or_else(
                    || {
                        let layer = CAShapeLayer::new();
                        // SAFETY: Core Animation's constants.
                        unsafe {
                            layer.setLineCap(kCALineCapRound);
                            layer.setLineJoin(kCALineJoinRound);
                        }
                        self.host.addSublayer(&layer);
                        layer
                    },
                    |(layer, _)| layer.clone(),
                );
                draw(&layer, mark, scale);
                if !plays {
                    layer.removeAllAnimations();
                    for (n, track) in mark.tracks.iter().enumerate() {
                        play(&layer, n, track, mark);
                    }
                }
                held.insert(mark.key.clone(), (layer, mark.clone()));
            }
        });
    }
}

impl Motions {
    /// How many marks move now: `show`'s, their animations not over.
    pub(crate) fn moving(&self) -> usize {
        self.marks
            .borrow()
            .values()
            .filter(|(layer, _)| layer.animationKeys().is_some_and(|keys| !keys.is_empty()))
            .count()
    }
}

/// `f`'s changes with no animation of Core Animation's own.
pub(crate) fn at_once(f: impl FnOnce()) {
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    f();
    CATransaction::commit();
}

fn draw(layer: &CAShapeLayer, mark: &Mark, scale: CGFloat) {
    let path = CGMutablePath::new();
    for (n, [x, y]) in mark.points.iter().enumerate() {
        let (x, y) = (CGFloat::from(*x), CGFloat::from(*y));
        // SAFETY: a path of our own, no transform.
        unsafe {
            match n {
                0 => CGMutablePath::move_to_point(Some(&path), std::ptr::null(), x, y),
                _ => CGMutablePath::add_line_to_point(Some(&path), std::ptr::null(), x, y),
            }
        }
    }
    if mark.closed {
        CGMutablePath::close_subpath(Some(&path));
    }
    let colour = |[r, g, b, a]: Colour| CGColor::new_srgb(r.into(), g.into(), b.into(), a.into());
    layer.setContentsScale(scale);
    layer.setPosition(CGPoint { x: mark.at[0].into(), y: mark.at[1].into() });
    layer.setPath(Some(&path));
    layer.setStrokeColor(mark.line.map(|(line, _)| colour(line)).as_deref());
    layer.setLineWidth(mark.line.map_or(0., |(_, width)| width.into()));
    layer.setFillColor(mark.fill.map(colour).as_deref());
    layer.setOpacity(mark.opacity);
}

fn play(layer: &CAShapeLayer, n: usize, Track(of, keys): &Track, mark: &Mark) {
    let path = match of {
        Of::Opacity => "opacity",
        Of::Scale => "transform.scale",
        Of::Drop => "transform.translation.y",
        Of::Start => "strokeStart",
        Of::End => "strokeEnd",
    };
    let animation = CAKeyframeAnimation::animationWithKeyPath(Some(&NSString::from_str(path)));
    let numbers = |of: &dyn Fn(&(f32, f32)) -> f32| {
        NSArray::from_retained_slice(&keys.iter().map(|key| NSNumber::new_f32(of(key))).collect::<Vec<_>>())
    };
    let ease = CAMediaTimingFunction::functionWithControlPoints(0.4, 0., 0.6, 1.);
    // SAFETY: numbers, as each of these properties takes.
    unsafe { animation.setValues(Some(numbers(&|key| key.1).cast_unchecked())) };
    animation.setKeyTimes(Some(&numbers(&|key| key.0)));
    animation.setTimingFunctions(Some(&NSArray::from_retained_slice(&vec![ease; keys.len().saturating_sub(1)])));
    animation.setDuration(mark.secs.into());
    if !mark.once {
        animation.setRepeatCount(f32::INFINITY);
        // Begun at one moment long past, so marks of one length keep one beat.
        animation.setBeginTime(1.);
    }
    // Slow, small motions: half a display's refreshes are enough.
    let rate = CAFrameRateRange { minimum: 24., maximum: 60., preferred: 30. };
    let as_animation: &CAAnimation = &animation;
    as_animation.setPreferredFrameRateRange(rate);
    layer.addAnimation_forKey(&animation, Some(&NSString::from_str(&n.to_string())));
}

/// The live layer may outlive its view, held by the city's painter: its marks do not.
impl Drop for Motions {
    fn drop(&mut self) {
        at_once(|| self.host.removeFromSuperlayer());
    }
}
