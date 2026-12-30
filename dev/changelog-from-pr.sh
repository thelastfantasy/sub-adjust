#!/usr/bin/env bash
# 把发布 PR 描述中给用户看的部分（`<!-- 更新说明结束 -->` 之前）写到 CHANGELOG.md 顶部，作为这个版本的条目。
# 在发布分支（vX.Y.Z）上、写好 PR 描述之后运行，然后提交 CHANGELOG.md：
#   dev/changelog-from-pr.sh 27          # 版本号取自 PR 的分支名
#   dev/changelog-from-pr.sh 27 v2.5.0   # 或者手动指定
# 之后修改了 PR 描述，重新运行一次即可（替换已有条目，保留原来的日期）。CI 会检查两者一致。
# 需要 gh（已登录）。
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
pr=${1:?用法: dev/changelog-from-pr.sh <PR 编号> [版本号]}
version=${2:-$(gh pr view "$pr" --json headRefName --jq .headRefName | grep -oE '^v[0-9]+\.[0-9]+\.[0-9]+' || true)}
[ -n "$version" ] || { echo "PR #$pr 的分支名不是 vX.Y.Z，请手动指定版本号" >&2; exit 1; }
notes=$(mktemp)
trap 'rm -f "$notes"' EXIT
gh pr view "$pr" --json body --jq .body >"$notes"
cargo run -q --locked -p release-tool -- changelog "$version" "$notes" CHANGELOG.md
