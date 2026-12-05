//! Built-in OCR with PaddleOCR's PP-OCR models (Apache-2.0), run by the
//! pure-Rust `rten` engine: no system OCR, no external program, no network.
//!
//! Pipeline, following PaddleOCR's inference defaults:
//! 1. Detection (DB): the image is resized so its longer side is at most
//!    960 px (sides multiples of 32), normalized with ImageNet mean/std in
//!    BGR order; the probability map is thresholded at 0.3, connected
//!    regions with a mean score ≥ 0.6 become boxes, expanded ("unclipped")
//!    by `area · 1.5 / perimeter`.
//! 2. Recognition (SVTR/CTC): each box is cropped, resized to height 48
//!    (any width, no padding), normalized to [-1, 1] (BGR); the output is
//!    decoded greedily (blank = 0, the dictionary, then a space).
//! 3. Boxes are grouped into lines by vertical overlap and joined
//!    ([`crate::join_words`]).
//!
//! Detection runs on a private pool of at most four threads; recognition
//! runs boxes concurrently on the same pool (one line gains little from
//! more threads, several lines do).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rten::{Model, RunOptions, ThreadPool};
use rten_tensor::NdTensor;
use rten_tensor::prelude::*;
use sp_core::Rect;
use sp_image::resample::{Filter, resize};
use sp_image::{Image, Order};

use crate::{OcrEngine, OcrResult};

type Error = Box<dyn std::error::Error + Send + Sync>;

const DET_LIMIT: usize = 960;
const DET_THRESH: f32 = 0.3;
const BOX_THRESH: f32 = 0.6;
const UNCLIP: f32 = 1.5;
const REC_HEIGHT: usize = 48;
const REC_MAX_WIDTH: usize = 2400;
const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const STD: [f32; 3] = [0.229, 0.224, 0.225];

pub struct PpOcr {
    det: Model,
    rec: Model,
    /// Blank first, then the dictionary, then a space.
    chars: Vec<String>,
    /// Detection pool (up to four threads).
    pool: Arc<ThreadPool>,
    /// One single-thread pool per recognition worker.
    line_pools: Vec<Arc<ThreadPool>>,
}

/// Model files of a folder: `*det*.onnx`, `*rec*.onnx`, `*keys*.txt` or `*dict*.txt`.
pub fn find_models(dir: &Path) -> Option<(PathBuf, PathBuf, PathBuf)> {
    let entries: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.filter_map(|e| e.ok().map(|e| e.path())).collect();
    let find = |pred: &dyn Fn(&str) -> bool| {
        let mut v: Vec<&PathBuf> = entries.iter().filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| pred(&n.to_ascii_lowercase()))).collect();
        v.sort();
        v.first().map(|p| (*p).clone())
    };
    let det = find(&|n| n.ends_with(".onnx") && n.contains("det"))?;
    let rec = find(&|n| n.ends_with(".onnx") && n.contains("rec"))?;
    let keys = find(&|n| n.ends_with(".txt") && (n.contains("keys") || n.contains("dict")))?;
    Some((det, rec, keys))
}

impl PpOcr {
    pub fn load(dir: &Path) -> Result<Self, String> {
        let (det, rec, keys) = find_models(dir).ok_or_else(|| format!("no PP-OCR models in {}", dir.display()))?;
        let det = Model::load_file(&det).map_err(|e| format!("{}: {e}", det.display()))?;
        let rec = Model::load_file(&rec).map_err(|e| format!("{}: {e}", rec.display()))?;
        let dict = std::fs::read_to_string(&keys).map_err(|e| format!("{}: {e}", keys.display()))?;
        let mut chars = vec![String::new()];
        chars.extend(dict.lines().map(|l| l.trim_end_matches('\r').to_string()));
        chars.push(" ".into());
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(1, 4);
        let line_pools = (0..threads).map(|_| Arc::new(ThreadPool::with_num_threads(1))).collect();
        Ok(Self { det, rec, chars, pool: Arc::new(ThreadPool::with_num_threads(threads)), line_pools })
    }

    fn opts(pool: &Arc<ThreadPool>) -> Option<RunOptions> {
        Some(RunOptions::default().with_thread_pool(Some(pool.clone())))
    }

