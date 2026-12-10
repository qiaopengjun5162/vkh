//! 生产辅助工具：热词纠正 / 元信息检查 / 抽帧 / OCR。
//!
//! 这些是 Python 正本 Skill scripts 里辅助脚本的等价移植：
//! - `correct_terms.py` → terms（两级热词纠正）
//! - `inspect_meta.py`  → meta（yt-dlp JSON 精简 + format 推荐）
//! - `extract_frames.sh`→ frames（ffmpeg 抽帧）
//! - `ocr_slides.sh`    → ocr（tesseract 幻灯片 OCR）
//!
//! 与正本一样：terms 默认只报告不写回，--inplace 才改；review 级词绝不自动替换。

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// 热词表：auto / review 两级。
type TermTable = (BTreeMap<String, String>, BTreeMap<String, String>);

/// 默认热词表路径：与二进制同目录的 terms_zh.json，其次 vault 的 Skill scripts 目录。
pub fn default_terms_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        let sibling = exe.with_file_name("terms_zh.json");
        if sibling.is_file() {
            return sibling;
        }
    }
    let home = std::env::var("HOME").unwrap_or_default();
    // 正本在 Skill 的 scripts/ 下，不在 vault 的 tools/ 目录。
    PathBuf::from(format!(
        "{home}/.workbuddy/skills/video-to-project-notes/scripts/terms_zh.json"
    ))
}

fn load_terms(path: &Path, extra: Option<&Path>) -> Result<TermTable, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("读热词表失败 {}: {e}", path.display()))?;
    let data: Value =
        serde_json::from_str(&text).map_err(|e| format!("热词表不是合法 JSON: {e}"))?;
    let mut auto = BTreeMap::new();
    let mut review = BTreeMap::new();
    if let Some(obj) = data.get("auto").and_then(Value::as_object) {
        for (k, v) in obj {
            if let Some(s) = v.as_str() {
                auto.insert(k.clone(), s.to_string());
            }
        }
    }
    if let Some(obj) = data.get("review").and_then(Value::as_object) {
        for (k, v) in obj {
            if let Some(s) = v.as_str() {
                review.insert(k.clone(), s.to_string());
            }
        }
    }
    if let Some(extra) = extra {
        let t = std::fs::read_to_string(extra).map_err(|e| format!("读自定义热词表失败: {e}"))?;
        let d: Value =
            serde_json::from_str(&t).map_err(|e| format!("自定义热词表不是合法 JSON: {e}"))?;
        if let Some(obj) = d.get("auto").and_then(Value::as_object) {
            for (k, v) in obj {
                if let Some(s) = v.as_str() {
                    auto.insert(k.clone(), s.to_string());
                }
            }
        }
        if let Some(obj) = d.get("review").and_then(Value::as_object) {
            for (k, v) in obj {
                if let Some(s) = v.as_str() {
                    review.insert(k.clone(), s.to_string());
                }
            }
        }
    }
    Ok((auto, review))
}

/// 两级热词纠正的结果。
#[derive(Debug, serde::Serialize)]
pub struct TermsResult {
    pub corrected: String,
    pub auto_hits: BTreeMap<String, usize>,
    pub review_hits: BTreeMap<String, usize>,
    pub unused_auto: Vec<String>,
    pub changed: bool,
}

/// 按误识词长度降序替换，避免短词先替换掉长词的一部分（与正本一致）。
pub fn apply_terms(
    original: &str,
    terms: &Path,
    extra: Option<&Path>,
    no_auto: bool,
) -> Result<TermsResult, String> {
    let (auto, review) = load_terms(terms, extra)?;
    let mut corrected = original.to_string();
    let mut auto_hits = BTreeMap::new();
    if !no_auto {
        let mut wrongs: Vec<&String> = auto.keys().collect();
        wrongs.sort_by_key(|w| std::cmp::Reverse(w.len())); // 长度降序
        for wrong in wrongs {
            let n = corrected.matches(wrong.as_str()).count();
            if n > 0 {
                auto_hits.insert(wrong.clone(), n);
                corrected = corrected.replace(wrong.as_str(), &auto[wrong]);
            }
        }
    }
    let mut review_hits = BTreeMap::new();
    for w in review.keys() {
        let n = corrected.matches(w.as_str()).count();
        if n > 0 {
            review_hits.insert(w.clone(), n);
        }
    }
    let unused_auto = auto
        .keys()
        .filter(|w| !auto_hits.contains_key(*w))
        .cloned()
        .collect();
    Ok(TermsResult {
        changed: corrected != original,
        corrected,
        auto_hits,
        review_hits,
        unused_auto,
    })
}

