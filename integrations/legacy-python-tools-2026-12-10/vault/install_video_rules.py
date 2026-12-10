#!/usr/bin/env python3
"""把「视频处理先查重」的约定注入到项目的 AGENTS.md / CLAUDE.md。

用途：WorkBuddy 的 skill 只对 WorkBuddy 生效。换到 Cursor / Claude Code /
Codex / Windsurf 时，AI 读的是项目自己的 AGENTS.md 或 CLAUDE.md，
不会主动跑去 vault 看规范。本脚本把一段短约定写进这些文件，
让任何编辑器打开这些项目都会先查重、再动手。

特性：
  - 幂等：用 <!-- video-kb:begin --> ... <!-- video-kb:end --> 标记块，
    重复运行只替换块内内容，不会重复追加。
  - 不破坏原文件：只追加/替换标记块，其余内容原样保留。
  - 纯标准库，系统 python3 即可。

用法：
    # 推荐：注入编辑器全局记忆（一次覆盖所有项目，零副本）
    python3 install_video_rules.py --globals --dry-run
    python3 install_video_rules.py --globals

    # 按需：注入指定项目的 AGENTS.md / CLAUDE.md
    python3 install_video_rules.py --project ~/Code/Rust/assay

    # 按需：批量扫项目根
    python3 install_video_rules.py --scan ~/Code --dry-run
"""

from __future__ import annotations

import argparse
import os
import sys
from pathlib import Path

BEGIN = "<!-- video-kb:begin -->"
END = "<!-- video-kb:end -->"

DEFAULT_VAULT = "~/Library/Mobile Documents/com~apple~CloudDocs/ObsidianMain"

SNIPPET = """{begin}
## 视频 / 文章 / 仓库：先查重，再动手

用户丢来**视频链接、音频文件、公众号/博客文章、GitHub 仓库**，或要求"转写 / 总结 / 吸收 / 提炼 / 看看这个能不能用到项目里"时，
第一件事是**查重，不是下载**。查重第一命令是 `vkh`（Rust 单二进制，~2ms，任意工作目录可调用；
完整规范在 `{vault}/00-CONFIG/video-notes-tools/AGENTS.md`）：

```bash
vkh check "<任意链接 / BV号 / 标题关键词>"      # 命中退出 0；新来源退出 1；缺文件退出 3
vkh check "<链接>" --json                       # 未命中也返回合法 JSON（found:false + dataless 清单）
```

`vkh` 在 `~/.local/bin/vkh`（源码 `~/Code/Rust/vkh`）。没有就先 `cd ~/Code/Rust/vkh && cargo build --release && cp target/release/vkh ~/.local/bin/`；
实在没有才退到 `python3 "{vault}/00-CONFIG/video-notes-tools/check_video.py" "<链接>"`（同一套契约的等价实现）。
查重命中就直接读返回路径，**不要重新下载/转写/抽帧**——换窗口、换项目都不重跑，靠的是这条命令现场扫 vault，不是会话记忆。
未命中（退出码 1）再跑 `intake.py` 拉元信息、定档位与范围：
`python3 "{vault}/00-CONFIG/video-notes-tools/intake.py" "<链接>"`。

| 码 | 动作 |
| --- | --- |
| 0 | 已做过 → 直接读返回路径用，不下载 / 不转写 / 不抽帧 |
| 1 | 确实没有 → 跑 `intake.py` 定档生产（视频档 / 文档档自动分流） |
| 3 | 已做但缺文件（多为 iCloud 未同步）→ **不要重跑**，先同步 vault |

视频转写引擎不在系统 PATH，用 `~/.workbuddy/binaries/python/envs/default/bin/python`，
否则 `ModuleNotFoundError: faster_whisper`。文档不转写，直接抓正文蒸馏。

落地后要写案例：`check_case.py --project <项目>` 查先例，判决（采纳/部分采纳/拒绝）写进 `20-WIKI/案例库/`。
{end}
"""

# 各编辑器的「全局记忆」文件：写一次，所有项目都生效，不产生项目级副本。
GLOBAL_TARGETS = [
    "~/.claude/CLAUDE.md",                        # Claude Code
    "~/.codex/AGENTS.md",                         # Codex
    "~/.codeium/windsurf/memories/global_rules.md",  # Windsurf
]


def build_snippet(vault: str) -> str:
    return SNIPPET.format(begin=BEGIN, end=END, vault=vault.rstrip("/"))


