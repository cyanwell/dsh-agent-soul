//! 中 / 英 / 日 / 韩 四语种商业级（60–80+ 层标准）部位语义识别器。
//!
//! 特性：
//! - 剥离 Photoshop/CSP 常见副本与编号后缀（`拷贝` / `副本` / `copy` / `のコピー` / `복사본` / `_01` / `(2)` 等）；
//! - 保留互斥手势槽编号（`Hand_L_0..5` / `左手势1` / `hand_gesture_r_2` 等 -> `HandGestureSlot`）；
//! - 文件夹路径上下文继承（如在 `眼睛`/`Eye`/`目`/`눈` 文件夹下的 `高光` 识别为 `EyeHighlight`）；
//! - Alpha 包围盒质心角色左右消歧（严格遵循行业标准：角色左侧在画面右侧 `x > face_cx`，
//!   角色右侧在画面左侧 `x < face_cx`；横跨中轴线的双眼/双发合层保持双侧语义）；
//! - 支持热加载 `semantic_pack` 插件追加自定义词典/关键字规则并高优先级覆盖；
//! - 100% 向后兼容 SoulRig v1/v2/v3 旧版图层命名。

use serde::{Deserialize, Serialize};

use crate::ir::{BodySide, SemanticPart};
use crate::psd::PsdLayer;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticPackRule {
    /// 命中任意关键字即触发（大小写不敏感）
    #[serde(default)]
    pub keywords: Vec<String>,
    /// 若非空，则必须同时包含这些关键字
    #[serde(default)]
    pub all_keywords: Vec<String>,
    /// 若非空，则文件夹路径需包含其中任意关键字
    #[serde(default)]
    pub folder_keywords: Vec<String>,
    /// 命中的目标语义
    pub part: SemanticPart,
    /// 优先级（越大越优先，默认 100 高于内置规则）
    #[serde(default = "default_rule_priority")]
    pub priority: i32,
}

fn default_rule_priority() -> i32 {
    100
}

#[derive(Debug, Clone)]
pub struct SemanticMatch {
    pub part: SemanticPart,
    pub confidence: f32,
    pub normalized_name: String,
    pub matched_by: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,  // 角色左（画面右侧）
    Right, // 角色右（画面左侧）
    None,
}

/// 剥离副本/编号/括号修饰后缀并统一小写。
pub fn normalize_layer_name(raw: &str) -> String {
    let mut s = raw.trim().to_lowercase();
    s = s.replace('（', "(").replace('）', ")").replace('　', " ");

    loop {
        let before = s.clone();
        s = s.trim().to_string();

        // 剥离尾部括号编号，如 "(1)", "(copy)"
        if let Some(open) = s.rfind('(') {
            if s.ends_with(')') && open > 0 {
                let inside = s[open + 1..s.len() - 1].trim();
                let is_noise = inside.is_empty()
                    || inside
                        .chars()
                        .all(|c| c.is_ascii_digit() || c.is_whitespace())
                    || inside.contains("copy")
                    || inside.contains("拷贝")
                    || inside.contains("副本")
                    || inside.contains("コピー")
                    || inside.contains("복사");
                if is_noise {
                    s.truncate(open);
                    continue;
                }
            }
        }

        let copy_suffixes = [
            "のコピー",
            "コピー",
            "복사본",
            "拷贝",
            "副本",
            "复制",
            " copy",
            "_copy",
            "-copy",
            "copy",
        ];
        let mut stripped = false;
        // 先剥尾部纯数字后缀（如 "拷贝 2" 中的 " 2"、"_01" 中的 "_01"），严格 UTF-8 字符边界安全
        let prefix = s.trim_end_matches(|c: char| c.is_ascii_digit());
        let tail = &s[prefix.len()..];
        if !tail.is_empty() && tail.len() <= 3 {
            if prefix.ends_with(' ')
                || prefix.ends_with('_')
                || prefix.ends_with('-')
                || prefix.ends_with('#')
            {
                let trimmed_prefix = prefix[..prefix.len() - 1].trim_end();
                if !trimmed_prefix.is_empty() {
                    s = trimmed_prefix.to_string();
                    stripped = true;
                }
            }
        }
        if stripped {
            continue;
        }

        for suf in copy_suffixes {
            if s.ends_with(suf) && s.len() > suf.len() {
                s.truncate(s.len() - suf.len());
                s = s.trim_end_matches([' ', '_', '-', '.']).to_string();
                stripped = true;
                break;
            }
        }

        if !stripped || s == before {
            break;
        }
    }

    s.trim().to_string()
}

fn detect_explicit_side(name_norm: &str, folder_norm: &str) -> Side {
    let check_text = |text: &str| -> Side {
        let has_cjk_left = text.contains('左') || text.contains("왼") || text.contains("ひだり");
        let has_cjk_right = text.contains('右') || text.contains("오른") || text.contains("みぎ");
        if has_cjk_left && !has_cjk_right {
            return Side::Left;
        }
        if has_cjk_right && !has_cjk_left {
            return Side::Right;
        }

        let tokens: Vec<&str> = text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|t| !t.is_empty())
            .collect();
        let has_en_left = tokens.iter().any(|&t| t == "l" || t == "left");
        let has_en_right = tokens.iter().any(|&t| t == "r" || t == "right");
        if has_en_left && !has_en_right {
            return Side::Left;
        }
        if has_en_right && !has_en_left {
            return Side::Right;
        }
        if text.ends_with("_l") || text.ends_with("-l") || text.ends_with(".l") {
            return Side::Left;
        }
        if text.ends_with("_r") || text.ends_with("-r") || text.ends_with(".r") {
            return Side::Right;
        }
        Side::None
    };

    let s = check_text(name_norm);
    if s != Side::None {
        return s;
    }
    check_text(folder_norm)
}

