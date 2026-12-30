import SwiftUI

/// A cloud computer you don't have yet, past the last computer in the pager (and from Computers › New Cloud
/// Computer). It isn't yours yet, so it is only a drawing on a dot grid: the Hall of Fame takes turns, one
/// computer you don't own after another, its name and year under it. Select the owning organization before creating it.
/// Pressing the button stops on the one showing, which fills in, its colour rising from the floor; then its own
/// page opens.
struct NewComputerPage: View {
    @Environment(AppStore.self) private var store
    @Environment(\.accessibilityReduceMotion) private var still
    /// Quiet escape hatch for people who want to connect their own Mac or PC instead.
    var useOwn: (() -> Void)? = nil

    @State private var turn = 0
    @State private var form = ComputerCreation()
    /// How far its colour has risen, 0…1; nil until the button is pressed.
    @State private var rise: CGFloat?
    @State private var done = 0
    private var destinations: [SpaceInfo] { store.directory.spaces.filter { $0.canCreateProjects } }
    private var destination: SpaceInfo? { destinations.creationDestination(form.selected) }
    private var inOrganization: Set<String> {
        Set(store.directory.computers.filter { $0.isCloud && $0.organizationId == form.selected }.map(\.id))
    }

    static let hero: CGFloat = 220
    static let stageHeight: CGFloat = 330
    /// Where the computer's feet stand, from the top of the stage.
    static let floor: CGFloat = 262

    /// The Hall of Fame without the shapes you already have (all of it once you have every one).
    private var turns: [String] {
        let have = Set(store.directory.computers.map(\.shape))
        let left = store.pickerOrder.filter { !have.contains($0) }
        return left.isEmpty ? store.pickerOrder : left
    }
    private var shape: String {
        let t = turns
        return form.held?.shape ?? (t.isEmpty ? "imacg3" : t[turn % t.count])
    }
    /// It comes in the first colour you don't have yet.
    private var color: String {
        if let held = form.held { return held.color }
        let used = Set(store.directory.computers.map(\.color))
        return store.quietColors.first { !used.contains($0) } ?? store.quietColors.first ?? "#5F6670"
    }
    private var nick: String { form.held?.name ?? store.shape(shape)?.nick ?? "Cloud computer" }
    private var failure: String? { form.failure?.message }
    private var full: Bool { form.full }