    /// Text boxes in image coordinates (x, y, w, h).
    pub fn detect(&self, img: &Image) -> Result<Vec<[usize; 4]>, Error> {
        let (w, h) = (img.width() as usize, img.height() as usize);
        let ratio = (DET_LIMIT as f32 / w.max(h) as f32).min(1.0);
        let rh = (((h as f32 * ratio) / 32.0).round() as usize * 32).max(32);
        let rw = (((w as f32 * ratio) / 32.0).round() as usize * 32).max(32);
        let small = resize(img, rw as u32, rh as u32, if rw < w { Filter::Area } else { Filter::Bilinear });
        let bgr = bgr_planes(&small);
        let mut data = Vec::with_capacity(3 * rw * rh);
        for c in 0..3 {
            data.extend(bgr[c].iter().map(|v| (v - MEAN[c]) / STD[c]));
        }
        let input = NdTensor::from_data([1, 3, rh, rw], data);
        let out: NdTensor<f32, 4> = self.det.run_one(input.view().into(), Self::opts(&self.pool))?.try_into()?;
        let map: Vec<f32> = out.iter().copied().collect();
        let boxes = db_boxes(&map, rw, rh);
        let (sx, sy) = (w as f32 / rw as f32, h as f32 / rh as f32);
        Ok(boxes
            .into_iter()
            .filter_map(|[x0, y0, x1, y1]| {
                let x0 = ((x0 * sx).floor().max(0.0)) as usize;
                let y0 = ((y0 * sy).floor().max(0.0)) as usize;
                let x1 = ((x1 * sx).ceil() as usize).min(w);
                let y1 = ((y1 * sy).ceil() as usize).min(h);
                (x1 > x0 + 2 && y1 > y0 + 2).then_some([x0, y0, x1 - x0, y1 - y0])
            })
            .collect())
    }

    /// Text and confidence of one cropped line image.
    pub fn recognize_line(&self, crop: &Image) -> Result<(String, f32), Error> {
        self.recognize_line_on(crop, &self.pool)
    }

    fn recognize_line_on(&self, crop: &Image, pool: &Arc<ThreadPool>) -> Result<(String, f32), Error> {
        let (w, h) = (crop.width() as usize, crop.height() as usize);
        let target = ((REC_HEIGHT as f32 * w as f32 / h.max(1) as f32).ceil() as usize).clamp(16, REC_MAX_WIDTH);
        let line = resize(crop, target as u32, REC_HEIGHT as u32, if target < w { Filter::Area } else { Filter::Bilinear });
        let bgr = bgr_planes(&line);
        let mut data = Vec::with_capacity(3 * REC_HEIGHT * target);
        for plane in &bgr {
            data.extend(plane.iter().map(|v| (v - 0.5) / 0.5));
        }
        let input = NdTensor::from_data([1, 3, REC_HEIGHT, target], data);
        let out: NdTensor<f32, 3> = self.rec.run_one(input.view().into(), Self::opts(pool))?.try_into()?;
        let [_, t, classes] = out.shape();
        let flat: Vec<f32> = out.iter().copied().collect();
        Ok(ctc_decode(&flat, t, classes, &self.chars))
    }
}

/// A process-wide engine, loaded on first use and released after
/// [`IDLE_RELEASE`] without use (the models take ~40 MB in memory).
pub fn shared(dir: &Path) -> Result<Arc<PpOcr>, String> {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Instant;

    struct Slot {
        dir: PathBuf,
        engine: Arc<PpOcr>,
        used: Instant,
    }
    static SLOT: Mutex<Option<Slot>> = Mutex::new(None);
    static REAPER: AtomicBool = AtomicBool::new(false);

    let mut slot = SLOT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = slot.as_mut().filter(|s| s.dir == dir) {
        s.used = Instant::now();
        return Ok(s.engine.clone());
    }
    let engine = Arc::new(PpOcr::load(dir)?);
    *slot = Some(Slot { dir: dir.to_path_buf(), engine: engine.clone(), used: Instant::now() });
    if !REAPER.swap(true, Ordering::AcqRel) {
        std::thread::spawn(|| {
            loop {
                std::thread::sleep(IDLE_RELEASE / 4);
                let mut slot = SLOT.lock().unwrap_or_else(|e| e.into_inner());
                if slot.as_ref().is_some_and(|s| s.used.elapsed() >= IDLE_RELEASE) {
                    *slot = None;
                }
                if slot.is_none() {
                    REAPER.store(false, Ordering::Release);
                    break;
                }
            }
        });
    }
    Ok(engine)
}

