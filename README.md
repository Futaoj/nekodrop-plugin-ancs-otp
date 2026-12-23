# iPhone通知互联

> **无需在 iPhone 安装常驻 App，零网络权限、纯本地蓝牙读取**——通过 Apple 原生 **ANCS**（Apple Notification Center Service），在 Windows 收到 iPhone 短信或邮箱/应用推送验证码的瞬间自动提取、写入剪贴板，并在主面板状态栏与 **Neko Island 灵动岛**弹出验证码卡片。

- **Plugin ID**: `ancs-otp`
- **Publisher**: `Futaoj`
- **Version**: `0.4.3`
- **Repository**: [Futaoj/nekodrop-plugin-ancs-otp](https://github.com/Futaoj/nekodrop-plugin-ancs-otp)
- **Requirements**: Windows 10 / 11（带蓝牙）、nekodrop `v3.6.0+`、iPhone（iOS）
- **Sandbox Permissions**: `bluetooth`, `ancs`, `clipboard`, `notify`, `ui-bar`, `ui-menu`（**无 `lan` / `internet` / 文件读写权限**）

---

## 核心特性

- **双转发模式自由切换**
  - **仅验证码（默认）**：自动接收并提取短信、**Apple Mail、Gmail、Outlook、QQ 邮箱、微信、Telegram** 等全部应用通知中的验证码，自动复制并在灵动岛/状态栏展示胶囊；普通非验证码通知不打扰。
  - **全部通知**：将 iPhone 收到的全部新通知（微信、QQ、邮件、日历、快递、来电等）实时转发为 Windows 系统通知；遇到包含验证码的通知时，仍会自动提取、写入剪贴板并在灵动岛/状态栏展示胶囊。
  - 内置短时队列排队发送，避免短时间连发多条消息时触发通知节流而丢失。
- **高精度中英文识别，强抗误报**
  - 支持 4–8 位数字码、`123-456` / `123 456`、`G-123456` 及强语境 6 位混合码；
  - 自动排除快递取件码（丰巢/驿站/菜鸟）、银行卡尾号、金额、日期时间、手机号、客服热线、订单号与 URL 中的数字；
  - 同一验证码 60 秒内自动去重，不反复弹窗。
- **即收即贴 + 灵动岛联动**
  - 实测端到端延迟 `< 100 ms`，自动写入 Windows 剪贴板，在网页/软件中直接 `Ctrl+V` 即可；
  - 状态栏与 **Neko Island 灵动岛**同步展示验证码卡片，支持一键重新复制与关闭；
  - 托盘右键菜单支持「复制最近验证码 / 重新连接 iPhone / 暂停自动抓取」。
- **严格隐私与最小权限**
  - 插件运行在 Windows **AppContainer 沙箱**中，完全无网络访问权限；
  - 原始短信/邮件正文与验证码**仅在内存中短暂存活**（默认 45 秒自动清除），绝不落盘，绝不写入日志；
  - 仅在 `--data/state.json` 保存你主动绑定的 iPhone 蓝牙地址与设备别名。

---

## 安装与授权

1. **安装插件**
   - **从自定义商店源安装**：打开 nekodrop → **设置 → 商店 → 添加来源**，填入 `https://github.com/Futaoj/nekodrop-plugin-ancs-otp` 后安装；
   - **从本地文件安装**：在 [Releases](https://github.com/Futaoj/nekodrop-plugin-ancs-otp/releases) 下载 `ancs-otp-0.4.3.nekoplugin`，在 **设置 → 插件 → 从文件安装** 选择该文件，确认权限并完成安装。
2. **开启独立 ANCS 授权（必须）**
   - 打开 **设置 → 插件**，找到 **iPhone通知互联**，开启 **「读取 iPhone 通知（ANCS）」** 并确认授权（插件每次升级版本后都需重新确认一次，这是 nekodrop 的隐私保护机制）。

---

## 首次连接与绑定 iPhone（二选一）

由于 Apple 设备对外广播的是定时轮换的随机 BLE 地址，建议通过下面任意一种方式完成首次绑定；**绑定成功后插件会自动记住你的 iPhone，后续开机自动重连，无需重复操作**。

### 方式 A：使用 LightBlue 反连绑定（推荐，周围苹果设备多时最稳）

1. 在 iPhone App Store 安装免费工具 **`LightBlue`**（Punch Through 出品）。
2. 确保电脑与 iPhone 的 **`Bluetooth`** 均已开启，打开 **`LightBlue`** → 停留在 **`Peripherals`** 页面下拉扫描。
3. 在 **`Peripherals Nearby`** 中找到这台电脑（显示为你的 Windows 计算机名，或其 `Advertisement Data` 中包含 Service UUID `6E6B6472-616E-6373-6F74-7062696E6401`），点击 **`Connect`**。
4. 若弹出配对与通知提示，请全部允许：
   - iPhone **`Bluetooth Pairing Request`** → 点 **`Pair`**
   - Windows 右下角配对通知 → 点 **`Connect` / `Allow`**
   - iPhone **`Allow "..." to Receive Your iPhone Notifications?`** → 点 **`Allow`**
5. 连接后向下滚动找到自定义 Service 与 Characteristic：
   - **Service UUID**: `6E6B6472-616E-6373-6F74-7062696E6401`
   - **Characteristic UUID**: `6E6B6472-616E-6373-6F74-7062696E6402`
6. 点开该 Characteristic → 点击 **`Write new value`** → 格式选 **`Hex`** → 输入 `01` → 点击 **`Write`**。
7. 写入后插件立即收到你 iPhone 的真实蓝牙地址，自动保存并建立 ANCS 连接；随后即可直接关闭 **`LightBlue`**。

### 方式 B：系统蓝牙配对 + 近场扫描连接（无需安装任何 iOS App）

1. 在 Windows **设置 → 蓝牙和其他设备 → 添加设备** 中先完成与 iPhone 的蓝牙配对。
2. 将 iPhone **紧贴电脑**并保持亮屏，在 nekodrop 左侧栏打开本插件页面，点击 **「重新扫描」**。
3. 列表按信号强度排序，最靠前（RSSI 最接近 `0`，如 `-20 ~ -35 dBm`）的一项即为你的 iPhone，点击右侧 **「连接」**。
4. 也可以在插件设置项 **`deviceAddress`** 中直接填入 iPhone 的蓝牙 MAC 地址（`AA:BB:CC:DD:EE:FF`）固定连接。

### 开启 iPhone 通知共享（关键！）

绑定完成后，请在 iPhone 上核对以下两项设置：

1. **`Settings` → `Bluetooth` → 找到电脑名称右侧 `ⓘ`** → 打开 **`Share System Notifications`**（共享系统通知）。
2. **`Settings` → `Notifications` → `Show Previews`** → 设为 **`Always`** 或 **`When Unlocked`**（若设为 `Never`，iOS 不会向 ANCS 发送短信/邮件正文，导致无法提取验证码）。

---

## 在独立页面中管理全部设置

所有配置项均集中在左侧栏独立的 **「iPhone通知互联」** 页面内，按功能分组排列，点击滑块即时生效、无需重启或重连蓝牙（「设置 → 插件」列表页不再堆叠冗长设置项）：

- **连接状态**：查看连接与蓝牙状态、快捷重连或暂停抓取。
- **转发模式**：
  - **转发信息模式**：二选一直接切换 **仅验证码**（接收短信、邮箱及全部应用的验证码）或 **全部通知**（接收并转发全部新消息）。
- **验证码与提醒**：
  - **自动复制验证码**、**发送 Windows 提示通知**、**在通知中隐藏验证码**、**验证码卡片显示时长**（支持自定义填写 `1~60 秒`）。
- **设备管理 & 附近的 Apple BLE 设备**：解绑已记住的 iPhone、手动指定蓝牙地址或扫描连接附近设备。

> 所有偏好设置保存在插件数据目录的 `settings.json` 中，绝不存储任何短信、通知正文或验证码内容。

---

## 常见问题排查

- **插件提示「未开启 ANCS 授权」**：请到 **设置 → 商店 → 已安装插件** 中重新开启 **「读取 iPhone 通知（ANCS）」**（升级插件版本后需要重新授权）。
- **已连接但收不到验证码**：
  1. 确认 iPhone 蓝牙详情页的 **`Share System Notifications`** 为开启状态；
  2. 确认 iPhone **`Show Previews`** 未设为 `Never`；
  3. 如果是邮箱/微信验证码，确认插件设置中已关闭 **「仅监听系统短信」**；
  4. 可先点击插件页底部的 **「测试验证码」** 按钮验证剪贴板、通知与胶囊链路是否正常。
- **LightBlue 里看不到电脑或自定义 Service**：请确认电脑蓝牙适配器支持 BLE Peripheral 角色（插件页蓝牙状态若显示「不支持 BLE 外设角色」，请改用方式 B 扫描连接）。
- **重连后不会补抓历史旧短信**：插件会自动过滤 ANCS `PreExisting` 标志，仅处理连接后的新通知，避免旧验证码刷屏。

---

## 更新日志

### v0.4.3
- 精简全部通知模式的 Windows 弹窗格式：标题仅显示应用名（如「飞书」「微信」），正文仅显示消息内容。

### v0.4.2
- 移除「仅监听系统短信」选项，精简为纯粹的二选一模式：**仅验证码**（接收短信、邮箱及全部应用中的验证码）或 **全部通知**（转发全部新消息）。

### v0.4.1
- 优化独立设置页视觉：移除整行勾选底色，去除括弧附加描述，将 **转发信息模式** 改为同行双段切换（左 `仅验证码` / 右 `全部通知`）。
- **验证码卡片显示时长** 改为自定义输入，支持填写 `1~60 秒`。

### v0.4.0
- 将全部设置项迁出「设置 → 插件」列表页，统一收拢到插件独立的 **「iPhone通知互联」** 页面中，修改即时生效并持久化到本地 `settings.json`（无需重启或断开蓝牙）。
- 按功能对设置项分组：**连接状态 / 转发与筛选 / 验证码与提醒 / 设备管理 / 附近的 Apple BLE 设备 / 首次连接步骤**。
- 将 **转发信息模式（仅验证码 / 所有通知）** 改为滑块开关，去除所有设置项的第二行冗长描述文案。

### v0.3.1
- 插件正式更名为 **「iPhone通知互联」**（英文 `iPhone Notification Sync`），覆盖验证码自动抓取与全通知转发能力。

### v0.3.0
- 新增 **「转发模式」** 设置（`forwardMode`），支持在 **「仅转发验证码」** 与 **「转发所有通知」** 之间切换。
- 「转发所有通知」模式下支持将微信、QQ、邮件、日历、电话等全部 iPhone 新通知实时转发为 Windows 系统通知，包含常见应用友好中文名映射与防丢失短时排队；含验证码的通知仍自动提取复制并弹出灵动岛/状态栏胶囊。
- 侧栏管理页连接状态卡片新增当前转发模式一行展示。

### v0.2.0
- 精简原生侧栏管理页文案，移除连接状态、蓝牙状态、快捷操作及已记住设备下的冗长描述，界面更清爽聚焦。
- 优化底部测试按钮文案为「测试验证码」，避免窄窗下文字截断。
- 完善用户使用说明文档，补充 LightBlue 英文界面操作指引、邮箱验证码配置及常见问题排查。
- 优化打包校验与云端发布工作流，版本校验与 `Cargo.toml` / `plugin.json` 自动保持一致。

### v0.1.0
- 首个可用版本：支持 Apple ANCS 通知监听、Data Source 分片重组、中英文高精度 OTP 提取与去重、自动写入剪贴板、Neko Island / 状态栏联动胶囊、托盘菜单与 LightBlue GATT 反连绑定。

---

## English Quick Guide

1. Install `ancs-otp-0.4.3.nekoplugin` in **nekodrop → Settings → Plugins** (or add `https://github.com/Futaoj/nekodrop-plugin-ancs-otp` as a Store source).
2. Grant **Read iPhone notifications (ANCS)** under **Settings → Plugins**.
3. Open the standalone **iPhone Notification Sync** sidebar page to bind your iPhone and configure all grouped settings live (toggle **Forwarding mode** between OTP-only and All notifications, SMS-only filter, auto-copy, alerts, and card duration).
4. On iPhone, enable **Settings → Bluetooth → ⓘ → Share System Notifications** and ensure **Settings → Notifications → Show Previews** is not `Never`.
