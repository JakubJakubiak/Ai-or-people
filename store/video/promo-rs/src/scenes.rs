//! The edit: scene list (loaded from scenes.toml) and how each scene is drawn.

use std::path::Path;

use image::RgbaImage;
use serde::Deserialize;
use tiny_skia::Pixmap;

use crate::gfx::{self, Fonts, H, W};

pub const FPS: f64 = 30.0;

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Full-frame opening shot with a stacked headline.
    Hook,
    /// Phone with a 3-2-1 countdown.
    Quiz,
    /// Plain phone shot.
    Phone,
    /// Phone that shakes at the moment of a wrong answer.
    Fail,
    /// Quick cuts of several reveals.
    Montage,
    /// Phone zoomed in on the tip panel.
    Tip,
    /// Closing card.
    End,
}

#[derive(Deserialize, Clone)]
pub struct Caption {
    pub from: f64,
    pub to: f64,
    pub white: String,
    pub yellow: String,
}

#[derive(Deserialize, Clone)]
pub struct Scene {
    pub kind: Kind,
    /// Start in the gameplay recording (seconds).
    #[serde(default)]
    pub src: f64,
    pub dur: f64,
    /// Seconds of live footage; the last frame is held for the rest.
    pub live: Option<f64>,
    /// Source row the zoom of a `tip` scene centres on.
    #[serde(default = "default_focus")]
    pub focus_y: f32,
    /// Scene second of the "correct" sound.
    pub ding: Option<f64>,
    /// Scene second of the "wrong" sound (and of the shake in a `fail` scene).
    pub buzz: Option<f64>,
    /// Countdown ticks in a `quiz` scene.
    #[serde(default)]
    pub ticks: bool,
    /// Recording seconds of the reveals in a `montage` scene (0.6 s each).
    #[serde(default)]
    pub montage: Vec<f64>,
    #[serde(default)]
    pub caption: Vec<Caption>,
}

fn default_focus() -> f32 {
    2000.0
}

#[derive(Deserialize)]
pub struct Config {
    /// First source row of the ad banner (painted over).
    #[serde(default = "default_ad_top")]
    pub ad_top: u32,
    pub scene: Vec<Scene>,
}

fn default_ad_top() -> u32 {
    2196
}

impl Config {
    pub fn load(path: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        Ok(toml::from_str(&std::fs::read_to_string(path)?)?)
    }

    pub fn total(&self) -> f64 {
        self.scene.iter().map(|s| s.dur).sum()
    }

    /// Start time of every scene.
    pub fn cuts(&self) -> Vec<f64> {
        let mut t = 0.0;
        self.scene
            .iter()
            .map(|s| {
                let start = t;
                t += s.dur;
                start
            })
            .collect()
    }
}

pub struct Ctx {
    pub fonts: Fonts,
    pub icon: RgbaImage,
    pub shadow: Pixmap,
}

/// Draws one frame. `t` is the time inside the scene, `global_t` the time in
/// the whole video, `src` the gameplay frame (empty for the end card).
pub fn render_frame(ctx: &Ctx, sc: &Scene, i: usize, global_t: f32, src: &[u8]) -> Pixmap {
    let t = i as f32 / FPS as f32;
    let mut pm = Pixmap::new(W, H).expect("canvas");

    match sc.kind {
        Kind::Hook => gfx::full_bleed(&mut pm, src, 1.0 + 0.06 * t / sc.dur as f32),
        Kind::End => gfx::end_card(&mut pm, &ctx.fonts, &ctx.icon, t, global_t),
        _ => {
            gfx::background(&mut pm, global_t);
            let mut shake = 0;
            if sc.kind == Kind::Fail {
                let at = sc.buzz.unwrap_or(1.9) as f32;
                if (at..at + 0.4).contains(&t) {
                    shake = (18.0 * (t * 90.0).sin() * (1.0 - (t - at) / 0.4)).round() as i32;
                }
            }
            let (scale, focus) = match sc.kind {
                Kind::Tip => (1.0 + 0.55 * (t / 1.2).min(1.0), sc.focus_y),
                Kind::Montage => (1.0 + 0.04 * ((t % 0.6) / 0.6), 0.0),
                _ => (1.0, 0.0),
            };
            gfx::draw_phone(&mut pm, &ctx.shadow, src, scale, focus, shake);
            if sc.kind == Kind::Quiz && sc.ticks {
                gfx::countdown(&mut pm, &ctx.fonts, t);
            }
        }
    }

    for c in &sc.caption {
        if (c.from as f32..c.to as f32).contains(&t) {
            let age = t - c.from as f32;
            if sc.kind == Kind::Hook {
                gfx::stacked(&mut pm, &ctx.fonts, &c.white, &c.yellow, age, 820.0);
            } else {
                gfx::caption(&mut pm, &ctx.fonts, &c.white, &c.yellow, age, 150.0, sc.kind == Kind::Tip);
            }
        }
    }
    if sc.kind != Kind::Hook || i > 0 {
        gfx::flash(&mut pm, t);
    }
    pm
}
