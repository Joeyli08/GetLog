# GetLog

GetLog 是一个用 Rust 编写的串口调试与日志记录工具，操作习惯参考经典串口助手 **SSCOM**：选择串口、设置波特率、带时间戳实时显示、按关键词过滤与高亮、发送指令、固定常用指令、自动发送，以及开箱即用的日志落盘与录制。

界面采用纯 Rust 的 **egui/eframe 原生窗口**，不依赖浏览器、不依赖 WebView/Electron；**单文件免安装**，解压后双击 `GetLog.exe` 即可运行。Windows 优先，同时支持 macOS 与 Linux。另保留可选的本地 HTTP + WebSocket 服务模式（`serve`），便于浏览器访问或远程调试。

![GetLog 主界面](docs/screenshot.png)

## 功能特性

| 功能 | 说明 |
|---|---|
| 串口选择 | 枚举本机串口（名称、友好名、VID:PID、厂商、类型），定时热插拔扫描，设备拔出自动断开 |
| 串口参数 | 标准波特率列表 + 自定义 300–4,000,000；数据位 5–8、停止位 1/1.5/2、校验 None/Odd/Even/Mark/Space、流控 None/RTS-CTS/XON-XOFF；串口号与波特率共用灰底圆角输入框样式，双击波特率数字或选择「自定义…」均可在原框内直接输入，不弹独立窗口；连接中修改参数自动重连 |
| 时间戳 | 默认 `[YYYY-MM-DD HH:MM:SS.mmm]`（带年月日），可选 `HH:MM:SS.mmm`、帧间时间差或关闭；时间戳取帧首字节到达时刻，CRLF 跨包也不漂移 |
| 实时显示 | 文本 / HEX 视图；UTF-8 / GBK / Latin-1 解码；按行、固定字节、原始块、空闲间隔多种分帧；文本高亮支持文字色与填充色 |
| 关键词过滤与高亮 | 多规则、包含 / 排除模式、正则、大小写敏感；过滤只影响界面显示，日志始终全量写入。过滤器每条规则独占一个圆角矩形框，关键词直接按设置的字色/填充色展示；添加/编辑弹窗按大类分圆角框：关键词与输入框、字色与色块及「其他颜色」、填充色与色块及「其他颜色」、匹配方式、预览；提供 **12 个标准预设色（含白色、黑色）**与**自定义取色面板**（饱和度/明度方块 + 色相条 + 新旧颜色对比）；支持 `filter.json` 导入 / 导出 |
| 指令发送 | 文本 / HEX（严格校验）、行尾 `\r\n` / `\r` / `\n` / 无、Clear + Send（清屏后发送）、Hide Sent（不回显发送内容） |
| 固定指令 | 常用指令固定在右栏，可添加、导入、导出（`preset.json`），支持延时、启用/禁用、排序 |
| 自动发送 | 多条指令按各自间隔循环发送，支持次数限制（0 = 不限），`send_list.json` 导入 / 导出 |
| 日志保存 | **打开串口即自动新建 `.log` 并实时写入**，默认同时记录 RX 接收与 TX 发送内容（信号中的 TX 也会落盘，可在设置取消「日志包含发送内容」）；默认保存到 `D:\LOG`（Windows；无权限时自动回退到软件目录 `temp/`），Mac/Linux 默认可执行文件同目录 `logs/`；文件名模板默认 `%PORT_%Y-%m-%d_%H-%M-%S.log`（如 `COM7_2026-12-30_08-36-25.log`）；设置里可直接输入路径或弹窗选择文件夹，目录不存在自动创建；勾选「同时保存过滤文件」后，日志分析框中的命中内容会另存为 `<日志文件名>(filter).log`（随主日志同步分包） |
| 文件分包 | 默认开启，可切换「按大小」（默认 50 MB，1–4096 MB 可调）或「按时间」（自定义分钟，含 5/15/30 分、1 小时、1 天快捷选项）；分包文件在原文件名后递增 `(1)`、`(2)`…，如 `COM7_2026-12-30_08-36-25(1).log`，不覆盖旧文件 |
| 录制 | 点击「● 录制」另存一份独立录制文件（先写入 `temp/`）；结束录制后弹出重命名与选择保存文件夹窗口，类似手机录音机的保存流程 |
| 界面布局 | 顶部工具栏与下方三栏各自为独立的圆角矩形卡片：顶部「文件 / 设置 / 串口 / 收发 / 分析」独立成框；左「串口参数」、中「当前会话 + 日志分析」、右「发送接收」各自独立成框并底部对齐，卡片之间仅留白、不绘制分割线；左右栏可收起并完全隐藏；三栏之间在卡片间隙处仍可用鼠标拖动调整宽度（双击恢复默认），中栏可一直拖窄到只剩「当前会话」四个字；后三个顶部按钮一键切换显隐，日志分析显隐由顶部「分析」按钮控制；串口设置、发送设置、固定指令、自动发送、过滤器各自独立成框，固定指令与自动发送的每条指令与过滤器一样单独一条圆角框；设置页按大类用圆角矩形分组（接收编码与下拉框、时间戳格式与下拉框、日志文件名模板与输入框、日志文件保存地址与输入框、文件分包、显示过滤、日志内容），底部含「导入 / 导出」与「关于」；日志分析可停靠到当前会话的 上/下/左/右，中栏与日志分析之间的分割线也可拖动（双击恢复默认比例）；所有弹窗均可按住标题栏自由拖动位置 |
| 其他 | DTR / RTS / Break 控制、清屏、导出会话、收发字节数 / 实时速率 / 连接时长统计、配置导入导出、便携目录 |

