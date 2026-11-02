//! Video in and out through ffmpeg subprocesses (raw frames over pipes).

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use crate::gfx::{self, SRC_H, SRC_W};
use crate::scenes::FPS;

const FRAME_BYTES: usize = (SRC_W * SRC_H * 4) as usize;

/// Gameplay frames of one scene, read lazily from a list of segments
/// `(start seconds, frame count)`. When the footage runs out the last frame is
/// repeated, so a scene can hold on to a reveal.
pub struct FrameFeed {
    video: PathBuf,
    segments: VecDeque<(f64, usize)>,
    current: Option<(Child, ChildStdout, usize)>,
    last: Option<Vec<u8>>,
    ad_top: u32,
}

impl FrameFeed {
    pub fn new(video: &Path, segments: Vec<(f64, usize)>, ad_top: u32) -> Self {
        Self { video: video.to_path_buf(), segments: segments.into(), current: None, last: None, ad_top }
    }

    fn open(&mut self) -> bool {
        let Some((start, n)) = self.segments.pop_front() else { return false };
        let mut child = Command::new("ffmpeg")
            .args(["-v", "error", "-ss", &format!("{start:.3}"), "-i"])
            .arg(&self.video)
            .args(["-vf", &format!("fps={FPS}"), "-frames:v", &n.to_string(), "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("could not start ffmpeg");
        let out = child.stdout.take().expect("ffmpeg stdout");
        self.current = Some((child, out, n));
        true
    }

    pub fn next(&mut self) -> Vec<u8> {
        loop {
            if self.current.is_none() && !self.open() {
                return self.last.clone().expect("no gameplay frames could be decoded");
            }
            let (child, out, left) = self.current.as_mut().expect("open segment");
            let mut frame = vec![0_u8; FRAME_BYTES];
            if *left > 0 && out.read_exact(&mut frame).is_ok() {
                *left -= 1;
                if *left == 0 {
                    let _ = child.wait();
                    self.current = None;
                }
                gfx::hide_ad(&mut frame, self.ad_top);
                self.last = Some(frame.clone());
                return frame;
            }
            // Segment ended early (or was empty).
            let _ = child.kill();
            let _ = child.wait();
            self.current = None;
            if let Some(last) = &self.last {
                if self.segments.is_empty() {
                    return last.clone();
                }
            }
        }
    }
}

impl Drop for FrameFeed {
    fn drop(&mut self) {
        if let Some((child, _, _)) = self.current.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub struct Encoder {
    child: Child,
    stdin: Option<ChildStdin>,
}

impl Encoder {
    pub fn new(out: &Path) -> Self {
        let mut child = Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", &format!("{}x{}", gfx::W, gfx::H)])
            .args(["-r", &FPS.to_string(), "-i", "-", "-c:v", "libx264", "-preset", "medium", "-crf", "18", "-pix_fmt", "yuv420p"])
            .arg(out)
            .stdin(Stdio::piped())
            .spawn()
            .expect("could not start ffmpeg");
        let stdin = child.stdin.take();
        Self { child, stdin }
    }

    pub fn write_rgb(&mut self, rgb: &[u8]) {
        self.stdin.as_mut().expect("encoder open").write_all(rgb).expect("ffmpeg closed its input");
    }

    pub fn finish(mut self) {
        drop(self.stdin.take());
        let status = self.child.wait().expect("ffmpeg");
        assert!(status.success(), "ffmpeg failed while encoding");
    }
}

/// Drops the alpha channel of a premultiplied RGBA canvas that is fully opaque.
pub fn rgba_to_rgb(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len() / 4 * 3);
    for px in rgba.chunks_exact(4) {
        out.extend_from_slice(&px[..3]);
    }
    out
}

/// Muxes the silent video with the raw 16-bit mono soundtrack.
pub fn mux(video: &Path, audio_raw: &Path, sample_rate: usize, out: &Path) {
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-i"])
        .arg(video)
        .args(["-f", "s16le", "-ar", &sample_rate.to_string(), "-ac", "1", "-i"])
        .arg(audio_raw)
        .args(["-c:v", "copy", "-c:a", "aac", "-b:a", "192k", "-shortest", "-movflags", "+faststart"])
        .arg(out)
        .status()
        .expect("could not start ffmpeg");
    assert!(status.success(), "ffmpeg failed while muxing");
}

/// Finds the moments where a round is answered: the border of the media card
/// turns green (right) or red (wrong). Prints one line per answer.
pub fn analyze(video: &Path) {
    let (w, h) = (540_usize, 1200_usize);
    let mut child = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(video)
        .args(["-vf", "fps=10,scale=540:1200", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .stdout(Stdio::piped())
        .spawn()
        .expect("could not start ffmpeg");
    let mut out = child.stdout.take().expect("stdout");
    let mut buf = vec![0_u8; w * h * 3];
    let mut frame = 0_usize;
    let mut state = "";
    while out.read_exact(&mut buf).is_ok() {
        let (mut green, mut red) = (0, 0);
        for y in (300..1000).step_by(10) {
            for x in 16..30 {
                let p = &buf[(y * w + x) * 3..(y * w + x) * 3 + 3];
                let (r, g, b) = (i32::from(p[0]), i32::from(p[1]), i32::from(p[2]));
                if g > 170 && r < 120 && (100..200).contains(&b) {
                    green += 1;
                } else if r > 200 && (80..160).contains(&g) && (90..180).contains(&b) {
                    red += 1;
                }
            }
        }
        let now = if green >= 6 { "correct" } else if red >= 6 { "wrong" } else { "" };
        if now != state && !now.is_empty() {
            println!("{:7.1}s  {now}", frame as f64 / 10.0);
        }
        state = now;
        frame += 1;
    }
    let _ = child.wait();
}