fn detect_explicit_center(text: &str) -> bool {
    if text.contains('中') || text.contains("중앙") || text.contains("中央") || text.contains("まんなか") {
        return true;
    }
    text.split(|c: char| !c.is_alphanumeric())
        .any(|tok| tok == "c" || tok == "center" || tok == "mid" || tok == "middle")
}

fn contains_any(text: &str, patterns: &[&str]) -> bool {
    patterns.iter().any(|p| text.contains(p))
}

fn has_ascii_word(text: &str, word: &str) -> bool {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| tok == word)
}

/// 在编号剥离之前探测互斥手势槽（如 `Hand_L_0`、`HandGesture_R_2`、`左手势3`、`手のポーズ_L_1`、`손제스처_R_4`）。
fn detect_hand_gesture_slot(raw_name: &str, folder_norm: &str) -> Option<(BodySide, u8)> {
    let low = raw_name
        .trim()
        .to_lowercase()
        .replace('（', "(")
        .replace('）', ")")
        .replace('　', " ");
    let in_hand_folder = contains_any(
        folder_norm,
        &["手势", "手部", "gesture", "hand", "手のポーズ", "제스처", "손"],
    );
    let is_gesture_kw = contains_any(
        &low,
        &[
            "手势",
            "gesture",
            "hand_slot",
            "handslot",
            "hand_pose",
            "handpose",
            "手のポーズ",
            "ハンドポーズ",
            "손제스처",
            "제스처",
        ],
    );
    let is_hand_kw = has_ascii_word(&low, "hand")
        || low.contains("hand_")
        || low.contains("手掌")
        || low.contains("左手")
        || low.contains("右手")
        || low.contains("손");

    if !is_gesture_kw && !is_hand_kw && !in_hand_folder {
        return None;
    }

    // 解析末尾或 `slot` 后的 0..=5 槽位数字
    let mut slot: Option<u8> = None;
    for tok in low.split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty()) {
        if let Some(rest) = tok.strip_prefix("slot") {
            if let Ok(n) = rest.parse::<u8>() {
                if n <= 5 {
                    slot = Some(n);
                }
            }
        } else if let Some(rest) = tok.strip_prefix("gesture") {
            if let Ok(n) = rest.parse::<u8>() {
                if n <= 5 {
                    slot = Some(n);
                }
            }
        } else if let Some(rest) = tok.strip_prefix("pose") {
            if let Ok(n) = rest.parse::<u8>() {
                if n <= 5 {
                    slot = Some(n);
                }
            }
        }
    }
    if slot.is_none() {
        let digits: String = low
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        if !digits.is_empty() && digits.len() <= 2 {
            let prefix = &low[..low.len() - digits.len()];
            let separated = prefix.ends_with('_')
                || prefix.ends_with('-')
                || prefix.ends_with(' ')
                || prefix.ends_with("手势")
                || prefix.ends_with("手")
                || prefix.ends_with("slot")
                || prefix.ends_with("pose")
                || prefix.ends_with("gesture")
                || prefix.ends_with("제스처");
            if separated {
                if let Ok(n) = digits.parse::<u8>() {
                    if n <= 5 {
                        slot = Some(n);
                    }
                }
            }
        }
    }

    let slot_index = slot?;
    let side = match detect_explicit_side(&low, folder_norm) {
        Side::Left => BodySide::Left,
        Side::Right => BodySide::Right,
        Side::None => BodySide::Center,
    };
    Some((side, slot_index))
}

fn apply_side(base: SemanticPart, side: Side) -> SemanticPart {
    let body_side = match side {
        Side::Left => BodySide::Left,
        Side::Right => BodySide::Right,
        Side::None => return base,
    };
    base.with_side(body_side)
}

fn is_bilateral_base(part: SemanticPart) -> bool {
    matches!(
        part,
        SemanticPart::HairSide
            | SemanticPart::HairSideInner
            | SemanticPart::HairSideOuter
            | SemanticPart::Ear
            | SemanticPart::Eyebrow
            | SemanticPart::EyeWhite
            | SemanticPart::EyeScleraShadow
            | SemanticPart::EyeIris
            | SemanticPart::EyePupil
            | SemanticPart::EyeHighlight
            | SemanticPart::EyeLash
            | SemanticPart::EyeLashLower
            | SemanticPart::EyelidSkinUpper
            | SemanticPart::EyelidSkinLower
            | SemanticPart::EyelidCrease
            | SemanticPart::ShoulderCap
            | SemanticPart::ArmUpper
            | SemanticPart::ArmForearm
            | SemanticPart::SleeveCuff
            | SemanticPart::ArmWrist
            | SemanticPart::Hand
            | SemanticPart::HandGestureSlot {
                side: BodySide::Center,
                ..
            }
    )
}

