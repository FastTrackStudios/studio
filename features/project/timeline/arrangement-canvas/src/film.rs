//! An item that shows stills side by side (#1144): a video's frames, an
//! image. Each is as wide as its shape makes it at the row's height, shows
//! the item where its left edge stands, and comes from whoever makes them
//! off the window thread ([`Film`]).

use std::sync::Arc;

use kurbo::{Affine, Rect, Shape as _};
use theme::pages::{Canvas as PageCanvas, SlotAt};

use crate::model::Detail;
use crate::picture::image_in;

/// What there is of a still asked for.
#[derive(Debug, Clone, PartialEq)]
pub enum Still {
    Made(peniko::ImageData),
    /// It's being made; this one's drawn until then.
    Meanwhile(peniko::ImageData),
    Waiting,
    /// There's none to come: nothing is drawn there, nor asked again.
    Never,
}

/// An item's stills. Asked as the window draws, so quick.
pub trait Film: Send + Sync {
    /// What it draws now, as a number: another once a still arrives.
    fn key(&self) -> u64;

    /// How wide a still is, of its height.
    ///
    /// # Errors
    /// Not known: yet (true), or ever (false).
    fn aspect(&self) -> Result<f64, bool>;

    /// The still `into` seconds into the item, of a strip `every` seconds
    /// apart, for a row `tall` pixels of the target.
    fn still(&self, into: f64, every: f64, tall: f64) -> Still;

    /// Frames a second it moves at, or none (0, the default).
    fn moving_fps(&self) -> f64 {
        0.0
    }
}

/// Fills its slot with an item's stills.
pub struct FilmDetail {
    slot: &'static str,
    film: Arc<dyn Film>,
    length: f64,
}

impl FilmDetail {
    /// `film` filling `slot` of an item `length` seconds long.
    #[must_use]
    pub fn new(slot: &'static str, film: Arc<dyn Film>, length: f64) -> FilmDetail {
        FilmDetail { slot, film, length }
    }
}

/// How tall the target's pixels are in `at`'s units.
fn scale(at: Affine) -> f64 {
    at.as_coeffs()[3].abs().max(1e-9)
}

impl Detail for FilmDetail {
    fn slot(&self) -> &str {
        self.slot
    }

    fn key(&self) -> u64 {
        self.film.key()
    }

    fn moving_fps(&self) -> f64 {
        self.film.moving_fps()
    }

