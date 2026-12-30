//! A single route table for both rail and compact navigation. Legacy IDs are
//! kept for deep links from a receipt, the ION constellation and Tide R2.
use super::*;
use EchoSubTab as Tab;
use JouskaMemoryAxis as Axis;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Destination {
    View(Axis),
    Tool(Tab),
}
use Destination::{Tool, View};
pub(super) const SECTIONS: [(&str, &[Destination]); 5] = [
    (
        "01  来源",
        &[Tool(Tab::Ledger), Tool(Tab::Diary), Tool(Tab::IndexSync)],
    ),
    ("02  检索", &[Tool(Tab::Search), Tool(Tab::StarMap)]),
    ("03  证据", &[View(Axis::Topics), View(Axis::RoundRecall)]),
    ("04  上下文", &[View(Axis::Handoff), Tool(Tab::Hmm)]),
    (
        "05  评估",
        &[
            Tool(Tab::Observatory),
            View(Axis::Health),
            Tool(Tab::Doctor),
        ],
    ),
];
impl Destination {
    pub(super) fn current(self, state: &PanelsState) -> bool {
        match self {
            View(a) => state.echo_jouska_active == Some(a),
            Tool(t) => state.echo_jouska_active.is_none() && state.echo_sub_tab == t,
        }
    }
    pub(super) fn label(self) -> &'static str {
        match self {
            View(a) => a.label_zh(),
            Tool(t) => t.label_zh(),
        }
    }
    pub(super) fn color(self) -> Color32 {
        match self {
            View(a) => a.accent(),
            Tool(t) => t.accent(),
        }
    }
    pub(super) fn activate(self, api: &ApiHub, state: &mut PanelsState) {
        if self.current(state) {
            return;
        }
        match self {
            View(a) => {
                state.echo_jouska_active = Some(a);
                refresh_jouska_axis(api, state, a);
            }
            Tool(t) => activate_echo_subtab(api, state, t),
        }
    }
}
pub(super) fn overview(ui: &mut Ui, api: &ApiHub, state: &mut PanelsState) {
    let tp = active_palette();
    if let Some(req) = state.echo_workspace_request.take() {
        match req.try_recv() {
            Ok(Ok(v)) if v.ok && v.telemetry_only && v.schema=="agentsoul.echo-hub/1" => state.echo_workspace_snapshot = Some(v),
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                state.echo_workspace_request = Some(req);
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(400));
            }
            _ => state.echo_workspace_snapshot = Some(Default::default()),
        }
    }
    ui.horizontal_wrapped(|ui| {
        let label = if let Some(s) = &state.echo_workspace_snapshot {
            let metric = |n:Option<u64>| n.map(|value|value.to_string()).unwrap_or_else(||"未知".to_owned());
            format!(
                "话题 {}  /  运行 {}  /  待验收 {}  /  已提交回填 {}",
                metric(s.workspace.topics), metric(s.workspace.active),
                metric(s.workspace.pending_review),metric(s.process.committed_cold_page_ins)
            )
        } else {
            "查看本工作区的会话调度与换气回填".to_owned()
        };
        ui.label(
            egui::RichText::new(label)
                .size(12.0)
                .color(tp.text_secondary),
        );
        if crate::ui_kit::micro_pill_button(ui, "OneChat", tp.accent_primary, true)
            .on_hover_text("查看独立话题、原话引用和持续任务")
            .clicked()
        {
            state.pending_open_tab = Some("onechat".into());
        }
        if crate::ui_kit::micro_pill_button(ui, "更新读数", tp.accent_secondary, false).clicked()
            && state.echo_workspace_request.is_none()
        {
            state.echo_workspace_request = Some(api.echo_workspace_summary());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_echo_tool_and_receipt_has_exactly_one_owning_layer() {
        let all: Vec<_> = SECTIONS.iter().flat_map(|x| x.1).copied().collect();
        for entry in Axis::ALL
            .into_iter()
            .map(View)
            .chain(Tab::ALL.into_iter().map(Tool))
        {
            assert_eq!(
                all.iter().filter(|x| **x == entry).count(),
                1,
                "{}",
                entry.label()
            );
        }
        assert_eq!(all.len(), 12);
    }
}