    var body: some View {
        // The computer, its name and the button are one group, a little above the middle.
        VStack(spacing: 0) {
            Spacer(minLength: 8)
            stage
            if store.requiresCreationOrganization {
                Menu {
                    ForEach(destinations, id: \.id) { org in
                        Button(org.name) { form.select(org.id) }
                    }
                } label: {
                    Label(destination?.name ?? "Select an organization", systemImage: "building.2")
                }
                .disabled(rise != nil || destinations.isEmpty)
                .accessibilityIdentifier("new-computer-organization")
            }
            button.padding(.top, 26)
            Text(failure ?? " ")
                .font(PO.text).foregroundStyle(PO.danger)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, 36).padding(.top, 12)
                .opacity(failure == nil ? 0 : 1)
            Spacer(minLength: 8)
            if let useOwn, rise == nil {
                Button(action: useOwn) {
                    HStack(spacing: 4) {
                        Text("Have a Mac or PC?").foregroundStyle(PO.subtle)
                        Text("Use it instead").foregroundStyle(PO.ink).fontWeight(.medium)
                    }
                    .font(PO.note)
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .padding(.bottom, 16)
                .accessibilityIdentifier("use-own-computer")
            } else {
                Spacer(minLength: 0)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .task(id: rise == nil && failure == nil && !still) { await takeTurns() }
        .task(id: form.submitting?.operation) {
            if let submission = form.submitting { await animate(submission) }
        }
        .onChange(of: inOrganization) { old, next in
            form.directoryChanged(removedComputer: !old.isSubset(of: next),
                                  selectionAvailable: !store.requiresCreationOrganization || destination != nil)
        }
        .onChange(of: destination?.id) {
            form.directoryChanged(removedComputer: false,
                                  selectionAvailable: !store.requiresCreationOrganization || destination != nil)
        }
        .sensoryFeedback(.success, trigger: done)
    }

    // MARK: the stand

    private var stage: some View {
        let tint = Color(hex: color)
        return ZStack(alignment: .top) {
            HallDotGrid().padding(.horizontal, 24)
            Ellipse()
                .fill(RadialGradient(colors: [rise == nil ? PO.ink.opacity(0.05) : tint.opacity(0.24), .clear],
                                     center: .center, startRadius: 0, endRadius: 150))
                .frame(width: 380, height: 300)
                .offset(y: 28)
                .animation(.easeInOut(duration: 0.6), value: rise == nil)
            exhibit(tint: tint)
                .id(shape)
                .transition(.blurReplace)
            Text("\(store.shape(shape)?.real ?? nick) · \(String(store.shape(shape)?.year ?? 0))")
                .font(PO.text).monospacedDigit()
                .foregroundStyle(PO.subtle)
                .offset(y: Self.floor + 26)
                .id("caption-\(shape)")
                .transition(.opacity)
        }
        .frame(maxWidth: .infinity)
        .frame(height: Self.stageHeight, alignment: .top)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(store.shape(shape)?.real ?? nick), \(String(store.shape(shape)?.year ?? 0))")
    }

    /// The drawing and, while it becomes yours, the real one rising over it behind a bright line.
    private func exhibit(tint: Color) -> some View {
        let h = Self.hero
        let foot = (ComputerMetrics.foot[shape] ?? 21.6) * h / 24
        let r = rise ?? 0
        let it = Computer(id: "new", name: nick, shape: shape, color: color, kind: "cloud", status: .running,
                          size: nil, region: nil, hw: nil, seen: nil, folders: [])
        return ZStack(alignment: .top) {
            GhostComputer(shape: shape, size: h)
            if rise != nil {
                ComputerFigure(it, size: h, presence: .empty, badge: false) {
                    if r >= 1 { StandbyFace() } else { OffFace() }
                }
                .mask(alignment: .bottom) { Rectangle().frame(height: h * r) }
                LinearGradient(stops: [.init(color: .white.opacity(0), location: 0), .init(color: .white, location: 0.25),
                                       .init(color: .white, location: 0.75), .init(color: .white.opacity(0), location: 1)],
                               startPoint: .leading, endPoint: .trailing)
                    .frame(width: h - 28, height: 2)
                    .shadow(color: tint.opacity(0.7), radius: 6)
                    .offset(y: h * (1 - r) - 1)
                    .opacity(r > 0 && r < 1 ? 1 : 0)
            }
        }
        .frame(width: h, height: h)
        .offset(y: Self.floor - foot)
    }

    // MARK: the button

    private var button: some View {
        Button { form.begin(in: store, name: nick, shape: shape, color: color) } label: {
            HStack(spacing: 10) {
                if rise != nil {
                    Ring(size: 14, color: PO.canvas)
                    Text("Getting \(nick)…")
                } else {
                    Text(failure != nil && !full ? "Try Again" : "Get a Cloud Computer")
                }
            }
        }
        .buttonStyle(InkButtonStyle())
        .frame(maxWidth: 280)
        .disabled(form.submitting != nil || full || !store.capabilities.createComputer || (store.requiresCreationOrganization && destination == nil))
        .allowsHitTesting(rise == nil)
        .accessibilityIdentifier("new-cloud-computer")
    }

    // MARK: what happens

    private func takeTurns() async {
        guard rise == nil, failure == nil, !still else { return }
        while !Task.isCancelled {
            try? await Task.sleep(for: .seconds(2.6))
            if Task.isCancelled { return }
            withAnimation(.easeInOut(duration: 0.76)) { turn += 1 }
        }
    }

    private func animate(_ submission: ComputerCreation.Submission) async {
        var created: String?
        defer {
            rise = nil
            form.finish(submission, computerId: created, in: store)
        }
        rise = 0
        let started = ContinuousClock.now
        // Show the empty drawing for one frame before the fill starts.
        try? await Task.sleep(for: .milliseconds(30))
        guard !Task.isCancelled else { return }
        withAnimation(still ? nil : .easeOut(duration: 1.5)) { rise = 0.85 }
        created = await form.submit(submission, in: store)
        guard created != nil else {
            withAnimation(still ? nil : .easeIn(duration: 0.45)) { rise = 0 }
            try? await Task.sleep(for: .milliseconds(still ? 0 : 450))
            return
        }
        let left = Duration.seconds(1.5) - (ContinuousClock.now - started)
        if left > .zero && !still { try? await Task.sleep(for: left) }
        guard !Task.isCancelled else { return }
        withAnimation(still ? nil : .easeOut(duration: 0.3)) { rise = 1 }
        done += 1
        try? await Task.sleep(for: .milliseconds(still ? 200 : 700))
    }
}

/// Its screen before it's yours: off.
private struct OffFace: View {
    var body: some View {
        LinearGradient(colors: [Color(hex: "#1D1E22"), Color(hex: "#121316")], startPoint: .topLeading, endPoint: .bottomTrailing)
    }
}

/// Its screen once it's yours: dim glass with a cursor waiting.
private struct StandbyFace: View {
    @Environment(\.accessibilityReduceMotion) private var still
    var body: some View {
        GeometryReader { g in
            TimelineView(.periodic(from: .now, by: 0.55)) { ctx in
                let on = still || Int(ctx.date.timeIntervalSinceReferenceDate / 0.55) % 2 == 0
                Rectangle().fill(Color(hex: "#CFE3D2").opacity(on ? 0.85 : 0))
                    .frame(width: max(1, g.size.width * 0.07), height: g.size.height * 0.12)
                    .offset(x: g.size.width * 0.12, y: g.size.height * 0.16)
            }
        }
        .background(RadialGradient(colors: [Color(hex: "#262A31"), Color(hex: "#0F1114")], center: UnitPoint(x: 0.3, y: 0.2),
                                   startRadius: 0, endRadius: 120))
    }
}
