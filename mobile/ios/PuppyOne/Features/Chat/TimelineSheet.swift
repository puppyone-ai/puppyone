import SwiftUI

/// "Worked for …" opened: four lanes of where the time went, or the same as a list.
struct TimelineSheet: View {
    var turn: Turn?
    @State private var asList = false
    private let lanes = [("think", "Thinking"), ("explore", "Reading"), ("run", "Running"), ("edit", "Editing")]

    var body: some View {
        NavigationStack {
            let spans = turn?.tl ?? []
            let total = max(spans.last?.end ?? 1, 1)
            List {
                Picker("View", selection: $asList) {
                    Text("Lanes").tag(false)
                    Text("List").tag(true)
                }
                    .pickerStyle(.segmented).listRowBackground(Color.clear).listRowInsets(EdgeInsets())
                if asList {
                    ForEach(Array(spans.enumerated()), id: \.offset) { _, s in
                        HStack {
                            Circle().fill(Ribbon.colors[s.kind] ?? .gray).frame(width: 8, height: 8)
                            Text(s.label.isEmpty ? s.kind.capitalized : s.label).lineLimit(1)
                            Spacer()
                            Text(fmtSeconds(((s.end - s.start) * 10).rounded() / 10)).foregroundStyle(.secondary).monospacedDigit()
                        }
                    }
                } else {
                    ForEach(lanes.indices, id: \.self) { li in
                        let kind = lanes[li].0, name = lanes[li].1
                        let mine = spans.filter { $0.kind == kind }
                        VStack(alignment: .leading, spacing: 6) {
                            HStack {
                                Text(name).font(.subheadline.weight(.medium))
                                Spacer()
                                Text(fmtSeconds((mine.reduce(0) { $0 + $1.end - $1.start } * 10).rounded() / 10)).font(.subheadline).foregroundStyle(.secondary).monospacedDigit()
                            }
                            GeometryReader { geo in
                                ZStack(alignment: .leading) {
                                    Capsule().fill(Color(.secondarySystemFill)).frame(height: 8)
                                    ForEach(Array(mine.enumerated()), id: \.offset) { _, s in
                                        Capsule().fill(Ribbon.colors[kind] ?? .gray)
                                            .frame(width: max(3, geo.size.width * (s.end - s.start) / total), height: 8)
                                            .offset(x: geo.size.width * s.start / total)
                                    }
                                }
                            }
                            .frame(height: 8)
                        }
                        .padding(.vertical, 4)
                    }
                }
            }
            .navigationTitle(turn?.worked.map { "Worked for \(fmtSeconds($0))" } ?? "Working")
            .navigationBarTitleDisplayMode(.inline)
        }
    }
}
