import SwiftUI

/// 会话列表：新建、切换、重命名（只改本机显示名）、删除（要输入会话名确认，删了找不回来）。
@MainActor
struct SessionListView: View {
    @ObservedObject var model: ChatModel
    @ObservedObject private var titles = SessionTitles.shared
    @Environment(\.palette) private var p
    @Environment(\.dismiss) private var dismiss
    @State private var renaming: SessionItem? = nil
    @State private var renameText = ""
    @State private var showRename = false
    @State private var deleting: SessionItem? = nil
    @State private var deleteText = ""
    @State private var showDelete = false
    @State private var deleteError: String? = nil
    @State private var showDeleteError = false

    private var deleteTitle: String {
        guard let s = deleting else { return "删除会话？" }
        return "删除「\(titles.title(s))」？"
    }

    private var deleteMessage: String {
        guard let s = deleting else { return "" }
        return "删掉就找不回来了。请输入会话名「\(titles.title(s))」确认。"
    }

    var body: some View {
        NavigationStack {
            List {
                Section {
                    Button("+ 新会话") {
                        Task { await model.newSession() }
                        dismiss()
                    }
                    .disabled(model.live != nil)
                    .accessibilityIdentifier("sessions_new")
                }
                Section {
                    if model.sessions.isEmpty {
                        Text("暂无匹配会话，点「+ 新会话」开启对话")
                            .font(.footnote)
                            .foregroundStyle(p.textMuted)
                    }
                    ForEach(model.sessions) { s in
                        Button {
                            Task { await model.open(s.id) }
                            dismiss()
                        } label: {
                            SessionRow(session: s, title: titles.title(s), current: s.id == model.currentId)
                        }
                        .disabled(model.live != nil && s.id != model.currentId)
                        .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                            Button("删除…", role: .destructive) { beginDelete(s) }
                            Button("重命名…") { beginRename(s) }
                                .tint(p.accentSecondary)
                        }
                        .contextMenu {
                            Button("重命名…") { beginRename(s) }
                            Button("删除会话…", role: .destructive) { beginDelete(s) }
                        }
                        .accessibilityIdentifier("session_row_\(s.id)")
                    }
                } header: {
                    Text("最近会话")
                } footer: {
                    Text("左滑或长按会话行：重命名 / 删除")
                }
            }
            .navigationTitle("会话列表")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("关闭") { dismiss() }
                }
            }
            .alert("重命名会话", isPresented: $showRename) {
                TextField("会话名", text: $renameText)
                    .accessibilityIdentifier("rename_field")
                Button("保存") {
                    if let s = renaming { titles.rename(s.id, renameText) }
                    renaming = nil
                }
                Button("取消", role: .cancel) { renaming = nil }
            } message: {
                Text("只改这台手机上的显示名（最多 40 字），不改会话本身；清空就恢复原标题。")
            }
            .alert(deleteTitle, isPresented: $showDelete) {
                TextField("会话名", text: $deleteText)
                    .accessibilityIdentifier("delete_confirm_field")
                Button("删除", role: .destructive) { confirmDelete() }
                Button("算了", role: .cancel) { deleting = nil }
            } message: {
                Text(deleteMessage)
            }
            .alert("没有删除", isPresented: $showDeleteError) {
                Button("知道了", role: .cancel) {}
            } message: {
                Text(deleteError ?? "")
            }
        }
    }

    private func beginRename(_ s: SessionItem) {
        renaming = s
        renameText = titles.title(s)
        showRename = true
    }

    private func beginDelete(_ s: SessionItem) {
        deleting = s
        deleteText = ""
        showDelete = true
    }

    private func confirmDelete() {
        guard let s = deleting else { return }
        deleting = nil
        if deleteText.trimmingCharacters(in: .whitespacesAndNewlines) == titles.title(s) {
            Task { await model.delete(s) }
        } else {
            deleteError = "输入的会话名对不上，没有删。"
            showDeleteError = true
        }
    }
}

struct SessionRow: View {
    @Environment(\.palette) private var p
    let session: SessionItem
    let title: String
    let current: Bool

    private var subtitle: String {
        let when = Date(timeIntervalSince1970: Double(session.updatedAt) / 1000).formatted(date: .numeric, time: .shortened)
        let state = session.activeTurn != nil ? "生成中" : when
        return "\(session.frames) 帧 · " + state
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(title)
                .font(.body)
                .foregroundStyle(current ? p.accentPrimary : p.textPrimary)
                .lineLimit(1)
            Text(subtitle)
                .font(.caption)
                .foregroundStyle(p.textMuted)
        }
        .padding(.vertical, 2)
    }
}