/// 分类单个基础部位（尚未做质心左右消歧）
fn classify_base(
    raw_name: &str,
    name_norm: &str,
    folder_norm: &str,
    custom_rules: &[SemanticPackRule],
) -> (SemanticPart, f32, String) {
    // 1. 优先匹配热加载 semantic_pack 自定义规则（按 priority 降序）
    if !custom_rules.is_empty() {
        let mut sorted: Vec<&SemanticPackRule> = custom_rules.iter().collect();
        sorted.sort_by(|a, b| b.priority.cmp(&a.priority));
        for rule in sorted {
            let folder_ok = rule.folder_keywords.is_empty()
                || rule
                    .folder_keywords
                    .iter()
                    .any(|k| folder_norm.contains(&k.to_lowercase()));
            if !folder_ok {
                continue;
            }
            let all_ok = rule.all_keywords.is_empty()
                || rule
                    .all_keywords
                    .iter()
                    .all(|k| name_norm.contains(&k.to_lowercase()));
            let any_ok = rule.keywords.is_empty()
                || rule
                    .keywords
                    .iter()
                    .any(|k| name_norm.contains(&k.to_lowercase()));
            if all_ok && any_ok && (!rule.keywords.is_empty() || !rule.all_keywords.is_empty()) {
                return (rule.part, 0.99, "plugin:semantic_pack".to_string());
            }
        }
    }

    let in_eye_folder = contains_any(folder_norm, &["眼", "目", "eye", "눈"]);
    let in_mouth_folder = contains_any(folder_norm, &["嘴", "口", "mouth", "lip", "입"]);
    let in_hair_folder = contains_any(folder_norm, &["发", "髪", "hair", "머리"]);
    let in_brow_folder = contains_any(folder_norm, &["眉", "brow", "まゆ", "눈썹"]);
    let in_arm_folder = contains_any(folder_norm, &["臂", "手", "arm", "腕", "팔", "손"]);

    // 1.5 优先识别互斥手势槽（保留末尾槽位编号 0..=5）
    if let Some((side, slot_index)) = detect_hand_gesture_slot(raw_name, folder_norm) {
        return (
            SemanticPart::HandGestureSlot { side, slot_index },
            0.97,
            "builtin:hand_gesture_slot".into(),
        );
    }

    // 2. 商业一线眼部精细拆层（眼白阴影、上下眼睑肉色遮罩、双眼皮、下睫毛、瞳仁、眼高光、上睫毛、虹膜、眼白）
    if contains_any(
        name_norm,
        &[
            "眼白阴影",
            "巩膜阴影",
            "白眼阴影",
            "eye_sclera_shadow",
            "eye sclera shadow",
            "sclera_shadow",
            "sclera shadow",
            "eyewhite_shadow",
            "白目影",
            "白目の影",
            "흰자그림자",
        ],
    ) {
        return (
            SemanticPart::EyeScleraShadow,
            0.97,
            "builtin:eye_sclera_shadow".into(),
        );
    }

    if contains_any(
        name_norm,
        &[
            "上眼睑遮罩",
            "上眼皮肉色",
            "上眼皮遮罩",
            "上眼皮",
            "上眼睑肉",
            "eyelid_skin_upper",
            "eyelid skin upper",
            "upper_eyelid_skin",
            "upper eyelid skin",
            "eyelid_upper_skin",
            "上まぶた肌",
            "上瞼肌",
            "위눈꺼풀피부",
            "위눈꺼풀",
        ],
    ) {
        return (
            SemanticPart::EyelidSkinUpper,
            0.97,
            "builtin:eyelid_skin_upper".into(),
        );
    }

    if contains_any(
        name_norm,
        &[
            "下眼睑遮罩",
            "下眼皮肉色",
            "下眼皮遮罩",
            "下眼皮",
            "下眼睑肉",
            "卧蚕遮罩",
            "eyelid_skin_lower",
            "eyelid skin lower",
            "lower_eyelid_skin",
            "lower eyelid skin",
            "eyelid_lower_skin",
            "下まぶた肌",
            "下瞼肌",
            "아래눈꺼풀피부",
            "아래눈꺼풀",
        ],
    ) {
        return (
            SemanticPart::EyelidSkinLower,
            0.97,
            "builtin:eyelid_skin_lower".into(),
        );
    }

    if contains_any(
        name_norm,
        &[
            "双眼皮",
            "眼褶",
            "眼睑褶",
            "眼皮褶",
            "eyelid_crease",
            "eyelid crease",
            "double_eyelid",
            "double eyelid",
            "crease",
            "二重",
            "二重線",
            "まぶた線",
            "쌍꺼풀",
            "눈꺼풀선",
        ],
    ) {
        return (
            SemanticPart::EyelidCrease,
            0.96,
            "builtin:eyelid_crease".into(),
        );
    }

    if contains_any(
        name_norm,
        &[
            "下睫毛",
            "下眼线",
            "下眼睑线",
            "eyelash_lower",
            "eyelash lower",
            "eye_lash_lower",
            "eye lash lower",
            "lower_lash",
            "lower lash",
            "lower_eyelash",
            "下まつげ",
            "下まつ毛",
            "下アイライン",
            "아래속눈썹",
            "언더아이라인",
        ],
    ) {
        return (
            SemanticPart::EyeLashLower,
            0.96,
            "builtin:eye_lash_lower".into(),
        );
    }

    if contains_any(
        name_norm,
        &[
            "眼高光",
            "眸光",
            "星光",
            "eye highlight",
            "eye_highlight",
            "eyehighlight",
            "catchlight",
            "eye shine",
            "目の光",
            "눈광",
        ],
    ) || (in_eye_folder
        && contains_any(
            name_norm,
            &[
                "高光",
                "highlight",
                "specular",
                "shine",
                "ハイライト",
                "하이라이트",
                "光",
            ],
        ))
    {
        return (
            SemanticPart::EyeHighlight,
            0.96,
            "builtin:eye_highlight".into(),
        );
    }

    if contains_any(
        name_norm,
        &[
            "睫毛",
            "眼线",
            "眼睑",
            "眼眶",
            "eyelash",
            "eye_lash",
            "lash",
            "eyeliner",
            "eyelid",
            "まつげ",
            "まつ毛",
            "アイライン",
            "속눈썹",
            "아이라인",
        ],
    ) {
        return (SemanticPart::EyeLash, 0.96, "builtin:eye_lash".into());
    }

    // 独立瞳仁核心（保留旧版 "瞳孔" / "iris" / "눈동자" 向后兼容归 EyeIris）
    if contains_any(
        name_norm,
        &[
            "瞳仁",
            "瞳心",
            "黑瞳",
            "核心瞳孔",
            "eye_pupil",
            "eye pupil",
            "pupil_core",
            "pupil core",
            "瞳の中心",
            "동공핵",
            "동공중심",
        ],
    ) {
        return (SemanticPart::EyePupil, 0.96, "builtin:eye_pupil".into());
    }

    if contains_any(
        name_norm,
        &[
            "瞳孔",
            "瞳",
            "虹膜",
            "眼球",
            "眼珠",
            "iris",
            "pupil",
            "eyeball",
            "黒目",
            "虹彩",
            "눈동자",
            "홍채",
        ],
    ) {
        return (SemanticPart::EyeIris, 0.96, "builtin:eye_iris".into());
    }

    if contains_any(
        name_norm,
        &[
            "眼白",
            "巩膜",
            "白眼",
            "sclera",
            "eye white",
            "eye_white",
            "eyewhite",
            "white of eye",
            "白目",
            "眼球白",
            "흰자",
            "눈흰자",
        ],
    ) || (in_eye_folder && contains_any(name_norm, &["白", "white"]))
    {
        return (SemanticPart::EyeWhite, 0.96, "builtin:eye_white".into());
    }

    // 2.5 商业一线嘴部精细拆层（上下唇肉色遮罩、上下牙、舌头、口腔）
    if contains_any(
        name_norm,
        &[
            "上唇遮罩",
            "上唇肉色",
            "上嘴唇皮肤",
            "mouth_upper_skin",
            "mouth upper skin",
            "upper_lip_skin",
            "upper lip skin",
            "上唇肌",
            "윗입술피부",
        ],
    ) {
        return (
            SemanticPart::MouthUpperSkin,
            0.96,
            "builtin:mouth_upper_skin".into(),
        );
    }

    if contains_any(
        name_norm,
        &[
            "下唇遮罩",
            "下唇肉色",
            "下嘴唇皮肤",
            "mouth_lower_skin",
            "mouth lower skin",
            "lower_lip_skin",
            "lower lip skin",
            "下唇肌",
            "아랫입술피부",
        ],
    ) {
        return (
            SemanticPart::MouthLowerSkin,
            0.96,
            "builtin:mouth_lower_skin".into(),
        );
    }

    if contains_any(
        name_norm,
        &[
            "上牙",
            "上排牙",
            "上牙齿",
            "teeth_upper",
            "teeth upper",
            "upper_teeth",
            "upper teeth",
            "上の歯",
            "上歯",
            "윗니",
        ],
    ) {
        return (SemanticPart::TeethUpper, 0.96, "builtin:teeth_upper".into());
    }

    if contains_any(
        name_norm,
        &[
            "下牙",
            "下排牙",
            "下牙齿",
            "teeth_lower",
            "teeth lower",
            "lower_teeth",
            "lower teeth",
            "下の歯",
            "下歯",
            "아랫니",
        ],
    ) {
        return (SemanticPart::TeethLower, 0.96, "builtin:teeth_lower".into());
    }

    if contains_any(name_norm, &["牙齿", "牙", "teeth", "tooth", "歯", "치아", "이빨"]) {
        return (SemanticPart::Teeth, 0.96, "builtin:teeth".into());
    }

    if contains_any(name_norm, &["舌头", "舌", "tongue", "혀"]) {
        return (SemanticPart::Tongue, 0.96, "builtin:tongue".into());
    }

    if contains_any(
        name_norm,
        &[
            "口腔",
            "嘴内",
            "口内",
            "嘴腔",
            "嘴底",
            "mouth interior",
            "mouth_interior",
            "mouth inside",
            "mouth cavity",
            "oral",
            "mouth back",
            "口の中",
            "입안",
            "구강",
        ],
    ) || (in_mouth_folder && contains_any(name_norm, &["内", "底", "inside", "back", "in"]))
    {
        return (
            SemanticPart::MouthInterior,
            0.95,
            "builtin:mouth_interior".into(),
        );
    }

    // 2.8 商业级阴影层与发饰吊链（优先于通用头发/脖子/饰品）
    if contains_any(
        name_norm,
        &[
            "发影",
            "刘海阴影",
            "头发阴影",
            "额头阴影",
            "hair_shadow",
            "hair shadow",
            "bang_shadow",
            "髪影",
            "髪の影",
            "前髪影",
            "머리그림자",
        ],
    ) {
        return (SemanticPart::HairShadow, 0.96, "builtin:hair_shadow".into());
    }

    if contains_any(
        name_norm,
        &[
            "颈影",
            "脖子阴影",
            "下巴阴影",
            "neck_shadow",
            "neck shadow",
            "chin_shadow",
            "首影",
            "首の影",
            "목그림자",
        ],
    ) {
        return (SemanticPart::NeckShadow, 0.96, "builtin:neck_shadow".into());
    }

    if contains_any(
        name_norm,
        &[
            "吊链",
            "银链",
            "流苏",
            "垂饰",
            "挂坠",
            "耳坠",
            "accessory_chain",
            "accessory chain",
            "chain",
            "tassel",
            "pendant",
            "チェーン",
            "タッセル",
            "체인",
            "태슬",
        ],
    ) {
        return (
            SemanticPart::AccessoryChain,
            0.96,
            "builtin:accessory_chain".into(),
        );
    }

    // 位于躯干/胸领/腰部的丝带领结（如 `Body_Ribbon`）归属 `Body`，防止误挂头饰 `Accessory` 随转头漂移
    if contains_any(
        name_norm,
        &[
            "body_ribbon",
            "body ribbon",
            "chest_ribbon",
            "chest ribbon",
            "collar_ribbon",
            "waist_ribbon",
            "胸口丝带",
            "衣领丝带",
            "腰带",
            "胸结",
        ],
    ) {
        return (SemanticPart::Body, 0.96, "builtin:body_ribbon".into());
    }

    if contains_any(
        name_norm,
        &[
            "发饰",
            "蝴蝶",
            "发卡",
            "发夹",
            "头饰",
            "饰品",
            "丝带",
            "领结",
            "accessory",
            "ribbon",
            "hairpin",
            "butterfly",
            "ornament",
            "bow",
            "髪飾り",
            "リボン",
            "蝶",
            "アクセサリー",
            "装飾",
            "머리장식",
            "리본",
            "나비",
            "액세서리",
        ],
    ) {
        return (SemanticPart::Accessory, 0.95, "builtin:accessory".into());
    }

    if contains_any(
        name_norm,
        &["眉毛", "眉", "eyebrow", "brow", "まゆ", "눈썹"],
    ) || in_brow_folder
    {
        return (SemanticPart::Eyebrow, 0.95, "builtin:eyebrow".into());
    }

    // 3. 头发分区（呆毛、前发左中右、侧发内外、后发左中右，100% 兼容旧版通用三区）
    if contains_any(
        name_norm,
        &["呆毛", "翘毛", "ahoge", "アホ毛", "あほ毛", "바보털"],
    ) {
        return (SemanticPart::Ahoge, 0.96, "builtin:ahoge".into());
    }

    if contains_any(
        name_norm,
        &[
            "前发",
            "刘海",
            "浏海",
            "front hair",
            "hair front",
            "hair_front",
            "bangs",
            "fringe",
            "前髪",
            "まえがみ",
            "앞머리",
        ],
    ) || (in_hair_folder && contains_any(name_norm, &["前", "front", "bang"]))
    {
        let side = detect_explicit_side(name_norm, folder_norm);
        if side == Side::Left {
            return (
                SemanticPart::HairFrontLeft,
                0.96,
                "builtin:hair_front_left".into(),
            );
        }
        if side == Side::Right {
            return (
                SemanticPart::HairFrontRight,
                0.96,
                "builtin:hair_front_right".into(),
            );
        }
        if detect_explicit_center(name_norm) {
            return (
                SemanticPart::HairFrontCenter,
                0.96,
                "builtin:hair_front_center".into(),
            );
        }
        return (SemanticPart::HairFront, 0.95, "builtin:hair_front".into());
    }

    if contains_any(
        name_norm,
        &[
            "侧发",
            "鬓发",
            "鬓角",
            "side hair",
            "hair side",
            "hair_side",
            "sidelock",
            "横髪",
            "もみあげ",
            "サイドヘア",
            "옆머리",
        ],
    ) || (in_hair_folder && contains_any(name_norm, &["侧", "鬓", "side", "横"]))
    {
        if contains_any(name_norm, &["内", "inner", "in_", "内側", "안쪽"]) {
            return (
                SemanticPart::HairSideInner,
                0.96,
                "builtin:hair_side_inner".into(),
            );
        }
        if contains_any(name_norm, &["外", "outer", "out_", "外側", "바깥"]) {
            return (
                SemanticPart::HairSideOuter,
                0.96,
                "builtin:hair_side_outer".into(),
            );
        }
        return (SemanticPart::HairSide, 0.95, "builtin:hair_side".into());
    }

    if contains_any(
        name_norm,
        &[
            "后发",
            "背后发",
            "披发",
            "长发",
            "back hair",
            "hair back",
            "hair_back",
            "rear hair",
            "後ろ髪",
            "うしろがみ",
            "後髪",
            "뒷머리",
        ],
    ) || (in_hair_folder && contains_any(name_norm, &["后", "後", "back", "rear"]))
    {
        let side = detect_explicit_side(name_norm, folder_norm);
        if side == Side::Left {
            return (
                SemanticPart::HairBackLeft,
                0.96,
                "builtin:hair_back_left".into(),
            );
        }
        if side == Side::Right {
            return (
                SemanticPart::HairBackRight,
                0.96,
                "builtin:hair_back_right".into(),
            );
        }
        if detect_explicit_center(name_norm) {
            return (
                SemanticPart::HairBackCenter,
                0.96,
                "builtin:hair_back_center".into(),
            );
        }
        return (SemanticPart::HairBack, 0.95, "builtin:hair_back".into());
    }

    // 3.5 四肢商业级多段拆层（肩帽 / 上臂 / 袖口 / 手腕 / 手掌 / 前臂）与裙摆
    if contains_any(
        name_norm,
        &[
            "肩帽",
            "肩垫",
            "肩袖头",
            "肩部饰",
            "shoulder_cap",
            "shoulder cap",
            "shouldercap",
            "肩キャップ",
            "肩当て",
            "어깨캡",
        ],
    ) {
        return (
            SemanticPart::ShoulderCap,
            0.96,
            "builtin:shoulder_cap".into(),
        );
    }

    if contains_any(
        name_norm,
        &[
            "袖口",
            "荷叶袖",
            "袖边",
            "袖饰",
            "sleeve_cuff",
            "sleeve cuff",
            "sleevecuff",
            "cuff",
            "袖先",
            "フリル袖",
            "소맷단",
            "커프스",
        ],
    ) {
        return (
            SemanticPart::SleeveCuff,
            0.96,
            "builtin:sleeve_cuff".into(),
        );
    }

    if contains_any(
        name_norm,
        &[
            "手腕",
            "腕部",
            "arm_wrist",
            "arm wrist",
            "wrist",
            "手首",
            "손목",
        ],
    ) {
        return (SemanticPart::ArmWrist, 0.96, "builtin:arm_wrist".into());
    }

    if contains_any(
        name_norm,
        &[
            "上臂",
            "大臂",
            "肩臂",
            "upper arm",
            "upper_arm",
            "upperarm",
            "arm upper",
            "arm_upper",
            "armupper",
            "shoulder arm",
            "shoulder_arm",
            "bicep",
            "上腕",
            "二の腕",
            "じょうわん",
            "윗팔",
            "상완",
            "위팔",
        ],
    ) || (in_arm_folder && contains_any(name_norm, &["上", "大", "upper", "shoulder", "윗"]))
    {
        return (SemanticPart::ArmUpper, 0.95, "builtin:arm_upper".into());
    }

    if contains_any(
        name_norm,
        &[
            "手掌",
            "左手掌",
            "右手掌",
            "手部",
            "左手",
            "右手",
            "hand_l",
            "hand_r",
            "hand_left",
            "hand_right",
            "palm",
            "手のひら",
            "左手首",
            "右手首",
            "손바닥",
        ],
    ) || has_ascii_word(name_norm, "hand")
        || has_ascii_word(name_norm, "hands")
    {
        return (SemanticPart::Hand, 0.95, "builtin:hand".into());
    }

    if contains_any(
        name_norm,
        &[
            "前臂",
            "小臂",
            "手臂",
            "胳膊",
            "forearm",
            "arm_forearm",
            "arm forearm",
            "lower arm",
            "lower_arm",
            "前腕",
            "ぜんわん",
            "腕",
            "手",
            "아래팔",
            "전완",
            "팔뚝",
            "팔",
            "손",
        ],
    ) || has_ascii_word(name_norm, "arm")
        || has_ascii_word(name_norm, "arms")
        || (in_arm_folder && contains_any(name_norm, &["前", "小", "下", "fore", "lower", "아래"]))
    {
        return (
            SemanticPart::ArmForearm,
            0.95,
            "builtin:arm_forearm".into(),
        );
    }

    // 3.6 猫耳（毛簇 / 耳背 / 前层）与蓬松大尾巴（根 / 中 / 梢），优先于通用耳/饰品/裙摆
    let in_cat_ear_folder = contains_any(
        folder_norm,
        &[
            "猫耳",
            "兽耳",
            "狐耳",
            "狼耳",
            "兔耳",
            "cat_ear",
            "cat ear",
            "catear",
            "nekomimi",
            "kemonomimi",
            "獣耳",
            "ケモ耳",
            "고양이귀",
            "동물귀",
        ],
    );
    let is_cat_ear_ctx = in_cat_ear_folder
        || contains_any(
            name_norm,
            &[
                "猫耳",
                "兽耳",
                "狐耳",
                "狼耳",
                "兔耳",
                "动物耳",
                "cat_ear",
                "cat ear",
                "catear",
                "nekomimi",
                "kemonomimi",
                "animal_ear",
                "animal ear",
                "fox_ear",
                "fox ear",
                "wolf_ear",
                "wolf ear",
                "bunny_ear",
                "獣耳",
                "ケモ耳",
                "猫みみ",
                "고양이귀",
                "동물귀",
            ],
        );
    if is_cat_ear_ctx {
        let side = detect_explicit_side(name_norm, folder_norm);
        let is_right = side == Side::Right;
        if contains_any(
            name_norm,
            &[
                "耳毛",
                "毛簇",
                "绒毛",
                "耳绒",
                "tuft",
                "fluff",
                "fur",
                "耳の毛",
                "内毛",
                "귀털",
            ],
        ) {
            return (
                if is_right {
                    SemanticPart::CatEarTuftRight
                } else {
                    SemanticPart::CatEarTuftLeft
                },
                0.97,
                "builtin:cat_ear_tuft".into(),
            );
        }
        if contains_any(
            name_norm,
            &[
                "耳背",
                "耳后",
                "背面",
                "后层",
                "back",
                "rear",
                "裏",
                "後ろ",
                "뒤",
            ],
        ) {
            return (
                if is_right {
                    SemanticPart::CatEarBackRight
                } else {
                    SemanticPart::CatEarBackLeft
                },
                0.97,
                "builtin:cat_ear_back".into(),
            );
        }
        return (
            if is_right {
                SemanticPart::CatEarRight
            } else {
                SemanticPart::CatEarLeft
            },
            0.97,
            "builtin:cat_ear".into(),
        );
    }

    let in_tail_folder = contains_any(folder_norm, &["尾巴", "尾", "tail", "尻尾", "しっぽ", "꼬리"]);
    if in_tail_folder
        || contains_any(
            name_norm,
            &[
                "尾巴",
                "猫尾",
                "狐尾",
                "兽尾",
                "大尾",
                "tail_root",
                "tail_mid",
                "tail_tip",
                "tail root",
                "tail mid",
                "tail tip",
                "尻尾",
                "しっぽ",
                "꼬리",
            ],
        )
        || has_ascii_word(name_norm, "tail")
    {
        if contains_any(
            name_norm,
            &["根", "基部", "root", "base", "付け根", "根本", "뿌리", "밑동"],
        ) {
            return (SemanticPart::TailRoot, 0.97, "builtin:tail_root".into());
        }
        if contains_any(
            name_norm,
            &["尖", "梢", "末", "尾端", "tip", "end", "先", "先端", "끝"],
        ) {
            return (SemanticPart::TailTip, 0.97, "builtin:tail_tip".into());
        }
        return (SemanticPart::TailMid, 0.96, "builtin:tail_mid".into());
    }

    // 3.7 多层荷叶边裙摆（外 / 中 / 内，优先于通用 Skirt）
    let in_skirt_folder = contains_any(folder_norm, &["裙", "skirt", "dress", "スカート", "치마"]);
    let is_ruffle_kw = contains_any(
        name_norm,
        &[
            "荷叶边",
            "裙边",
            "蕾丝边",
            "花边",
            "衬裙",
            "裙衬",
            "百褶",
            "ruffle",
            "frill",
            "lace",
            "petticoat",
            "フリル",
            "レース",
            "프릴",
            "레이스",
        ],
    );
    if !in_arm_folder
        && (is_ruffle_kw
            || (in_skirt_folder
                && contains_any(
                    name_norm,
                    &[
                        "外层", "中层", "内层", "outer", "mid", "middle", "inner", "外", "中", "内",
                    ],
                ))
            || contains_any(
                name_norm,
                &[
                    "外裙",
                    "中裙",
                    "内裙",
                    "skirt_ruffle_outer",
                    "skirt_ruffle_mid",
                    "skirt_ruffle_inner",
                    "skirt_outer",
                    "skirt_mid",
                    "skirt_inner",
                ],
            ))
    {
        if contains_any(name_norm, &["内", "里", "衬", "inner", "in_", "petticoat", "内側", "안쪽"]) {
            return (
                SemanticPart::SkirtRuffleInner,
                0.97,
                "builtin:skirt_ruffle_inner".into(),
            );
        }
        if contains_any(name_norm, &["中", "mid", "middle", "中央", "중간"]) {
            return (
                SemanticPart::SkirtRuffleMid,
                0.97,
                "builtin:skirt_ruffle_mid".into(),
            );
        }
        return (
            SemanticPart::SkirtRuffleOuter,
            0.97,
            "builtin:skirt_ruffle_outer".into(),
        );
    }

    if contains_any(
        name_norm,
        &[
            "裙摆",
            "下摆",
            "长裙",
            "裙子",
            "裙",
            "skirt",
            "dress hem",
            "dress_hem",
            "skirt_hem",
            "スカート",
            "치마",
        ],
    ) {
        return (SemanticPart::Skirt, 0.95, "builtin:skirt".into());
    }

    // 4. 身体、颈部、耳、脸、腮红、鼻、嘴唇
    if contains_any(
        name_norm,
        &[
            "躯干",
            "身体",
            "上衣",
            "衣服",
            "服装",
            "衣领",
            "胸",
            "body",
            "torso",
            "clothes",
            "outfit",
            "chest",
            "体",
            "胴体",
            "服",
            "衣装",
            "몸통",
            "몸",
            "옷",
            "의상",
        ],
    ) {
        return (SemanticPart::Body, 0.94, "builtin:body".into());
    }

    if contains_any(name_norm, &["脖子", "颈部", "颈", "neck", "首", "목"]) {
        return (SemanticPart::Neck, 0.94, "builtin:neck".into());
    }

    if contains_any(name_norm, &["耳朵", "耳", "ear", "귀"]) {
        return (SemanticPart::Ear, 0.94, "builtin:ear".into());
    }

    if contains_any(
        name_norm,
        &[
            "腮红",
            "脸红",
            "红晕",
            "blush",
            "cheek",
            "頬",
            "チーク",
            "볼터치",
            "홍조",
        ],
    ) {
        return (SemanticPart::Blush, 0.92, "builtin:blush".into());
    }

    if contains_any(name_norm, &["鼻子", "鼻", "nose", "코"]) {
        return (SemanticPart::Nose, 0.92, "builtin:nose".into());
    }

    if contains_any(
        name_norm,
        &["嘴唇", "唇", "嘴", "口", "mouth", "lip", "입술", "입"],
    ) {
        return (SemanticPart::MouthLip, 0.90, "builtin:mouth_lip".into());
    }

    if contains_any(
        name_norm,
        &["脸部", "面部", "脸", "顔", "輪郭", "face", "head", "얼굴"],
    ) {
        return (SemanticPart::Face, 0.93, "builtin:face".into());
    }

    // 5. 泛化高光/头发回退
    if contains_any(name_norm, &["高光", "highlight", "ハイライト", "하이라이트"]) {
        return (
            SemanticPart::EyeHighlight,
            0.72,
            "builtin:fallback_highlight".into(),
        );
    }
    if in_hair_folder {
        return (
            SemanticPart::HairBack,
            0.65,
            "builtin:folder_hair_fallback".into(),
        );
    }
    if in_eye_folder {
        return (
            SemanticPart::EyeWhite,
            0.65,
            "builtin:folder_eye_fallback".into(),
        );
    }

    (SemanticPart::Unknown, 0.0, "unmatched".into())
}

