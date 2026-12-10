# vkh — Video Knowledge Hub

[![CI](https://github.com/qiaopengjun5162/vkh/actions/workflows/ci.yml/badge.svg)](https://github.com/qiaopengjun5162/vkh/actions/workflows/ci.yml)

视频知识库的命令行工具：**查重、定位、归档、体检**。

唯一事实源是 Obsidian vault 里的 Markdown 与附件；这个二进制只读写那棵目录，
没有数据库、没有服务端、没有后台进程。

```console
$ vkh check BV1mNkBzrEKM
命中 1 条，直接复用，不要重跑
  AI-Native 版本管理引擎
  https://www.bilibili.com/video/BV1mNkBzrEKM
  ...
```

## 为什么有这个项目

原来这套流程是 7 个 Python 脚本（Obsidian `00-CONFIG/video-notes-tools/`），
跑得没问题，但每次都要带解释器、路径靠脚本内硬编码拼接、给别的程序调用还得解析 stdout。

这个 Rust 版本重写的是**同一套契约**，换来三件事：

1. **单二进制分发**：拷一个文件到任何机器就能跑，不需要 Python 环境
2. **`--json` + 退出码稳定**：MoonPub / Hermes 可以直接当库调，不用刮输出
3. **启动快**：约 2ms（Python 约 50ms），适合被别的工具高频调用

**Python 版本已于 2026-12-10 删除**：vkh 完整覆盖查重 / 定档 / 案例 / 规则注入 / 热词 / 元信息 / 抽帧 / OCR 全部能力，
逐字段对账一致后移除。旧 Python 版备份在 `integrations/legacy-python-tools-2026-12-10/`（仅作历史留档，不再是运行依赖）。
唯一保留的 Python 是档 A 的 faster-whisper 转写引擎（Python 库，Rust 无等价实现）。

## 等价性是怎么验过的（历史）

Python 版已于 2026-12-10 删除。下面的对账是**删除前**做过的实测，用来证明 Rust 没有偷偷改契约；
旧脚本现在只在 `integrations/legacy-python-tools-2026-12-10/` 留档，不再是运行依赖，
日常不要再调它。

当时对同一个真实 vault 跑过：

```console
$ vkh --vault "$V" list --json > /tmp/rust.json
$ python3 integrations/legacy-python-tools-2026-12-10/vault/check_video.py \
    --vault "$V" --list --json > /tmp/py.json
```

然后逐字段比对 `id / title / url / url_norm / source_kind / speaker / date / kinds`
以及 `files` 的 `(kind, rel)` 序列。结果：**10 条归档、8 个字段、文件清单零差异**。

五种查询形态（裸 BV 号 / 带追踪参数的链接 / 标题关键词 / 不存在的 BV / GitHub 链接）
命中的 ID 集合与退出码也全部一致。

反向也测过：**Rust 归档写出的 `meta.json`，旧 Python 脚本能完整读出来**，字段一字不差。

现在改 ID / URL / 路径 / 映射规则后，跑 `cargo test`，再用真实 vault 做 `check` 和 `verify` 冒烟。
只有要复核历史契约时才动备份脚本，不要重新部署 Python。

## 安装

```console
$ cd /Users/qiaopengjun/Code/Rust/vkh
$ cargo build --release
$ cp target/release/vkh ~/.local/bin/
```

## 命令

| 命令 | 用途 |
|---|---|
| `check <QUERY>` | 查重。命中直接复用已有成果，别重跑 |
| `check --list` / `list` | 列出全部已归档来源 |
| `locate <QUERY> --path <类>` | 拿到某一类资料的绝对路径 |
| `verify` | 体检：已归档的成果文件是否齐全可读 |
| `archive <WORKDIR> [--source URL] [--title 标题]` | 把转写产物归档进 vault |
| `intake <QUERY> [--json] [--no-fetch]` | 收到链接的第一条命令：查重 + 分析 + 定范围 |
| `case query [--project P] [--pattern P] [--all] [--json]` | 查案例：这个项目判过同类问题吗 |
| `case render [--project P] [--out 文件]` | 把案例库渲染成单文件 HTML |
| `install-rules --globals [--dry-run]` | 把「先查重」规范注入编辑器全局记忆（幂等） |
| `terms <逐字稿> [--inplace] [--extra 表] [--json]` | ASR 热词纠正：auto 级替换，review 级只报告 |
| `meta <文件>` | 检查 yt-dlp 元信息，推荐最小音轨与低清视频流 |
| `frames <视频> <目录> <秒> [秒 ...]` | ffmpeg 抽帧 |
| `ocr <帧目录> [输出文件]` | tesseract 幻灯片 OCR |
| `id <QUERY>` / `url <URL>` | 打印归一化结果，调试与集成用 |

`QUERY` 可以是 BV 号、视频链接、文章链接、或标题关键词。
`--vault <DIR>` 是全局参数，查库类命令都认；`--json` 只在给程序读的命令上提供，
准确参数看 `vkh <命令> --help`。

### 退出码

**这是给程序用的契约，不要改**（删除 Python 前已与旧脚本逐码对齐）：

| 码 | 含义 | 调用方该做什么 |
|---|---|---|
| `0` | 命中 / 一切正常 | 复用已有产物 |
| `1` | 没找到 / 新来源 | 走完整流程（下载 + 转写） |
| `2` | 参数错误 | 修调用，不要重试 |
| `3` | 缺项但不阻塞 | 记警告，继续；文件可能在 iCloud 未落地 |

`3` 这个码是刻意分开的：缺几个附件不该让整条流水线当成失败重跑一遍下载。

### vault 怎么找

优先级：`--vault` > 环境变量 `OBSIDIAN_VAULT` > 从当前目录向上探测 > iCloud 默认路径。

## 数据契约

索引文件 `00-CONFIG/video-notes-index.json`（`video-notes-index/v1`）和各类产物目录
沿用历史 Python 版定义；现在事实源是这个 Rust 工具和 vault 里的真实文件，
格式不再由旧脚本定义。

产物位置：

```
10-RAW/视频逐字稿/<日期>_<标题>_逐字稿.md
10-RAW/音视频转写/<ID>/{transcript.txt, transcript.srt, meta.json}
20-WIKI/视频笔记/<标题>-开发笔记.md
Attachments/视频笔记/<ID>/
```

ID 归一化规则（BV 号抽取、URL 去追踪参数、`bili:` 前缀别名）在 `src/id.rs`，
有单测钉住；历史对账记录见上文。

## 跟其它工具的接法

### Obsidian

vault 本身就是事实源，这个工具不碰 Obsidian 的格式约定。归档出来的都是普通 `.md` +
附件，Obsidian 里照常可读可搜。`verify` 会识别 iCloud 的 dataless 占位文件
（`st_size > 0 && st_blocks == 0`），提示"在本机打开下载"而不是误报文件丢失。

### MoonPub

**已接入**（moonpub `c63f562`，PR #289）：`moonpub intake video <url>` 就是这里来的。

写文章前先查重，避免同一个视频被转写两遍：

```rust
// 伪代码：调 --json，解析 ids
let out = Command::new("vkh")
    .args(["check", url, "--json"])
    .output()?;
match out.status.code() {
    Some(0) => { /* 已有逐字稿，直接读 locate 给的路径 */ }
    Some(1) => { /* 新来源，走完整流程 */ }
    _ => {}
}
```

因为退出码是契约，不需要解析文本判断结果。

MoonPub 侧的落地细节：`VKH_BIN` 可指定二进制绝对路径（cron 里 PATH 常被精简），
`--vault` 透传；命中就写 `Inbox/Video/<日期>-<slug>.md`（剥掉逐字稿自带 frontmatter、
去掉「· 开发笔记」这类产物后缀），新来源返回**非零退出**——退出码 0 对下游等于「素材已落盘」。

### Hermes

**已接入**（2026-12-09）：定时任务 `视频知识库体检(vkh_verify)`，每周一 10:30，
`no_agent` 直出脚本 `~/.hermes/scripts/vkh_verify_watch.sh`。

设计原则是**只报变化，不报常态**：

| 情况 | 行为 |
|---|---|
| 新出现未落地 / 缺失 / 读不了 | 报，只列新增项 |
| 和上次完全一样 | 静默（stdout 为空 = Hermes 不投递） |
| 全部恢复 | 报一次，清空状态 |
| vkh 不在 / 超时 / 输出异常 | 只报一次，恢复时再说一声 |
| 真缺失（problems）/ 读不了（errors） | 每次都报 |

iCloud 周期性把不常打开的文件收走是**常态不是故障**，每周把同样的 16 个文件再念一遍
只会训练人忽略告警。状态在 `~/.hermes/cron/state/vkh-verify.json`，
完整快照每轮都会写到 `~/.hermes/cron/output/vkh-verify-latest.md`（投递失败的兜底）。

手工跑：

```console
$ bash ~/.hermes/scripts/vkh_verify_watch.sh      # 有变化才输出
$ vkh verify --json                               # 原始数据，退出码 3 = 缺项不阻塞
```

## 设计取舍

- **不重写下载与转写**。`yt-dlp` / `ffmpeg` / `faster-whisper` 继续当外部命令调用。
  重新实现 B 站与 YouTube 的解析是长期战场，收益远小于成本。
- **不做判断类工作**。选哪档处理、抽帧图讲了什么、笔记怎么写，这些留给人或上层 agent。
  工具只负责"有没有、在哪、齐不齐"这三件确定性的事。
- **不引入数据库**。vault 里的文件就是索引；多一份状态就多一处会不一致的地方。
- **`ids_match` 比历史 Python 脚本多做一步**：旧脚本只在 entry 自带 `bili:` 前缀时补裸 BV 别名，
  方向不对称；这里两个方向都认。只对 bili 生效——`yt:` / `gh:` 没有历史裸写法，
  给它们加别名会引入不该有的匹配。

## 已知限制

- 归档只复制转写类产物，不处理视频文件本身
- `verify` 依赖 Unix 的 `st_blocks`；Windows 上 dataless 检测不生效（会返回 false，不误报）
- 索引文件由 `collect` 每次实时扫描生成，不做缓存——vault 大时会慢，但目前规模无感

## 开发

```console
$ cargo fmt --all
$ cargo clippy --all-targets -- -D warnings
$ cargo test
```

改 ID / URL / 路径规则后，**必须**先跑 `cargo test`，再用真实 vault 做 `check` / `verify` 冒烟；
要复核历史契约时才动备份脚本，不要重新部署 Python。
