# GetLog

用 Rust 编写的串口调试与日志记录工具。原生桌面窗口，单文件免安装，支持 Windows / macOS / Linux；另提供可选的 HTTP + WebSocket 服务模式。

![GetLog 主界面](docs/screenshot.png)

## 功能

- **串口**：热插拔枚举；波特率 300–4,000,000，数据位 5–8，停止位 1/1.5/2，校验 None/Odd/Even/Mark/Space，流控与 DTR/RTS/Break；连接中修改参数自动重连，设备拔出自动断开。
- **收发与显示**：文本 / HEX；UTF-8 / GBK / Latin-1；按行、固定字节、原始块、空闲间隔分帧；时间戳格式可配；`Clear + Send`、`Hide Sent`；串口参数里的 `\r\n` 对全局发送生效（固定指令、自动发送、定时发送按原样内容发送并追加全局换行）。
- **过滤与高亮**：包含 / 排除、正则、大小写敏感；支持文字色与背景色；过滤只影响显示，日志始终全量写入；`filter.json` 导入导出；过滤器启用勾选只对操作之后到达的新日志生效，已显示的历史高亮与日志分析汇总保持不变、不回溯。
- **固定指令与自动发送**：固定指令点击即发，支持启用、排序，导入兼容自动发送的 `text/delay` 格式（忽略 `delay`，无分组字段）；自动发送支持每条独立间隔，范围 10ms–24 小时，支持次数限制与 `delay` 格式 JSON；导入后未修改直接导出时逐字节还原原文件，只回写用户改过的字段，保留未知字段与键顺序。
- **日志与录制**：打开串口自动新建 `.log` 并实时写入收发内容（开启「日志包含发送内容」后，手动发送、固定指令、自动发送、定时发送的 TX 都会写入日志与录制文件）；按大小或时间分包；可选同步保存过滤文件；独立录制并在结束后重命名保存。
- **界面**：egui/eframe 原生窗口；左中右三栏可收起、拖动调整宽度（双击复位）；窄窗口自动让位；右栏三个区块之间可上下拖动调整高度；固定指令 / 自动发送 / 过滤器各自支持整列拖动名称列宽度；日志分析可四向停靠；大量条目虚拟滚动；历史帧重渲染、导出、录制保存在后台线程执行。
- **配置**：便携模式 `config/config.json`；全部设置（串口、显示、过滤高亮、日志、发送、固定指令、自动发送、发送历史、界面布局与窗口尺寸）统一保存在配置中，拷贝 `config/config.json` 到另一台电脑即可替换使用；日志目录默认以相对路径 `log` 保存；后台防抖保存；配置损坏时先备份 `.bak` 再回退默认值。

## 快速开始

### 便携版

解压发布包到任意可写目录，双击 `GetLog.exe` 即可运行。当前版本 2.1.1，可在 [Releases](https://github.com/Joeyli08/GetLog/releases) 下载便携包。

### 源码构建

需要 Rust 1.75+。

```bash
cargo build --release
# 产物：target/release/getlog（Windows 为 getlog.exe）
```

交叉编译 Windows 64 位版本：

```bash
rustup target add x86_64-pc-windows-gnu
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
  cargo build --release --target x86_64-pc-windows-gnu
# 产物：target/x86_64-pc-windows-gnu/release/getlog.exe
```

## 命令行

```text
getlog [OPTIONS] [COMMAND]

Commands:
  app     启动原生桌面窗口（默认）
  serve   启动 HTTP + WebSocket 服务
  ports   枚举当前串口
  check   核心自检
  demo    连接指定串口并打印 3 秒接收内容

Options:
  --host <HOST>        绑定地址 [default: 127.0.0.1]
  -p, --port <PORT>    服务端口（0 = 自动分配）
  --token <TOKEN>      访问令牌（REST/WS 使用 X-Auth-Token 或 ?token=）
  --web-dir <DIR>      覆盖内置前端资源目录
  --no-open            启动后不自动打开浏览器
  --config <FILE>      配置文件路径
  --allow-any-origin   允许任意 Origin（仅局域网部署使用）
```

`serve` 默认嵌入 `web/` 前端资源，单文件即可运行。

## 数据位置

| 内容 | 默认位置 |
|---|---|
| 配置文件 | 可执行文件同目录 `config/config.json`（不可写时回退用户配置目录） |
| 日志文件 | 可执行文件同目录 `log/`（默认配置里为相对路径 `log`，目录不存在时自动创建；不可写时回退 `temp/`） |
| 临时数据 | 可执行文件同目录 `temp/`（录制临时文件、日志回退目录） |

日志后缀固定为 `.log`，文件名默认形如 `COM7_2026-12-30_08-36-25.log`。旧版本配置中的默认 `D:\LOG`（以及旧版默认 `logs/`）会在启动时自动迁移为新的默认 `log`，用户手动设置的其他绝对路径保持不变。移植到另一台电脑时，只需替换 `config/config.json`，日志目录会自动跟随新电脑的 exe 目录。

## 导入导出

- `filter.json`：过滤 / 高亮规则，兼容常见串口日志工具字段。
- `send_list.json`：自动发送列表，格式 `[{"text":"mac\r\n","delay":50}, ...]`，`delay` 为发送间隔（ms）。
- `preset.json`：固定指令列表，使用 `text` 字段（兼容自动发送 `text/delay` 格式，`delay` 不生效）。
- `config.json`：完整应用配置（含界面布局与窗口尺寸）。

自动发送与固定指令支持原文保真：导入后未修改的条目在导出时保持原始文件内容不变；修改过的条目仅更新被修改字段，其余键值、未知字段与顺序原样保留。所有导入入口均支持选择文件或直接粘贴 JSON 文本。

## 项目结构

```text
GetLog
├── crates/core     getlog-core     串口收发、分帧、编解码、过滤高亮、日志、事件总线
├── crates/gui      getlog-gui      egui/eframe 桌面界面
├── crates/server   getlog-server   REST + WebSocket 服务（嵌入 web/）
├── crates/cli      getlog          可执行入口
├── web/            浏览器界面
├── assets/         图标资源
├── scripts/        端到端测试脚本
└── docs/           截图
```

核心设计：读写句柄分离；连接带 generation 防止旧读线程误断新连接；核心通过 `broadcast` 事件总线向 GUI / WebSocket 发布帧与状态；分帧、编解码、过滤、高亮均在核心库完成；`serialport` 关闭 `libudev` 以保持免安装。

## 测试

```bash
cargo test --workspace
# 端到端验收（Linux，需要 socat 与 websocket-client）
python3 scripts/e2e_test.py
```

## License

MIT
