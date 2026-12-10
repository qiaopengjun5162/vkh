//! vkh —— 视频知识库（Video Knowledge Hub）。
//!
//! 把「视频吸收」从一次性任务变成可跨项目复用的资产库：任何项目收到链接，
//! 先查 Obsidian vault 里有没有处理过；命中就复用，没有才生产。
//!
//! 设计约束（与历史 Python 版 `00-CONFIG/video-notes-tools/` 对齐，现已纯 Rust 实现）：
//! - 唯一事实源是 vault 里的普通 md 文件，不依赖会被 iCloud 收走的索引；
//! - ID 归一、URL 归一、五类归档的扫描顺序必须与旧脚本逐字节等价；
//! - 退出码语义固定：0 命中 / 1 未找到 / 2 参数错 / 3 命中但缺文件。
//!
//! 与 MoonPub / Hermes 的结合点就是 `--json` + 退出码：调用方不需要解析人话。

pub mod archive;
pub mod cases;
pub mod collect;
pub mod id;
pub mod intake;
pub mod rules;
pub mod tools;
pub mod vault;
