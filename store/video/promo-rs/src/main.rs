//! Promo video editor for "Human or AI?": cuts a 1080x2400 gameplay recording
//! into a 30 s vertical ad (1080x1920) with captions, effects and a
//! synthesised soundtrack.
//!
//!     cargo run --release -- render <recording.mp4>
//!     cargo run --release -- analyze <recording.mp4>   # when does each round end?

mod audio;
mod gfx;
mod scenes;
mod video;

use std::path::PathBuf;
use std::time::Instant;

use rayon::prelude::*;

use scenes::{Config, Ctx, FPS, Kind};
use video::{Encoder, FrameFeed};

const BATCH: usize = 20;
const FONT: &str = "/System/Library/Fonts/SFNS.ttf";

fn arg_value(args: &[String], name: &str) -> Option<PathBuf> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(PathBuf::from)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let video_dir = here.parent().expect("store/video");

    let (cmd, recording) = match (args.first().map(String::as_str), args.get(1)) {
        (Some(c @ ("render" | "analyze")), Some(r)) => (c, PathBuf::from(r)),
        _ => {
            eprintln!("usage: promo-rs render|analyze <recording.mp4> [--scenes scenes.toml] [--out promo.mp4]");
            std::process::exit(2);
        }
    };
    if cmd == "analyze" {
        video::analyze(&recording);
        return Ok(());
    }

    let scenes_path = arg_value(&args, "--scenes").unwrap_or_else(|| video_dir.join("scenes.toml"));
    let out = arg_value(&args, "--out").unwrap_or_else(|| video_dir.join("promo-30s.mp4"));
    let cfg = Config::load(&scenes_path)?;
    let ctx = Ctx {
        fonts: gfx::Fonts::load(FONT.as_ref())?,
        icon: image::open(video_dir.parent().expect("store").join("icon-512.png"))?.to_rgba8(),
        shadow: gfx::phone_shadow(),
    };

    let started = Instant::now();
    let silent = out.with_extension("silent.mp4");
    let mut encoder = Encoder::new(&silent);
    let cuts = cfg.cuts();
    for (idx, sc) in cfg.scene.iter().enumerate() {
        let frames = (sc.dur * FPS).round() as usize;
        let segments = match sc.kind {
            Kind::End => vec![],
            Kind::Montage => sc.montage.iter().map(|s| (*s, (0.6 * FPS).round() as usize)).collect(),
            _ => vec![(sc.src, (sc.live.unwrap_or(sc.dur) * FPS).round() as usize)],
        };
        let mut feed = FrameFeed::new(&recording, segments, cfg.ad_top);
        let mut done = 0;
        while done < frames {
            let n = BATCH.min(frames - done);
            let sources: Vec<Vec<u8>> = (0..n).map(|_| if sc.kind == Kind::End { Vec::new() } else { feed.next() }).collect();
            let rendered: Vec<Vec<u8>> = sources
                .par_iter()
                .enumerate()
                .map(|(k, src)| {
                    let i = done + k;
                    let global_t = (cuts[idx] + i as f64 / FPS) as f32;
                    video::rgba_to_rgb(scenes::render_frame(&ctx, sc, i, global_t, src).data())
                })
                .collect();
            for frame in &rendered {
                encoder.write_rgb(frame);
            }
            done += n;
        }
        println!("scene {idx} ({:?}) done, {:.1}s of video, {:.1}s elapsed", sc.kind, cuts[idx] + sc.dur, started.elapsed().as_secs_f32());
    }
    encoder.finish();

    let pcm = audio::soundtrack(&cfg);
    let raw = out.with_extension("pcm");
    std::fs::write(&raw, pcm.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>())?;
    video::mux(&silent, &raw, audio::SR, &out);
    std::fs::remove_file(&silent)?;
    std::fs::remove_file(&raw)?;
    println!("{} ({:.1}s)", out.display(), started.elapsed().as_secs_f32());
    Ok(())
}
