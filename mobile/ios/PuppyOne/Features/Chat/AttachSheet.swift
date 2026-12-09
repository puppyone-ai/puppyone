import PhotosUI
import SwiftUI
import UniformTypeIdentifiers

struct AttachSheet: View {
    @Environment(\.dismiss) private var dismiss
    var computer: Computer
    var add: (String) -> Void
    @State private var photo: PhotosPickerItem?
    @State private var importing = false

    var body: some View {
        NavigationStack {
            List {
                PhotosPicker(selection: $photo, matching: .images) { Label("Photo Library", systemImage: "photo.on.rectangle") }
                Button {
                    add("IMG_\(Int.random(in: 1000...9999)).jpg")
                    dismiss()
                } label: { Label("Take Photo", systemImage: "camera") }
                Button {
                    add("README.md")
                    dismiss()
                } label: { Label("A File on \(computer.name)", systemImage: "folder") }
                Button { importing = true } label: { Label("A File on This iPhone", systemImage: "iphone") }
            }
            .navigationTitle("Attach")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button { dismiss() } label: { Image(systemName: "xmark") } } }
            .onChange(of: photo) { _, p in
                if p != nil {
                    add("Photo.jpg")
                    dismiss()
                }
            }
            .fileImporter(isPresented: $importing, allowedContentTypes: [.item]) { r in
                if case .success(let url) = r {
                    add(url.lastPathComponent)
                    dismiss()
                }
            }
        }
    }
}