def upsert(path: Path, snippet: str, dry_run: bool) -> str:
    """返回动作描述：created / appended / replaced / unchanged / skipped。"""
    try:
        original = path.read_text(encoding="utf-8") if path.exists() else ""
    except OSError as exc:  # iCloud 占位符会在这里超时
        return f"skipped (读取失败: {exc.__class__.__name__})"

    if BEGIN in original and END in original:
        head, _, rest = original.partition(BEGIN)
        _, _, tail = rest.partition(END)
        new_text = head + snippet.rstrip("\n") + tail
        action = "replaced"
    elif original.strip():
        new_text = original.rstrip("\n") + "\n\n" + snippet
        action = "appended"
    else:
        new_text = snippet
        action = "created"

    if new_text == original:
        return "unchanged"

    if not dry_run:
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(new_text, encoding="utf-8")
    return action


def find_projects(root: Path, files: list[str], max_depth: int = 2) -> list[tuple[Path, list[Path]]]:
    """扫 root 下的**项目根**（默认最深两层），不碰子模块 / worktree / 第三方库。

    用户的生态分层是 ~/Code/<语言>/<项目> 或 ~/Code/<项目>，所以两层足够。
    再深就是子模块、worktree、vendor 库，注进去只会制造垃圾。
    """
    found: list[tuple[Path, list[Path]]] = []
    root = root.expanduser().resolve()
    skip_dirs = {
        ".git", "node_modules", "target", "dist", "build", ".venv", "venv",
        "__pycache__", ".next", "vendor", ".worktrees", "lib", "libs",
        "third_party", "thirdparty", ".cache",
    }
    for dirpath, dirnames, filenames in os.walk(root):
        depth = len(Path(dirpath).relative_to(root).parts)
        if depth >= max_depth:
            dirnames[:] = []
        dirnames[:] = [d for d in dirnames if d not in skip_dirs and not d.startswith(".")]
        hits = [Path(dirpath) / f for f in files if f in filenames]
        if hits:
            found.append((Path(dirpath), hits))
    return found


def main() -> int:
    ap = argparse.ArgumentParser(description="注入视频处理查重约定到项目 AGENTS.md / CLAUDE.md")
    ap.add_argument("--globals", dest="globals_", action="store_true",
                    help="注入各编辑器的全局记忆文件（推荐：一次覆盖所有项目）")
    ap.add_argument("--scan", metavar="ROOT", help="扫描根目录（如 ~/Code）")
    ap.add_argument("--project", metavar="DIR", action="append", default=[],
                    help="指定项目目录，可重复")
    ap.add_argument("--depth", type=int, default=2,
                    help="扫描深度（默认 2：~/Code/<语言>/<项目>）")
    ap.add_argument("--files", default="AGENTS.md,CLAUDE.md",
                    help="注入哪些文件名，逗号分隔（默认 AGENTS.md,CLAUDE.md）")
    ap.add_argument("--vault", default=os.environ.get("OBSIDIAN_VAULT", DEFAULT_VAULT),
                    help="Obsidian vault 路径")
    ap.add_argument("--dry-run", action="store_true", help="只预览，不写盘")
    args = ap.parse_args()

    files = [f.strip() for f in args.files.split(",") if f.strip()]
    snippet = build_snippet(str(Path(args.vault).expanduser()))

    targets: list[Path] = []
    if args.globals_:
        for raw in GLOBAL_TARGETS:
            p = Path(raw).expanduser()
            if p.parent.exists():          # 编辑器装过才写，不凭空造目录
                targets.append(p)
            else:
                print(f"  跳过（编辑器未安装）: {raw}")
    if args.scan:
        for proj, hits in find_projects(Path(args.scan), files, args.depth):
            targets.extend(hits)
    for proj in args.project:
        for f in files:
            p = Path(proj).expanduser() / f
            if p.exists():
                targets.append(p)
            else:
                print(f"  跳过（不存在）: {p}")

    if not targets:
        print("没有找到目标文件。用 --project 指定项目，或检查 --files。", file=sys.stderr)
        return 1

    print(f"{'[预览] ' if args.dry_run else ''}处理 {len(targets)} 个文件：\n")
    counts: dict[str, int] = {}
    for path in sorted(set(targets)):
        action = upsert(path, snippet, args.dry_run)
        counts[action.split(" ")[0]] = counts.get(action.split(" ")[0], 0) + 1
        mark = {"created": "+", "appended": "+", "replaced": "~",
                "unchanged": "="}.get(action.split(" ")[0], "!")
        try:
            shown = "~/" + str(path.relative_to(Path.home()))
        except ValueError:
            shown = str(path)
        print(f"  {mark} {action:<28} {shown}")

    print("\n汇总: " + ", ".join(f"{k}={v}" for k, v in sorted(counts.items())))
    if args.dry_run:
        print("（预览模式，未写入任何文件）")
    else:
        print("注入完成。标记块可重复运行替换，不会重复叠加。")
    return 0


if __name__ == "__main__":
    sys.exit(main())
