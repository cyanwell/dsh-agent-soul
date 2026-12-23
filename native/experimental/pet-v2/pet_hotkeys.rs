// native/agent-soul-desktop/src/pet_hotkeys.rs
// 独立桌宠统一可自定义交互热键模型：
// - 支持单修饰键（如 RightCtrl / Alt / LeftShift）、常规组合键（如 Alt+Shift+Space / Ctrl+Alt+V）、
//   功能键（F1-F24）与鼠标侧键（MouseX1 / MouseX2 / MouseMiddle）；
// - 支持 Win32 RegisterHotKey 参数转换（系统级拦截）与 GetAsyncKeyState 边沿/按住检测双路径；
// - 支持实时按键录制器（普通键按下即录、单修饰键抬起即录、Backspace 清空）与全热键冲突检测；
// - 完全向后兼容 Phase 2 旧版 pet-prefs.json 中的 "right-ctrl" / "mouse-x1" / "alt-v" 等配置值。

/// 单个可绑定的物理按键 / 组合键
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KeyBinding {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    /// Windows Virtual-Key 码；0 表示未绑定（禁用）
    pub vk: u16,
}

/// 桌宠全部 7 项交互热键配置（持久化到 pet-prefs.json）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PetHotkeyConfig {
    /// 唤起 / 收起桌宠速聊输入框（默认 Alt+Shift+Space）
    pub toggle_input: KeyBinding,
    /// 按键说话 PTT（默认 RightCtrl）
    pub ptt: KeyBinding,
    /// 穿透态下按住临时实化 / 拖拽修饰键（默认 Alt）
    pub hold_interact: KeyBinding,
    /// 取消当前录音 / 收起输入框与设置窗（默认 Esc）
    pub cancel: KeyBinding,
    /// 可选：一键开关自动虚化避让（默认未绑定）
    pub toggle_avoid: KeyBinding,
    /// 全局快捷取外部窗口选区并暂存到桌宠输入栏（默认 Ctrl+Alt+C）
    pub capture_selection: KeyBinding,
    /// 全局快捷截取外部窗口画面并暂存到桌宠输入栏（默认 Ctrl+Alt+S）
    pub capture_screenshot: KeyBinding,
}

/// 热键槽位枚举（供录制器与冲突检测使用）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PetHotkeySlot {
    ToggleInput,
    Ptt,
    HoldInteract,
    Cancel,
    ToggleAvoid,
    CaptureSelection,
    CaptureScreenshot,
}

impl PetHotkeySlot {
    pub const ALL: [Self; 7] = [
        Self::ToggleInput,
        Self::Ptt,
        Self::HoldInteract,
        Self::Cancel,
        Self::ToggleAvoid,
        Self::CaptureSelection,
        Self::CaptureScreenshot,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::ToggleInput => "唤起 / 收起打字",
            Self::Ptt => "按键说话 (PTT)",
            Self::HoldInteract => "临时实化 / 拖动",
            Self::Cancel => "取消录音 / 收起",
            Self::ToggleAvoid => "切换自动避让",
            Self::CaptureSelection => "快捷取选区",
            Self::CaptureScreenshot => "快捷截屏",
        }
    }

    pub fn allow_empty(self) -> bool {
        matches!(
            self,
            Self::ToggleAvoid | Self::Cancel | Self::CaptureSelection | Self::CaptureScreenshot
        )
    }
}

impl Default for PetHotkeyConfig {
    fn default() -> Self {
        Self {
            toggle_input: KeyBinding::default_toggle_input(),
            ptt: KeyBinding::default_ptt(),
            hold_interact: KeyBinding::default_hold_interact(),
            cancel: KeyBinding::default_cancel(),
            toggle_avoid: KeyBinding::NONE,
            capture_selection: KeyBinding::default_capture_selection(),
            capture_screenshot: KeyBinding::default_capture_screenshot(),
        }
    }
}

impl PetHotkeyConfig {
    pub fn get(&self, slot: PetHotkeySlot) -> KeyBinding {
        match slot {
            PetHotkeySlot::ToggleInput => self.toggle_input,
            PetHotkeySlot::Ptt => self.ptt,
            PetHotkeySlot::HoldInteract => self.hold_interact,
            PetHotkeySlot::Cancel => self.cancel,
            PetHotkeySlot::ToggleAvoid => self.toggle_avoid,
            PetHotkeySlot::CaptureSelection => self.capture_selection,
            PetHotkeySlot::CaptureScreenshot => self.capture_screenshot,
        }
    }

    pub fn set(&mut self, slot: PetHotkeySlot, binding: KeyBinding) {
        match slot {
            PetHotkeySlot::ToggleInput => self.toggle_input = binding,
            PetHotkeySlot::Ptt => self.ptt = binding,
            PetHotkeySlot::HoldInteract => self.hold_interact = binding,
            PetHotkeySlot::Cancel => self.cancel = binding,
            PetHotkeySlot::ToggleAvoid => self.toggle_avoid = binding,
            PetHotkeySlot::CaptureSelection => self.capture_selection = binding,
            PetHotkeySlot::CaptureScreenshot => self.capture_screenshot = binding,
        }
    }

