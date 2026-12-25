use agentsoul_assets::{
    apca_contrast, check_font_bytes, check_font_filename, check_local_font_hint,
    default_manifest, generate_theme, generate_theme_for_archetype, nudge_oklch_for_apca,
    validate_svg_safe, validate_theme_apca, ApcaRole, ApcaThreshold, ColorMode, DecorRole,
    FontGuardErrorCode, Oklch, Rgba8, SurfaceTier, ThemeArchetype, ThemeSeed,
    AA_BUFAN_XINGJUE_SHA256, APCA_BODY_MIN_LC, APCA_LARGE_CONTROL_MIN_LC, APCA_MUTED_MIN_LC,
    DESKTOP_CANVAS_DECOR_ROLES, DESKTOP_CANVAS_PALETTE_SLOTS, NOISE_AMOUNT_MAX, TOKENS_SCHEMA_JSON,
};

#[test]
fn oklch_srgb_roundtrip_is_accurate() {
    let samples = [
        Rgba8::rgb(0, 0, 0),
        Rgba8::rgb(255, 255, 255),
        Rgba8::rgb(20, 42, 86),
        Rgba8::rgb(85, 244, 241),
        Rgba8::rgb(225, 29, 72),
        Rgba8::rgb(249, 205, 117),
        Rgba8::rgb(52, 232, 158),
    ];
    for c in samples {
        let back = c.to_oklch().to_srgb();
        assert!(
            (back.r as i16 - c.r as i16).abs() <= 1
                && (back.g as i16 - c.g as i16).abs() <= 1
                && (back.b as i16 - c.b as i16).abs() <= 1,
            "roundtrip drift for {c:?}: got {back:?}"
        );
    }
}

#[test]
fn apca_reference_polarities_and_thresholds() {
    let black = Rgba8::rgb(0, 0, 0);
    let white = Rgba8::rgb(255, 255, 255);

    let bow = apca_contrast(black, white);
    let wob = apca_contrast(white, black);
    assert!(bow > 105.0 && bow < 107.0, "expected BoW ~106, got {bow}");
    assert!(wob < -106.0 && wob > -109.0, "expected WoB ~-107.9, got {wob}");

    let same = apca_contrast(Rgba8::rgb(128, 128, 128), Rgba8::rgb(128, 128, 128));
    assert_eq!(same, 0.0);
}

#[test]
fn apca_auto_nudge_lifts_low_contrast_seed() {
    let bg = Rgba8::rgb(16, 24, 42);
    let dim_fg = Oklch::new(0.28, 0.04, 240.0);
    assert!(apca_contrast(dim_fg.to_srgb(), bg).abs() < APCA_BODY_MIN_LC);

    let out = nudge_oklch_for_apca(dim_fg, bg, APCA_BODY_MIN_LC);
    assert!(out.nudged);
    assert!(out.satisfied);
    assert!(
        out.lc.abs() >= APCA_BODY_MIN_LC,
        "nudged Lc too low: {}",
        out.lc
    );
}