pub const IDLE_RELEASE: std::time::Duration = std::time::Duration::from_secs(180);

/// B, G, R planes in [0, 1], composited over white.
fn bgr_planes(img: &Image) -> [Vec<f32>; 3] {
    let (ri, bi) = match img.order() {
        Order::Rgba => (0, 2),
        Order::Bgra => (2, 0),
    };
    let n = img.width() as usize * img.height() as usize;
    let mut planes = [Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n)];
    for p in img.data().chunks_exact(4) {
        let white = 255 - u32::from(p[3]);
        let v = |c: u8| (u32::from(c) + white).min(255) as f32 / 255.0;
        planes[0].push(v(p[bi]));
        planes[1].push(v(p[1]));
        planes[2].push(v(p[ri]));
    }
    planes
}

/// DB post-processing on a probability map: boxes (x0, y0, x1, y1) in map pixels.
pub fn db_boxes(map: &[f32], w: usize, h: usize) -> Vec<[f32; 4]> {
    let mut seen = vec![false; w * h];
    let mut out = Vec::new();
    let mut stack = Vec::new();
    for start in 0..w * h {
        if seen[start] || map[start] <= DET_THRESH {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        let (mut sum, mut n) = (0.0f32, 0usize);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
            sum += map[i];
            n += 1;
            let mut push = |j: usize| {
                if !seen[j] && map[j] > DET_THRESH {
                    seen[j] = true;
                    stack.push(j);
                }
            };
            if x > 0 {
                push(i - 1);
            }
            if x + 1 < w {
                push(i + 1);
            }
            if y > 0 {
                push(i - w);
            }
            if y + 1 < h {
                push(i + w);
            }
        }
        let (bw, bh) = ((x1 - x0 + 1) as f32, (y1 - y0 + 1) as f32);
        if n < 4 || bw.min(bh) < 3.0 || sum / (n as f32) < BOX_THRESH {
            continue;
        }
        let d = bw * bh * UNCLIP / (2.0 * (bw + bh));
        out.push([x0 as f32 - d, y0 as f32 - d, x1 as f32 + 1.0 + d, y1 as f32 + 1.0 + d]);
    }
    out
}

/// Greedy CTC decoding: best class per step, repeats and blanks dropped.
pub fn ctc_decode(probs: &[f32], steps: usize, classes: usize, chars: &[String]) -> (String, f32) {
    let mut text = String::new();
    let mut prev = 0usize;
    let (mut conf, mut n) = (0.0f32, 0usize);
    for t in 0..steps {
        let row = &probs[t * classes..(t + 1) * classes];
        let (best, p) = row.iter().copied().enumerate().fold((0, f32::MIN), |acc, (i, v)| if v > acc.1 { (i, v) } else { acc });
        if best != 0 && best != prev {
            if let Some(c) = chars.get(best) {
                text.push_str(c);
                conf += p;
                n += 1;
            }
        }
        prev = best;
    }
    (text, if n > 0 { conf / n as f32 } else { 0.0 })
}

/// Groups recognized boxes into lines: top to bottom, left to right.
pub fn group_lines(mut items: Vec<([usize; 4], String)>) -> Vec<String> {
    items.sort_by_key(|(b, _)| b[1] + b[3] / 2);
    let mut lines: Vec<Vec<([usize; 4], String)>> = Vec::new();
    for it in items {
        let (b, _) = &it;
        let yc = b[1] as f32 + b[3] as f32 / 2.0;
        let joined = lines.last_mut().filter(|l| {
            let (lb, _) = &l[0];
            let lyc = lb[1] as f32 + lb[3] as f32 / 2.0;
            (yc - lyc).abs() < 0.5 * b[3].min(lb[3]) as f32
        });
        match joined {
            Some(l) => l.push(it),
            None => lines.push(vec![it]),
        }
    }
    lines
        .into_iter()
        .map(|mut l| {
            l.sort_by_key(|(b, _)| b[0]);
            let words: Vec<String> = l.into_iter().map(|(_, t)| t).collect();
            crate::join_words(&words)
        })
        .collect()
}