    /// 检测非空热键之间的重复冲突（含左右修饰键与通用修饰键重合，如 Alt 与 LeftAlt）
    pub fn detect_conflicts(&self) -> Vec<(PetHotkeySlot, PetHotkeySlot)> {
        let mut out = Vec::new();
        for i in 0..PetHotkeySlot::ALL.len() {
            let a_slot = PetHotkeySlot::ALL[i];
            let a = self.get(a_slot);
            if a.is_empty() {
                continue;
            }
            for &b_slot in &PetHotkeySlot::ALL[(i + 1)..] {
                let b = self.get(b_slot);
                if b.is_empty() {
                    continue;
                }
                if a.conflicts_with(b) {
                    out.push((a_slot, b_slot));
                }
            }
        }
        out
    }

    pub fn slot_has_conflict(&self, slot: PetHotkeySlot) -> Option<PetHotkeySlot> {
        for (a, b) in self.detect_conflicts() {
            if a == slot {
                return Some(b);
            }
            if b == slot {
                return Some(a);
            }
        }
        None
    }
}

// 常用 Windows Virtual-Key 常量（不依赖 cfg(windows)，确保跨平台与无头单测一致）
pub const VK_MBUTTON_U16: u16 = 0x04;
pub const VK_XBUTTON1_U16: u16 = 0x05;
pub const VK_XBUTTON2_U16: u16 = 0x06;
pub const VK_BACK_U16: u16 = 0x08;
pub const VK_TAB_U16: u16 = 0x09;
pub const VK_RETURN_U16: u16 = 0x0D;
pub const VK_SHIFT_U16: u16 = 0x10;
pub const VK_CONTROL_U16: u16 = 0x11;
pub const VK_MENU_U16: u16 = 0x12; // Alt
pub const VK_PAUSE_U16: u16 = 0x13;
pub const VK_CAPITAL_U16: u16 = 0x14; // CapsLock
pub const VK_ESCAPE_U16: u16 = 0x1B;
pub const VK_SPACE_U16: u16 = 0x20;
pub const VK_PRIOR_U16: u16 = 0x21; // PageUp
pub const VK_NEXT_U16: u16 = 0x22; // PageDown
pub const VK_END_U16: u16 = 0x23;
pub const VK_HOME_U16: u16 = 0x24;
pub const VK_LEFT_U16: u16 = 0x25;
pub const VK_UP_U16: u16 = 0x26;
pub const VK_RIGHT_U16: u16 = 0x27;
pub const VK_DOWN_U16: u16 = 0x28;
pub const VK_INSERT_U16: u16 = 0x2D;
pub const VK_DELETE_U16: u16 = 0x2E;
pub const VK_LWIN_U16: u16 = 0x5B;
pub const VK_RWIN_U16: u16 = 0x5C;
pub const VK_F1_U16: u16 = 0x70;
pub const VK_F24_U16: u16 = 0x87;
pub const VK_LSHIFT_U16: u16 = 0xA0;
pub const VK_RSHIFT_U16: u16 = 0xA1;
pub const VK_LCONTROL_U16: u16 = 0xA2;
pub const VK_RCONTROL_U16: u16 = 0xA3;
pub const VK_LMENU_U16: u16 = 0xA4;
pub const VK_RMENU_U16: u16 = 0xA5;
pub const VK_OEM_1_U16: u16 = 0xBA; // ;
pub const VK_OEM_PLUS_U16: u16 = 0xBB; // =
pub const VK_OEM_COMMA_U16: u16 = 0xBC; // ,
pub const VK_OEM_MINUS_U16: u16 = 0xBD; // -
pub const VK_OEM_PERIOD_U16: u16 = 0xBE; // .
pub const VK_OEM_2_U16: u16 = 0xBF; // /
pub const VK_OEM_3_U16: u16 = 0xC0; // `
pub const VK_OEM_4_U16: u16 = 0xDB; // [
pub const VK_OEM_5_U16: u16 = 0xDC; // \
pub const VK_OEM_6_U16: u16 = 0xDD; // ]
pub const VK_OEM_7_U16: u16 = 0xDE; // '

impl KeyBinding {
    pub const NONE: Self = Self {
        ctrl: false,
        alt: false,
        shift: false,
        win: false,
        vk: 0,
    };

    pub const fn new(ctrl: bool, alt: bool, shift: bool, win: bool, vk: u16) -> Self {
        Self {
            ctrl,
            alt,
            shift,
            win,
            vk,
        }
    }

    pub const fn single(vk: u16) -> Self {
        Self::new(false, false, false, false, vk)
    }

    pub const fn default_toggle_input() -> Self {
        Self::new(false, true, true, false, VK_SPACE_U16)
    }

    pub const fn default_ptt() -> Self {
        Self::single(VK_RCONTROL_U16)
    }

    pub const fn default_hold_interact() -> Self {
        Self::single(VK_MENU_U16)
    }

    pub const fn default_cancel() -> Self {
        Self::single(VK_ESCAPE_U16)
    }

    pub const fn default_capture_selection() -> Self {
        Self::new(true, true, false, false, 0x43) // Ctrl+Alt+C
    }

