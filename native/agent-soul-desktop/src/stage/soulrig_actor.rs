//! `soul-stage` 路线 A/D：将 `SoulRigStageController` 无缝适配进统一 `StageActor` 契约 (`SoulRigStageActor`)。
//!
//! 职责：
//! - 将统一 `StageAffectiveInput`（视线 `gaze_xy`、7 态 `Live2DAction`、`AffectiveModulation`、
//!   实时口型 `lip_energy`、皮肤环境光 `StageAmbientTint` 与底部柔和羽化 `BottomFeather`）
//!   精确映射到 `SoulRigStageController`；
//! - 默认 `rim_color[3] = 0.0` 彻底杜绝半透明发丝边缘假白边；
//! - 完整支持帧去重共享求值、13 套内置 3D 动作、4 区域 `SkinInteractionManifest` 触控与延迟 GL 资源安全回收。

use std::path::Path;

use egui::Painter;
use studio_rig::ir::{AmbientLightConfig, SoulRigDocument};

use super::gl_common::glow;
use super::{
    ActorCapabilities, ActorKind, StageActor, StageAffectiveInput, StageHitOutcome,
    StageRenderViewport,
};
use crate::affective::AffectiveModulation;
use crate::live2d::Live2DState;
use crate::soulrig_stage::SoulRigStageController;

pub struct SoulRigStageActor {
    actor_id: String,
    display_name: String,
    controller: SoulRigStageController,
    bridge_live2d: Live2DState,
}

impl SoulRigStageActor {
    /// 封装已有的 `SoulRigStageController`。
    pub fn new(mut controller: SoulRigStageController) -> Self {
        if controller.has_document() && !controller.is_enabled() {
            controller.set_enabled(true);
        }
        let actor_id = controller
            .active_model_path()
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str())
            .unwrap_or("soulrig-actor")
            .to_string();
        let display_name = controller
            .active_summary()
            .map(|s| s.name)
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| actor_id.clone());

        Self {
            actor_id,
            display_name,
            controller,
            bridge_live2d: Live2DState::default(),
        }
    }

    /// 从磁盘 `.soulrig` 文件直接创建 `SoulRigStageActor`。
    pub fn from_soulrig_path(path: &Path, has_gl: bool) -> Result<Self, String> {
        let mut ctrl = SoulRigStageController::new(None, None, has_gl);
        ctrl.load_model_from_path(path)?;
        ctrl.set_enabled(true);
        Ok(Self::new(ctrl))
    }

    /// 从内存 `SoulRigDocument` 直接创建 `SoulRigStageActor`（供工坊热同步与离线单元测试使用）。
    pub fn from_document(
        doc: SoulRigDocument,
        model_id: impl Into<String>,
        has_gl: bool,
    ) -> Self {
        let id_str = model_id.into();
        let name = if doc.name.trim().is_empty() {
            id_str.clone()
        } else {
            doc.name.clone()
        };
        let mut ctrl = SoulRigStageController::new(None, None, has_gl);
        ctrl.install_document(doc, None, Some(id_str.clone()));
        ctrl.ensure_base_idle();
        ctrl.set_enabled(true);
        Self {
            actor_id: id_str,
            display_name: name,
            controller: ctrl,
            bridge_live2d: Live2DState::default(),
        }
    }

    #[inline]
    pub fn inner(&self) -> &SoulRigStageController {
        &self.controller
    }

    #[inline]
    pub fn inner_mut(&mut self) -> &mut SoulRigStageController {
        &mut self.controller
    }

    #[inline]
    pub fn into_inner(self) -> SoulRigStageController {
        self.controller
    }

    fn sync_bridge_state(&mut self, input: &StageAffectiveInput) {
        self.bridge_live2d.action = input.action;
        // StageAffectiveInput.gaze_xy 约定 +Y 向上；Live2DState.look_y 约定 +Y 向下，取反精确对齐
        self.bridge_live2d.look_x = input.gaze_xy[0].clamp(-1.0, 1.0);
        self.bridge_live2d.look_y = -input.gaze_xy[1].clamp(-1.0, 1.0);
        self.bridge_live2d.streaming_speaking = input.speaking;
        self.bridge_live2d.mouth_val = if input.speaking || input.lip_energy > 0.01 {
            input.lip_energy.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let eff_mod = if input.zen_mode {
            AffectiveModulation::ZERO
        } else {
            input.modulation
        };
        self.controller.set_affective_modulation(eff_mod);
    }
}

