# GetLog

用 Rust 编写的串口调试与日志记录工具。原生桌面窗口，单文件免安装，支持 Windows / macOS / Linux；另提供可选的 HTTP + WebSocket 服务模式。

![GetLog 主界面](docs/screenshot.png)

## 功能

- **串口**：热插拔枚举；波特率 300–4,000,000，数据位 5–8，停止位 1/1.5/2，校验 None/Odd/Even/Mark/Space，流控与 DTR/RTS/Break；连接中修改参数自动重连，设备拔出自动断开。
- **收发与显示**：文本 / HEX；UTF-8 / GBK / Latin-1；按行、固定字节、原始块、空闲间隔分帧；时间戳格式可配；`Clear + Send`、`Hide Sent`。
- **过滤与高亮**：包含 / 排除、正则、大小写敏感；支持文字色与背景色；过滤只影响显示，日志始终全量写入；`filter.json` 导入导出。
- **固定指令与自动发送**：固定指令支持延时、启用、排序；自动发送支持独立间隔与次数限制；均可导入导出。
- **日志与录制**：打开串口自动新建 `.log` 并实时写入；按大小或时间分包；可选同步保存过滤文件；独立录制并在结束后重命名保存。
- **界面**：egui/eframe 原生窗口；左中右三栏可收起、拖动调整宽度；窄窗口自动让位；日志分析可四向停靠；大量条目虚拟滚动；历史帧重渲染、导出、录制保存在后台线程执行。
- **配置**：便携模式 `config/config.json`；后台防抖保存发送历史与配置；配置损坏时先备份 `.bak` 再回退默认值。

## 快速开始

### 便携版

解压发布包到任意可写目录，双击 `GetLog.exe` 即可运行。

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
| 临时数据 | 可执行文件同目录 `temp/`（录制临时文件、日志回退目录） |
| 日志文件 | Windows：`D:\LOG`；macOS / Linux：可执行文件同目录 `logs/`（不可写时回退 `temp/`） |

日志后缀固定为 `.log`，目录不存在时自动创建。

## 导入导出

- `filter.json`：过滤 / 高亮规则，兼容常见串口日志工具字段。
- `send_list.json`：自动发送列表。
- `preset.json`：固定指令列表。
- `config.json`：完整应用配置。

所有导入入口均支持选择文件或直接粘贴 JSON 文本。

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