impl OcrEngine for PpOcr {
    fn recognize(&self, img: &Image) -> Result<OcrResult, String> {
        // Tiny snips are upscaled so text reaches the size the models expect.
        let img = if img.height() < 64 {
            let k = (64.0 / img.height().max(1) as f32).min(4.0);
            resize(img, (img.width() as f32 * k) as u32, (img.height() as f32 * k) as u32, Filter::Bilinear)
        } else {
            img.clone()
        };
        let boxes = self.detect(&img).map_err(|e| e.to_string())?;
        let threads = self.line_pools.len().min(boxes.len().max(1));
        // Longest lines first, dealt round-robin, so workers finish together.
        let mut order: Vec<usize> = (0..boxes.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(boxes[i][2] * 1024 / boxes[i][3].max(1)));
        let shares: Vec<Vec<[usize; 4]>> = (0..threads).map(|t| order.iter().skip(t).step_by(threads).map(|&i| boxes[i]).collect()).collect();
        let results: Vec<([usize; 4], String)> = std::thread::scope(|s| {
            let handles: Vec<_> = shares
                .iter()
                .zip(&self.line_pools)
                .map(|(part, pool)| {
                    let img = &img;
                    s.spawn(move || {
                        part.iter()
                            .filter_map(|b| {
                                let crop = img.crop(Rect::new(b[0] as i32, b[1] as i32, b[2] as i32, b[3] as i32));
                                let (text, conf) = self.recognize_line_on(&crop, pool).ok()?;
                                (conf >= 0.5 && !text.trim().is_empty()).then(|| (*b, text.trim().to_string()))
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
        });
        Ok(OcrResult { lines: group_lines(results) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_finds_blobs_and_unclips() {
        let (w, h) = (40, 20);
        let mut map = vec![0.0f32; w * h];
        for y in 8..12 {
            for x in 5..25 {
                map[y * w + x] = 0.9;
            }
        }
        map[2 * w + 35] = 0.95; // a single noisy pixel is ignored
        let b = db_boxes(&map, w, h);
        assert_eq!(b.len(), 1);
        let [x0, y0, x1, y1] = b[0];
        // 20×4 region, d = 80·1.5 / 48 = 2.5.
        assert_eq!([x0, y0, x1, y1], [2.5, 5.5, 27.5, 14.5]);
    }

    #[test]
    fn ctc_greedy_decoding() {
        let chars: Vec<String> = ["", "a", "b", " "].iter().map(|s| s.to_string()).collect();
        // a a _ a b _ b  → "aab" … repeats collapse, blanks separate.
        let steps = [1, 1, 0, 1, 2, 0, 2];
        let mut probs = vec![0.0f32; steps.len() * 4];
        for (t, &c) in steps.iter().enumerate() {
            probs[t * 4 + c] = 0.9;
        }
        let (text, conf) = ctc_decode(&probs, steps.len(), 4, &chars);
        assert_eq!(text, "aabb");
        assert!((conf - 0.9).abs() < 1e-6);
    }

    #[test]
    fn lines_are_grouped_and_ordered() {
        let items = vec![
            ([200, 12, 50, 20], "world".to_string()),
            ([10, 10, 80, 22], "Hello".to_string()),
            ([10, 50, 30, 20], "文字".to_string()),
            ([45, 52, 30, 20], "识别".to_string()),
        ];
        assert_eq!(group_lines(items), ["Hello world", "文字识别"]);
    }

    /// End to end with real models: SP_PPOCR_MODELS=<dir> and a test image
    /// SP_PPOCR_IMAGE=<png>; skipped otherwise.
    #[test]
    fn real_models_when_available() {
        let (Some(dir), Some(img)) = (std::env::var_os("SP_PPOCR_MODELS"), std::env::var_os("SP_PPOCR_IMAGE")) else { return };
        let ocr = PpOcr::load(Path::new(&dir)).unwrap();
        let image = sp_image::codec::decode(&std::fs::read(img).unwrap()).unwrap();
        let t = std::time::Instant::now();
        let r = ocr.recognize(&image).unwrap();
        eprintln!("{:?} in {:?}", r.lines, t.elapsed());
        let t = std::time::Instant::now();
        let boxes = ocr.detect(&image).unwrap();
        let det = t.elapsed();
        let r2 = ocr.recognize(&image).unwrap();
        eprintln!("warm: {:?} total, detection {det:?}, {} boxes", t.elapsed() - det, boxes.len());
        assert_eq!(r, r2);
        assert!(!r.lines.is_empty());
    }
}