#[test]
fn all_four_archetypes_dark_and_light_pass_apca_gates() {
    let thresholds = ApcaThreshold {
        body_lc: APCA_BODY_MIN_LC,
        muted_lc: APCA_MUTED_MIN_LC,
        large_control_lc: APCA_LARGE_CONTROL_MIN_LC,
    };
    for archetype in ThemeArchetype::ALL {
        for mode in [ColorMode::Dark, ColorMode::Light] {
            let theme = generate_theme_for_archetype(archetype, mode)
                .unwrap_or_else(|e| panic!("{archetype:?} {mode:?} failed: {e}"));
            assert!(theme.apca_report.passed);
            assert_eq!(theme.geometry.grid_unit_px, 4);
            assert_eq!(theme.surface.embedded_blur_mix, 0.0);
            assert!(theme.surface.refraction <= 0.06);
            assert_eq!(theme.motion.idle_hz, 0);
            assert!(theme.typography.min_readable_size_px >= 12.0);
            assert!(theme.apca_thresholds.body_lc >= APCA_BODY_MIN_LC);
            assert!(theme.apca_thresholds.muted_lc >= APCA_MUTED_MIN_LC);
            assert!(theme.apca_thresholds.large_control_lc >= APCA_LARGE_CONTROL_MIN_LC);

            // Independently re-validate all 6 semantic foreground/background pairs against 75/60/45.
            let p = &theme.palette;
            let pairs = [
                ("text/paper", ApcaRole::Body, p.text_rgba().unwrap(), p.paper_rgba().unwrap()),
                ("text/soft", ApcaRole::Body, p.text_rgba().unwrap(), p.soft_rgba().unwrap()),
                ("muted/paper", ApcaRole::Muted, p.muted_rgba().unwrap(), p.paper_rgba().unwrap()),
                (
                    "accent/paper",
                    ApcaRole::LargeControl,
                    p.accent_rgba().unwrap(),
                    p.paper_rgba().unwrap(),
                ),
                (
                    "onAccent/accent",
                    ApcaRole::Body,
                    p.on_accent_rgba().unwrap(),
                    p.accent_rgba().unwrap(),
                ),
                (
                    "warm/paper",
                    ApcaRole::LargeControl,
                    p.warm_rgba().unwrap(),
                    p.paper_rgba().unwrap(),
                ),
            ];
            let report = validate_theme_apca(&pairs, thresholds);
            assert!(
                report.passed,
                "{archetype:?} {mode:?} failed independent APCA gate: {:?}",
                report.failures()
            );
            let body_lc = report.entries[0].lc;
            match mode {
                ColorMode::Dark => assert!(body_lc < -APCA_BODY_MIN_LC, "expected WoB <= -75, got {body_lc}"),
                ColorMode::Light => assert!(body_lc > APCA_BODY_MIN_LC, "expected BoW >= +75, got {body_lc}"),
            }

            // Check LG-002 embedded relief alpha floor.
            match mode {
                ColorMode::Dark => assert!(theme.surface.embedded_relief_alpha_min >= 196),
                ColorMode::Light => assert!(theme.surface.embedded_relief_alpha_min >= 228),
            }

            // Ensure serialized JSON carries all 10 DesktopCanvas palette slots.
            let val = serde_json::to_value(&theme).expect("serialize generated theme");
            let pal = val["palette"].as_object().expect("palette object");
            for slot in DESKTOP_CANVAS_PALETTE_SLOTS {
                assert!(
                    pal.contains_key(slot),
                    "missing DesktopCanvas palette slot `{slot}`"
                );
            }
            let decor = val["decorSlots"].as_object().expect("decorSlots object");
            for role in DESKTOP_CANVAS_DECOR_ROLES {
                assert!(
                    decor.contains_key(role),
                    "missing DesktopCanvas decor slot `{role}`"
                );
            }
        }
    }
}

#[test]
fn all_eight_desktop_canvas_themes_pass_apca_gates() {
    let manifest = default_manifest();
    assert_eq!(manifest.themes.len(), 8);
    let thresholds = ApcaThreshold {
        body_lc: APCA_BODY_MIN_LC,
        muted_lc: APCA_MUTED_MIN_LC,
        large_control_lc: APCA_LARGE_CONTROL_MIN_LC,
    };

    for entry in &manifest.themes {
        let p = &entry.palette;
        let paper = p.paper_rgba().expect("valid paper hex");
        let text = p.text_rgba().expect("valid text hex");
        let muted = p.muted_rgba().expect("valid muted hex");
        let accent = p.accent_rgba().expect("valid accent hex");
        let on_accent = p.on_accent_rgba().expect("valid onAccent hex");
        let soft = p.soft_rgba().expect("valid soft hex");
        let warm = p.warm_rgba().expect("valid warm hex");

        let pairs = [
            ("text/paper", ApcaRole::Body, text, paper),
            ("text/soft", ApcaRole::Body, text, soft),
            ("muted/paper", ApcaRole::Muted, muted, paper),
            ("accent/paper", ApcaRole::LargeControl, accent, paper),
            ("onAccent/accent", ApcaRole::Body, on_accent, accent),
            ("warm/paper", ApcaRole::LargeControl, warm, paper),
        ];
        let report = validate_theme_apca(&pairs, thresholds);
        assert!(
            report.passed,
            "DesktopCanvas theme `{}` ({:?}) failed APCA 75/60/45: {:?}",
            entry.id,
            entry.mode,
            report.failures()
        );

        let body_lc = report.entries[0].lc;
        match entry.mode {
            ColorMode::Dark => assert!(
                body_lc <= -APCA_BODY_MIN_LC,
                "theme `{}` expected dark polarity WoB <= -75, got {body_lc:.2}",
                entry.id
            ),
            ColorMode::Light => assert!(
                body_lc >= APCA_BODY_MIN_LC,
                "theme `{}` expected light polarity BoW >= +75, got {body_lc:.2}",
                entry.id
            ),
        }
    }
}

