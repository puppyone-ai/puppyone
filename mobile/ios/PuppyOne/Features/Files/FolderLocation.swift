import SwiftUI

/// Show the end of the path. The menu keeps each ancestor reachable even when
/// the same folder name appears at different depths.
struct FolderLocation: View {
    let parts: [String]
    let go: (Int) -> Void

    var body: some View {
        if let current = parts.last {
            Menu {
                Button("All folders") { go(0) }
                ForEach(parts.indices, id: \.self) { index in
                    if index == parts.count - 1 {
                        Label(current, systemImage: "checkmark")
                    } else {
                        Button(parts[index]) { go(index + 1) }
                    }
                }
            } label: {
                HStack(spacing: 5) {
                    ViewThatFits(in: .horizontal) {
                        Text(parts.joined(separator: " / ")).fixedSize()
                        Text(current).lineLimit(1).truncationMode(.middle)
                    }
                    Image(systemName: "chevron.down").font(.caption2.weight(.semibold))
                }
                .foregroundStyle(PO.muted)
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(Rectangle())
            }
            .accessibilityLabel(parts.joined(separator: " / "))
            .accessibilityIdentifier("files-location")
        } else {
            Text("All folders").lineLimit(1)
        }
    }
}