    pub const fn default_capture_screenshot() -> Self {
        Self::new(true, true, false, false, 0x53) // Ctrl+Alt+S
    }

    pub fn is_empty(self) -> bool {
        self.vk == 0
    }

    pub fn is_standalone_modifier(self) -> bool {
        is_modifier_vk(self.vk)
    }

    pub fn is_mouse_button(self) -> bool {
        matches!(self.vk, VK_MBUTTON_U16 | VK_XBUTTON1_U16 | VK_XBUTTON2_U16)
    }

    pub fn has_any_modifier(self) -> bool {
        self.ctrl || self.alt || self.shift || self.win
    }

    /// 归一化修饰位，避免把 `Alt` 自身同时又勾选 `alt: true`
    pub fn normalized(mut self) -> Self {
        if self.vk == 0 {
            return Self::NONE;
        }
        if matches!(self.vk, VK_CONTROL_U16 | VK_LCONTROL_U16 | VK_RCONTROL_U16) {
            self.ctrl = false;
        }
        if matches!(self.vk, VK_MENU_U16 | VK_LMENU_U16 | VK_RMENU_U16) {
            self.alt = false;
        }
        if matches!(self.vk, VK_SHIFT_U16 | VK_LSHIFT_U16 | VK_RSHIFT_U16) {
            self.shift = false;
        }
        if matches!(self.vk, VK_LWIN_U16 | VK_RWIN_U16) {
            self.win = false;
        }
        self
    }

    /// 判定两个热键是否会互相冲突（把左右修饰键视为与其通用修饰键冲突）
    pub fn conflicts_with(self, other: Self) -> bool {
        let a = self.normalized();
        let b = other.normalized();
        if a.is_empty() || b.is_empty() {
            return false;
        }
        if a == b {
            return true;
        }
        if a.ctrl == b.ctrl && a.alt == b.alt && a.shift == b.shift && a.win == b.win {
            return vk_modifier_family(a.vk).is_some()
                && vk_modifier_family(a.vk) == vk_modifier_family(b.vk)
                && (is_generic_modifier_vk(a.vk) || is_generic_modifier_vk(b.vk));
        }
        false
    }

    /// 是否可能与普通输入框打字冲突（用于在输入框获焦时暂停该热键）
    pub fn may_conflict_with_typing(self) -> bool {
        if self.is_empty() || self.is_mouse_button() || self.is_standalone_modifier() {
            return false;
        }
        if (VK_F1_U16..=VK_F24_U16).contains(&self.vk) {
            return false;
        }
        // 单字母/数字/空格/标点，或仅 Shift+字符、Alt+字母 等容易在打字或快捷键中误触
        let is_text_key = (0x30..=0x39).contains(&self.vk)
            || (0x41..=0x5A).contains(&self.vk)
            || self.vk == VK_SPACE_U16
            || (VK_OEM_1_U16..=VK_OEM_7_U16).contains(&self.vk);
        is_text_key && (!self.ctrl && !self.win)
    }

    /// 转为 Win32 `RegisterHotKey` 所需的 `(fsModifiers, vk)`。
    /// 单独修饰键、鼠标键、以及无修饰的普通打字键不走 `RegisterHotKey`，自动交由非侵入轮询路径。
    pub fn to_win32_register_hotkey(self) -> Option<(u32, u32)> {
        let b = self.normalized();
        if b.is_empty() || b.is_mouse_button() || b.is_standalone_modifier() {
            return None;
        }
        let is_fn_key = (VK_F1_U16..=VK_F24_U16).contains(&b.vk);
        if !b.has_any_modifier() && !is_fn_key {
            return None;
        }
        // Win32 MOD_* 常量：ALT=0x0001, CONTROL=0x0002, SHIFT=0x0004, WIN=0x0008, NOREPEAT=0x4000
        let mut mods: u32 = 0x4000;
        if b.alt {
            mods |= 0x0001;
        }
        if b.ctrl {
            mods |= 0x0002;
        }
        if b.shift {
            mods |= 0x0004;
        }
        if b.win {
            mods |= 0x0008;
        }
        Some((mods, b.vk as u32))
    }

