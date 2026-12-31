use super::*;
use crate::thumbnail::Thumbnail;

const WIDTH: f32 = 488.;
const HEIGHT: f32 = 184.;
const CENTER_Y: f32 = 80.;
const PAIR_PROGRESS: f32 = 3. / 8.;
const KEYS: [&str; 5] = [
    "sync-art-front",
    "sync-art-left",
    "sync-art-right",
    "sync-art-back-left",
    "sync-art-back-right",
];

struct Print {
    size: f32,
    x: f32,
    y: f32,
    degrees: f32,
}

// Keep the same five paper frames mounted. The inner pair opens first,
// followed by the smaller pair behind it. Empty frames stay in the stack.
fn placement(slot: usize, progress: Option<f32>) -> Print {
    let t = progress.unwrap_or_default().clamp(0., 1.);
    let side = if slot % 2 == 1 { -1. } else { 1. };
    match slot {
        0 => Print {
            size: 150.,
            x: 0.,
            y: 0.,
            degrees: 0.,
        },
        1 | 2 => {
            let open = (t / PAIR_PROGRESS).min(1.);
            Print {
                size: 138.,
                x: side * (11. + 64. * open),
                y: 5. + 5. * open,
                degrees: side * (5. + 3. * open),
            }
        }
        _ => {
            let open = ((t - PAIR_PROGRESS) / PAIR_PROGRESS).clamp(0., 1.);
            Print {
                size: 123.,
                x: side * (24. + 114. * open),
                y: 10. + 16. * open,
                degrees: side * (10. + 6. * open),
            }
        }
    }
}

// Attach the scan's cached image handles even during decode. Rune needs their
// pixel sources in the tree to repaint when a background decode finishes.
fn previews<'a>(
    keys: &[String],
    images: &'a HashMap<String, Thumbnail>,
    progress: Option<f32>,
) -> [Option<(usize, &'a Thumbnail)>; 5] {
    let mut loaded = keys.iter().enumerate().filter_map(|(i, path)| {
        let thumb = images.get(path)?;
        thumb.image.error().is_none().then_some((i, thumb))
    });
    std::array::from_fn(|slot| {
        let t = progress?;
        if slot >= 3 && t <= PAIR_PROGRESS {
            return None;
        }
        loaded.next()
    })
}

fn artwork(thumb: &Thumbnail, size: f32, reduced: bool) -> El {
    let [w, h] = thumb.grid.map_or([size, size], |grid| {
        crate::thumbnail::pixel_fit(grid, size, size)
    });
    let paper = el().size(w, h).clip_rounded(size * 0.035);
    if reduced && (!thumb.image.is_ready() || thumb.image.is_animated()) {
        // Pause only this view of an animated thumbnail, leaving the gallery alone.
        let control = AnimationControl::new();
        control.pause();
        paper.pixels_fit(&thumb.image.controlled(&control), SurfaceFit::Fit)
    } else {
        paper.pixels_fit(thumb.image.pixels(), SurfaceFit::Fit)
    }
}

pub(super) fn fan(
    s: &State,
    p: Style,
    cx: &mut Cx<State>,
    progress: Option<f32>,
    scale: f32,
) -> El {
    let reduced = cx.is_reduced_motion();
    let motion = if reduced {
        Spring::NONE
    } else {
        Spring::new(0.42, 0.)
    };
    let mut fan = el()
        .key("sync-art")
        .size(WIDTH * scale, HEIGHT * scale)
        .frame_motion(Anim::INSTANT);
    fan = if reduced {
        fan.instant_changes()
    } else {
        fan.animated_changes()
    };

    let previews = previews(&s.sync_previews, &s.images, progress);
    for (slot, &key) in KEYS.iter().enumerate().rev() {
        let thumb = previews[slot];
        let print = placement(slot, progress.filter(|_| thumb.is_some()));
        let edge = print.size * scale;
        let mut frame = el()
            .key(key)
            .absolute((WIDTH * scale - edge) * 0.5, CENTER_Y * scale - edge * 0.5)
            .size(edge, edge)
            .center()
            .radius(if slot == 0 { 10. * scale } else { 8. * scale })
            .fill(Color::WHITE)
            .border(0.75 * scale, Color::BLACK.alpha(0.12))
            .shadow(scale, 2. * scale, Color::BLACK.alpha(0.06))
            .shadow(
                5. * scale,
                10. * scale,
                Color::BLACK.alpha(if p.k.dark { 0.22 } else { 0.10 }),
            )
            .frame_motion(Anim::INSTANT)
            .offset(print.x * scale, print.y * scale)
            .offset_motion(motion)
            .rotate(print.degrees.to_radians())
            .rotate_motion(motion);
        if let Some((source, thumb)) = thumb {
            let image = artwork(thumb, edge - 10. * scale, reduced)
                .key(format!("{key}-image-{source}"))
                .transition(Transition::opacity());
            frame = frame.child(image);
        } else if slot == 0
            && let Some(mark) = s.icons.get("mark")
        {
            frame = frame.child(
                el().key("sync-art-mark")
                    .size(72. * scale, 72. * scale)
                    .pixels_fit(mark.pixels(), SurfaceFit::Fit),
            );
        }
        fan = fan.child(frame);
    }
    fan
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_previews_only_use_cached_images_from_this_scan() {
        let cache = ImageCache::new(std::sync::Arc::new(|| {}));
        let failed = cache.load(&b"invalid image"[..]);
        assert!(failed.wait().is_err());
        let image = cache.load(&include_bytes!("../../assets/mark.png")[..]);
        let images = HashMap::from([
            (
                "failed".to_owned(),
                Thumbnail {
                    image: failed,
                    grid: None,
                },
            ),
            ("cached".to_owned(), Thumbnail { image, grid: None }),
        ]);
        let keys = ["failed".to_owned(), "cached".to_owned()];
        assert!(previews(&keys, &images, None).iter().all(Option::is_none));
        assert!(
            previews(&keys[..1], &images, Some(1.))
                .iter()
                .all(Option::is_none)
        );
        let prints = previews(&keys, &images, Some(1.));
        assert_eq!(prints[0].unwrap().0, 1);
        assert!(prints[1..].iter().all(Option::is_none));
    }

    #[test]
    fn sync_prints_open_in_pairs_inside_the_same_frame() {
        let early = Some(3. / 8.);
        let late = Some(6. / 8.);
        assert_eq!(placement(1, early).x, -75.);
        assert_eq!(placement(3, early).x, placement(3, None).x);
        assert_eq!(placement(3, late).x, -138.);
        for progress in [None, Some(0.), early, Some(0.5), late, Some(1.)] {
            for slot in [1, 3] {
                let a = placement(slot, progress);
                let b = placement(slot + 1, progress);
                assert_eq!(a.x, -b.x);
                assert_eq!(a.degrees, -b.degrees);
                let (s, c) = b.degrees.to_radians().sin_cos();
                let reach = b.size * (s + c) * 0.5;
                assert!(b.x + reach < WIDTH * 0.5);
                assert!(CENTER_Y + b.y - reach >= 0.);
                assert!(CENTER_Y + b.y + reach <= HEIGHT);
            }
        }
    }
}
