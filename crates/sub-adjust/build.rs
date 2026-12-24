// Windows：为 exe 嵌入图标与版本信息（版本、产品名等取自 Cargo.toml）。
// 图标使用 ID 1，GPUI 也从这里读取窗口与任务栏图标。
fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon.ico");
    #[cfg(windows)]
    {
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            let mut res = winresource::WindowsResource::new();
            res.set_icon("../../assets/icon.ico")
                .set("ProductName", "sub-adjust")
                .set("FileDescription", "字幕时间轴调整工具")
                .set("LegalCopyright", "Copyright (c) thelastfantasy. MIT License.");
            res.compile().expect("无法嵌入 Windows 资源");
        }
    }
}
