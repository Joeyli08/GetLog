fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon.ico");

    // build.rs 运行在宿主机上，必须用 CARGO_CFG_TARGET_OS 判断目标平台，
    // 这样在 macOS / Linux 上交叉编译 Windows 版时也能写入图标与版本资源。
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let mut res = winres::WindowsResource::new();
    res.set_icon("../../assets/icon.ico");
    res.set("ProductName", "GetLog");
    res.set("FileDescription", "GetLog 串口调试工具");
    res.set("OriginalFilename", "getlog.exe");

    // 交叉编译（例如 Linux → x86_64-pc-windows-gnu）时改用目标前缀的 MinGW 工具
    let target = std::env::var("TARGET").unwrap_or_default();
    let host = std::env::var("HOST").unwrap_or_default();
    if target != host {
        let prefix = if target.starts_with("x86_64") {
            "x86_64-w64-mingw32"
        } else if target.starts_with("aarch64") {
            "aarch64-w64-mingw32"
        } else if target.starts_with("i686") {
            "i686-w64-mingw32"
        } else {
            ""
        };
        if !prefix.is_empty() {
            res.set_windres_path(&format!("{}-windres", prefix));
            res.set_ar_path(&format!("{}-ar", prefix));
        }
    }

    if let Err(e) = res.compile() {
        eprintln!("警告：无法编译 Windows 图标资源: {}", e);
        return;
    }
    // MinGW 交叉链接时静态库里的资源对象不会被自动拉入，直接把 resource.o 交给链接器
    if let Ok(out) = std::env::var("OUT_DIR") {
        let obj = std::path::Path::new(&out).join("resource.o");
        if obj.exists() {
            println!("cargo:rustc-link-arg={}", obj.display());
        }
    }
}