    /// 解析持久化字符串（兼容新版 `"Alt+Shift+Space"` 与旧版 `"right-ctrl"` / `"mouse-x1"` / `"alt-v"`）
    pub fn parse(raw: &str) -> Self {
        let s = raw.trim();
        if s.is_empty()
            || s.eq_ignore_ascii_case("none")
            || s.eq_ignore_ascii_case("unbound")
            || s == "未绑定"
        {
            return Self::NONE;
        }

        // 旧版 Phase 2 兼容别名
        match s.to_ascii_lowercase().as_str() {
            "right-ctrl" | "rightctrl" | "rctrl" => return Self::single(VK_RCONTROL_U16),
            "left-ctrl" | "leftctrl" | "lctrl" => return Self::single(VK_LCONTROL_U16),
            "mouse-x1" | "mousex1" | "xbutton1" | "mouse4" => return Self::single(VK_XBUTTON1_U16),
            "mouse-x2" | "mousex2" | "xbutton2" | "mouse5" => return Self::single(VK_XBUTTON2_U16),
            "mouse-mid" | "mousemid" | "mbutton" | "mouse3" => return Self::single(VK_MBUTTON_U16),
            "alt-v" => return Self::new(false, true, false, false, b'V' as u16),
            _ => {}
        }

        let parts: Vec<&str> = s
            .split('+')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .collect();
        if parts.is_empty() {
            return Self::NONE;
        }

        let mut ctrl = false;
        let mut alt = false;
        let mut shift = false;
        let mut win = false;
        let mut vk: u16 = 0;

        for (idx, part) in parts.iter().enumerate() {
            let is_last = idx + 1 == parts.len();
            let low = part.to_ascii_lowercase();
            if !is_last {
                match low.as_str() {
                    "ctrl" | "control" => {
                        ctrl = true;
                        continue;
                    }
                    "alt" | "menu" => {
                        alt = true;
                        continue;
                    }
                    "shift" => {
                        shift = true;
                        continue;
                    }
                    "win" | "meta" | "super" => {
                        win = true;
                        continue;
                    }
                    _ => {}
                }
            }
            if let Some(code) = parse_vk_token(&low) {
                vk = code;
            }
        }

        if vk == 0 {
            return Self::NONE;
        }
        Self {
            ctrl,
            alt,
            shift,
            win,
            vk,
        }
        .normalized()
    }

    /// 序列化为稳定、人类可读的配置字符串（写入 `pet-prefs.json`）
    pub fn to_config_string(self) -> String {
        let b = self.normalized();
        if b.is_empty() {
            return String::new();
        }
        let mut parts: Vec<String> = Vec::with_capacity(5);
        if b.ctrl {
            parts.push("Ctrl".to_string());
        }
        if b.alt {
            parts.push("Alt".to_string());
        }
        if b.shift {
            parts.push("Shift".to_string());
        }
        if b.win {
            parts.push("Win".to_string());
        }
        parts.push(vk_to_config_token(b.vk));
        parts.join("+")
    }

    /// 供桌宠界面显示的友好中文名称（严禁易乱码符号）
    pub fn label_zh(self) -> String {
        let b = self.normalized();
        if b.is_empty() {
            return "未绑定".to_string();
        }
        let mut parts: Vec<String> = Vec::with_capacity(5);
        if b.ctrl {
            parts.push("Ctrl".to_string());
        }
        if b.alt {
            parts.push("Alt".to_string());
        }
        if b.shift {
            parts.push("Shift".to_string());
        }
        if b.win {
            parts.push("Win".to_string());
        }
        parts.push(vk_to_label_zh(b.vk));
        parts.join(" + ")
    }

    /// 实时检测该按键/组合键当前是否被物理按下。
    /// - `allow_extra_mods == true`：用于“按住临时实化”修饰键，按下目标键即可触发，兼容顺手同时按其他键；
    /// - `allow_extra_mods == false`：用于组合触发热键，要求修饰键精确匹配以防串键误触。
    pub fn is_pressed(self, allow_extra_mods: bool) -> bool {
        let b = self.normalized();
        if b.is_empty() {
            return false;
        }
        #[cfg(windows)]
        {
            if !is_vk_down(b.vk) {
                return false;
            }
            if allow_extra_mods && !b.has_any_modifier() {
                return true;
            }
            let ctrl_down = is_vk_down(VK_CONTROL_U16);
            let alt_down = is_vk_down(VK_MENU_U16);
            let shift_down = is_vk_down(VK_SHIFT_U16);
            let win_down = is_vk_down(VK_LWIN_U16) || is_vk_down(VK_RWIN_U16);

            let check_mod = |req: bool, cur: bool, same_family: bool| -> bool {
                if same_family {
                    true
                } else if allow_extra_mods {
                    !req || cur
                } else {
                    req == cur
                }
            };

            let fam = vk_modifier_family(b.vk);
            check_mod(b.ctrl, ctrl_down, fam == Some(ModFamily::Ctrl))
                && check_mod(b.alt, alt_down, fam == Some(ModFamily::Alt))
                && check_mod(b.shift, shift_down, fam == Some(ModFamily::Shift))
                && check_mod(b.win, win_down, fam == Some(ModFamily::Win))
        }
        #[cfg(not(windows))]
        {
            let _ = allow_extra_mods;
            false
        }
    }
}

/// 热键录制结果
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyCaptureResult {
    /// 尚未捕获到完整按键
    Pending,
    /// 成功捕获到新按键
    Captured(KeyBinding),
    /// 用户按 Backspace 请求清空绑定
    Cleared,
}

/// 实时按键录制状态机（脱离 HWND，支持单修饰键抬起录制 + 组合键按下录制 + 鼠标侧键录制）
#[derive(Debug, Default)]
pub struct HotkeyRecorder {
    pub active_slot: Option<PetHotkeySlot>,
    waiting_release_all: bool,
    pending_solo_mod: Option<u16>,
    saw_non_mod_with_mod: bool,
}

