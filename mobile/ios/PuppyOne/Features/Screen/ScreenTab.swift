import SwiftUI

struct ScreenTab: View {
    @Environment(AppStore.self) private var store
    var c: Computer
    @State private var full = false
    @State private var publishNote = false

    var body: some View {
        Section {
            if !c.isCloud {
                ContentUnavailableView {
                    Label("Its screen stays on it", systemImage: "display")
                } description: {
                    Text("Phones see the screens of cloud computers. Publish this folder to the Cloud to watch Agents work from here.")
                } actions: {
                    Button("Publish to Cloud") { publishNote = true }.buttonStyle(.glassProminent)
                }
            } else if c.status == .asleep {
                ContentUnavailableView {
                    Label("\(c.name) is asleep", systemImage: "moon.zzz")
                } description: { Text("It wakes in a few seconds.") } actions: {
                    if store.capabilities.computerActions {
                        Button("Wake") { store.backend.admin?.wake(computerId: c.id) }.buttonStyle(.glassProminent)
                    }
                }
            } else if !c.status.isUp {
                VStack(spacing: 12) {
                    ProgressView()
                    Text(c.status.label).foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, minHeight: 180)
            } else {
                let mine = store.tookOver.contains(c.id)
                VStack(spacing: 14) {
                    ScreenWithControl(cid: c.id).clipShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
                    HStack(spacing: 6) {
                        Circle().fill(mine ? Color.orange : Color.green).frame(width: 7, height: 7)
                        Text(mine ? "You’re in control. Drag to move the pointer." :
                                store.isBusy(c.id) ? "An Agent is using it. Take over to use it yourself." : "Idle")
                            .font(.footnote).foregroundStyle(.secondary)
                        Spacer()
                    }
                    HStack(spacing: 10) {
                        Button {
                            if mine { store.tookOver.remove(c.id) } else { store.tookOver.insert(c.id) }
                        } label: {
                            Label(mine ? "Give Back" : "Take Over", systemImage: mine ? "arrow.uturn.backward" : "hand.raised.fill").frame(maxWidth: .infinity)
                        }
                        .buttonStyle(.glassProminent).tint(mine ? .orange : .accentColor)
                        Button { full = true } label: { Image(systemName: "arrow.up.left.and.arrow.down.right") }
                            .buttonStyle(.glass)
                    }
                    .controlSize(.large)
                }
                .padding(.vertical, 6)
                .listRowInsets(EdgeInsets(top: 12, leading: 12, bottom: 12, trailing: 12))
            }
        }
        .fullScreenCover(isPresented: $full) { FullScreenView(cid: c.id) }
        .alert("Publish to Cloud", isPresented: $publishNote) { Button("OK") {} } message: {
            Text("Open PuppyOne on \(c.name) and choose Publish to Cloud on a folder. It gets its own cloud computer.")
        }
    }
}
