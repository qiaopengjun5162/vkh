#!/usr/bin/env python3
"""视频知识库体检看门狗（vkh verify）。

设计原则：**只报变化，不报常态**。
iCloud 会周期性地把不常打开的文件收走（dataless），这属于正常状态，
每周把同一批 16 个文件再念一遍只会让人习惯性忽略告警。所以：

- 新出现的缺失 / 未落地文件 → 报（列出新增项）
- 和上次完全一样 → 静默（stdout 为空，Hermes 不投递）
- 全部恢复 → 报一次，然后清空状态
- 真缺文件（problems）/ 读不了（errors）/ vkh 不在 → 每次都报

退出码沿用 vkh 契约：0 齐全 / 3 缺项但不阻塞 / 其他为真失败。
本脚本自己的退出码恒为 0，避免 cron 把「有缺项」记成任务失败。
"""

import json
import os
import subprocess
import sys
from pathlib import Path

DEFAULT_VAULT = (
    "~/Library/Mobile Documents/com~apple~CloudDocs/ObsidianMain"
)
# Path("~/x") 不会展开 ~（会造出一个名叫「~」的相对目录），必须先 expanduser。
STATE_PATH = Path(os.path.expanduser("~/.hermes/cron/state/vkh-verify.json"))
# 投递渠道可能失败（Telegram 经代理 502 是常态），报告另存一份，不至于只能靠推送。
LATEST_PATH = Path(os.path.expanduser("~/.hermes/cron/output/vkh-verify-latest.md"))


def vault_path() -> str:
    return os.environ.get("VKH_VAULT") or os.path.expanduser(DEFAULT_VAULT)


def vkh_bin() -> str:
    return os.environ.get("VKH_BIN") or os.path.expanduser("~/.local/bin/vkh")


def load_state() -> dict:
    try:
        return json.loads(STATE_PATH.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}


def save_state(state: dict) -> None:
    STATE_PATH.parent.mkdir(parents=True, exist_ok=True)
    tmp = STATE_PATH.with_suffix(".tmp")
    tmp.write_text(json.dumps(state, ensure_ascii=False, indent=2), encoding="utf-8")
    tmp.replace(STATE_PATH)


def save_latest(dataless, problems, errors, vault: str) -> None:
    """完整快照落盘：投递失败时用户仍能自己翻，不必等下一次告警。"""
    lines = [
        "# 视频知识库体检（最新一次）",
        "",
        f"- vault：`{vault}`",
        f"- 未落地（iCloud 收走）：{len(dataless)}",
        f"- 真缺失：{len(problems)}",
        f"- 读不了：{len(errors)}",
    ]
    for label, items in (("真缺失", problems), ("读不了", errors)):
        if items:
            lines.append(f"\n## {label}")
            lines.extend(f"- {x}" for x in items)
    if dataless:
        lines.append("\n## iCloud 未落地（不是文件丢了，不要重新转写）")
        lines.extend(f"- {x}" for x in dataless)
    lines.append("\n在本机打开 Obsidian 等这些文件下载完成即可；资料已在 vault 里。")
    try:
        LATEST_PATH.parent.mkdir(parents=True, exist_ok=True)
        LATEST_PATH.write_text("\n".join(lines) + "\n", encoding="utf-8")
    except OSError:
        pass


def run_verify(binary: str, vault: str):
    """返回 (exit_code, payload 或 None, stderr)。"""
    try:
        proc = subprocess.run(
            [binary, "--vault", vault, "verify", "--json"],
            capture_output=True,
            text=True,
            timeout=180,
        )
    except FileNotFoundError:
        return 127, None, f"{binary} not found"
    except subprocess.TimeoutExpired:
        return 124, None, "verify 超过 180 秒未返回（iCloud 卡住？）"
    try:
        payload = json.loads(proc.stdout or "{}")
    except ValueError:
        payload = None
    return proc.returncode, payload, proc.stderr.strip()