## 界面预览

- **左栏「串口参数」**：串口设置（串口号、波特率、数据位、停止位、校验位、流控）与发送设置（`\r\n`、`HEX`、`Clear + Send`、`Hide Sent`）两个独立矩形框；串口号与波特率统一为灰底圆角样式，波特率可直接在框内输入。
- **中栏「当前会话」**：实时收发日志与「日志分析」上下 / 左右停靠。标题栏右侧显示连接状态、RX / TX（字节数超过 1024 自动换算为 KB / MB）、速率、时长，以及 文本/HEX、时间戳、自动滚动开关；左右两侧控件统一行高并严格水平居中对齐。
- **右栏「发送接收」**：发送输入框 + 「固定指令」「自动发送」「过滤器」三个可折叠圆角区块，每个区块底部都有「添加 / 导入 / 导出」。

## 快速开始

### 直接运行（Windows 便携版）

1. 解压 `GetLog-1.0.0-portable-windows-x64.zip` 到任意可写目录；
2. 双击 `GetLog.exe`，打开原生窗口即可使用，不弹命令行黑框、不需要浏览器；
3. 目录内附带 `config/config.json` 默认配置、`使用说明.txt` 与 `示例/` 导入样例。

### 从源码构建

需要 Rust 1.75+（edition 2021）。

```bash
cargo build --release
# 产物：target/release/getlog（Windows 下为 getlog.exe，带 GetLog 图标与产品信息）
```

在 Linux / macOS 上交叉编译 Windows 64 位发布版（需要 `mingw-w64`）：

```bash
rustup target add x86_64-pc-windows-gnu
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
  cargo build --release --target x86_64-pc-windows-gnu
# 产物：target/x86_64-pc-windows-gnu/release/getlog.exe
```

> `getlog-server` 默认启用 `embed-web`，会把 `web/` 嵌入可执行文件；运行时可用 `--web-dir` 覆盖。
> `crates/cli/build.rs` 按目标平台把 `assets/icon.ico` 与产品信息编入 Windows 资源；macOS 打包可使用 `assets/icon.icns`。

### 命令行