/// 批量识别整份 PSD 图层的语义（两阶段：先识别基础部位并确定脸部中轴 `face_cx`，
/// 再做显式左右 + Alpha 包围盒质心角色左右消歧）。
pub fn classify_layers(
    layers: &[PsdLayer],
    canvas_width: u32,
    custom_rules: &[SemanticPackRule],
) -> Vec<SemanticMatch> {
    let mut prelim: Vec<(SemanticPart, f32, String, String, String)> =
        Vec::with_capacity(layers.len());

    // 阶段 1：基础语义分类 + 估算脸部中轴线
    let mut face_cx = canvas_width as f32 * 0.5;
    for layer in layers {
        let name_norm = normalize_layer_name(&layer.name);
        let folder_norm = layer
            .folder_path
            .iter()
            .map(|f| normalize_layer_name(f))
            .collect::<Vec<_>>()
            .join("/");
        let (part, conf, matched_by) =
            classify_base(&layer.name, &name_norm, &folder_norm, custom_rules);
        if part == SemanticPart::Face {
            if let Some((_, _, _, _, cx, _, _)) = layer.alpha_stats() {
                face_cx = cx;
            }
        }
        prelim.push((part, conf, name_norm, folder_norm, matched_by));
    }

    // 阶段 2：角色左右严格消歧（名称显式左右优先，其次单侧 Alpha 包围盒质心）
    let mut results = Vec::with_capacity(layers.len());
    for (idx, (base_part, conf, name_norm, folder_norm, matched_by)) in
        prelim.into_iter().enumerate()
    {
        let mut final_part = base_part;
        let mut final_by = matched_by;

        if is_bilateral_base(base_part) || base_part.is_cat_ear() {
            let explicit = detect_explicit_side(&name_norm, &folder_norm);
            if explicit != Side::None {
                final_part = apply_side(base_part, explicit);
                final_by.push_str("+name_side");
            } else if let Some((min_x, _, max_x, _, cx, _, _)) = layers[idx].alpha_stats() {
                // 若明显横跨脸部中轴线两侧，则属于双眼/双侧合层，保留双侧语义
                let spans_center = min_x < face_cx - 8.0 && max_x > face_cx + 8.0;
                if !spans_center {
                    if cx > face_cx + 4.0 {
                        final_part = apply_side(base_part, Side::Left);
                        final_by.push_str("+centroid_L");
                    } else if cx < face_cx - 4.0 {
                        final_part = apply_side(base_part, Side::Right);
                        final_by.push_str("+centroid_R");
                    }
                }
            }
        }

        results.push(SemanticMatch {
            part: final_part,
            confidence: conf,
            normalized_name: name_norm,
            matched_by: final_by,
        });
    }

    results
}