impl StageActor for SoulRigStageActor {
    fn actor_id(&self) -> &str {
        &self.actor_id
    }

    fn display_name(&self) -> &str {
        &self.display_name
    }

    fn kind(&self) -> ActorKind {
        ActorKind::SoulRig
    }

    fn capabilities(&self) -> ActorCapabilities {
        ActorCapabilities {
            kind: Some(ActorKind::SoulRig),
            supports_gaze_follow: true,
            supports_lip_sync: true,
            supports_blink: true,
            supports_motions: true,
            supports_hit_regions: true,
            supports_transparent_companion: true,
            prefers_60fps_when_idle: false,
        }
    }

    fn canvas_size(&self) -> [u32; 2] {
        self.controller
            .active_doc_arc()
            .map(|d| [d.canvas.width.max(1), d.canvas.height.max(1)])
            .unwrap_or([1024, 1280])
    }

    fn estimated_vram_bytes(&self) -> u64 {
        self.controller.estimated_vram_bytes()
    }

    fn needs_continuous_60fps(&self) -> bool {
        self.controller.needs_60fps()
    }

    fn step(&mut self, input: &StageAffectiveInput) {
        self.sync_bridge_state(input);
        let dt = if input.dt.is_finite() && input.dt > 0.0 {
            input.dt.clamp(0.001, 0.05)
        } else {
            1.0 / 60.0
        };
        let _ = self
            .controller
            .evaluate_frame_shared(input.frame_id, &self.bridge_live2d, dt);
    }

    fn paint_gl(
        &mut self,
        painter: &Painter,
        viewport: StageRenderViewport,
        input: &StageAffectiveInput,
    ) -> bool {
        self.sync_bridge_state(input);
        let (fade_start, fade_end) = if input.bottom_feather.is_enabled() {
            (input.bottom_feather.start_y, input.bottom_feather.end_y)
        } else {
            (1.0, 1.0)
        };
        let ambient = AmbientLightConfig {
            multiply: input.ambient.multiply,
            screen: input.ambient.screen,
            bottom_fade_start: fade_start,
            bottom_fade_end: fade_end,
            // 默认 rim_alpha 锁死 0.0，彻底根除半透明边缘白光晕
            rim_color: [1.0, 1.0, 1.0, 0.0],
        };
        let dt = if input.dt.is_finite() && input.dt > 0.0 {
            input.dt.clamp(0.001, 0.05)
        } else {
            1.0 / 60.0
        };
        self.controller.paint_gl_with_ambient(
            painter,
            input.frame_id,
            viewport.clip_rect,
            viewport.draw_rect,
            viewport.is_pip,
            &self.bridge_live2d,
            dt,
            ambient,
        )
    }

    fn trigger_motion(&mut self, motion_id: &str) -> bool {
        self.controller.play_motion(motion_id)
    }

    fn hit_test_and_interact(&mut self, nx: f32, ny: f32) -> Option<StageHitOutcome> {
        let out = self.controller.interact_manifest_at(nx, ny)?;
        Some(StageHitOutcome {
            region_id: out.region_id,
            label: out.label,
            motion_id: Some(out.motion_id),
            whisper: Some(out.whisper),
        })
    }

    fn take_gl_cleanup(&mut self) -> Option<Box<dyn FnOnce(&glow::Context) + Send + 'static>> {
        self.controller.take_gl_renderer_cleanup()
    }

    fn destroy_gl(&mut self, gl: &glow::Context) {
        self.controller.destroy_gl(gl);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_soulrig_actor_adapter_step_motion_and_hit_test() {
        let (doc, _, _) = studio_rig::create_demo_rig("SoulRig适配器测试", None).unwrap();
        let mut actor = SoulRigStageActor::from_document(doc, "demo-soulrig", false);
        assert_eq!(actor.kind(), ActorKind::SoulRig);
        assert_eq!(actor.actor_id(), "demo-soulrig");
        assert!(actor.estimated_vram_bytes() > 0);

        let input = StageAffectiveInput {
            frame_id: 7,
            dt: 1.0 / 60.0,
            gaze_xy: [0.65, 0.25],
            lip_energy: 0.72,
            speaking: true,
            ..Default::default()
        };
        actor.step(&input);
        assert!(actor.inner().latest_evaluated_frame().is_some());

        assert!(actor.trigger_motion("wave_hello"));
        let hit = actor
            .hit_test_and_interact(0.45, 0.10)
            .expect("hit head_pat");
        assert_eq!(hit.region_id, "head_pat");
    }
}
