#!/usr/bin/env bash
# 打包发布产物：package.sh <target> <version>
#
#   x86_64-pc-windows-msvc     → dist/sub-adjust_<v>_windows-x64.zip
#   universal-apple-darwin     → dist/sub-adjust_<v>_macos-universal.dmg（arm64 + x86_64）
#   *-apple-darwin             → dist/sub-adjust_<v>_macos-<arch>.dmg
#   x86_64-unknown-linux-gnu   → dist/ 下的 .tar.gz、.AppImage、.deb（x64）
#   aarch64-unknown-linux-gnu  → 同上（arm64）
#
# 另外生成自动更新用的更新包 dist/sub-adjust_<v>_update_<平台>.tar.gz（平台标识见
# crates/sub-adjust/src/update/install.rs），发布时由 release-tool 汇总进签名的 latest.json。
#
# 需先以对应 target 构建（universal 需同时构建 aarch64 与 x86_64）。
# PROFILE 环境变量选择构建配置，默认 release（CI 中可用 debug 快速验证打包流程）。
set -euo pipefail
target=$1
version=$2
profile=${PROFILE:-release}
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"
stage=$(mktemp -d)
mkdir -p dist

bin_dir() { echo "target/$1/$profile"; }
common_files=(README.md LICENSE sub_adjust.lua)

# 自动更新包：update_package <平台标识> <目录> <文件…>（文件路径相对于目录）
update_package() {
    local key=$1 dir=$2
    shift 2
    # COPYFILE_DISABLE：macOS 的 tar 不要附带 ._ 元数据文件
    COPYFILE_DISABLE=1 tar -C "$dir" -czf "dist/sub-adjust_${version}_update_$key.tar.gz" "$@"
}

package_windows() {
    local name="sub-adjust_${version}_windows-x64" dir
    dir=$(bin_dir "$target")
    mkdir "$stage/$name"
    cp "$dir/sub-adjust.exe" "${common_files[@]}" "$stage/$name/"
    # 控制台版：在 cmd / PowerShell 中使用，终端会等待其结束（GUI 版 sub-adjust.exe 不会）
    cp "$dir/sub-adjust-cli.exe" "$stage/$name/"
    (cd "$stage" && 7z a -tzip "$root/dist/$name.zip" "$name" >/dev/null)
    update_package windows-x64 "$stage/$name" sub-adjust.exe sub-adjust-cli.exe
}

package_macos() {
    local arch_label app bin
    if [ "$target" = universal-apple-darwin ]; then
        arch_label=universal
    else
        arch_label=${target%%-*}
        [ "$arch_label" = aarch64 ] && arch_label=arm64
    fi
    local name="sub-adjust_${version}_macos-$arch_label"
    app="$stage/dmg/sub-adjust.app"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

    bin="$app/Contents/MacOS/sub-adjust"
    if [ "$target" = universal-apple-darwin ]; then
        lipo -create -output "$bin" \
            "$(bin_dir aarch64-apple-darwin)/sub-adjust" \
            "$(bin_dir x86_64-apple-darwin)/sub-adjust"
    else
        cp "$(bin_dir "$target")/sub-adjust" "$bin"
    fi
    lipo -info "$bin"
    cp assets/icon.icns "$app/Contents/Resources/sub-adjust.icns"
    sed "s/@VERSION@/${version#v}/g" .github/scripts/Info.plist >"$app/Contents/Info.plist"

    # 签名必须是修改 .app 的最后一步，之后任何改动都会让签名失效（打开时提示"已损坏"）。
    # 没有 Apple 开发者证书，使用 ad-hoc 签名；Apple Silicon 上未签名的程序无法运行。
    codesign --force --deep --sign - "$app"
    codesign --verify --deep --strict --verbose=2 "$app"
    # 自动更新包按架构分开（各约一半大小，下载更快，也不超过 jsDelivr 单文件 20MB 的限制）：
    # 已安装的 universal 版本会被替换为本机架构的版本
    if [ "$arch_label" = universal ]; then
        local arch thin
        for arch in aarch64 x86_64; do
            thin="$stage/update-$arch/sub-adjust.app"
            mkdir -p "$(dirname "$thin")"
            cp -R "$app" "$thin"
            lipo "$bin" -thin "$([ $arch = aarch64 ] && echo arm64 || echo x86_64)" -output "$thin/Contents/MacOS/sub-adjust"
            codesign --force --deep --sign - "$thin"
            codesign --verify --deep --strict "$thin"
            update_package "macos-$arch" "$(dirname "$thin")" sub-adjust.app
        done
    fi

    # dmg：.app + 指向 /Applications 的快捷方式，打开后拖拽安装
    ln -s /Applications "$stage/dmg/Applications"
    hdiutil create -volname "sub-adjust" -srcfolder "$stage/dmg" -ov -format UDZO "dist/$name.dmg"
    hdiutil verify "dist/$name.dmg"
}

