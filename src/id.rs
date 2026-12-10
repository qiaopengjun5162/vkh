//! 来源 ID 归一：把任意链接 / 关键词压成一个稳定 ID。
//!
//! 这一层对齐历史 `00-CONFIG/video-notes-tools/check_video.py` 的 `source_id` /
//! `normalize_url` 必须逐字节等价——ID 一分叉，同一条视频在两套工具里就是两条，
//! 查重会静默失效（不报错，只是「没找到」，然后重复下载一遍）。
//!
//! 归一顺序固定：平台 ID（bili / yt / gh）→ web(host/path)。
//! 平台 ID 优先，因为链接上的追踪参数可能把 URL 改得面目全非，但 BV 号不会变。

use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

/// B站 BV 号：BV + 10 位字母数字。
pub static BV_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(BV[0-9A-Za-z]{10})").expect("BV_RE 是合法正则"));

/// YouTube 视频 ID：watch?v= / shorts/ / embed/ / youtu.be/ 后面 11 位。
pub static YT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?:youtube\.com/(?:watch\?(?:.*&)?v=|shorts/|embed/)|youtu\.be/)([A-Za-z0-9_-]{11})",
    )
    .expect("YT_RE 是合法正则")
});

/// GitHub 仓库：owner/repo。
pub static GH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"github\.com/([A-Za-z0-9_.-]+)/([A-Za-z0-9_.-]+)").expect("GH_RE 是合法正则")
});

/// 分享链接里的追踪参数。不剔掉的话，同一篇文章换个分享渠道就变成「没处理过」。
pub static TRACKING_PARAMS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    [
        "spm_id_from",
        "vd_source",
        "from",
        "seid",
        "share_source",
        "share_medium",
        "share_plat",
        "share_session_id",
        "share_tag",
        "timestamp",
        "unique_k",
        "utm_source",
        "utm_medium",
        "utm_campaign",
        "utm_term",
        "utm_content",
        "fbclid",
        "gclid",
        "ref",
        "ref_src",
        "feature",
        "si",
        "t",
        "trackid",
    ]
    .into_iter()
    .collect()
});

/// 把链接压成 `host/path?有效query`：去掉协议、末尾斜杠、片段和追踪参数。
///
/// 非 http(s) 输入原样小写返回（BV 号、标题关键词走这条路）。
pub fn normalize_url(url: &str) -> String {
    let u = url.trim();
    if u.is_empty() {
        return String::new();
    }
    let lower = u.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return lower;
    }

    let after_scheme = match u.find("://") {
        Some(i) => &u[i + 3..],
        None => u,
    };

    // authority 到第一个 / ? # 为止
    let auth_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let authority = &after_scheme[..auth_end];
    let rest = &after_scheme[auth_end..];

    // 先切片段，再切 query
    let without_fragment = match rest.find('#') {
        Some(i) => &rest[..i],
        None => rest,
    };
    let (path, query) = match without_fragment.find('?') {
        Some(i) => (&without_fragment[..i], &without_fragment[i + 1..]),
        None => (without_fragment, ""),
    };

    // Python 是 rstrip("/")：去掉所有尾部斜杠
    let path = path.trim_end_matches('/');

    let mut keep: Vec<(String, String)> = Vec::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = match pair.find('=') {
            Some(i) => (&pair[..i], &pair[i + 1..]),
            None => (pair, ""),
        };
        let k = percent_decode_plus(k);
        let v = percent_decode_plus(v);
        if TRACKING_PARAMS.contains(k.to_lowercase().as_str()) {
            continue;
        }
        keep.push((k, v));
    }
    keep.sort();

    let mut out = format!("{}{}", authority.to_lowercase(), path);
    if !keep.is_empty() {
        let q = keep
            .iter()
            .map(|(k, v)| format!("{}={}", quote_plus(k), quote_plus(v)))
            .collect::<Vec<_>>()
            .join("&");
        out.push('?');
        out.push_str(&q);
    }
    out
}

/// 把任意链接 / 关键词归一成稳定 ID。
///
/// 返回空串表示「认不出来」——调用方不该拿空串去比对。
pub fn source_id(query: &str) -> String {
    let q = query.trim();
    if let Some(c) = BV_RE.captures(q) {
        return format!("bili:{}", &c[1]);
    }
    if let Some(c) = YT_RE.captures(q) {
        return format!("yt:{}", &c[1]);
    }
    if let Some(c) = GH_RE.captures(q) {
        let mut repo = c[2].to_string();
        if repo.ends_with(".git") {
            repo.truncate(repo.len() - 4);
        }
        return format!("gh:{}/{}", &c[1], repo).to_lowercase();
    }
    let norm = normalize_url(q);
    if !norm.is_empty() && norm.contains('/') {
        let truncated: String = norm.chars().take(80).collect();
        return format!("web:{truncated}");
    }
    String::new()
}

/// 历史归档的 id 有裸 BV 号、也有 `bili:` 前缀，比对时两边都认。
pub fn id_aliases(eid: &str) -> Vec<String> {
    let lower = eid.to_lowercase();
    let mut out = vec![lower.clone()];
    if let Some(rest) = lower.strip_prefix("bili:") {
        out.push(rest.to_string());
    }
    out
}

