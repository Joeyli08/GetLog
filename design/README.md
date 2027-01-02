# GL 项目 · 图标设计全套交付包

基于你提供的 **G + L** 字母图标重建的可编辑矢量设计系统。

**配色规则**：浅色系统＝白色底，深色系统＝深墨色底；蓝→青绿渐变仅用于 G/L 字标本身，不使用渐变底或青绿底。

## 快速开始

| 需求 | 推荐文件 |
|---|---|
| 浅色系统 App 图标 | `01_SVG_矢量源文件/gl-icon-app-light.svg` |
| 深色系统 App 图标 | `01_SVG_矢量源文件/gl-icon-app-dark.svg` |
| 网页 / 文档独立标志 | `01_SVG_矢量源文件/gl-logo-primary.svg` |
| 深色背景独立标志 | `01_SVG_矢量源文件/gl-logo-white.svg` |
| 网页标签 Favicon | `03_平台适配/web/favicon.ico`（浅）/ `favicon-dark-32.png`（深） |
| 查看整套方案 | `05_预览展示/preview.html`（浏览器直接打开） |
| 完整规范 | `04_品牌规范/brand-guidelines.md` |

## 目录结构

```
GL-Design-Kit/
├── 01_SVG_矢量源文件/       11 款可编辑 SVG（白底、深墨底、透明字标、单色、反白、线性、制图稿）
├── 02_PNG_位图导出/         多尺寸 PNG（16 ~ 2048，浅/深双色底）+ 浅/深社交分享图
├── 03_平台适配/
│   ├── ios/                 GLAppIcon.appiconset（白底）+ GLAppIcon-dark.appiconset（深墨底）
│   ├── android/             mipmap-* 各密度 ic_launcher.png（白底）+ ic_launcher_dark.png（深墨底）
│   └── web/                 favicon.ico / 浅深 favicon / apple-touch-icon / webmanifest
├── 04_品牌规范/             设计规范 MD + 可视化手册 HTML + design-tokens
├── 05_预览展示/             方案总览页 preview.html
└── README.md
```

## 核心参数

- 元素：字母 **G** + **L**（圆头粗笔画）
- 字标渐变：`#1F74FC → #17AEDE → #16DCC1`，22° 斜向（仅字标）
- 容器底色：浅色 `#FFFFFF` / 深色 `#0B1220`，圆角 224 u（22%）
- 画布：1024 × 1024 u，字标 800 × 440 u
- 保真度：矢量轮廓与原图形状 IoU = 97.5%

## 可编辑性

所有 SVG 的 G 与 L 各自为独立 `<path>`，带语义化 `id`（`gl-letter-g`、`gl-letter-l`），
可直接在 Figma / Illustrator / Sketch 中打开编辑；渐变、颜色与容器均为独立定义。