def short_list(items, limit=5) -> str:
    head = "\n".join(f"    - {x}" for x in items[:limit])
    if len(items) > limit:
        head += f"\n    …另有 {len(items) - limit} 个"
    return head


def report_broken(status: str, message: str, state: dict, vault: str) -> int:
    """跑不了也只报一次：同一个坏状态重复念，等于训练人忽略告警。"""
    if state.get("status") != status:
        print(message)
    save_state(
        {
            "dataless": [],
            "problems": [],
            "errors": [],
            "status": status,
            "vault": vault,
            "last_exit": None,
        }
    )
    return 0


def main() -> int:
    binary = vkh_bin()
    vault = vault_path()
    state = load_state()

    code, data, err = run_verify(binary, vault)

    if code == 127:
        return report_broken(
            "missing_bin",
            "视频知识库体检跑不了：找不到 vkh\n"
            f"  期望路径：{binary}\n"
            "  修法：cd ~/Code/Rust/vkh && cargo build --release && "
            "cp target/release/vkh ~/.local/bin/vkh\n"
            "  或者用 VKH_BIN 指定绝对路径。",
            state,
            vault,
        )

    if code == 124:
        return report_broken("timeout", f"视频知识库体检超时：{err}", state, vault)

    if data is None:
        return report_broken(
            "bad_output",
            f"视频知识库体检失败（vkh 退出码 {code}），输出不是 JSON：\n"
            f"  {err[:400] or '(无输出)'}\n"
            "  手工复核：vkh --vault <vault> verify --json",
            state,
            vault,
        )

    dataless = sorted(data.get("dataless") or [])
    problems = sorted(data.get("problems") or [])
    errors = sorted(data.get("errors") or [])

    prev_dataless = set(state.get("dataless") or [])
    prev_problems = set(state.get("problems") or [])
    prev_errors = set(state.get("errors") or [])

    new_dataless = [x for x in dataless if x not in prev_dataless]
    new_problems = [x for x in problems if x not in prev_problems]
    new_errors = [x for x in errors if x not in prev_errors]

    was_clear = not (prev_dataless or prev_problems or prev_errors)
    now_clear = not (dataless or problems or errors)
    was_broken = state.get("status") not in (None, "ok")

    lines = []

    # 无论报不报，都刷新一次完整快照。
    save_latest(dataless, problems, errors, vault)

    if was_broken:
        lines.append("视频知识库体检恢复可跑了（上次跑不了）。")

    if problems or errors:
        lines.append("视频知识库有真问题（不是 iCloud 未落地）：")
        if new_problems:
            lines.append(f"  新增缺失 {len(new_problems)} 个：")
            lines.append(short_list(new_problems))
        elif problems:
            lines.append(f"  仍缺失 {len(problems)} 个（上次已报）：")
            lines.append(short_list(problems))
        if new_errors:
            lines.append(f"  新增读不了 {len(new_errors)} 个：")
            lines.append(short_list(new_errors))
        elif errors:
            lines.append(f"  仍读不了 {len(errors)} 个（上次已报）：")
            lines.append(short_list(errors))

    if new_dataless:
        lines.append(
            f"视频知识库新增 {len(new_dataless)} 个文件被 iCloud 收走"
            f"（共 {len(dataless)} 个未落地，不是文件丢了）："
        )
        lines.append(short_list(new_dataless))
        lines.append(
            "  这些资料已经在 vault 里，**不要重新下载视频或重新转写**；"
            "在本机打开 Obsidian 等下载完成即可。"
        )

    if now_clear and not was_clear:
        lines.append("视频知识库已全部落地，之前的缺项都恢复了。")

    if lines:
        print("\n".join(lines))

    save_state(
        {
            "dataless": dataless,
            "problems": problems,
            "errors": errors,
            "status": "ok",
            "vault": vault,
            "last_exit": code,
        }
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
