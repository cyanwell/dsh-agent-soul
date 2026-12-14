import SwiftUI

// 「设置与系统」几页（灵魂机制、体检、灵魂方舟）共用的小件。
// 名字都带 Sys 前缀，免得和对话页、记忆与数据页新建的组件重名。

/// 时间给人看：RFC 3339（带不带毫秒都行）→「2026-12-09 21:30」（本机时区）；解析不了原样显示。
enum SysTime {
    private static let withFraction: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return f
    }()

    private static let plain: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime]
        return f
    }()

    private static let display: DateFormatter = {
        let f = DateFormatter()
        f.dateFormat = "yyyy-MM-dd HH:mm"
        return f
    }()

    static func text(_ iso: String) -> String {
        if let d = withFraction.date(from: iso) ?? plain.date(from: iso) {
            return display.string(from: d)
        }
        return iso
    }
}

/// 体检状态的中文（ok / warn / error / pending / info；pending 是跳过，不等于通过）。
func sysStatusLabel(_ status: String) -> String {
    switch status {
    case "ok": return "通过"
    case "warn": return "注意"
    case "error": return "出错"
    case "pending": return "跳过"
    case "info": return "信息"
    default: return status
    }
}

/// 体检状态色：用主题的语义色（同安卓 Pages.kt color(CheckStatus)）。
func sysStatusColor(_ status: String, _ p: SoulPalette) -> Color {
    switch status {
    case "ok": return p.ok
    case "warn": return p.warn
    case "error": return p.err
    case "info": return p.info
    default: return p.textMuted
    }
}

/// 小徽标：一小段字，语义色描边加淡底（同安卓 SemanticBadge）。
struct SysBadge: View {
    @Environment(\.palette) private var p
    let text: String
    let color: Color

    var body: some View {
        Text(text)
            .font(.caption2.bold())
            .foregroundStyle(color)
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(Capsule().fill(color.opacity(p.isLight ? 0.10 : 0.16)))
            .overlay(Capsule().stroke(color.opacity(0.6), lineWidth: 1))
    }
}

/// 一行「名目：值」（方舟的检查报告用）。
struct SysField: View {
    @Environment(\.palette) private var p
    let label: String
    let value: String

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 0) {
            Text(label + "：")
                .font(.caption)
                .foregroundStyle(p.textSecondary)
            Text(value)
                .font(.caption)
                .foregroundStyle(p.textPrimary)
                .textSelection(.enabled)
        }
    }
}

/// 一行整数输入（同 Components.SettingNumberRow，但能填更多位、带说明）：只收数字，最多 maxDigits 位；空着不改原值。
/// error 是引擎点名的原因。
struct SysNumberRow: View {
    @Environment(\.palette) private var p
    let title: String
    @Binding var value: UInt64
    let id: String
    var maxDigits: Int = 6
    var hint: String? = nil
    var error: String? = nil
    @State private var text = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(title)
                    .font(.subheadline)
                    .foregroundStyle(error == nil ? p.textSecondary : p.err)
                Spacer()
                TextField("0", text: $text)
                    .keyboardType(.numberPad)
                    .multilineTextAlignment(.trailing)
                    .textFieldStyle(.roundedBorder)
                    .frame(maxWidth: 110)
                    .accessibilityIdentifier(id)
            }
            if let h = hint {
                Text(h)
                    .font(.caption)
                    .foregroundStyle(p.textMuted)
            }
            if let e = error {
                Text(e)
                    .font(.caption)
                    .foregroundStyle(p.err)
            }
        }
        .onAppear { text = String(value) }
        .onChange(of: text) { t in
            let digits = String(t.filter { $0.isASCII && $0.isNumber }.prefix(maxDigits))
            if digits != t {
                text = digits
                return
            }
            if let v = UInt64(digits), v != value { value = v }
        }
        .onChange(of: value) { v in
            if UInt64(text) != v { text = String(v) }
        }
    }
}

/// 卡片标题（同安卓 CardTitle）。
struct SysCardTitle: View {
    @Environment(\.palette) private var p
    let text: String

    var body: some View {
        Text(text)
            .font(.headline)
            .foregroundStyle(p.textPrimary)
    }
}
