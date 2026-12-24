# iPhone通知互联（iPhone Notification Sync）

> **无需在 iPhone 安装常驻后台 App、零网络权限、纯本地蓝牙读取**——通过 Apple 原生 **ANCS（Apple Notification Center Service）**，在 Windows 上实时接收 iPhone 的**验证码（短信 / 邮箱 / 各类 App）**或**全部系统通知**，自动提取验证码写入剪贴板，并在 nekodrop 顶部状态栏 / 灵动岛弹出快捷卡片。

- **Plugin ID**: `ancs-otp`
- **Publisher**: `Futaoj`
- **Version**: `0.5.0`
- **Repository**: [Futaoj/nekodrop-plugin-ancs-otp](https://github.com/Futaoj/nekodrop-plugin-ancs-otp)
- **Requirements**: Windows 10 / 11（带蓝牙）、nekodrop `v3.6.0+`、iPhone（iOS）
- **Sandbox Permissions**: `bluetooth`, `ancs`, `clipboard`, `notify`, `ui-bar`, `ui-menu`（**无 `lan` / `internet` / 文件读写权限**）

---

## 核心特性

- **双转发模式自由切换**
  - **仅验证码（默认）**：自动接收并提取**短信、Apple Mail、Gmail、Outlook、QQ 邮箱、微信、飞书、Telegram** 等全部应用推送中的验证码，自动写入剪贴板并在顶部状态栏 / 灵动岛弹出快捷卡片；普通非验证码通知不打扰。
  - **全部通知**：将 iPhone 收到的全部新通知（飞书、微信、QQ、邮件、日历、快递、来电等）以「`应用名 · 联系人` + 消息正文」形式实时转发为 Windows 系统通知；遇到含验证码的通知时仍自动提取复制并弹出胶囊。
  - 内置短时队列排队发送，避免短时间连收多条消息时触发宿主节流而丢失。
- **高精度中英文识别，强抗误报**
  - 支持 4–8 位数字码、`123-456` / `123 456`、`G-123456` 及强语境 6 位混合码；
  - 自动排除快递取件码（丰巢/驿站/菜鸟）、银行卡尾号、金额、日期时间、手机号、客服热线、订单号与 URL 中的数字；
  - 同一验证码 60 秒内自动去重，不反复弹窗。
- **独立插件页管理全部设置，即时生效**
  - 所有配置项分组集中在左侧栏独立的 **「iPhone通知互联」** 页面中，切换模式、开关提醒、自定义 `1~60 秒` 卡片显示时长均即时生效，无需重启或断开蓝牙。
- **会话级历史记录（仅存内存）**
  - 独立页面内置 **「历史记录」** 卡片，按时间倒序保留最近 20 条验证码与通知记录，每条均支持一键 **「复制」**，也支持随时 **「清空记录」**；所有记录仅保存在内存，退出插件立即清除、绝不落盘。
- **严格隐私与最小权限**
  - 插件运行在 Windows **AppContainer 沙箱**中，**无任何网络权限**；
  - 原始短信/通知正文与验证码**仅在内存中短暂存活**，到期自动清除，绝不落盘、绝不写入日志；
  - 仅在数据目录保存绑定设备地址（`state.json`）与偏好开关（`settings.json`）。

---

## 一、安装插件与开启授权

### 1. 安装插件

任选其一：

- **方式一（推荐 · 商店源安装）**：打开 nekodrop → 左侧栏 **商店** → 在 **模块来源** 输入框填入仓库地址：
  `https://github.com/Futaoj/nekodrop-plugin-ancs-otp`
  点击 **添加**，随后在商店列表中找到 **「iPhone通知互联」** 点击安装。
- **方式二（本地文件安装）**：前往 [GitHub Releases](https://github.com/Futaoj/nekodrop-plugin-ancs-otp/releases) 下载最新的 `ancs-otp-0.5.0.nekoplugin`，打开 nekodrop → 左侧栏 **商店** → 点击右上角 **从文件安装...** 选择该文件完成安装。

<p><img src="docs/images/01_store_source.png" width="560" alt="nekodrop 商店页面：添加模块来源或从文件安装" /></p>

### 2. 开启 ANCS 通知读取授权（必须）

安装完成后，打开左侧栏 **插件** → 切换到 **工具** 分类 → 找到 **「iPhone通知互联」**，打开 **「读取 iPhone 通知（ANCS）」** 开关并在弹窗中点击允许。

> ⚠️ **注意**：这是 nekodrop 的独立隐私保护机制——每次升级插件版本后，都需要在这里重新确认开启一次 ANCS 授权。

<p><img src="docs/images/02_plugins_ancs_grant.png" width="560" alt="插件 → 工具页面：开启读取 iPhone 通知（ANCS）授权" /></p>

---

## 二、首次绑定 iPhone（重点：周围苹果设备很多时怎么精准绑定？）

### 为什么直接扫描容易“认错设备”？

在办公室、宿舍、咖啡馆或商场等环境里，周围通常有十几台 iPhone、iPad、Mac、AirPods 和 Apple Watch。为了保护隐私，Apple 设备广播的蓝牙地址都是**随机且定时轮换**的，而且默认**不广播设备名称**，所以在插件的「附近的 Apple BLE 设备」列表里会看到一长串几乎长得一模一样的 `Apple BLE 设备 · -4x dBm`：

<p><img src="docs/images/03_nearby_many_apple.png" width="520" alt="周围苹果设备众多时，扫描列表中出现大量随机地址 Apple BLE 设备" /></p>

如果你不想一台台盲猜，推荐使用 **LightBlue 反连绑定法**——让 **你的 iPhone 主动找到电脑并“报到”**，一次成功、零误连。**绑定完成后插件会自动记住你的 iPhone，之后开机自动重连，LightBlue 可以直接关闭甚至卸载。**

---

### 方法一：使用 LightBlue 反连绑定（周围苹果设备多时强烈推荐）

#### 第 1 步：准备工作
1. 在 iPhone App Store 搜索并安装免费工具 **`LightBlue`**（开发者为 Punch Through）。
2. 确保电脑和 iPhone 的蓝牙都已打开，且 nekodrop 已完成前面「开启 ANCS 授权」步骤。
3. 在 nekodrop 左侧栏点开 **「iPhone通知互联」** 页面，确认「连接状态」中显示 **`蓝牙已开启`**（若显示「仅支持扫描连接」，说明当前电脑蓝牙适配器不支持 BLE 外设模式，请跳过方法一改用下方「方法二」）。

#### 第 2 步：在 LightBlue 中定位并连接你的 Windows 电脑
1. 打开 iPhone 上的 **`LightBlue`**，停留在底部 **`Devices`** 标签页（页面标题为 **`Peripherals Nearby`**），下拉刷新扫描。
2. 如果周围蓝牙设备很多，可以用顶部搜索框 **`Search peripherals by name`** 输入你的 Windows 计算机名关键词（可在 Windows「设置 → 系统 → 系统信息」查看设备名称，例如 `WIN-JQTEPTBAI3E`），也可以点右上角排序图标按信号强度排序，把手机贴近电脑找到信号最强（数值最接近 `0`）的电脑设备。
3. 找到你的电脑后，点击右侧 **`Connect`**。

<p><img src="docs/images/ios_01_lightblue_nearby.jpg" width="300" alt="LightBlue 的 Peripherals Nearby 列表：搜索并连接 Windows 电脑" /></p>

#### 第 3 步：等待连接并同意配对 / 通知弹窗
点击 `Connect` 后，LightBlue 会显示 **`Interrogating...`** 正在读取设备服务：

<p><img src="docs/images/ios_02_lightblue_interrogating.jpg" width="300" alt="LightBlue 正在连接并读取电脑 GATT 服务（Interrogating...）" /></p>

首次连接时，iPhone 和 Windows 会连续弹出以下系统提示，请**全部允许**：
1. iPhone 弹窗 **`Bluetooth Pairing Request`** → 点击 **`Pair`**（配对）；
2. Windows 右下角弹出配对确认通知 → 点击 **`连接` / `允许`**；
3. iPhone 弹窗 **`Allow "<电脑名>" to Receive Your iPhone Notifications?`** → 点击 **`Allow`**（允许）。

#### 第 4 步：找到绑定特征并写入 `01` 完成“报到”
1. 进入电脑设备详情页后，**一直向下滚动到底部**，找到插件发布的自定义服务与特征：
   - **Service UUID**：`0x6E6B6472-616E-6373-6F74-7062696E6401`
   - **Characteristic UUID**：`0x6E6B6472-616E-6373-6F74-7062696E6402`（属性为 `Read, Write, Write without Response`）
2. 点击进入该特征（`...6402`）。

<p><img src="docs/images/ios_03_lightblue_service_list.jpg" width="300" alt="向下滚动到底部找到服务 0x6E6B6472-...6401 与特征 0x6E6B6472-...6402" /></p>

3. 进入特征详情页后，确认右上角格式为 **`Hex`**（若不是可点右上角按钮切回 `Hex`），然后点击蓝色按钮 **`Write new value`**。

<p><img src="docs/images/ios_04_lightblue_characteristic.jpg" width="300" alt="特征详情页：确认右上角为 Hex，点击蓝色 Write new value 按钮" /></p>

4. 在 `Hex Value` 输入框中填入 **`01`**（其实任意字节均可），点击右下角蓝色 **`Send`** 按钮发送。

<p><img src="docs/images/ios_05_lightblue_hex_send.jpg" width="300" alt="在 Hex Value 中输入 01，点击右下角 Send 发送" /></p>

5. 发送瞬间，nekodrop 插件会立即获取你 iPhone 的真实蓝牙地址，自动保存并建立 ANCS 连接。切回电脑查看 **「iPhone通知互联」** 页面，状态变为 **`已连接 · <你的 iPhone 名称>`** 即代表绑定大功告成！此时可以直接关闭或卸载 LightBlue。

<p><img src="docs/images/09_connected_top.png" width="560" alt="绑定成功后，iPhone通知互联页面显示已连接状态与转发模式设置" /></p>

---

### 方法二：不装第三方 App，靠系统配对 + 贴近信号强度连接（备选）

如果电脑蓝牙不支持 BLE 外设模式，或周围苹果设备很少，可直接用此方式：
1. 在 Windows **设置 → 蓝牙和其他设备 → 添加设备** 中先将电脑与 iPhone 完成系统蓝牙配对。
2. 把 iPhone **紧贴电脑**并保持屏幕点亮，在 nekodrop **「iPhone通知互联」** 页面底部点击 **「开始扫描 / 重新扫描」**。
3. 「附近的 Apple BLE 设备」按信号强度（RSSI）从强到弱排序，排在最顶部（通常在 `-20 ~ -35 dBm`）的一项即为你的 iPhone，点击右侧 **「连接」**。
4. 如果你已知 iPhone 的蓝牙地址，也可以直接在「设备管理」的 **「手动指定 iPhone 蓝牙地址」** 输入 `AA:BB:CC:DD:EE:FF` 并点 **「保存地址」**。

---

## 三、核对 iPhone 系统设置（收不到通知必查这两项）

绑定成功后，请务必在 iPhone 上确认以下两项设置已打开，否则 iOS 不会把通知正文推送给电脑：

1. **开启共享系统通知**
   - 路径：**`设置` → `蓝牙` → 找到你的电脑名称，点击右侧 `ⓘ`** → 打开 **`共享系统通知`**（英文：`Share System Notifications`）。

<p><img src="docs/images/ios_06_ios_share_notifications.jpg" width="300" alt="iPhone 蓝牙详情页：确认开启共享系统通知" /></p>

2. **允许显示通知预览**
   - 路径：**`设置` → `通知` → `显示预览`**（英文：`Show Previews`）→ 设为 **`始终`**（`Always`）或 **`解锁时`**（`When Unlocked`），**不要设为 `永不`（`Never`）**。
   - 若只想针对某个 App（如 Gmail、飞书、微信）调整，也可在对应 App 的通知设置里单独打开「显示预览」。

<p><img src="docs/images/ios_07_ios_show_previews.png" width="300" alt="iPhone 通知 → 显示预览：设为始终或解锁时，不要选永不" /></p>

---

## 四、功能设置与日常使用

打开 nekodrop 左侧栏独立的 **「iPhone通知互联」** 页面，所有设置即时生效，无需重启插件：

<p><img src="docs/images/12_settings_lower.png" width="560" alt="iPhone通知互联独立页面下半部分：自定义显示时长、设备管理与附近设备扫描" /></p>

### 1. 转发模式（二选一）
- **仅验证码（默认）**：自动识别并提取**短信、Apple Mail、Gmail、Outlook、微信、飞书等全部应用**推送中的验证码，自动写入 Windows 剪贴板并在状态栏 / 灵动岛弹出验证码卡片；普通非验证码消息不会打扰你。
- **全部通知**：将 iPhone 收到的**全部新通知**（飞书、微信、QQ、邮件、日历、快递、来电等）以「`应用名 · 联系人` + 消息正文」形式实时转发到 Windows；如果某条通知里包含验证码，仍会自动提取复制并弹出验证码卡片。

### 2. 验证码与提醒
- **自动复制验证码**：开启后识别到验证码立即写入剪贴板，直接在网页/软件里 `Ctrl+V` 即可；关闭后仍可在卡片中手动点击复制。
- **发送 Windows 提示通知**：识别到验证码时是否同时弹出 Windows 系统通知。
- **在通知中隐藏验证码**：开启后插件发出的通知正文隐藏具体数字（适合投屏或多人共屏场景）。
- **验证码卡片显示时长（1~60 秒）**：自由填写秒数后点 **「保存时长」**；倒计时结束后自动收起卡片并从内存彻底清除验证码。

### 3. 历史记录（仅存内存）
- 独立页面中的 **「历史记录」** 卡片会按时间倒序展示本次会话收到的最近 20 条验证码与通知记录（格式为 `HH:MM:SS · 内容`）。
- 每条记录右侧提供一键 **「复制」**（验证码记录复制验证码数字，普通通知记录复制消息正文），顶部支持一键 **「清空记录」**；退出 nekodrop 后内存记录自动清除，不会写入硬盘。

<p><img src="docs/images/15_history_card.png" width="560" alt="历史记录卡片：支持验证码与普通通知倒序展示、一键复制与一键清空" /></p>

### 4. 快捷测试与实际效果
- 页面右下角点击 **「测试验证码」**，无需真发短信即可立刻验证剪贴板写入、状态栏胶囊与通知弹窗是否正常；托盘右键菜单还支持随时 **「复制最近验证码 / 重新连接 iPhone / 暂停自动抓取」**。

<p><img src="docs/images/13_otp_capsule.png" width="440" alt="主面板顶部状态栏弹出验证码快捷卡片，支持一键重新复制或关闭" /></p>

<p><img src="docs/images/14_all_notify_toast.png" width="380" alt="全部通知模式下 Windows 右下角实时弹出 iPhone 应用通知效果" /></p>

---

## 五、常见问题排查

| 现象 | 排查与解决方法 |
| --- | --- |
| 提示「未开启 ANCS 授权」 | 打开左侧栏 **插件 → 工具**，重新开启 **「读取 iPhone 通知（ANCS）」**（升级插件版本后需重新授权一次）。 |
| 已连接但收不到任何通知 | ① 检查 iPhone 蓝牙详情页的 **「共享系统通知」** 是否打开；② 检查 iPhone **「显示预览」** 未设为「永不」；③ 确认没有处于「暂停抓取」状态；④ 先点页面右下角 **「测试验证码」** 确认弹窗与剪贴板链路正常。 |
| LightBlue 里搜不到电脑 | ① 确认电脑与 iPhone 蓝牙均已开启；② 确认插件页显示 **「蓝牙已开启」**（若提示「仅支持扫描连接」请改用方法二）；③ 在 LightBlue 的 `Devices` 页面下拉刷新，并用 `Search peripherals by name` 按电脑名称搜索。 |
| LightBlue 发送 `01` 没反应 | 确认进入的是特征 `...6402`（不是服务 `...6401`），写入格式为 **`Hex`** 并点击了右下角 **`Send`**；若之前弹出的配对请求点过取消，请在 iPhone 蓝牙里「忽略此设备」后重新 Connect。 |
| 重连后旧短信没有补推 | 正常设计。插件自动忽略连接前的历史通知（ANCS `PreExisting`），避免重连时旧消息刷屏。 |
| 隐私是否安全？ | 插件运行在 Windows AppContainer 沙箱中，**无任何网络权限**；短信/通知正文与验证码仅在内存中短暂存活，到期自动清除，绝不写入硬盘或日志。 |

---

## 更新日志

### v0.5.0
- 新增 **「历史记录」** 功能：在独立插件页按时间倒序展示最近 20 条验证码与通知记录，支持逐条一键 **「复制」** 与一键 **「清空记录」**；记录仅存于内存、退出自动清除、绝不落盘或写日志。

### v0.4.4
- 恢复「全部通知」模式下 Windows 通知标题中的联系人/发件人显示（如 `飞书 · Futaoj`、`微信 · 张三`）。
- 补全带有 Windows 端与 iPhone 端全流程实机截图的完整使用教程（含周围苹果设备众多时的 LightBlue 反连绑定图文指引）。

### v0.4.3
- 调整「全部通知」模式通知格式。

### v0.4.2
- 移除「仅监听系统短信」选项，精简为纯粹的二选一模式：**仅验证码**（接收短信、邮箱及全部应用中的验证码）或 **全部通知**（转发全部新消息）。

### v0.4.1
- 优化独立设置页视觉：移除整行勾选底色，去除括号附加描述，将 **转发信息模式** 改为同行双段切换（左 `仅验证码` / 右 `全部通知`）。
- **验证码卡片显示时长** 改为自定义输入，支持填写 `1~60 秒`。

### v0.4.0
- 将全部设置项迁出「插件」列表页，统一收拢到独立的 **「iPhone通知互联」** 页面中，分组排列、修改即时生效并持久化到本地 `settings.json`。

### v0.3.1
- 插件正式更名为 **「iPhone通知互联」**（英文 `iPhone Notification Sync`）。

### v0.3.0
- 新增 **「转发模式」**，支持在仅转发验证码与转发全部 iPhone 通知间切换，内置防节流短时排队。

### v0.2.0
- 精简原生侧栏文案并完善用户文档与自动发布流程。

### v0.1.0
- 首个可用版本：支持 Apple ANCS 通知监听、Data Source 分片重组、中英文高精度 OTP 提取与去重、自动写入剪贴板、状态栏/灵动岛联动胶囊、托盘菜单与 LightBlue GATT 反连绑定。

---

## English Quick Guide

1. Install `ancs-otp-0.5.0.nekoplugin` in **nekodrop → Store → Install from file...** (or add `https://github.com/Futaoj/nekodrop-plugin-ancs-otp` under **Store → Sources**).
2. Enable **Read iPhone notifications (ANCS)** under **Plugins → Tools → iPhone Notification Sync**.
3. Bind your iPhone in the standalone **iPhone Notification Sync** page — when surrounded by many Apple devices, use **LightBlue** on iOS (`Devices` → search your PC name → `Connect` → allow pairing & notifications → scroll to Service `6E6B6472-616E-6373-6F74-7062696E6401` → Characteristic `6E6B6472-616E-6373-6F74-7062696E6402` → `Write new value` → `Hex` `01` → `Send`).
4. On iPhone, enable **Settings → Bluetooth → ⓘ → Share System Notifications** and set **Settings → Notifications → Show Previews** to **Always** or **When Unlocked** (not **Never**).
5. Switch live between **OTP only** (across SMS, Mail, and all apps) and **All notifications** directly in the plugin page.
