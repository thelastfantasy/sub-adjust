# Windows 代码签名（SignPath Foundation）

release workflow 已接入 [SignPath](https://signpath.io) 的 GitHub Action。未配置时自动跳过签名，照常发布未签名版本。

## 启用步骤

1. 在 [SignPath Foundation](https://signpath.org) 为本项目提交开源签名申请，按要求完成审核。
2. 在 SignPath 中：
   - 创建项目（slug 默认使用 `sub-adjust`），关联 Trusted Build System「GitHub.com」，并安装 SignPath GitHub App；
   - 将 `.signpath/artifact-configuration.xml` 设为项目的 Artifact Configuration；
   - 确认签名策略 slug（默认使用 `release-signing`）；
   - 为提交签名请求的用户生成 API Token。
3. 在 GitHub 仓库 Settings → Secrets and variables → Actions 中配置：

   | 类型 | 名称 | 值 |
   | --- | --- | --- |
   | Secret | `SIGNPATH_API_TOKEN` | SignPath API Token |
   | Variable | `SIGNPATH_ORGANIZATION_ID` | SignPath 组织 ID |
   | Variable | `SIGNPATH_PROJECT_SLUG` | 项目 slug（与默认值 `sub-adjust` 相同时可不填） |
   | Variable | `SIGNPATH_SIGNING_POLICY_SLUG` | 签名策略 slug（与默认值 `release-signing` 相同时可不填） |

配置完成后，下次发布时会签名 `sub-adjust.exe` 和 `sub-adjust-cli.exe`（发布包中改名为 `sub-adjust.com`）。若签名策略要求人工审批，workflow 会等待审批完成（最长 1 小时）。