package_linux() {
    # 各工具对架构的叫法不同：文件名用 x64/arm64，AppImage 用 x86_64/aarch64，deb 用 amd64/arm64
    local label appimage_arch deb_arch ld_arch
    case "$target" in
        x86_64-*) label=x64 appimage_arch=x86_64 deb_arch=amd64 ld_arch=x86-64 ;;
        aarch64-*) label=arm64 appimage_arch=aarch64 deb_arch=arm64 ld_arch=AArch64 ;;
        *) echo "unsupported linux target $target" >&2; exit 1 ;;
    esac
    local dir name
    dir=$(bin_dir "$target")
    name="sub-adjust_${version}_linux-$label"

    # tar.gz：解压即用
    mkdir "$stage/$name"
    cp "$dir/sub-adjust" "${common_files[@]}" assets/linux/sub-adjust.desktop "$stage/$name/"
    # Linux 版内置了 Noto Sans CJK 的子集（SIL OFL 1.1），许可证随程序分发
    cp assets/fonts/LICENSE-OFL.txt "$stage/$name/"
    cp assets/linux/sub-adjust-256.png "$stage/$name/sub-adjust.png"
    tar -C "$stage" -czf "dist/$name.tar.gz" "$name"
    update_package "linux-$appimage_arch" "$stage/$name" sub-adjust

    # AppImage：单文件，双击运行。显卡驱动 / Vulkan / 字体使用系统自带的，
    # 只打包可能缺失的 xkbcommon 相关库，并用 rpath 指向 AppImage 内的 usr/lib。
    local appdir="$stage/AppDir"
    mkdir -p "$appdir/usr/bin" "$appdir/usr/lib" \
        "$appdir/usr/share/applications" "$appdir/usr/share/icons/hicolor/256x256/apps"
    cp "$dir/sub-adjust" "$appdir/usr/bin/"
    patchelf --set-rpath '$ORIGIN/../lib' "$appdir/usr/bin/sub-adjust"
    for lib in libxkbcommon.so.0 libxkbcommon-x11.so.0 libxcb-xkb.so.1; do
        cp -L "$(ldconfig -p | awk -v l="$lib" -v a="$ld_arch" '$1 == l && index($0, a) { print $NF; exit }')" "$appdir/usr/lib/"
    done
    mkdir -p "$appdir/usr/share/doc/sub-adjust"
    cp LICENSE assets/fonts/LICENSE-OFL.txt "$appdir/usr/share/doc/sub-adjust/"
    cp assets/linux/sub-adjust.desktop "$appdir/usr/share/applications/"
    cp assets/linux/sub-adjust-256.png "$appdir/usr/share/icons/hicolor/256x256/apps/sub-adjust.png"
    cp assets/linux/sub-adjust.desktop "$appdir/"
    cp assets/linux/sub-adjust-256.png "$appdir/sub-adjust.png"
    ln -s usr/bin/sub-adjust "$appdir/AppRun"
    APPIMAGE_EXTRACT_AND_RUN=1 ARCH=$appimage_arch "${APPIMAGETOOL:-appimagetool}" --no-appstream \
        "$appdir" "dist/sub-adjust_${version}_linux-$appimage_arch.AppImage"
    mkdir "$stage/appimage-update"
    cp "dist/sub-adjust_${version}_linux-$appimage_arch.AppImage" "$stage/appimage-update/sub-adjust.AppImage"
    update_package "linux-$appimage_arch-appimage" "$stage/appimage-update" sub-adjust.AppImage

    # deb：Debian / Ubuntu 安装包
    local deb_args=(-p sub-adjust --no-build --target "$target" --output "dist/sub-adjust_${version}_linux-$deb_arch.deb")
    [ "$profile" = release ] || deb_args+=(--profile "$([ "$profile" = debug ] && echo dev || echo "$profile")")
    cargo deb "${deb_args[@]}"
    dpkg-deb --info "dist/sub-adjust_${version}_linux-$deb_arch.deb" | sed -n '/Package:/,/Description:/p'
}

case "$target" in
    *windows*) package_windows ;;
    *apple-darwin) package_macos ;;
    *linux*) package_linux ;;
    *)
        echo "unknown target $target" >&2
        exit 1
        ;;
esac
ls -l dist