fn human_size(n: u64) -> String {
    let mut v = n as f64;
    for unit in ["B", "KB", "MB", "GB"] {
        if v < 1024.0 {
            return format!("{v:.0}{unit}");
        }
        v /= 1024.0;
    }
    format!("{v:.1}TB")
}

/// 读 yt-dlp --dump-single-json 输出，打印精简元信息与最小音轨/低清视频流推荐。
pub fn inspect_meta(path: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("读 meta 失败: {e}"))?;
    let d: Value = serde_json::from_str(&text).map_err(|e| format!("meta 不是合法 JSON: {e}"))?;
    let s = |k: &str| d.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let mut out = String::new();
    out.push_str(&format!("标题: {}\n", s("title")));
    out.push_str(&format!("UP主: {}\n", s("uploader")));
    out.push_str(&format!(
        "时长(秒): {}\n",
        d.get("duration")
            .and_then(Value::as_u64)
            .map(|n| n.to_string())
            .unwrap_or_else(|| "?".into())
    ));
    out.push_str(&format!("发布日期: {}\n", s("upload_date")));

    let subs: Vec<String> = d
        .get("subtitles")
        .and_then(Value::as_object)
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default();
    let autos: Vec<String> = d
        .get("automatic_captions")
        .and_then(Value::as_object)
        .map(|o| o.keys().take(8).cloned().collect())
        .unwrap_or_default();
    out.push_str(&format!("字幕轨: {:?}\n", subs));
    out.push_str(&format!("自动字幕轨: {:?}\n", autos));

    let size_of = |f: &Value| -> u64 {
        f.get("filesize")
            .and_then(Value::as_u64)
            .or_else(|| f.get("filesize_approx").and_then(Value::as_u64))
            .unwrap_or(0)
    };
    let mut audio: Vec<&Value> = Vec::new();
    let mut video: Vec<&Value> = Vec::new();
    if let Some(formats) = d.get("formats").and_then(Value::as_array) {
        for f in formats {
            let vc = f.get("vcodec").and_then(Value::as_str).unwrap_or("");
            let ac = f.get("acodec").and_then(Value::as_str).unwrap_or("");
            if vc == "none" && ac != "none" {
                audio.push(f);
            } else if vc != "none" && ac == "none" {
                video.push(f);
            }
        }
    }
    let abr_of = |f: &Value| f.get("abr").and_then(Value::as_f64).unwrap_or(0.0);
    audio.sort_by(|a, b| {
        abr_of(a)
            .partial_cmp(&abr_of(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    video.sort_by_key(|a| size_of(a));

    out.push_str("\n推荐音轨(最小码率, 识别用):\n");
    for f in audio.iter().take(3) {
        let fid = f.get("format_id").and_then(Value::as_str).unwrap_or("?");
        let ext = f.get("ext").and_then(Value::as_str).unwrap_or("?");
        out.push_str(&format!(
            "  -f {fid:>6}  ext={ext}  abr={}  ~{}\n",
            f.get("abr")
                .map(|v| v.to_string())
                .unwrap_or_else(|| "?".into()),
            human_size(size_of(f))
        ));
    }
    out.push_str("推荐视频流(低清, 抽帧用):\n");
    for f in video.iter().take(3) {
        let fid = f.get("format_id").and_then(Value::as_str).unwrap_or("?");
        let ext = f.get("ext").and_then(Value::as_str).unwrap_or("?");
        let res = f.get("resolution").and_then(Value::as_str).unwrap_or("?");
        out.push_str(&format!(
            "  -f {fid:>6}  ext={ext}  {res}  ~{}\n",
            human_size(size_of(f))
        ));
    }
    if !audio.is_empty() {
        let hint = if subs.is_empty() && autos.is_empty() {
            "无字幕, 必须走 ASR"
        } else {
            "有字幕, 优先下字幕"
        };
        out.push_str(&format!("\nSUBTITLE_HINT: {hint}\n"));
    }
    Ok(out)
}

/// ffmpeg 抽帧：对每个时间点执行 ffmpeg -ss <t> -i <video> -frames:v 1 -q:v 2。
pub fn extract_frames(
    video: &Path,
    out_dir: &Path,
    times: &[String],
) -> Result<Vec<String>, String> {
    std::fs::create_dir_all(out_dir).map_err(|e| format!("建输出目录失败: {e}"))?;
    let mut lines = Vec::new();
    for t in times {
        let name = format!("f_{t}.jpg");
        let dest = out_dir.join(&name);
        let status = Command::new("ffmpeg")
            .args(["-loglevel", "error", "-ss", t, "-i"])
            .arg(video)
            .args(["-frames:v", "1", "-q:v", "2"])
            .arg(&dest)
            .arg("-y")
            .status()
            .map_err(|e| format!("调用 ffmpeg 失败（PATH 里有 ffmpeg 吗？）: {e}"))?;
        if !status.success() {
            return Err(format!("ffmpeg 抽帧失败: t={t}s"));
        }
        lines.push(format!("frame at {t}s -> {}", dest.display()));
    }
    Ok(lines)
}

/// tesseract 幻灯片 OCR：对帧目录里的 jpg/png 逐张跑，写入 slides_ocr.txt。
/// 没有 tesseract 时返回提示、不算失败（与正本一致）。
pub fn ocr_slides(dir: &Path, out: Option<&Path>) -> Result<String, String> {
    let has = Command::new("sh")
        .args(["-c", "command -v tesseract >/dev/null 2>&1"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !has {
        return Ok("找不到 tesseract，跳过 OCR（不影响主流程）".to_string());
    }
    let dest = out
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| dir.join("slides_ocr.txt"));
    let mut content = String::new();
    let mut frames: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("读帧目录失败: {e}"))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            matches!(
                p.extension().and_then(|x| x.to_str()),
                Some("jpg") | Some("jpeg") | Some("png")
            )
        })
        .collect();
    frames.sort();
    for f in frames {
        let name = f.file_name().and_then(|x| x.to_str()).unwrap_or("?");
        content.push_str(&format!("=== {name} ===\n"));
        let output = Command::new("tesseract")
            .arg(&f)
            .args(["stdout", "-l", "chi_sim+eng", "--psm", "6"])
            .output();
        if let Ok(o) = output {
            let text = String::from_utf8_lossy(&o.stdout);
            for line in text.lines().filter(|l| !l.trim().is_empty()) {
                content.push_str(line);
                content.push('\n');
            }
        }
    }
    std::fs::write(&dest, &content).map_err(|e| format!("写 OCR 文本失败: {e}"))?;
    let lines = content.lines().count();
    Ok(format!("OCR 文本: {} ({lines} 行)", dest.display()))
}

#[cfg(test)]
mod tests {
    use super::apply_terms;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn terms_respects_length_order_and_review_never_replaces() {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("vkh_terms_{}_{}.json", std::process::id(), n));
        fs::write(
            &path,
            r#"{"auto":{"KVcache":"KV cache","cache":"cache"},"review":{"window":"winnow"}}"#,
        )
        .unwrap();
        let r = apply_terms("KVcache and cache and window", &path, None, false).unwrap();
        let _ = fs::remove_file(&path);
        assert_eq!(r.corrected, "KV cache and cache and window");
        assert_eq!(r.auto_hits.get("KVcache"), Some(&1));
        assert_eq!(r.review_hits.get("window"), Some(&1)); // 只报告，未替换
        assert!(r.corrected.contains("window"));
    }
}
