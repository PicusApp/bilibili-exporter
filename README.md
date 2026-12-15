# Bilibili Exporter

将 B 站 Windows 客户端缓存的视频合并导出为单个 mp4 文件的桌面工具。

应用扫描 B 站客户端的下载缓存目录（每个视频是一个包含 `.videoInfo` 元数据和两个 `.m4s` 分段的文件夹），以卡片网格展示（封面 / UP主 / 分P 信息），一键将视频与音频流合成为单个 mp4。

## 功能

- **自动扫描**缓存目录，卡片展示已缓存的视频（封面、标题、UP主、视频组）
- **单卡导出 / 全部导出**：纯 Rust 合流（无 ffmpeg 依赖）
- **设置**（工具栏右上角）：配置 B 站下载路径与导出路径；旧版 Tauri 应用的配置会被自动迁移

## 合流原理

B 站客户端把视频/音频分别存为带 9 字节伪头的 fMP4 分段（`.m4s`）。本应用用 [`re_mp4`](https://crates.io/crates/re_mp4) 解析分段（自动跳过伪头），提取 H.264/AAC 样本，再用 [`mp4`](https://crates.io/crates/mp4) 重新封装为标准 mp4 —— 全程流拷贝、无转码。

> HEVC(H.265) / AV1 编码的缓存暂不支持，导出时会给出提示。

## 构建与运行

需要 Rust 1.92+（MSVC 工具链）与 Visual Studio 2022 生成工具（C++ 工作负载，含 Windows SDK —— `build.rs` 用其中的 `rc.exe` 把图标和版本信息嵌入 exe）：

```sh
cargo run --release
```

Windows 下使用 DirectX 12 渲染（GPUI），无需任何外部依赖。

### 构建安装包

安装 [Inno Setup](https://jrsoftware.org/isinfo.php) 6.3+（`winget install --id JRSoftware.InnoSetup -e`），然后：

```sh
powershell -File installer\build.ps1   # 已有 release 构建时可加 -SkipBuild
```

产物：`target\installer\Bilibili-Exporter-<版本>-x64-Setup.exe`（版本号取自 `Cargo.toml`）。安装向导为简体中文 / 英文，默认仅为当前用户安装、无需管理员权限。`installer\ChineseSimplified.isl` 取自 [Inno Setup 官方仓库](https://github.com/jrsoftware/issrc/blob/main/Files/Languages/ChineseSimplified.isl)。

## 测试

```sh
cargo test
```

端到端测试用 ffmpeg 生成测试数据（仅测试需要）；另有一个针对真实 B 站缓存目录的集成测试（`--ignored`）：

```sh
BILI_REAL_CACHE_DIR="C:\Users\<user>\Videos\bilibili\<id>" cargo test --test e2e -- --include-ignored
```

## 技术栈

[GPUI](https://gpui.rs)（Zed 的 GPU 加速 UI 框架）+ [GPUI Kit](https://gpui-kit.com) 组件库，界面 100% Rust。