impl HotkeyRecorder {
    pub fn start(&mut self, slot: PetHotkeySlot) {
        self.active_slot = Some(slot);
        // 等待点击「录制」按钮时的鼠标/残留按键释放后再开始监听
        self.waiting_release_all = true;
        self.pending_solo_mod = None;
        self.saw_non_mod_with_mod = false;
    }

    pub fn stop(&mut self) {
        self.active_slot = None;
        self.waiting_release_all = false;
        self.pending_solo_mod = None;
        self.saw_non_mod_with_mod = false;
    }

    pub fn is_recording(&self) -> bool {
        self.active_slot.is_some()
    }

    /// 轮询当前系统物理按键态，返回录制结果
    pub fn poll_system(&mut self) -> HotkeyCaptureResult {
        if self.active_slot.is_none() {
            return HotkeyCaptureResult::Pending;
        }
        #[cfg(windows)]
        {
            let snapshot = sample_system_keys();
            self.poll_with_snapshot(&snapshot)
        }
        #[cfg(not(windows))]
        {
            HotkeyCaptureResult::Pending
        }
    }

    /// 纯逻辑录制步进（供单测与系统轮询共用）
    pub fn poll_with_snapshot(&mut self, snap: &KeyPollSnapshot) -> HotkeyCaptureResult {
        let Some(slot) = self.active_slot else {
            return HotkeyCaptureResult::Pending;
        };

        if self.waiting_release_all {
            if snap.pressed_main_vk.is_none() && snap.pressed_solo_mod_vk.is_none() {
                self.waiting_release_all = false;
            }
            return HotkeyCaptureResult::Pending;
        }

        // 先检测普通键 / 功能键 / 鼠标侧键
        if let Some(vk) = snap.pressed_main_vk {
            // Backspace 在无修饰键且允许留空时用于清空热键
            if vk == VK_BACK_U16
                && !snap.ctrl
                && !snap.alt
                && !snap.shift
                && !snap.win
                && slot.allow_empty()
            {
                self.stop();
                return HotkeyCaptureResult::Cleared;
            }
            self.saw_non_mod_with_mod = true;
            let binding = KeyBinding::new(snap.ctrl, snap.alt, snap.shift, snap.win, vk).normalized();
            self.stop();
            return HotkeyCaptureResult::Captured(binding);
        }

        // 若只按着修饰键：先记下最近按下的具体修饰键（区分左右 Ctrl/Alt/Shift），等全部松开瞬间录成单修饰键
        if let Some(mod_vk) = snap.pressed_solo_mod_vk {
            self.pending_solo_mod = Some(mod_vk);
            return HotkeyCaptureResult::Pending;
        }

        if let Some(mod_vk) = self.pending_solo_mod.take() {
            if !self.saw_non_mod_with_mod {
                // 对临时实化修饰键，若用户按的是左/右 Alt，归一为通用 Alt 更符合日常习惯；其他槽位保留左右区分
                let final_vk = if slot == PetHotkeySlot::HoldInteract
                    && matches!(mod_vk, VK_LMENU_U16 | VK_RMENU_U16)
                {
                    VK_MENU_U16
                } else {
                    mod_vk
                };
                self.stop();
                return HotkeyCaptureResult::Captured(KeyBinding::single(final_vk));
            }
            self.saw_non_mod_with_mod = false;
        }

        HotkeyCaptureResult::Pending
    }
}

/// 某帧物理键盘与鼠标侧键采样快照
#[derive(Debug, Default, Clone, Copy)]
pub struct KeyPollSnapshot {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub pressed_main_vk: Option<u16>,
    pub pressed_solo_mod_vk: Option<u16>,
}

#[cfg(windows)]
fn is_vk_down(vk: u16) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 }
}