/// 判断两个 ID 是否指向同一条来源（含 bili: 前缀别名）。
///
/// 比旧脚本多做一步：旧脚本的 `id_aliases` 只在 entry 自己带 `bili:` 前缀时才补裸 BV，
/// 所以「entry 是裸 BV、query 归一后带前缀」这一方向要靠后续的 URL / 原标题兜底。
/// 这里按「核心 ID」比较，两个方向都认，少一次兜底失败。
///
/// 只对 `bili:` 剥前缀：`gh:` / `yt:` / `web:` 剥了会让 `owner/repo`、
/// `host/path` 这种裸串误命中，宁可少认也不要错认。
pub fn ids_match(a: &str, b: &str) -> bool {
    core_id(a) == core_id(b)
}

/// 去掉 `bili:` 前缀后的核心 ID（小写）。
fn core_id(s: &str) -> String {
    let lower = s.to_lowercase();
    lower
        .strip_prefix("bili:")
        .map(str::to_string)
        .unwrap_or(lower)
}

/// `unquote_plus`：`%XX` 解码，`+` 视为空格。
fn percent_decode_plus(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16);
                let lo = (bytes[i + 2] as char).to_digit(16);
                match (hi, lo) {
                    (Some(h), Some(l)) => {
                        out.push((h * 16 + l) as u8);
                        i += 3;
                    }
                    _ => {
                        out.push(bytes[i]);
                        i += 1;
                    }
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `quote_plus`：保留 `A-Za-z0-9_.-~`，空格写成 `+`，其余 percent-encode。
fn quote_plus(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => {
                out.push(*b as char)
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bv_wins_over_share_params() {
        assert_eq!(
            source_id(
                "https://www.bilibili.com/video/BV1hzkBzEEK9?spm_id_from=333.999&vd_source=abc"
            ),
            "bili:BV1hzkBzEEK9"
        );
    }

    #[test]
    fn bare_bv_is_accepted() {
        assert_eq!(source_id("BV1hzkBzEEK9"), "bili:BV1hzkBzEEK9");
    }

    #[test]
    fn youtube_variants_collapse_to_one_id() {
        for u in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://youtu.be/dQw4w9WgXcQ",
            "https://www.youtube.com/shorts/dQw4w9WgXcQ",
            "https://www.youtube.com/embed/dQw4w9WgXcQ",
        ] {
            assert_eq!(source_id(u), "yt:dQw4w9WgXcQ", "{u}");
        }
    }

    #[test]
    fn github_id_drops_git_suffix_and_lowercases() {
        assert_eq!(
            source_id("https://github.com/Owner/Repo.git"),
            "gh:owner/repo"
        );
    }

    #[test]
    fn tracking_params_do_not_split_the_same_article() {
        let a = normalize_url("https://mp.weixin.qq.com/s/abc?utm_source=x&spm_id_from=1");
        let b = normalize_url("https://mp.weixin.qq.com/s/abc");
        assert_eq!(a, b);
        assert_eq!(a, "mp.weixin.qq.com/s/abc");
    }

    #[test]
    fn meaningful_query_survives_and_is_sorted() {
        let u = normalize_url("https://example.com/p?b=2&a=1&utm_medium=x");
        assert_eq!(u, "example.com/p?a=1&b=2");
    }

    #[test]
    fn trailing_slashes_and_fragment_are_removed() {
        assert_eq!(
            normalize_url("https://Example.COM/path///#section"),
            "example.com/path"
        );
    }

    #[test]
    fn non_http_input_is_lowercased_not_parsed() {
        assert_eq!(normalize_url("BV1hzkBzEEK9"), "bv1hzkbzeek9");
    }

    #[test]
    fn web_id_truncates_at_80_chars() {
        let long = format!("https://example.com/{}", "a".repeat(200));
        let id = source_id(&long);
        assert!(id.starts_with("web:example.com/"));
        assert_eq!(id.chars().count(), 4 + 80);
    }

    #[test]
    fn bili_prefix_and_bare_bv_are_the_same_source() {
        assert!(ids_match("bili:BV1hzkBzEEK9", "bv1hzkbzeek9"));
        assert!(ids_match("BV1hzkBzEEK9", "bili:BV1hzkBzEEK9"));
        assert!(!ids_match("bili:BV1hzkBzEEK9", "BV1AAAAAAAAA"));
    }

    #[test]
    fn trackid_is_a_tracking_param_and_full_share_url_normalizes() {
        // B站分享链接里 trackid 也是追踪参数，不能让它把同一条视频判成新的。
        let full = "https://www.bilibili.com/video/BV12NkBzrEmo?spm_id_from=333.788.player.switch&vd_source=bba3c74b0f6a3741d178163e8828d21b&trackid=web_related_0.router-related-2589621-48s8n.1796713036937.103";
        assert_eq!(normalize_url(full), "www.bilibili.com/video/BV12NkBzrEmo");
        assert_eq!(source_id(full), "bili:BV12NkBzrEmo");
    }

    #[test]
    fn meaningful_p_query_survives_on_bili() {
        // 白名单不能过宽：分P p=2 是有效 query，不能被当追踪参数剔掉。
        let norm = normalize_url("https://www.bilibili.com/video/BV12NkBzrEmo?p=2");
        assert!(norm.contains("p=2"), "{norm}");
    }

    #[test]
    fn quote_plus_matches_python_urlencode() {
        assert_eq!(quote_plus("a b"), "a+b");
        assert_eq!(quote_plus("a/b"), "a%2Fb");
        assert_eq!(quote_plus("中文"), "%E4%B8%AD%E6%96%87");
    }

    #[test]
    fn percent_decode_treats_plus_as_space() {
        assert_eq!(percent_decode_plus("a+b"), "a b");
        assert_eq!(percent_decode_plus("%E4%B8%AD"), "中");
        assert_eq!(percent_decode_plus("%zz"), "%zz");
    }
}
