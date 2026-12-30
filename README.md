# About

字幕时间轴批量调整 & SRT 转 ASS & 帧率转换工具。纯 Rust 实现，界面基于 [GPUI](https://www.gpui.rs/) / [gpui-kit](https://gpui-kit.com)，支持 Windows、macOS（Intel / Apple Silicon）、Linux。

功能没 sushi 强大，但是主打一个轻巧、快速、简单：程序放到哪就自动针对该目录下的字幕文件进行操作，省去了挑选文件的步骤（也可以在界面里更改目录，规则见[默认目录](#默认目录)）。

支持 SRT、ASS、SSA。读入时自动识别编码（UTF-8 / UTF-16 / GBK / Big5 等），写回时保持原文件的编码、BOM 和换行风格。

# 下载

到 [Releases](https://github.com/thelastfantasy/sub-adjust/releases) 下载对应平台的文件：

| 平台 | 文件 | 说明 |
| --- | --- | --- |
| Windows x64 | `sub-adjust_vX.Y.Z_windows-x64.zip` | 解压即用 |
| macOS（Apple Silicon / Intel 通用） | `sub-adjust_vX.Y.Z_macos-universal.dmg` | 打开后把 `sub-adjust.app` 拖到「应用程序」 |
| Linux x64 / arm64 | `sub-adjust_vX.Y.Z_linux-x86_64.AppImage` / `linux-aarch64.AppImage` | 单文件，`chmod +x` 后双击运行 |
| Linux x64 / arm64（Debian / Ubuntu） | `sub-adjust_vX.Y.Z_linux-amd64.deb` / `linux-arm64.deb` | `sudo apt install ./sub-adjust_*.deb`，带菜单项与图标 |
| Linux x64 / arm64 | `sub-adjust_vX.Y.Z_linux-x64.tar.gz` / `linux-arm64.tar.gz` | 解压即用 |

## Windows

包中有两个程序：双击 `sub-adjust.exe` 打开图形界面（不会出现控制台窗口）；在 cmd / PowerShell 中使用命令行版 `sub-adjust-cli`（例如 `sub-adjust-cli --offset 3`），终端会正常等待并显示输出，退出码、管道、重定向都可正常使用。建议把解压目录加入 `PATH`。下文命令行示例中的 `sub-adjust` 在 Windows 上请替换为 `sub-adjust-cli`。

## macOS

程序没有经过 Apple 公证（需要付费开发者账号），首次打开时系统会提示「无法验证是否包含恶意软件」。放行一次后即可正常使用（每次更新版本后需重新放行），任选一种方法：

- **macOS 15 及以后**：打开「系统设置 → 隐私与安全性」，在页面底部找到 sub-adjust 的提示，点击「仍要打开」并确认；
- **macOS 14 及以前**：在 Finder 中按住 Control 点按 `sub-adjust.app`，选择「打开」，再在弹窗中点击「打开」；
- **终端**：`xattr -dr com.apple.quarantine /Applications/sub-adjust.app`

## Linux

- 需要 glibc 2.35 及以上（Ubuntu 22.04、Debian 12、Fedora 36 及更新的版本），以及 Vulkan 或 OpenGL（EGL）驱动（大多数发行版默认已安装 Mesa）。
- 支持 X11 与 Wayland。GNOME 等不提供窗口边框的 Wayland 桌面上，程序自己画标题栏（可拖动，双击最大化，带最小化 / 最大化 / 关闭按钮）。
- AppImage 需要系统有 `fusermount3`（fuse3，各桌面发行版默认已装），不需要 `libfuse2`；没有 FUSE 的环境（容器、WSL 等）可以加 `--appimage-extract-and-run` 参数运行。
- 界面字体：程序内置了只含界面用字的中文字体，系统里一个字体都没有也能正常显示。系统没有中文字体时，文件名等其他文字可能显示为方框，左下角会提示「缺少中文字体，点击下载」：点击后下载 Noto Sans CJK SC（约 16MB，与一键更新相同的下载源和签名校验）到 `~/.local/share/fonts/sub-adjust/`，立即生效，不需要 root 权限；不需要时可以点「不再提示」。deb 安装时会一并安装中文字体（`fonts-noto-cjk`）。
- 显示异常：没有显卡加速时（未开启 3D 加速的虚拟机、远程桌面等）会使用软件渲染。Mesa 24 之前的软件 Vulkan（lavapipe）显示全黑，程序检测到时会自动以 OpenGL 重新启动；也可以用环境变量手动指定：`SUB_ADJUST_RENDERER=gl sub-adjust` 强制 OpenGL，`SUB_ADJUST_RENDERER=vulkan` 关闭自动切换。
- 打不开窗口（没有可用的显卡驱动等）时会在终端打印原因，并尽量用 `zenity` / `kdialog` 弹窗说明，然后退出。

## 默认目录

程序启动时会自动选择要处理的目录，也可以在界面中随时更改：

- 在终端中启动，或在 Windows 上双击 exe：当前目录（即程序所在目录）；
- 放在普通文件夹中的 macOS `.app`、Linux AppImage：程序所在的文件夹；
- 安装到「应用程序」、通过 deb 安装等：上次选择的目录，首次使用时为「下载」文件夹（Linux 为主目录）。

## 自动更新

从 2.4.0 开始，图形界面支持一键更新：启动约 10 秒后在后台检查新版本（之后每 6 小时检查一次），发现后先下载并校验，然后在左侧栏底部显示「有新版本 x.y.z」。点开可以查看这一版的更新内容，点「立即更新」后自动替换并重启，回到原来的窗口位置、页面、目录、勾选和输入内容，重启后会提示「已更新到 x.y.z」。

- 不点「立即更新」就不会更新：下载好的更新包只放在缓存目录里，程序文件不会有任何改动。点「稍后」可以关闭提醒，下次启动或出现更新的版本时再提醒。
- 正在处理文件时不能更新，处理完成后「立即更新」才可以点。更新失败时会恢复为原来的版本，可以在提醒中重试。

- 适用于：Windows 解压版、macOS 的 `.app`、Linux 的 AppImage 与 tar.gz 解压版（需要对程序所在文件夹有写入权限）。AppImage 放在哪里都可以（包括 AppImageLauncher 的 `~/Applications`）；解压版的程序改过名字时不更新，改回 `sub-adjust`（Windows 为 `sub-adjust.exe`）即可。
- 不适用于：装在 Program Files、通过 scoop 或 deb 安装、直接在 dmg 里运行的程序，以及程序所在文件夹没有写入权限的情况。这时同样会检查新版本，提醒中只说明「请用包管理器更新或重新下载」（可以点「前往下载」打开下载页面），不提供「立即更新」，也不会下载更新包。
- 下载源依次为 jsDelivr、GitHub、公共 GitHub 加速代理，并会使用系统代理设置。版本信息带有 Ed25519 签名，更新包按其中记录的 SHA-256 校验，任何一项不符都不会安装。
- 命令行版不会自动更新，可以手动执行 `sub-adjust update`（Windows 为 `sub-adjust-cli update`）。
- 设置环境变量 `SUB_ADJUST_NO_UPDATE=1` 可以关闭自动更新。更新日志在缓存目录的 `sub-adjust/update.log` 中（Windows：`%LOCALAPPDATA%`，macOS：`~/Library/Caches`，Linux：`~/.cache`）。
- 2.3.1 及更早的版本没有这个功能，需要手动下载一次新版本。

# 功能

双击运行进入图形界面，三个功能在左侧切换，处理完成后会列出生成的文件（可一键在文件夹中显示）、失败原因和注意事项。时间轴调整和 SRT 转 ASS 可以把文件夹（或其中的文件）拖进窗口来切换目录。

文件列表可以勾选，只处理勾选的文件。时间轴调整和 SRT 转 ASS 会列出子目录（按文件夹分组，可展开 / 折叠）：当前目录中的文件默认勾选，子目录中的文件默认不勾选，勾选文件夹即勾选其下所有文件。

**时间轴调整**：将勾选的字幕的时间轴整体延后或提前。ASS/SSA 可以只调整指定图层、指定样式，也可以选择不调整注释行。**会覆盖原文件**，建议先备份。

**SRT 转 ASS**：将勾选的 SRT 转换为 `文件名.converted.ass`。可编辑 ASS 元数据模板，`{filename}` 会被替换为文件名；对白使用的样式：只有一个样式时用它，否则优先用名称含 `default` 的样式，都没有则用第一个。SRT 中的 `<i> <b> <u> <s> <font color>` 和 `{\anN}` 会转换为对应的 ASS 标签，多行字幕以 `\N` 换行。

**帧率转换**：选择字幕文件（或直接拖进窗口），填写源字幕对应的视频帧率和目标视频帧率，按比例换算时间轴。原文件保留，结果另存为 `原文件名.目标帧率-converted.扩展名`。

## 命令行

带参数运行即为命令行模式，不指定文件时作用于当前目录。完整说明见 `sub-adjust --help`，图形界面左下角的「命令行帮助」也会显示同样的内容。

```sh
# 将当前目录下所有字幕提前 2.5 秒
sub-adjust --offset -2.5

# 只调整图层 0 和 1 / 只调整指定样式 / 不调整注释行
sub-adjust --offset -2.5 --layers 0,1 example.ass
sub-adjust --offset 3 --styles Default,Sign --skip-comments

# 包含子目录（-r / --recursive，convert 同样支持）
sub-adjust --offset 1.5 -r

# SRT 转 ASS，可指定模板文件
sub-adjust convert --template template.txt

# 23.976fps 的字幕转换为 25fps
sub-adjust fps --from 23.976 --to 25 example.ass example.srt

# 完整帮助
sub-adjust --help
```

## Aegisub 脚本

`sub_adjust.lua` 是配合 Aegisub 自动化功能使用的批量调轴脚本，用法见脚本内注释。

# 代码签名策略

Windows 版本的免费代码签名由 [SignPath.io](https://signpath.io) 提供，证书由 [SignPath Foundation](https://signpath.org) 颁发（申请中，通过后的版本开始签名）。

- 提交者与审核者：[thelastfantasy](https://github.com/thelastfantasy)
- 签名审批者：[thelastfantasy](https://github.com/thelastfantasy)

签名的程序均由本仓库的 GitHub Actions 从源码构建（见 `.github/workflows/create-release.yml`）。

隐私说明：本程序只在检查和下载更新、以及用户点击下载中文字体时访问网络（jsDelivr、GitHub 及公共 GitHub 加速代理，见上文「自动更新」），请求中只包含程序版本号（User-Agent），不会上传任何文件或个人信息；可以通过环境变量 `SUB_ADJUST_NO_UPDATE=1` 关闭。除此之外，只有用户主动操作时才会访问网络（例如点击「反馈问题」打开 GitHub 页面）。

# 开发

```
crates/
├─ subtitle-core/   字幕解析、时间轴变换、格式转换（不依赖 GUI，可单独使用）
└─ sub-adjust/      命令行 + 图形界面
```

`subtitle-core` 中的核心抽象：

- `Event` / `Document`：一条字幕 / 一个字幕文件，SRT 与 ASS/SSA 各自实现，算法只针对 trait 编写一次。提供类似 DOM 的完整增删查改：
  - 增：`new_event`（按文件格式构造）、`insert`、`push`
  - 删：`remove`、`remove_where`、`clear`
  - 查：`len`、`event(i)`、`find`、`select`（及 `_mut` 版本）、`position(s)`；属性 `start` / `end` / `text` / `layer` / `style` / `actor` / `effect` / `field`
  - 改：`set_*` 系列（格式不支持或值不合法时返回 `false`）、`shift` / `retime`、`sort_by_time`，SRT 另有 `renumber`
  - 字幕以外的内容（ASS 的其他行、SRT 的杂行）在增删、排序时保持原位；`Subtitle` 提供同样的操作且无需区分格式；
- `Transform`：时间点映射（`Shift` 平移、`Rescale` 帧率换算），可用 `then` 组合；
- `Filter`：选择要处理的字幕（`layers`、`styles`、`actors`、`not_comment`、`time_range`、`active_at`、`text_contains`），可用 `and` / `or` / `not` 组合，闭包也可直接使用。例如 Default 样式的第 4 句对白：`sub.select(&styles(["Default"]).and(not_comment())).nth(3)`；
- `RichText`：与格式无关的字幕文本（文字、换行、样式标签），SRT 与 ASS 各自负责解析与输出；
- `Converter`：基于以上抽象的格式转换（`ToAss`、`ToSrt`）。

ASS/SSA 的字段按文件自身的 `Format:` 行解析，不依赖字段顺序；未修改的内容写回时与原文件逐字节一致。

```sh
cargo test --workspace     # 测试
cargo run -p sub-adjust    # 启动界面
```

Linux 编译需要的系统库见 `.github/scripts/install-linux-deps.sh`。

Linux 版内置的界面字体（`assets/fonts/`，Noto Sans CJK SC 子集，SIL OFL 1.1，见 `assets/fonts/LICENSE-OFL.txt`）只包含界面上用到的字。新增或修改界面文案后运行 `dev/subset-font.sh` 重新生成（需要 uv；本机缺少编译依赖时用 `CARGO="dev/run.sh cargo" dev/subset-font.sh`），测试会检查界面文字都在子集中。

### 远程 / 无桌面环境预览界面

`dev/` 下提供了一个 podman 容器环境（含 GUI 编译依赖、虚拟显示和软件渲染），可以在没有桌面的远程机器上编译并截图：

```sh
podman build -t sub-adjust-dev -f dev/Containerfile dev   # 首次
dev/run.sh cargo test --workspace                         # 在容器中执行任意命令
dev/run.sh dev/screenshot.sh                              # 截取三个页面 → target/screenshots/
dev/run.sh dev/screenshot.sh dev/shots/adjust-run.txt     # 按脚本操作界面后截图
```

截图脚本借助 gpui-kit 的 driver（`preview` feature，仅 debug 构建生效）按文字点击界面元素，操作序列的写法见 `dev/shots/` 下的示例。