#[cfg(windows)]
fn sample_system_keys() -> KeyPollSnapshot {
    let ctrl = is_vk_down(VK_CONTROL_U16) || is_vk_down(VK_LCONTROL_U16) || is_vk_down(VK_RCONTROL_U16);
    let alt = is_vk_down(VK_MENU_U16) || is_vk_down(VK_LMENU_U16) || is_vk_down(VK_RMENU_U16);
    let shift = is_vk_down(VK_SHIFT_U16) || is_vk_down(VK_LSHIFT_U16) || is_vk_down(VK_RSHIFT_U16);
    let win = is_vk_down(VK_LWIN_U16) || is_vk_down(VK_RWIN_U16);

    // 按明确白名单扫描非修饰主键（跳过鼠标左右键 0x01/0x02，避免点击界面按钮本身被录进去）
    let mut pressed_main_vk = None;
    let candidates: &[u16] = &[
        VK_MBUTTON_U16,
        VK_XBUTTON1_U16,
        VK_XBUTTON2_U16,
        VK_BACK_U16,
        VK_TAB_U16,
        VK_RETURN_U16,
        VK_PAUSE_U16,
        VK_CAPITAL_U16,
        VK_ESCAPE_U16,
        VK_SPACE_U16,
        VK_PRIOR_U16,
        VK_NEXT_U16,
        VK_END_U16,
        VK_HOME_U16,
        VK_LEFT_U16,
        VK_UP_U16,
        VK_RIGHT_U16,
        VK_DOWN_U16,
        VK_INSERT_U16,
        VK_DELETE_U16,
        VK_OEM_1_U16,
        VK_OEM_PLUS_U16,
        VK_OEM_COMMA_U16,
        VK_OEM_MINUS_U16,
        VK_OEM_PERIOD_U16,
        VK_OEM_2_U16,
        VK_OEM_3_U16,
        VK_OEM_4_U16,
        VK_OEM_5_U16,
        VK_OEM_6_U16,
        VK_OEM_7_U16,
    ];
    for &vk in candidates {
        if is_vk_down(vk) {
            pressed_main_vk = Some(vk);
            break;
        }
    }
    if pressed_main_vk.is_none() {
        for vk in 0x30u16..=0x39u16 {
            if is_vk_down(vk) {
                pressed_main_vk = Some(vk);
                break;
            }
        }
    }
    if pressed_main_vk.is_none() {
        for vk in 0x41u16..=0x5Au16 {
            if is_vk_down(vk) {
                pressed_main_vk = Some(vk);
                break;
            }
        }
    }
    if pressed_main_vk.is_none() {
        for vk in VK_F1_U16..=VK_F24_U16 {
            if is_vk_down(vk) {
                pressed_main_vk = Some(vk);
                break;
            }
        }
    }

    let pressed_solo_mod_vk = if is_vk_down(VK_RCONTROL_U16) {
        Some(VK_RCONTROL_U16)
    } else if is_vk_down(VK_LCONTROL_U16) {
        Some(VK_LCONTROL_U16)
    } else if is_vk_down(VK_RMENU_U16) {
        Some(VK_RMENU_U16)
    } else if is_vk_down(VK_LMENU_U16) {
        Some(VK_LMENU_U16)
    } else if is_vk_down(VK_RSHIFT_U16) {
        Some(VK_RSHIFT_U16)
    } else if is_vk_down(VK_LSHIFT_U16) {
        Some(VK_LSHIFT_U16)
    } else {
        None
    };

    KeyPollSnapshot {
        ctrl,
        alt,
        shift,
        win,
        pressed_main_vk,
        pressed_solo_mod_vk,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModFamily {
    Ctrl,
    Alt,
    Shift,
    Win,
}

fn vk_modifier_family(vk: u16) -> Option<ModFamily> {
    match vk {
        VK_CONTROL_U16 | VK_LCONTROL_U16 | VK_RCONTROL_U16 => Some(ModFamily::Ctrl),
        VK_MENU_U16 | VK_LMENU_U16 | VK_RMENU_U16 => Some(ModFamily::Alt),
        VK_SHIFT_U16 | VK_LSHIFT_U16 | VK_RSHIFT_U16 => Some(ModFamily::Shift),
        VK_LWIN_U16 | VK_RWIN_U16 => Some(ModFamily::Win),
        _ => None,
    }
}

fn is_modifier_vk(vk: u16) -> bool {
    vk_modifier_family(vk).is_some()
}

fn is_generic_modifier_vk(vk: u16) -> bool {
    matches!(vk, VK_CONTROL_U16 | VK_MENU_U16 | VK_SHIFT_U16)
}

fn parse_vk_token(low: &str) -> Option<u16> {
    if low.len() == 1 {
        let ch = low.as_bytes()[0];
        if ch.is_ascii_lowercase() {
            return Some((ch - b'a' + b'A') as u16);
        }
        if ch.is_ascii_digit() {
            return Some(ch as u16);
        }
    }
    if let Some(rest) = low.strip_prefix('f') {
        if let Ok(n) = rest.parse::<u16>() {
            if (1..=24).contains(&n) {
                return Some(VK_F1_U16 + (n - 1));
            }
        }
    }
    if let Some(hex) = low.strip_prefix("vk0x") {
        if let Ok(v) = u16::from_str_radix(hex, 16) {
            if v > 0 {
                return Some(v);
            }
        }
    }
    match low {
        "space" => Some(VK_SPACE_U16),
        "esc" | "escape" => Some(VK_ESCAPE_U16),
        "tab" => Some(VK_TAB_U16),
        "enter" | "return" => Some(VK_RETURN_U16),
        "backspace" | "back" => Some(VK_BACK_U16),
        "capslock" | "caps" => Some(VK_CAPITAL_U16),
        "pause" => Some(VK_PAUSE_U16),
        "pageup" | "pgup" => Some(VK_PRIOR_U16),
        "pagedown" | "pgdn" => Some(VK_NEXT_U16),
        "home" => Some(VK_HOME_U16),
        "end" => Some(VK_END_U16),
        "insert" | "ins" => Some(VK_INSERT_U16),
        "delete" | "del" => Some(VK_DELETE_U16),
        "left" => Some(VK_LEFT_U16),
        "up" => Some(VK_UP_U16),
        "right" => Some(VK_RIGHT_U16),
        "down" => Some(VK_DOWN_U16),
        "ctrl" | "control" => Some(VK_CONTROL_U16),
        "leftctrl" | "left-ctrl" | "lctrl" => Some(VK_LCONTROL_U16),
        "rightctrl" | "right-ctrl" | "rctrl" => Some(VK_RCONTROL_U16),
        "alt" | "menu" => Some(VK_MENU_U16),
        "leftalt" | "left-alt" | "lalt" => Some(VK_LMENU_U16),
        "rightalt" | "right-alt" | "ralt" => Some(VK_RMENU_U16),
        "shift" => Some(VK_SHIFT_U16),
        "leftshift" | "left-shift" | "lshift" => Some(VK_LSHIFT_U16),
        "rightshift" | "right-shift" | "rshift" => Some(VK_RSHIFT_U16),
        "mousex1" | "mouse-x1" | "xbutton1" | "mouse4" => Some(VK_XBUTTON1_U16),
        "mousex2" | "mouse-x2" | "xbutton2" | "mouse5" => Some(VK_XBUTTON2_U16),
        "mousemid" | "mouse-mid" | "mbutton" | "mouse3" => Some(VK_MBUTTON_U16),
        "semicolon" | ";" => Some(VK_OEM_1_U16),
        "equal" | "=" => Some(VK_OEM_PLUS_U16),
        "comma" | "," => Some(VK_OEM_COMMA_U16),
        "minus" | "-" => Some(VK_OEM_MINUS_U16),
        "period" | "." => Some(VK_OEM_PERIOD_U16),
        "slash" | "/" => Some(VK_OEM_2_U16),
        "backquote" | "tilde" | "`" => Some(VK_OEM_3_U16),
        "lbracket" | "[" => Some(VK_OEM_4_U16),
        "backslash" | "\\" => Some(VK_OEM_5_U16),
        "rbracket" | "]" => Some(VK_OEM_6_U16),
        "quote" | "'" => Some(VK_OEM_7_U16),
        _ => None,
    }
}

fn vk_to_config_token(vk: u16) -> String {
    if (0x41..=0x5A).contains(&vk) || (0x30..=0x39).contains(&vk) {
        return ((vk as u8) as char).to_string();
    }
    if (VK_F1_U16..=VK_F24_U16).contains(&vk) {
        return format!("F{}", vk - VK_F1_U16 + 1);
    }
    match vk {
        VK_SPACE_U16 => "Space".to_string(),
        VK_ESCAPE_U16 => "Esc".to_string(),
        VK_TAB_U16 => "Tab".to_string(),
        VK_RETURN_U16 => "Enter".to_string(),
        VK_BACK_U16 => "Backspace".to_string(),
        VK_CAPITAL_U16 => "CapsLock".to_string(),
        VK_PAUSE_U16 => "Pause".to_string(),
        VK_PRIOR_U16 => "PageUp".to_string(),
        VK_NEXT_U16 => "PageDown".to_string(),
        VK_HOME_U16 => "Home".to_string(),
        VK_END_U16 => "End".to_string(),
        VK_INSERT_U16 => "Insert".to_string(),
        VK_DELETE_U16 => "Delete".to_string(),
        VK_LEFT_U16 => "Left".to_string(),
        VK_UP_U16 => "Up".to_string(),
        VK_RIGHT_U16 => "Right".to_string(),
        VK_DOWN_U16 => "Down".to_string(),
        VK_CONTROL_U16 => "Ctrl".to_string(),
        VK_LCONTROL_U16 => "LeftCtrl".to_string(),
        VK_RCONTROL_U16 => "RightCtrl".to_string(),
        VK_MENU_U16 => "Alt".to_string(),
        VK_LMENU_U16 => "LeftAlt".to_string(),
        VK_RMENU_U16 => "RightAlt".to_string(),
        VK_SHIFT_U16 => "Shift".to_string(),
        VK_LSHIFT_U16 => "LeftShift".to_string(),
        VK_RSHIFT_U16 => "RightShift".to_string(),
        VK_XBUTTON1_U16 => "MouseX1".to_string(),
        VK_XBUTTON2_U16 => "MouseX2".to_string(),
        VK_MBUTTON_U16 => "MouseMid".to_string(),
        VK_OEM_1_U16 => "Semicolon".to_string(),
        VK_OEM_PLUS_U16 => "Equal".to_string(),
        VK_OEM_COMMA_U16 => "Comma".to_string(),
        VK_OEM_MINUS_U16 => "Minus".to_string(),
        VK_OEM_PERIOD_U16 => "Period".to_string(),
        VK_OEM_2_U16 => "Slash".to_string(),
        VK_OEM_3_U16 => "Backquote".to_string(),
        VK_OEM_4_U16 => "LBracket".to_string(),
        VK_OEM_5_U16 => "Backslash".to_string(),
        VK_OEM_6_U16 => "RBracket".to_string(),
        VK_OEM_7_U16 => "Quote".to_string(),
        other => format!("VK0x{other:02X}"),
    }
}

fn vk_to_label_zh(vk: u16) -> String {
    match vk {
        VK_SPACE_U16 => "空格".to_string(),
        VK_ESCAPE_U16 => "Esc".to_string(),
        VK_CONTROL_U16 => "Ctrl".to_string(),
        VK_LCONTROL_U16 => "左 Ctrl".to_string(),
        VK_RCONTROL_U16 => "右 Ctrl".to_string(),
        VK_MENU_U16 => "Alt".to_string(),
        VK_LMENU_U16 => "左 Alt".to_string(),
        VK_RMENU_U16 => "右 Alt".to_string(),
        VK_SHIFT_U16 => "Shift".to_string(),
        VK_LSHIFT_U16 => "左 Shift".to_string(),
        VK_RSHIFT_U16 => "右 Shift".to_string(),
        VK_XBUTTON1_U16 => "鼠标侧键 1".to_string(),
        VK_XBUTTON2_U16 => "鼠标侧键 2".to_string(),
        VK_MBUTTON_U16 => "鼠标中键".to_string(),
        VK_OEM_3_U16 => "` 波浪键".to_string(),
        _ => vk_to_config_token(vk),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_format_roundtrip_and_legacy_compat() {
        assert_eq!(KeyBinding::parse("right-ctrl"), KeyBinding::default_ptt());
        assert_eq!(KeyBinding::parse("mouse-x1"), KeyBinding::single(VK_XBUTTON1_U16));
        assert_eq!(
            KeyBinding::parse("alt-v"),
            KeyBinding::new(false, true, false, false, b'V' as u16)
        );
        assert_eq!(KeyBinding::parse(""), KeyBinding::NONE);

        let combo = KeyBinding::parse("Alt+Shift+Space");
        assert_eq!(combo, KeyBinding::default_toggle_input());
        assert_eq!(combo.to_config_string(), "Alt+Shift+Space");
        assert_eq!(combo.label_zh(), "Alt + Shift + 空格");
        let (mods, vk) = combo.to_win32_register_hotkey().expect("应支持系统热键注册");
        assert_eq!(vk, VK_SPACE_U16 as u32);
        assert_eq!(mods & 0x0001, 0x0001); // ALT
        assert_eq!(mods & 0x0004, 0x0004); // SHIFT

        // 单独修饰键和鼠标侧键不走 RegisterHotKey
        assert!(KeyBinding::default_ptt().to_win32_register_hotkey().is_none());
        assert!(KeyBinding::single(VK_XBUTTON2_U16)
            .to_win32_register_hotkey()
            .is_none());
    }

    #[test]
    fn conflict_detection_catches_duplicates_and_modifier_overlap() {
        let mut cfg = PetHotkeyConfig::default();
        assert!(cfg.detect_conflicts().is_empty());

        // 设为相同热键 → 检出冲突
        cfg.toggle_avoid = cfg.toggle_input;
        let c1 = cfg.detect_conflicts();
        assert_eq!(c1, vec![(PetHotkeySlot::ToggleInput, PetHotkeySlot::ToggleAvoid)]);

        // Alt 与 LeftAlt 视为冲突
        cfg.toggle_avoid = KeyBinding::NONE;
        cfg.ptt = KeyBinding::single(VK_LMENU_U16);
        let c2 = cfg.detect_conflicts();
        assert_eq!(c2, vec![(PetHotkeySlot::Ptt, PetHotkeySlot::HoldInteract)]);
    }

    #[test]
    fn recorder_captures_combo_solo_modifier_and_clear() {
        let mut rec = HotkeyRecorder::default();
        rec.start(PetHotkeySlot::ToggleInput);

        // 先放一帧空快照解除等待释放态
        assert_eq!(
            rec.poll_with_snapshot(&KeyPollSnapshot::default()),
            HotkeyCaptureResult::Pending
        );
        // 录组合键 Ctrl+Shift+K
        let hit = rec.poll_with_snapshot(&KeyPollSnapshot {
            ctrl: true,
            shift: true,
            pressed_main_vk: Some(b'K' as u16),
            ..Default::default()
        });
        assert_eq!(
            hit,
            HotkeyCaptureResult::Captured(KeyBinding::new(true, false, true, false, b'K' as u16))
        );
        assert!(!rec.is_recording());

        // 录单修饰键：按下 RightCtrl 后松开 → 捕获 RightCtrl
        rec.start(PetHotkeySlot::Ptt);
        assert_eq!(
            rec.poll_with_snapshot(&KeyPollSnapshot::default()),
            HotkeyCaptureResult::Pending
        );
        assert_eq!(
            rec.poll_with_snapshot(&KeyPollSnapshot {
                ctrl: true,
                pressed_solo_mod_vk: Some(VK_RCONTROL_U16),
                ..Default::default()
            }),
            HotkeyCaptureResult::Pending
        );
        assert_eq!(
            rec.poll_with_snapshot(&KeyPollSnapshot::default()),
            HotkeyCaptureResult::Captured(KeyBinding::single(VK_RCONTROL_U16))
        );

        // 可选槽位按 Backspace 清空
        rec.start(PetHotkeySlot::ToggleAvoid);
        let _ = rec.poll_with_snapshot(&KeyPollSnapshot::default());
        assert_eq!(
            rec.poll_with_snapshot(&KeyPollSnapshot {
                pressed_main_vk: Some(VK_BACK_U16),
                ..Default::default()
            }),
            HotkeyCaptureResult::Cleared
        );
    }
}
