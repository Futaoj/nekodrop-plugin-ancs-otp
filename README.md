# iPhone通知互联

> **无需在 iPhone 安装常驻 App，零网络权限、纯本地蓝牙读取**——通过 Apple 原生 **ANCS**（Apple Notification Center Service），在 Windows 收到 iPhone 短信或邮箱/应用推送验证码的瞬间自动提取、写入剪贴板，并在主面板状态栏与 **Neko Island 灵动岛**弹出验证码卡片。

- **Plugin ID**: `ancs-otp`
- **Publisher**: `Futaoj`
- **Version**: `0.3.1`
- **Repository**: [Futaoj/nekodrop-plugin-ancs-otp](https://github.com/Futaoj/nekodrop-plugin-ancs-otp)
- **Requirements**: Windows 10 / 11（带蓝牙）、nekodrop `v3.6.0+`、iPhone（iOS）
- **Sandbox Permissions**: `bluetooth`, `ancs`, `clipboard`, `notify`, `ui-bar`, `ui-menu`（**无 `lan` / `internet` / 文件读写权限**）

---

## 核心特性

- **双转发模式自由切换（v0.3.0 新增）**
  - **仅转发验证码（默认）**：仅在识别到验证码时自动复制并提醒；可配合「仅监听系统短信」开关选择只听短信，或同时监听 **Apple Mail、Gmail、Outlook、QQ 邮箱、微信、Telegram** 等应用的验证码。
  - **转发所有通知**：将 iPhone 收到的全部新通知（微信、QQ、邮件、日历、快递、来电等）实时转发为 Windows 系统通知；遇到包含验证码的通知时，仍会自动提取、写入剪贴板并在灵动岛/状态栏展示胶囊。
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
   - **从本地文件安装**：在 [Releases](https://github.com/Futaoj/nekodrop-plugin-ancs-otp/releases) 下载 `ancs-otp-0.3.1.nekoplugin`，在 **设置 → 商店 → 从文件安装** 选择该文件，确认权限并完成安装。
2. **开启独立 ANCS 授权（必须）**
   - 打开 **设置 → 商店 → 已安装插件**，点开本插件，勾选 **「读取 iPhone 通知（ANCS）」** 并确认授权（插件每次升级版本后都需重新确认一次，这是 nekodrop 的隐私保护机制）。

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

## 切换转发模式 & 开启邮箱验证码

打开 nekodrop → **设置 → 插件**，展开本插件设置：

- **转发所有 iPhone 通知到电脑**：将 **「转发模式」**（`forwardMode`）切换为 **「转发所有通知」**，即可把 iPhone 收到的所有新通知（微信、邮件、快递、日历等）推送到 Windows；若通知内含验证码，仍会自动提取复制并弹出胶囊。
- **仅转发验证码，但包含邮箱 / 其他 App**：保持 **「转发模式」** 为 **「仅转发验证码」**，同时将 **「仅监听系统短信」**（`smsOnly`）切换为 **关闭**。

> 请确保对应 App 在 iPhone 上开启了通知推送，且通知预览里能看到正文内容（不要折叠为“您有 1 封新消息”）。

---

## 设置项说明

| 设置项 (`key`) | 默认值 | 说明 |
| --- | --- | --- |
| 转发模式 (`forwardMode`) | `otp_only`（仅转发验证码） | 可选 **仅转发验证码** 或 **转发所有通知**；后者将全部新通知转发到 Windows，含验证码时仍自动提取复制 |
| 自动复制验证码 (`autoCopy`) | `true` | 识别后自动写入 Windows 剪贴板；关闭后仍可在胶囊中点击手动复制 |
| 发送 Windows 提示通知 (`notifyOnOtp`) | `true` | 弹出轻量系统通知；如已使用 Neko Island 或状态栏胶囊，可按需关闭 |
| 在本插件通知中隐藏验证码 (`maskInNotify`) | `false` | 通知正文仅显示「验证码已复制到剪贴板」，隐藏具体数字 |
| 仅监听系统短信 (`smsOnly`) | `true` | 仅在「仅转发验证码」模式下生效；关闭后支持邮箱、聊天软件等所有应用的验证码 |
| 验证码卡片显示秒数 (`displaySeconds`) | `45` | 范围 `10–180` 秒；到期后自动收起胶囊并从内存清除活跃验证码 |
| iPhone 蓝牙地址 (`deviceAddress`) | `""` | 可选 `AA:BB:CC:DD:EE:FF`；填写后优先使用，留空则自动记住最近绑定设备 |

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

1. Install `ancs-otp-0.3.1.nekoplugin` in **nekodrop → Settings → Store** (or add `https://github.com/Futaoj/nekodrop-plugin-ancs-otp` as a Store source).
2. Grant **Read iPhone notifications (ANCS)** under **Settings → Store → Installed**.
3. Bind your iPhone either by connecting in the plugin sidebar scan list (after Windows Bluetooth pairing) or using **LightBlue** on iOS: connect to your PC, open Service `6E6B6472-616E-6373-6F74-7062696E6401` → Characteristic `6E6B6472-616E-6373-6F74-7062696E6402`, and **Write new value** `01` (Hex).
4. On iPhone, enable **Settings → Bluetooth → ⓘ → Share System Notifications** and ensure **Settings → Notifications → Show Previews** is not `Never`.
5. In plugin settings, switch **Forwarding mode** (`forwardMode`) between **Verification codes only** (`otp_only`) and **All notifications** (`all_notifications`). In OTP-only mode, turn off **Only listen to Messages (SMS)** (`smsOnly`) to also capture email / IM codes.
