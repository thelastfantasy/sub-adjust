#!/usr/bin/env bash
# 某次运行里有任务因 GitHub 托管 runner 容量不足、排队约 15 分钟仍未被分配而被取消时，
# 重跑失败的任务。用法：rerun-queue-failures.sh <run-id> [第几次运行]
# 需要 GH_TOKEN 与 GITHUB_REPOSITORY；设置 DRY_RUN=1 时只判断、不重跑。
# 第二个参数只用于 DRY_RUN 回放历史运行的某次尝试，默认取最新一次。
set -euo pipefail

run_id=$1
repo=$GITHUB_REPOSITORY
max_attempts=${MAX_ATTEMPTS:-3}

read -r attempt workflow_id branch event < <(
  gh api "repos/$repo/actions/runs/$run_id" --jq '"\(.run_attempt) \(.workflow_id) \(.head_branch) \(.event)"'
)

jobs_attempt=${2:-$attempt}

# 不满足重跑条件时退出；DRY_RUN 时只打印，继续往下判断
skip() {
  echo "$1"
  if [ -z "${DRY_RUN:-}" ]; then exit 0; fi
}

if [ "$attempt" -ge "$max_attempts" ]; then
  skip "已经是第 $attempt 次运行，不再重跑。"
fi

# 同一分支已有更新的运行时不重跑：旧运行重跑会占用并发组，取消新的运行
latest=$(gh api -X GET "repos/$repo/actions/workflows/$workflow_id/runs" \
  -f branch="$branch" -f event="$event" -F per_page=1 --jq '.workflow_runs[0].id')
if [ "$latest" != "$run_id" ]; then
  skip "分支 $branch 上已有更新的运行 $latest，不重跑。"
fi

# 未分配到 runner 的任务没有 runner、没有执行任何步骤，只在 annotations 里留下这条错误。
# 只要有一个失败或取消的任务不是这种情况（真实失败），就不重跑：rerun --failed 会把它一起重跑，
# 对 Create Tag and Release 来说可能重复执行已部分完成的发布步骤。
queue_failed=()
other_failed=()
while read -r job runner; do
  if [ -z "$runner" ] &&
    gh api "repos/$repo/check-runs/$job/annotations" --jq '.[].message' </dev/null |
    grep -q 'was not acquired by Runner'; then
    queue_failed+=("$job")
  else
    other_failed+=("$job")
  fi
done < <(gh api "repos/$repo/actions/runs/$run_id/attempts/$jobs_attempt/jobs?per_page=100" \
  --jq '.jobs[] | select(.conclusion == "cancelled" or .conclusion == "failure") | "\(.id) \(.runner_name // "")"')

if [ ${#other_failed[@]} -gt 0 ]; then
  echo "有不是因排队失败而失败或取消的任务：${other_failed[*]}，不自动重跑。"
  exit 0
fi
if [ ${#queue_failed[@]} -eq 0 ]; then
  echo "没有因排队失败被取消的任务，不重跑。"
  exit 0
fi

echo "排队失败被取消的任务：${queue_failed[*]}"
if [ -n "${DRY_RUN:-}" ]; then
  echo "DRY_RUN：跳过重跑。"
  exit 0
fi
gh run rerun "$run_id" --failed --repo "$repo"
echo "已重跑运行 $run_id 中失败的任务（第 $((attempt + 1)) 次运行）。"
