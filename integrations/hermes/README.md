# Hermes 集成

这些脚本是 vkh 在 Hermes 侧的部署副本，**正本在这里**。

## 部署

```console
$ cp integrations/hermes/vkh_verify_watch.py ~/.hermes/scripts/
$ cp integrations/hermes/vkh_verify_watch.sh ~/.hermes/scripts/
$ chmod +x ~/.hermes/scripts/vkh_verify_watch.sh
```

任务由 Hermes 自己管理（**不要手改 `~/.hermes/cron/jobs.json`**）：

```console
$ hermes cron create '30 10 * * 1' \
    --name '视频知识库体检(vkh_verify)' \
    --script vkh_verify_watch.sh --no-agent --deliver origin
$ hermes cron runs <job-id>      # 看执行记录
$ hermes cron doctor            # 体检所有定时任务
```

## `vkh_verify_watch.sh` —— 体检看门狗

每周一 10:30 跑 `vkh verify --json`，**只报变化，不报常态**：

| 情况 | 行为 |
|---|---|
| 新出现未落地 / 缺失 / 读不了 | 报，只列新增项 |
| 和上次完全一样 | 静默（stdout 为空 = Hermes 不投递） |
| 全部恢复 | 报一次，清空状态 |
| vkh 不在 / 超时 / 输出不是 JSON | 只报一次，恢复时再说一声 |
| 真缺失（`problems`）/ 读不了（`errors`） | 每次都报 |

`iCloud` 周期性收走不常打开的文件是常态不是故障。每周把同样的 16 个再念一遍，
只会训练人忽略告警——所以状态要落盘比对。

- 状态：`~/.hermes/cron/state/vkh-verify.json`（上轮报过的集合）
- 快照：`~/.hermes/cron/output/vkh-verify-latest.md`（每轮都刷新，投递失败的兜底）

环境变量：`VKH_BIN`（默认 `~/.local/bin/vkh`）、`VKH_VAULT`（默认 iCloud 的 ObsidianMain）。

脚本自身退出码恒为 `0`：有缺项不等于任务失败，别让 cron 把「iCloud 没下载完」记成事故。