    fn moving(&self, canvas: &mut dyn PageCanvas, at: Affine, rect: Rect, seconds: f64) -> bool {
        let fps = self.film.moving_fps();
        if fps <= 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
            return true;
        }
        let into = (seconds.max(0.0) * fps).floor() / fps;
        match self.film.still(into, 1.0 / fps, rect.height() * scale(at)) {
            Still::Made(image) => {
                image_in(canvas, at, image, rect, rect);
                true
            }
            Still::Meanwhile(image) => {
                image_in(canvas, at, image, rect, rect);
                false
            }
            Still::Waiting => false,
            Still::Never => true,
        }
    }

    fn paint(&self, canvas: &mut dyn PageCanvas, slot: &SlotAt<'_>, whole: Rect, pixels_per_second: f64) -> bool {
        let rect = slot.rect;
        if rect.width() <= 0.0 || rect.height() <= 0.0 || self.length <= 0.0 || pixels_per_second <= 0.0 {
            return true;
        }
        let aspect = match self.film.aspect() {
            Ok(aspect) => aspect,
            Err(coming) => return !coming,
        };
        let across = (rect.height() * aspect).max(1.0);
        let every = across / pixels_per_second;
        let end = (whole.x0 + self.length * pixels_per_second).min(rect.x1);
        let from = ((rect.x0 - whole.x0) / across).floor().max(0.0) as usize;
        let to = ((end - whole.x0) / across).ceil().max(0.0) as usize;
        let tall = rect.height() * scale(slot.at);
        let mut ready = true;
        canvas.push_clip(slot.at, &rect.to_path(0.1));
        for n in from..to {
            let image = match self.film.still(n as f64 * every, every, tall) {
                Still::Made(image) => image,
                Still::Meanwhile(image) => {
                    ready = false;
                    image
                }
                Still::Waiting => {
                    ready = false;
                    continue;
                }
                Still::Never => continue,
            };
            let left = whole.x0 + n as f64 * across;
            let over = Rect::new(left, rect.y0, left + across, rect.y1);
            let drawn = Rect::new(left.max(rect.x0), rect.y0, (left + across).min(end), rect.y1);
            if drawn.width() > 0.0 {
                image_in(canvas, slot.at, image, over, drawn);
            }
        }
        canvas.pop();
        ready
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use kurbo::BezPath;
    use peniko::Brush;

    use super::*;

    /// Two wide to one tall; the stills asked for kept.
    struct Asked {
        aspect: Result<f64, bool>,
        gives: Still,
        asked: Mutex<Vec<(f64, f64, f64)>>,
    }

    impl Film for Asked {
        fn key(&self) -> u64 {
            1
        }
        fn aspect(&self) -> Result<f64, bool> {
            self.aspect
        }
        fn still(&self, into: f64, every: f64, tall: f64) -> Still {
            self.asked.lock().unwrap().push((into, every, tall));
            self.gives.clone()
        }
        fn moving_fps(&self) -> f64 {
            10.0
        }
    }

    #[derive(Default)]
    struct Images(Vec<Rect>);

    impl PageCanvas for Images {
        fn fill(&mut self, transform: Affine, _: peniko::Fill, brush: &Brush, _: Option<Affine>, shape: &BezPath) {
            assert!(matches!(brush, Brush::Image(_)));
            self.0.push(transform.transform_rect_bbox(shape.bounding_box()));
        }
        fn stroke(&mut self, _: Affine, _: &kurbo::Stroke, _: &Brush, _: &BezPath) {}
        fn push_clip(&mut self, _: Affine, _: &BezPath) {}
        fn push_opacity(&mut self, _: Affine, _: f32, _: &BezPath) {}
        fn pop(&mut self) {}
    }

    fn image() -> peniko::ImageData {
        peniko::ImageData {
            data: peniko::Blob::new(Arc::new(vec![9; 4 * 2 * 4])),
            format: peniko::ImageFormat::Rgba8,
            alpha_type: peniko::ImageAlphaType::Alpha,
            width: 4,
            height: 2,
        }
    }

    /// 10 s at 20 px a second in a slot 50 tall, on a target twice the size:
    /// stills 100 across, so 5 seconds apart. `seen` of it is on screen.
    fn painted(aspect: Result<f64, bool>, gives: Still, seen: (f64, f64)) -> (bool, Vec<Rect>, Vec<(f64, f64, f64)>) {
        let film = Arc::new(Asked {
            aspect,
            gives,
            asked: Mutex::default(),
        });
        let detail = FilmDetail::new("frames", film.clone(), 10.0);
        let slot = SlotAt {
            name: "frames",
            rect: Rect::new(seen.0, 0.0, seen.1, 50.0),
            at: Affine::scale(2.0),
            ink: peniko::Color::WHITE,
        };
        let mut images = Images::default();
        let ready = detail.paint(&mut images, &slot, Rect::new(0.0, 0.0, 200.0, 50.0), 20.0);
        let asked = film.asked.lock().unwrap().clone();
        (ready, images.0, asked)
    }

    #[test]
    fn stills_stand_side_by_side_each_showing_where_it_starts() {
        let (ready, images, asked) = painted(Ok(2.0), Still::Made(image()), (0.0, 200.0));
        assert!(ready);
        assert_eq!(images, [Rect::new(0.0, 0.0, 200.0, 100.0), Rect::new(200.0, 0.0, 400.0, 100.0)]);
        assert_eq!(asked, [(0.0, 5.0, 100.0), (5.0, 5.0, 100.0)]);
    }

    #[test]
    fn only_whats_on_screen_is_asked_for() {
        let (_, images, asked) = painted(Ok(2.0), Still::Made(image()), (150.0, 180.0));
        assert_eq!(
            (images, asked),
            (vec![Rect::new(300.0, 0.0, 360.0, 100.0)], vec![(5.0, 5.0, 100.0)])
        );
    }

    #[test]
    fn whats_being_made_is_drawn_again_and_what_never_comes_isnt() {
        let all = (0.0, 200.0);
        assert_eq!(painted(Ok(2.0), Still::Waiting, all).0, false);
        let (ready, images, _) = painted(Ok(2.0), Still::Meanwhile(image()), all);
        assert_eq!((ready, images.len()), (false, 2));
        let (ready, images, _) = painted(Ok(2.0), Still::Never, all);
        assert_eq!((ready, images.len()), (true, 0));
        assert_eq!(painted(Err(true), Still::Waiting, all).0, false, "not looked at yet");
        let (ready, _, asked) = painted(Err(false), Still::Never, all);
        assert_eq!((ready, asked.len()), (true, 0), "a file that isn't here");
    }

    #[test]
    fn it_moves_a_frame_at_a_time() {
        let film = Arc::new(Asked {
            aspect: Ok(2.0),
            gives: Still::Made(image()),
            asked: Mutex::default(),
        });
        let detail = FilmDetail::new("frames", film.clone(), 10.0);
        let mut images = Images::default();
        assert!(detail.moving(&mut images, Affine::IDENTITY, Rect::new(0.0, 0.0, 64.0, 36.0), 1.26));
        assert_eq!(images.0.len(), 1);
        assert!((film.asked.lock().unwrap()[0].0 - 1.2).abs() < 1e-9);
    }
}
