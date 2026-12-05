//! 中 / 英 / 日 / 韩 四语种部位语义识别器。
//!
//! 特性：
//! - 剥离 Photoshop/CSP 常见副本与编号后缀（`拷贝` / `副本` / `copy` / `のコピー` / `복사본` / `_01` / `(2)` 等）；
//! - 文件夹路径上下文继承（如在 `眼睛`/`Eye`/`目`/`눈` 文件夹下的 `高光` 识别为 `EyeHighlight`）；
//! - Alpha 包围盒质心角色左右消歧（严格遵循行业标准：角色左侧在画面右侧 `x > face_cx`，
//!   角色右侧在画面左侧 `x < face_cx`；横跨中轴线的双眼/双发合层保持双侧语义）；
//! - 支持热加载 `semantic_pack` 插件追加自定义词典/关键字规则并高优先级覆盖。

use serde::{Deserialize, Serialize};

use crate::ir::SemanticPart;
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
    // 统一全角括号与常见分隔符
    s = s
        .replace('（', "(")
        .replace('）', ")")
        .replace('　', " ");

    // 循环剥离尾部副本标记和编号
    loop {
        let before = s.clone();
        s = s.trim().to_string();

        // 剥离尾部括号编号，如 "(1)", "(copy)"
        if let Some(open) = s.rfind('(') {
            if s.ends_with(')') && open > 0 {
                let inside = s[open + 1..s.len() - 1].trim();
                let is_noise = inside.is_empty()
                    || inside.chars().all(|c| c.is_ascii_digit() || c.is_whitespace())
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

        // 剥离尾部副本词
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
        // 避免把 "highlight" 里的 "l" 或 "right" 误判：中文/日文/韩文直接子串，英文用边界 token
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
        // 兼容驼峰末尾如 EyeL / EyeR / HairSideL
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

fn contains_any(text: &str, patterns: &[&str]) -> bool {
    patterns.iter().any(|p| text.contains(p))
}

fn has_ascii_word(text: &str, word: &str) -> bool {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| tok == word)
}

fn apply_side(base: SemanticPart, side: Side) -> SemanticPart {
    match (base, side) {
        (SemanticPart::HairSide, Side::Left) => SemanticPart::HairSideLeft,
        (SemanticPart::HairSide, Side::Right) => SemanticPart::HairSideRight,
        (SemanticPart::Ear, Side::Left) => SemanticPart::EarLeft,
        (SemanticPart::Ear, Side::Right) => SemanticPart::EarRight,
        (SemanticPart::Eyebrow, Side::Left) => SemanticPart::EyebrowLeft,
        (SemanticPart::Eyebrow, Side::Right) => SemanticPart::EyebrowRight,
        (SemanticPart::EyeWhite, Side::Left) => SemanticPart::EyeWhiteLeft,
        (SemanticPart::EyeWhite, Side::Right) => SemanticPart::EyeWhiteRight,
        (SemanticPart::EyeIris, Side::Left) => SemanticPart::EyeIrisLeft,
        (SemanticPart::EyeIris, Side::Right) => SemanticPart::EyeIrisRight,
        (SemanticPart::EyeHighlight, Side::Left) => SemanticPart::EyeHighlightLeft,
        (SemanticPart::EyeHighlight, Side::Right) => SemanticPart::EyeHighlightRight,
        (SemanticPart::EyeLash, Side::Left) => SemanticPart::EyeLashLeft,
        (SemanticPart::EyeLash, Side::Right) => SemanticPart::EyeLashRight,
        (SemanticPart::ArmUpper, Side::Left) => SemanticPart::ArmUpperLeft,
        (SemanticPart::ArmUpper, Side::Right) => SemanticPart::ArmUpperRight,
        (SemanticPart::ArmForearm, Side::Left) => SemanticPart::ArmForearmLeft,
        (SemanticPart::ArmForearm, Side::Right) => SemanticPart::ArmForearmRight,
        _ => base,
    }
}

fn is_bilateral_base(part: SemanticPart) -> bool {
    matches!(
        part,
        SemanticPart::HairSide
            | SemanticPart::Ear
            | SemanticPart::Eyebrow
            | SemanticPart::EyeWhite
            | SemanticPart::EyeIris
            | SemanticPart::EyeHighlight
            | SemanticPart::EyeLash
            | SemanticPart::ArmUpper
            | SemanticPart::ArmForearm
    )
}

/// 分类单个基础部位（尚未做质心左右消歧）
fn classify_base(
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
    let in_arm_folder = contains_any(folder_norm, &["臂", "手", "arm", "腕", "팔"]);

    // 2. 高特异度部位优先（眼高光、睫毛、瞳孔、眼白、牙齿、舌头、口腔、发饰、眉毛）
    if contains_any(
        name_norm,
        &[
            "眼高光",
            "眸光",
            "星光",
            "eye highlight",
            "eyehighlight",
            "catchlight",
            "eye shine",
            "目の光",
            "눈광",
        ],
    ) || (in_eye_folder
        && contains_any(
            name_norm,
            &["高光", "highlight", "specular", "shine", "ハイライト", "하이라이트", "光"],
        ))
    {
        return (SemanticPart::EyeHighlight, 0.96, "builtin:eye_highlight".into());
    }

    if contains_any(
        name_norm,
        &[
            "睫毛",
            "眼线",
            "眼睑",
            "眼眶",
            "eyelash",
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

    if contains_any(
        name_norm,
        &["牙齿", "上牙", "下牙", "牙", "teeth", "tooth", "歯", "치아", "이빨"],
    ) {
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
        return (SemanticPart::MouthInterior, 0.95, "builtin:mouth_interior".into());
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

    if contains_any(name_norm, &["眉毛", "眉", "eyebrow", "brow", "まゆ", "눈썹"]) || in_brow_folder {
        return (SemanticPart::Eyebrow, 0.95, "builtin:eyebrow".into());
    }

    // 3. 头发三区（前发、侧发、后发）
    if contains_any(
        name_norm,
        &[
            "前发",
            "刘海",
            "浏海",
            "front hair",
            "hair front",
            "bangs",
            "fringe",
            "前髪",
            "まえがみ",
            "앞머리",
        ],
    ) || (in_hair_folder && contains_any(name_norm, &["前", "front", "bang"]))
    {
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
            "sidelock",
            "横髪",
            "もみあげ",
            "サイドヘア",
            "옆머리",
        ],
    ) || (in_hair_folder && contains_any(name_norm, &["侧", "鬓", "side", "横"]))
    {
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
            "rear hair",
            "後ろ髪",
            "うしろがみ",
            "後髪",
            "뒷머리",
        ],
    ) || (in_hair_folder && contains_any(name_norm, &["后", "後", "back", "rear"]))
    {
        return (SemanticPart::HairBack, 0.95, "builtin:hair_back".into());
    }

    // 3.5. 四肢（上臂 / 前臂与手）与裙摆（优先于通用 Body，防被“衣服/身体”截胡，且不与腮红冲突）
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
            "前臂",
            "小臂",
            "手臂",
            "手腕",
            "手掌",
            "胳膊",
            "forearm",
            "arm_forearm",
            "arm forearm",
            "lower arm",
            "lower_arm",
            "wrist",
            "前腕",
            "ぜんわん",
            "手首",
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
        || has_ascii_word(name_norm, "hand")
        || has_ascii_word(name_norm, "hands")
        || (in_arm_folder && contains_any(name_norm, &["前", "小", "下", "fore", "lower", "아래"]))
    {
        return (SemanticPart::ArmForearm, 0.95, "builtin:arm_forearm".into());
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

    if contains_any(name_norm, &["腮红", "脸红", "红晕", "blush", "cheek", "頬", "チーク", "볼터치", "홍조"]) {
        return (SemanticPart::Blush, 0.92, "builtin:blush".into());
    }

    if contains_any(name_norm, &["鼻子", "鼻", "nose", "코"]) {
        return (SemanticPart::Nose, 0.92, "builtin:nose".into());
    }

    if contains_any(name_norm, &["嘴唇", "唇", "嘴", "口", "mouth", "lip", "입술", "입"]) {
        return (SemanticPart::MouthLip, 0.90, "builtin:mouth_lip".into());
    }

    if contains_any(name_norm, &["脸部", "面部", "脸", "顔", "輪郭", "face", "head", "얼굴"]) {
        return (SemanticPart::Face, 0.93, "builtin:face".into());
    }

    // 5. 泛化高光/头发回退
    if contains_any(name_norm, &["高光", "highlight", "ハイライト", "하이라이트"]) {
        return (SemanticPart::EyeHighlight, 0.72, "builtin:fallback_highlight".into());
    }
    if in_hair_folder {
        return (SemanticPart::HairBack, 0.65, "builtin:folder_hair_fallback".into());
    }
    if in_eye_folder {
        return (SemanticPart::EyeWhite, 0.65, "builtin:folder_eye_fallback".into());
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
        let (part, conf, matched_by) = classify_base(&name_norm, &folder_norm, custom_rules);
        if part == SemanticPart::Face {
            if let Some((_, _, _, _, cx, _, _)) = layer.alpha_stats() {
                face_cx = cx;
            }
        }
        prelim.push((part, conf, name_norm, folder_norm, matched_by));
    }

    // 阶段 2：角色左右严格消歧（名称显式左右优先，其次单侧 Alpha 包围盒质心）
    let mut results = Vec::with_capacity(layers.len());
    for (idx, (base_part, conf, name_norm, folder_norm, matched_by)) in prelim.into_iter().enumerate() {
        let mut final_part = base_part;
        let mut final_by = matched_by;

        if is_bilateral_base(base_part) {
            let explicit = detect_explicit_side(&name_norm, &folder_norm);
            if explicit != Side::None {
                final_part = apply_side(base_part, explicit);
                final_by.push_str("+name_side");
            } else if let Some((min_x, _, max_x, _, cx, _, _)) = layers[idx].alpha_stats() {
                // 若明显横跨脸部中轴线两侧，则属于双眼/双侧合层，保留双侧语义
                let spans_center = min_x < face_cx - 8.0 && max_x > face_cx + 8.0;
                if !spans_center {
                    if cx > face_cx + 4.0 {
                        // 画面右侧 = 角色左侧 (Left)
                        final_part = apply_side(base_part, Side::Left);
                        final_by.push_str("+centroid_L");
                    } else if cx < face_cx - 4.0 {
                        // 画面左侧 = 角色右侧 (Right)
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