#[test]
fn zero_webview_crates_in_manifests_and_locks() {
    let forbidden = [
        "wry",
        "tao",
        "webview",
        "webview2",
        "webview2-com",
        "webview2-com-sys",
        "webkit",
        "webkit2gtk",
        "chromium",
        "cef",
        "cef-rs",
        "electron",
        "edge-webview",
        "tauri",
        "tauri-runtime",
        "tauri-runtime-wry",
        "tauri-build",
        "tauri-macros",
        "dioxus-desktop",
        "egui_wry",
    ];

    let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let crate_dirs = [manifest_dir.clone(), manifest_dir.join("../agentsoul-ui")];

    for dir in crate_dirs {
        let cargo_toml_path = dir.join("Cargo.toml");
        if cargo_toml_path.exists() {
            let text = std::fs::read_to_string(&cargo_toml_path).expect("read Cargo.toml");
            let mut in_deps = false;
            for line in text.lines() {
                let t = line.trim();
                if t.starts_with('[') {
                    in_deps = t.contains("dependencies");
                    continue;
                }
                if in_deps && !t.starts_with('#') {
                    if let Some((dep, _)) = t.split_once('=') {
                        let dep_name = dep.trim().trim_matches('"');
                        assert!(
                            !forbidden.contains(&dep_name),
                            "forbidden WebView dependency `{dep_name}` found in {}",
                            cargo_toml_path.display()
                        );
                    }
                }
            }
        }

        let cargo_lock_path = dir.join("Cargo.lock");
        if cargo_lock_path.exists() {
            let text = std::fs::read_to_string(&cargo_lock_path).expect("read Cargo.lock");
            for line in text.lines() {
                let t = line.trim();
                if let Some(rest) = t.strip_prefix("name = \"") {
                    if let Some(pkg) = rest.strip_suffix('"') {
                        assert!(
                            !forbidden.contains(&pkg),
                            "forbidden WebView crate `{pkg}` found in {}",
                            cargo_lock_path.display()
                        );
                        // Also reject any crate whose name contains `webview` or `webkit` or `chromium`.
                        let lower = pkg.to_ascii_lowercase();
                        assert!(
                            !lower.contains("webview")
                                && !lower.contains("webkit")
                                && !lower.contains("chromium"),
                            "forbidden browser/WebView crate `{pkg}` found in {}",
                            cargo_lock_path.display()
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn extreme_low_contrast_seed_auto_nudges_to_pass() {
    let hostile_seed = ThemeSeed {
        base: Oklch::new(0.18, 0.05, 250.0),
        accent: Oklch::new(0.19, 0.08, 250.0), // almost invisible on dark base!
        contrast: 0.1,
    };
    let theme = generate_theme(
        "hostile-dark",
        "Hostile",
        ThemeArchetype::CharacterTactical,
        ColorMode::Dark,
        hostile_seed,
    )
    .expect("auto-nudge should recover hostile accent seed");
    assert!(theme.apca_report.passed);
    let accent_audit = theme
        .apca_report
        .entries
        .iter()
        .find(|e| e.pair == "accent/paper")
        .unwrap();
    assert!(accent_audit.nudged_from_l.is_some());
    assert!(accent_audit.lc.abs() >= APCA_LARGE_CONTROL_MIN_LC);
}

#[test]
fn tokens_schema_json_is_valid_and_complete() {
    let v: serde_json::Value =
        serde_json::from_str(TOKENS_SCHEMA_JSON).expect("tokens.schema.json must be valid JSON");
    assert_eq!(v["$schema"], "https://json-schema.org/draft/2020-12/schema");
    let archetypes = v["properties"]["archetype"]["enum"].as_array().unwrap();
    assert_eq!(archetypes.len(), 4);
    let pal_req = v["properties"]["palette"]["required"].as_array().unwrap();
    assert_eq!(pal_req.len(), 10);
    let decor_req = v["properties"]["decorSlots"]["required"].as_array().unwrap();
    assert_eq!(decor_req.len(), 5);
    assert_eq!(v["properties"]["apcaThresholds"]["properties"]["bodyLc"]["minimum"], 75);
    assert_eq!(v["properties"]["apcaThresholds"]["properties"]["mutedLc"]["minimum"], 60);
    assert_eq!(
        v["properties"]["apcaThresholds"]["properties"]["largeControlLc"]["minimum"],
        45
    );
}

#[test]
fn manifest_validates_all_eight_desktop_canvas_themes() {
    let manifest = default_manifest();
    manifest.validate().expect("default manifest must be valid");
    assert_eq!(manifest.themes.len(), 8);
    assert_eq!(manifest.event_sounds.len(), 5);
    for id in ["selene", "river", "maple", "mori", "soda", "pixel", "bloom", "bay"] {
        let entry = manifest.find_theme(id).expect("missing DesktopCanvas theme");
        assert_eq!(entry.decor.all_refs().len(), 5);
        for (expected, r) in DecorRole::ALL.into_iter().zip(entry.decor.all_refs()) {
            assert_eq!(r.role, expected);
        }
    }
}

#[test]
fn font_guard_blocks_vf_filenames_and_copyright_names() {
    assert_eq!(
        check_font_filename("Inter-VF.ttf").unwrap_err().code,
        FontGuardErrorCode::VariableFontFilenameBlocked
    );
    assert_eq!(
        check_font_filename("SourceHanSansSC-VF.otf").unwrap_err().code,
        FontGuardErrorCode::VariableFontFilenameBlocked
    );
    assert_eq!(
        check_font_filename("NotoSans[wght].ttf").unwrap_err().code,
        FontGuardErrorCode::VariableFontFilenameBlocked
    );
    assert_eq!(
        check_font_filename("Aa不凡星爵.ttf").unwrap_err().code,
        FontGuardErrorCode::BlockedCopyrightName
    );
    assert_eq!(
        check_font_filename("5d26daa43b46a1562827428.ttf").unwrap_err().code,
        FontGuardErrorCode::BlockedCopyrightName
    );
    assert!(check_font_filename("HarmonyOS_Sans_SC_Regular.ttf").is_ok());
}

#[test]
fn font_guard_blocks_fvar_table_in_binary() {
    // Minimal synthetic SFNT header declaring 1 table: `fvar`.
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&0x0001_0000u32.to_be_bytes()); // TrueType sfnt version
    bytes.extend_from_slice(&1u16.to_be_bytes()); // numTables = 1
    bytes.extend_from_slice(&16u16.to_be_bytes()); // searchRange
    bytes.extend_from_slice(&0u16.to_be_bytes()); // entrySelector
    bytes.extend_from_slice(&0u16.to_be_bytes()); // rangeShift
    // Table record for `fvar`
    bytes.extend_from_slice(b"fvar");
    bytes.extend_from_slice(&0u32.to_be_bytes()); // checksum
    bytes.extend_from_slice(&28u32.to_be_bytes()); // offset
    bytes.extend_from_slice(&4u32.to_be_bytes()); // length
    bytes.extend_from_slice(&0u32.to_be_bytes()); // dummy table body

    let err = check_font_bytes("MyCustomRegular.ttf", &bytes).unwrap_err();
    assert_eq!(err.code, FontGuardErrorCode::VariableFontFvarTableBlocked);
    assert_eq!(
        AA_BUFAN_XINGJUE_SHA256,
        "B3FBFD3D6E55E4394550AB0D36017DE55F8B441A704777964DBEC7F80C97BB4A"
    );
}

#[test]
fn font_guard_accepts_static_windows_font_if_present() {
    let candidates = [
        r"C:\Windows\Fonts\consola.ttf",
        r"C:\Windows\Fonts\lucon.ttf",
    ];
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let info = check_font_bytes("static_mono.ttf", &bytes)
                .expect("static Windows monospace font must pass guard");
            assert!(!info.is_variable_font);
            assert!(!info.has_fvar_table);
            assert_eq!(info.sha256.len(), 64);
            return;
        }
    }
}

#[test]
fn manifest_rejects_absolute_paths_and_duplicate_ids() {
    let mut m = default_manifest();
    m.themes[0].decor.scene.path = r"C:\Windows\Temp\scene.png".into();
    assert!(m.validate().is_err());

    let mut dup = default_manifest();
    let clone = dup.themes[0].clone();
    dup.themes.push(clone);
    assert!(dup.validate().is_err());
}

#[test]
fn font_guard_blocks_fvar_in_real_windows_variable_font_if_present() {
    let candidates = [
        r"C:\Windows\Fonts\Bahnschrift.ttf",
        r"C:\Windows\Fonts\SitkaVF.ttf",
    ];
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let err = check_font_bytes("static_alias.ttf", &bytes)
                .expect_err("real Windows variable font must be rejected by fvar guard");
            assert_eq!(err.code, FontGuardErrorCode::VariableFontFvarTableBlocked);
            return;
        }
    }
}

#[test]
fn font_guard_blocks_absolute_paths_in_local_hints() {
    assert_eq!(
        check_local_font_hint(r"C:\Users\<USER>\Downloads\font.ttf")
            .unwrap_err()
            .code,
        FontGuardErrorCode::AbsolutePathInHintBlocked
    );
    assert_eq!(
        check_local_font_hint("/home/<USER>/fonts/font.ttf")
            .unwrap_err()
            .code,
        FontGuardErrorCode::AbsolutePathInHintBlocked
    );
    assert!(check_local_font_hint("Cascadia Mono").is_ok());
}

#[test]
fn surface_tier_enforces_lg002() {
    assert!(SurfaceTier::OuterShell.allows_blur());
    assert!(SurfaceTier::FloatingChrome.allows_blur());
    assert!(SurfaceTier::ModalOverlay.allows_blur());
    assert!(!SurfaceTier::EmbeddedRelief.allows_blur());
    assert_eq!(SurfaceTier::EmbeddedRelief.blur_mix(), 0.0);
}

#[test]
fn svg_guard_blocks_xss_and_allows_clean_icons() {
    assert!(validate_svg_safe("<svg viewBox='0 0 24 24'><path d='M0 0h24v24H0z'/></svg>").is_ok());
    for bad in [
        "<svg><script>alert(1)</script></svg>",
        "<!DOCTYPE svg SYSTEM 'http://evil'>",
        "<svg><foreignObject/></svg>",
        "<svg><image href='javascript:x'/></svg>",
        "<svg><animate attributeName='x'/></svg>",
        "<svg><use xlink:href='#a'/></svg>",
        "<svg><rect style='fill:url(data:image/png;base64,AA)'/></svg>",
    ] {
        assert!(validate_svg_safe(bad).is_err(), "expected SVG block for: {bad}");
    }
}

#[test]
fn jouska_461_noise_and_vibrancy_bounds_enforced() {
    for arch in ThemeArchetype::ALL {
        for mode in [ColorMode::Dark, ColorMode::Light] {
            let t = generate_theme_for_archetype(arch, mode).unwrap();
            assert!(t.surface.noise_amount <= NOISE_AMOUNT_MAX);
            assert!(t.surface.double_rim_inset_px >= 0.0);
            if arch != ThemeArchetype::EditorialPaper {
                let expected = if mode == ColorMode::Light { 1.16 } else { 1.42 };
                assert!((t.surface.saturate - expected).abs() < 1e-4);
            }
        }
    }
}

#[test]
fn apca_auto_nudge_boundary_cases_and_dead_zone_recovery() {
    // 1. Already-passing seed must NOT be nudged needlessly.
    let dark_bg = Rgba8::rgb(12, 16, 26);
    let crisp_fg = Oklch::new(0.95, 0.02, 220.0);
    let pass_out = nudge_oklch_for_apca(crisp_fg, dark_bg, APCA_BODY_MIN_LC);
    assert!(!pass_out.nudged);
    assert!(pass_out.satisfied);
    assert_eq!(pass_out.original_l, crisp_fg.l);

    // 2. Pure black / white & neutral gray extremes.
    let mid_gray = Rgba8::rgb(128, 128, 128);
    let gray_out = nudge_oklch_for_apca(Oklch::new(0.50, 0.0, 0.0), mid_gray, APCA_LARGE_CONTROL_MIN_LC);
    assert!(gray_out.nudged);
    assert!(gray_out.satisfied);
    assert!(gray_out.lc.abs() >= APCA_LARGE_CONTROL_MIN_LC);

    // 3. Mid-tone background polarity transition (L = 0.50 / 0.56 / 0.60).
    for l_bg in [0.50, 0.56, 0.60] {
        let bg = Oklch::new(l_bg, 0.03, 240.0).to_srgb();
        let out = nudge_oklch_for_apca(Oklch::new(l_bg, 0.08, 240.0), bg, APCA_MUTED_MIN_LC);
        assert!(out.nudged);
        assert!(
            out.satisfied && out.lc.abs() >= APCA_MUTED_MIN_LC,
            "mid-tone bg L={l_bg} failed to converge: Lc={:.2}",
            out.lc
        );
    }

    // 4. Dark-surface halation chroma clamp on high-chroma neon input.
    let clamped_low = Oklch::new(0.28, 0.35, 195.0).clamp_halation(true);
    let clamped_high = Oklch::new(0.88, 0.35, 195.0).clamp_halation(true);
    assert!(clamped_low.c <= 0.11);
    assert!(clamped_high.c <= 0.19);
    let neon_out = nudge_oklch_for_apca(Oklch::new(0.32, 0.32, 195.0), dark_bg, APCA_LARGE_CONTROL_MIN_LC);
    assert!(neon_out.satisfied && neon_out.oklch.c <= 0.19);

    // 5. Semi-transparent foreground compositing preserves polarity.
    let translucent_light = Rgba8::rgba(255, 255, 255, 180);
    let lc_wob = apca_contrast(translucent_light, dark_bg);
    assert!(lc_wob < -APCA_LARGE_CONTROL_MIN_LC, "expected WoB negative Lc, got {lc_wob}");
    let translucent_dark = Rgba8::rgba(15, 20, 30, 180);
    let lc_bow = apca_contrast(translucent_dark, Rgba8::rgb(245, 248, 252));
    assert!(lc_bow > APCA_LARGE_CONTROL_MIN_LC, "expected BoW positive Lc, got {lc_bow}");

    // 6. Unsatisfiable target must terminate cleanly with satisfied == false.
    let impossible = nudge_oklch_for_apca(Oklch::new(0.50, 0.02, 200.0), mid_gray, 120.0);
    assert!(impossible.nudged);
    assert!(!impossible.satisfied);

    // 7. Hostile mid-tone accent (L=0.65 dead zone) recovers across all 4 archetypes × Dark/Light.
    for arch in ThemeArchetype::ALL {
        for mode in [ColorMode::Dark, ColorMode::Light] {
            let mut seed = arch.default_seed(mode);
            seed.accent = Oklch::new(0.65, 0.22, seed.accent.h);
            let theme = generate_theme("deadzone-test", "Deadzone", arch, mode, seed)
                .unwrap_or_else(|e| panic!("deadzone seed failed for {arch:?} {mode:?}: {e}"));
            assert!(theme.apca_report.passed);
        }
    }
}
