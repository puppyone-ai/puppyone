import SwiftUI

/// The grid's scrollable frame is full size, but only the visible cells are built.
struct DelimitedTableSurface: View {
    let session: FileSession
    let table: DelimitedFile
    @State private var viewport = CGRect(x: 0, y: 0, width: 440, height: 900)
    @State private var position = ScrollPosition(edge: .top)
    @State private var active: IndexPath?
    @State private var reading: String?
    private let width: CGFloat = 144
    private let height: CGFloat = 46

    var body: some View {
        ScrollView([.horizontal, .vertical]) {
            ZStack(alignment: .topLeading) {
                Color.clear
                ForEach(visible(viewport.minY, viewport.maxY, height, table.rows.count), id: \.self) { row in
                    ForEach(visible(viewport.minX, viewport.maxX, width, table.columns), id: \.self) { col in
                        cell(row, col)
                            .offset(x: CGFloat(col) * width, y: CGFloat(row) * height)
                    }
                }
            }
            .frame(width: width * CGFloat(table.columns), height: height * CGFloat(table.rows.count))
        }
        .scrollPosition($position)
        .onAppear { position.scrollTo(point: session.offset) }
        .onScrollGeometryChange(for: CGRect.self) { $0.visibleRect } action: { _, rect in
            session.offset = rect.origin
            viewport = rect
        }
        .onChange(of: session.editing) { active = nil }
        .sheet(isPresented: Binding(get: { reading != nil }, set: { if !$0 { reading = nil } })) {
            NavigationStack {
                ScrollView {
                    Text(verbatim: reading ?? "").textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading).padding()
                }
                .navigationTitle("Cell value").navigationBarTitleDisplayMode(.inline)
                .toolbar { Button("Done") { reading = nil } }
            }.presentationDetents([.medium, .large])
        }
        .safeAreaInset(edge: .bottom) {
            if session.editing, session.conflict == nil, let active, active.section < table.rows.count, active.item < table.columns {
                HStack {
                    Text("\(active.section + 1), \(active.item + 1)").font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                    CellEditor(session: session, index: active).id(active)
                        .frame(height: 68)
                        .clipShape(RoundedRectangle(cornerRadius: 9))
                    Button("Done") { self.active = nil }.disabled(session.composing)
                }
                .padding(10).background(.bar)
            }
        }
    }

    private func visible(_ start: CGFloat, _ end: CGFloat, _ size: CGFloat, _ count: Int) -> Range<Int> {
        let low = min(count, max(0, Int(start / size) - 1))
        return low..<max(low, min(count, Int(end / size) + 2))
    }

    private func cell(_ row: Int, _ col: Int) -> some View {
        let index = IndexPath(item: col, section: row)
        let selected = active == index
        let text = table.value(row, col)
        return Button {
            if session.editing {
                if !session.composing { active = index }
            } else { reading = text }
        } label: {
            Text(verbatim: text)
                .font(.callout).lineLimit(2)
                .padding(.horizontal, 10)
                .frame(width: width, height: height, alignment: .leading)
                .background(selected ? Color.accentColor.opacity(0.1) : row.isMultiple(of: 2) ? Color.secondary.opacity(0.045) : .clear)
                .border(selected ? Color.accentColor : Color.secondary.opacity(0.18), width: selected ? 2 : 0.5)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Row \(row + 1), column \(col + 1), \(text)")
        .accessibilityIdentifier("file-cell-\(row)-\(col)")
        .contextMenu { ShareLink(item: text) }
    }
}
