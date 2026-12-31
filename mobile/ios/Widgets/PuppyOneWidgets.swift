import ActivityKit
import AppIntents
import SwiftUI
import WidgetKit

@main
struct PuppyOneWidgets: WidgetBundle {
    var body: some Widget { AgentLiveActivity() }
}

/// The island and Lock Screen while an Agent works: its mark and a running clock;
/// when it needs you, the command and Allow / Deny right there.
struct AgentLiveActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: AgentActivityAttributes.self) { ctx in
            LockScreenView(ctx: ctx)
                .activityBackgroundTint(Color.black.opacity(0.75))
                .activitySystemActionForegroundColor(.white)
        } dynamicIsland: { ctx in
            let s = ctx.state
            return DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    activityMark(ctx.attributes.agent)
                        .resizable().scaledToFit().frame(width: 28, height: 28).padding(.leading, 6)
                }
                DynamicIslandExpandedRegion(.trailing) {
                    HStack(spacing: 5) {
                        Mark(shape: ctx.attributes.computerShape, color: ctx.attributes.computerColor, size: 16)
                        Text(ctx.attributes.computerName).font(.footnote).foregroundStyle(.white.opacity(0.6)).lineLimit(1)
                    }
                    .padding(.trailing, 6)
                }
                DynamicIslandExpandedRegion(.bottom) {
                    VStack(alignment: .leading, spacing: 2) {
                        if s.state == "approval", let request = s.requestId {
                            Text("\(ctx.attributes.agentName) wants to run").font(.headline)
                            Text(s.command ?? "").font(.system(.footnote, design: .monospaced)).foregroundStyle(.white.opacity(0.62)).lineLimit(1)
                            HStack(spacing: 10) {
                                if s.canDeny == true {
                                    Button(intent: DenyIntent(chatId: ctx.attributes.chatId, requestId: request)) { Text("Deny").frame(maxWidth: .infinity) }
                                        .tint(.white.opacity(0.16))
                                }
                                if s.canAllowOnce == true {
                                    Button(intent: AllowIntent(chatId: ctx.attributes.chatId, requestId: request)) { Text("Allow Once").frame(maxWidth: .infinity) }
                                        .tint(.blue)
                                }
                            }
                            .buttonStyle(.borderedProminent).buttonBorderShape(.capsule).controlSize(.large)
                            .padding(.top, 10)
                        } else {
                            HStack {
                                Text(s.title).font(.headline).lineLimit(1)
                                Spacer()
                                if s.state == "working" { Text(s.startedAt, style: .timer).monospacedDigit().foregroundStyle(agentColor(ctx.attributes.agent)).frame(width: 60, alignment: .trailing) }
                            }
                            Text(s.state == "done" ? "Done" : s.step).font(.footnote).foregroundStyle(.white.opacity(0.62)).lineLimit(1)
                        }
                    }
                    .padding(.horizontal, 6)
                }
            } compactLeading: {
                activityMark(ctx.attributes.agent).resizable().scaledToFit().frame(width: 20, height: 20)
            } compactTrailing: {
                if s.state == "approval" {
                    Image(systemName: "hand.raised.fill").foregroundStyle(.orange)
                } else if s.state == "done" {
                    Image(systemName: "checkmark").foregroundStyle(.green)
                } else {
                    Text(s.startedAt, style: .timer).monospacedDigit().font(.subheadline.weight(.semibold))
                        .foregroundStyle(agentColor(ctx.attributes.agent)).frame(maxWidth: 44)
                }
            } minimal: {
                activityMark(ctx.attributes.agent).resizable().scaledToFit().frame(width: 20, height: 20)
            }
            .keylineTint(agentColor(ctx.attributes.agent))
        }
    }
}

private struct LockScreenView: View {
    var ctx: ActivityViewContext<AgentActivityAttributes>
    var body: some View {
        let s = ctx.state
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                activityMark(ctx.attributes.agent).resizable().scaledToFit().frame(width: 22, height: 22)
                Text(s.state == "approval" ? "\(ctx.attributes.agentName) wants to run" : s.title).font(.headline).lineLimit(1)
                Spacer()
                Mark(shape: ctx.attributes.computerShape, color: ctx.attributes.computerColor, size: 16)
                Text(ctx.attributes.computerName).font(.footnote).foregroundStyle(.white.opacity(0.6)).lineLimit(1)
            }
            if s.state == "approval", let request = s.requestId {
                Text(s.command ?? "").font(.system(.footnote, design: .monospaced)).foregroundStyle(.white.opacity(0.7)).lineLimit(1)
                HStack(spacing: 10) {
                    if s.canDeny == true {
                        Button(intent: DenyIntent(chatId: ctx.attributes.chatId, requestId: request)) { Text("Deny").frame(maxWidth: .infinity) }.tint(.white.opacity(0.16))
                    }
                    if s.canAllowOnce == true {
                        Button(intent: AllowIntent(chatId: ctx.attributes.chatId, requestId: request)) { Text("Allow Once").frame(maxWidth: .infinity) }.tint(.blue)
                    }
                }
                .buttonStyle(.borderedProminent).buttonBorderShape(.capsule)
            } else {
                HStack {
                    Text(s.state == "done" ? "Done" : s.step).font(.subheadline).foregroundStyle(.white.opacity(0.7)).lineLimit(1)
                    Spacer()
                    if s.state == "working" { Text(s.startedAt, style: .timer).monospacedDigit().foregroundStyle(agentColor(ctx.attributes.agent)).frame(width: 60, alignment: .trailing) }
                }
            }
        }
        .foregroundStyle(.white)
        .padding(16)
    }
}

private struct Mark: View {
    var shape: String
    var color: String
    var size: CGFloat
    var body: some View {
        ZStack {
            Image("mark-\(shape)-body").resizable().renderingMode(.template).foregroundStyle(hex(color))
            Image("mark-\(shape)-white").resizable().renderingMode(.template).foregroundStyle(.white)
        }
        .frame(width: size, height: size)
    }
}

private func activityMark(_ id: String) -> Image {
    guard let mark = ProviderMark.resolve(id) else { return Image(systemName: "terminal") }
    return Image(mark.launcher).renderingMode(mark.template ? .template : .original)
}

private func agentColor(_ a: String) -> Color {
    switch a {
    case "claude": hex("#F29C7C")
    case "codex": hex("#9DB4FF")
    default: hex("#F4C26B")
    }
}

private func hex(_ s: String) -> Color {
    let v = UInt64(s.dropFirst(), radix: 16) ?? 0x888888
    return Color(.sRGB, red: Double((v >> 16) & 0xFF) / 255, green: Double((v >> 8) & 0xFF) / 255, blue: Double(v & 0xFF) / 255)
}
