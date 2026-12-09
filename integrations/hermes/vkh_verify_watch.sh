#!/bin/bash
# 视频知识库体检 watchdog（vkh verify）
# 每周一 10:30 跑一次：只报变化，没问题就静默（stdout 为空 = Hermes 不投递）
# 依赖：~/.local/bin/vkh（可用 VKH_BIN 覆盖），vault 用 VKH_VAULT 覆盖
exec /usr/bin/python3 "$HOME/.hermes/scripts/vkh_verify_watch.py"
