# 更有趣的鼠标 · InterestingMouse

> 按住快捷键，直接在鼠标周围产生桌面透视并操作桌面。

<a href="docs/desktop-peek.gif?raw=true"><picture><source type="image/webp" srcset="docs/desktop-peek.webp"><img src="docs/desktop-peek.gif" alt="桌面透视演示" width="800"></picture></a>

有时候电脑上打开了许多界面铺满屏幕，想点一下桌面图标往往得最小化一堆窗口；如果直接按「显示桌面」，再打开新软件时原本排好的窗口布局又全乱了。**更有趣的鼠标**可以让你在不关闭、不最小化任何窗口的情况下直接操作桌面。

已兼容系统桌面及酷呆桌面（Coodesker）等部分桌面管理软件，但受限于不同软件的窗口机制，适配程度有限；遇到问题欢迎到 [Issues](https://github.com/nightwaterchen/InterestingMouse/issues) 反馈。

> ps：围绕功能我顺手做了一些有点怪异的小创意，希望你不会太讨厌。如果只想要透视，包里也带了**轻量版**可以随时一键切换。

<a href="docs/feature-showcase.gif?raw=true"><picture><source type="image/webp" srcset="docs/feature-showcase.webp"><img src="docs/feature-showcase.gif" alt="功能快切演示" width="800"></picture></a>

---

## 快速开始

支持 **Windows 10 x64 (19041+)** 和 **Windows 11 x64**，纯 Rust 原生编译，无需安装 .NET、WebView 或运行库。

1. 前往 [Releases](https://github.com/nightwaterchen/InterestingMouse/releases) 下载最新压缩包并解压到固定目录（保留同级 `assets` 和 `licenses`）。
2. 运行其中一个程序即可（右键托盘菜单随时互切）：
   - `InterestingMouse-Rust.exe`：**完整版**（桌面透视 + 全部小创意）
   - `InterestingMouse-Lite.exe`：**轻量版**（约 2.2 MB，只保留默认圆环桌面透视）
3. 默认按住 **`左 Ctrl` + `鼠标右键`** 开启桌面透视，松开还原。右键点击系统托盘图标可修改快捷键、切换版本、开关开机自启或退出。

## 里面有什么

- **桌面透视**：提供默认圆环、玻璃碎裂、像素透镜、柔性气泡 4 种出场方式，支持按应用设置白名单规则。
- **动画指针与拖尾**（完整版）：内置标准、黑色、群星、三渲二卡通手和 25 状态自定义混搭；支持柔和线条、电路纹与火花拖尾——开启火花拖尾后连续画圈，可以画出中心透明的金色传送门。
- **桌面小组件**（完整版，默认关闭）：
  - **音乐卡片与封面簇**：已适配网易云音乐、QQ 音乐、酷狗、酷我、Apple Music、Spotify、TIDAL，支持鼠标避让与本地/平台自身歌词（不会把听歌记录发给第三方补词服务）。
  - **手绘便签**：直接在桌面上输入记录与勾选待办。
  - **独立音频动效**：随系统声音响应的 5 种桌面动效。

## 使用提示

- **权限与自启**：软件目前未签名，因涉及全局快捷键、窗口捕获与系统光标，启动时会请求管理员权限；内置看门狗会在卡死或异常退出时尝试恢复光标与窗口状态。首次正常运行会自动开启一次开机自启，可在托盘菜单随时关闭。
- **已知限制**：透视镜头内暂不支持把桌面图标直接拖入文件夹或回收站；受系统保护窗口、更高权限窗口或部分硬件覆盖层可能影响捕获与穿透。
- **隐私说明**：所有配置、便签与缓存均保存在本机，详情见 [PRIVACY.md](PRIVACY.md)。

<details>
<summary>进阶说明：文件校验、数据目录、卸载与从源码构建</summary>

### 文件校验（可选）

下载 Release 同版本的 `.sha256` 文件后，可在 PowerShell 中核对：

```powershell
Get-FileHash .\InterestingMouse-1.0.0-win-x64.zip -Algorithm SHA256
```

### 数据目录、命令行退出与卸载

- 默认数据目录为 `%LOCALAPPDATA%\InterestingMouseRust`（支持 `--data-dir` 指定）。
- **升级**：先在托盘关闭开机自启并退出旧版，备份上述目录后再解压新版。
- **命令行退出**（若托盘无法操作，在同等权限 PowerShell 中执行）：
  ```powershell
  .\InterestingMouse-Rust.exe --exit
  ```
- **卸载**：托盘关闭开机自启 → 正常退出 → 删除程序目录及数据目录即可。

### 从源码构建

需要 Windows x64、Rust 1.99.1 MSVC（见 `rust/rust-toolchain.toml`）、VS C++ Build Tools 和 Windows SDK，在仓库根目录运行：

```powershell
& .\rust\tools\cargo.ps1 check --all-targets --locked
& .\rust\tools\cargo.ps1 test --lib --locked
& .\rust\tools\package.ps1
```

便携包和校验文件会生成在 `rust/artifacts/`。

</details>

## 开源许可

本项目代码采用 [GPL-3.0-only](LICENSE) 开源许可，第三方代码及素材署名见 `rust/THIRD-PARTY-NOTICES.md`。