```
getlog [OPTIONS] [COMMAND]

Commands:
  app    以原生桌面窗口启动（默认）
  serve  仅启动本地 HTTP + WebSocket 服务（可选，浏览器访问）
  ports  枚举当前串口
  check  核心自检（依赖、路径、编解码）
  demo   连接指定串口并打印 3 秒接收内容

Options:
  --host <HOST>        绑定地址 [default: 127.0.0.1]
  -p, --port <PORT>    服务端口（0 = 自动分配）
  --token <TOKEN>      访问令牌，设置后 REST/WS 需带 X-Auth-Token 或 ?token=
  --web-dir <WEB_DIR>  前端静态资源目录（默认使用嵌入界面）
  --no-open            启动后不自动打开浏览器
  --config <CONFIG>    配置文件路径（默认便携模式：exe 同目录 config\config.json）
  --allow-any-origin   允许任意 Origin（仅局域网部署时使用）
```

## 目录与数据

| 内容 | 默认位置 |
|---|---|
| 配置文件 | 可执行文件同目录 `config/config.json`（拷贝到另一台电脑替换即可迁移全部设置；旧版根目录 `config.json` 首次运行会自动迁移；软件目录不可写时回退系统用户配置目录） |
| 临时数据 | 可执行文件同目录 `temp/`（录制中的临时文件、日志目录无权限时的回退目录） |
| 日志文件 | Windows：`D:\LOG`；macOS / Linux：可执行文件同目录 `logs/`（可在界面修改，不存在时自动创建，后缀固定 `.log`） |

## 导入导出文件格式

- **`filter.json`**：过滤 / 高亮规则数组，字段与常见串口日志工具互通（`name` / `is_enable` / `text` / `foreground` / `background` / `is_case_sensitive` / `is_regex` / `log_analyze_option` 等）。
- **`send_list.json`**：自动发送指令列表，包含发送内容、格式（Text/Hex）、间隔等。
- **`preset.json`**：固定指令数组（`title` / `content` / `delay_ms` / `format` / `pinned` / `enabled` …）。
- **`config.json`**：完整应用配置，可在「设置」或「文件」菜单中导出 / 导入。

所有「导入」按钮都会先弹出导入窗口，可选择「选择文件…」从磁盘读取 JSON，也可直接点「粘贴文本」后在文本框内粘贴（Ctrl+V）JSON 文本立即导入；导入失败会在窗口内显示原因。

## 项目结构

```
GetLog
├── crates/core     getlog-core     纯 Rust 核心：串口收发、分帧、编解码、过滤高亮、日志、预设、事件总线
├── crates/gui      getlog-gui      egui/eframe 原生桌面窗口
├── crates/server   getlog-server   可选的 axum REST + WebSocket 服务，嵌入 web/ 前端
├── crates/cli      getlog          单文件可执行入口（原生窗口默认 / serve / ports / check / demo）
├── web/            可选的浏览器界面（serve 模式使用）
├── assets/         图标资源（PNG / 多尺寸 ICO / ICNS）
├── scripts/        虚拟串口端到端验收脚本
└── docs/           界面截图
```

设计要点：

- **读写分离**：串口读线程独占读句柄阻塞读取，发送使用独立写句柄；每次连接带 generation，避免旧读线程误断新连接。
- **事件总线**：核心通过 `broadcast` 通道发布帧、状态、日志事件，WebSocket 层只做转发，其他前端可直接订阅。
- **前端无关**：分帧、编解码、过滤、高亮区间计算等业务逻辑全部位于核心库。
- **免安装**：`serialport` 关闭 `libudev` 特性，Windows / macOS / Linux 无额外系统运行库依赖；配置、临时文件与日志默认写在可执行文件同目录（不可写时回退用户目录或 `temp/`）。

## 测试

```bash
# 单元测试
cargo test --workspace

# 端到端验收（Linux，需要 socat 与 pip install websocket-client）
python3 scripts/e2e_test.py
```

## License

MIT
