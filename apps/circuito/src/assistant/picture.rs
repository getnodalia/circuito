// SPDX-License-Identifier: MIT OR Apache-2.0
//! A picture of the work for the model: the drawing, the board and the panel under it, as the
//! person sees them and without the chat.

use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use circuito_app::agent::Hands;
use egui::{ColorImage, Context, Rect};
use nodalia_assistant::{Image, ToolOutput};
use serde_json::{json, Value};

use super::paint_soon;

/// The frames drawn before the picture, for what was just shown to be laid out and painted.
const SETTLE: u32 = 4;
/// The longest side of the picture given to the model.
const LONGEST: u32 = 1568;
/// How long what is still being worked out may hold the picture back.
const UNSETTLED: Duration = Duration::from_secs(10);
/// How long the window has to give it.
const PATIENCE: Duration = Duration::from_secs(30);

/// A picture on its way.
pub struct Shot {
    call: Value,
    asked: Instant,
    frames: u32,
    rx: Option<Receiver<Arc<ColorImage>>>,
    image: Option<Result<Arc<ColorImage>, String>>,
}

/// Shows what was asked for, waits for it to be drawn and takes the picture. True when there is
/// one, or an error to give.
pub fn ready(hands: &mut Hands, shot: &mut Option<Shot>, ctx: &Context, input: &Value) -> bool {
    if shot.as_ref().is_some_and(|s| s.call != *input) {
        *shot = None;
    }
    let shot = shot.get_or_insert_with(|| Shot {
        call: input.clone(),
        asked: Instant::now(),
        frames: 0,
        rx: None,
        image: hands.show(input).err().map(Err),
    });
    if let Some(Ok(image)) = shot.rx.as_ref().map(Receiver::try_recv) {
        shot.image = Some(Ok(image));
    }
    let waited = shot.asked.elapsed();
    if shot.image.is_none() && waited > PATIENCE {
        shot.image = Some(Err("the window did not draw in time: try again".to_owned()));
    }
    if shot.image.is_some() {
        return true;
    }
    if hands.settled() || waited > UNSETTLED {
        shot.frames += 1;
    }
    if shot.frames >= SETTLE && shot.rx.is_none() {
        let (tx, rx) = channel();
        let wake = ctx.clone();
        ctx.request_screenshot(move |image| {
            let _ = tx.send(image);
            paint_soon(&wake);
        });
        shot.rx = Some(rx);
    }
    paint_soon(ctx);
    false
}

/// The picture [`ready`] took, of the part of the window at `content`.
pub fn take(
    shot: &mut Option<Shot>,
    content: Rect,
    scale: f32,
    input: &Value,
) -> Result<ToolOutput, String> {
    let image = shot
        .take()
        .filter(|s| s.call == *input)
        .and_then(|s| s.image)
        .ok_or("there is no picture: the window has to be open to take one")??;
    Ok(ToolOutput {
        value: json!({"picture": "what is on screen, without the chat"}),
        images: vec![Image::png(&png(&image, content, scale)?)],
    })
}

/// The part of the window at `points` as a PNG no larger than the model takes.
fn png(window: &ColorImage, points: Rect, scale: f32) -> Result<Vec<u8>, String> {
    let [width, height] = window.size.map(|n| u32::try_from(n).unwrap_or(0));
    let rgb: Vec<u8> = window
        .pixels
        .iter()
        .flat_map(|p| [p.r(), p.g(), p.b()])
        .collect();
    let mut picture =
        image::RgbImage::from_raw(width, height, rgb).ok_or("the picture is broken")?;
    let px = |v: f32, most: u32| (v * scale).round().clamp(0.0, most as f32) as u32;
    let (x0, y0) = (px(points.left(), width), px(points.top(), height));
    let (x1, y1) = (px(points.right(), width), px(points.bottom(), height));
    if x1 > x0 + 1 && y1 > y0 + 1 {
        picture = image::imageops::crop_imm(&picture, x0, y0, x1 - x0, y1 - y0).to_image();
    }
    let long = picture.width().max(picture.height());
    if long > LONGEST {
        let to = |n: u32| (u64::from(n) * u64::from(LONGEST) / u64::from(long)).max(1) as u32;
        let (w, h) = (to(picture.width()), to(picture.height()));
        picture = image::imageops::resize(&picture, w, h, image::imageops::FilterType::Triangle);
    }
    let mut out = std::io::Cursor::new(Vec::new());
    picture
        .write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, Color32};

    #[test]
    fn the_picture_is_the_work_and_fits_what_the_model_takes() {
        let window = ColorImage::filled([4000, 2000], Color32::RED);
        let work = Rect::from_min_max(pos2(0.0, 40.0), pos2(1600.0, 1000.0));
        let out = image::load_from_memory(&png(&window, work, 2.0).unwrap()).unwrap();
        assert_eq!((out.width(), out.height()), (1568, 940));
        // A place that is not known yet is the whole window.
        let out = image::load_from_memory(&png(&window, Rect::NOTHING, 1.0).unwrap()).unwrap();
        assert_eq!((out.width(), out.height()), (1568, 784));
    }
}
