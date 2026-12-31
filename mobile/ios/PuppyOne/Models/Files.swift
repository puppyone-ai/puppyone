import Foundation

struct FileNode: Decodable, Hashable, Identifiable {
    var n: String
    var d: String
    var sz: String?
    var kids: [FileNode]?
    var id: String { n }
    var isFolder: Bool { kids != nil }
    var itemCount: String {
        let c = kids?.count ?? 0
        return "\(c) item\(c == 1 ? "" : "s")"
    }
}

func pathComponents(_ path: String) -> [String] { path.split(separator: "/").map(String.init) }

/// One file or folder as Explore lists it.
struct FileItem: Hashable, Identifiable {
    var name: String
    /// The tile: `folder`, `folder-empty`, or the format registry's kind.
    var kind: String
    var folder: Bool
    var when: String
    var grant: String? = nil
    var id: String { grant ?? name }
}

extension FileItem {
    init(core e: FileEntry) {
        name = e.name
        folder = e.folder
        kind = e.folder ? (e.empty == true ? "folder-empty" : "folder") : e.kind
        when = e.modifiedText
    }

    init(sample n: FileNode) {
        name = n.n
        folder = n.isFolder
        kind = n.isFolder ? ((n.kids ?? []).isEmpty ? "folder-empty" : "folder") : fileDisplayKind(name: n.n)
        when = n.d
    }
}

struct FileChange: Decodable, Hashable {
    var st: String
    var path: String
    var add: Int
    var del: Int
    init(st: String, path: String, add: Int, del: Int) {
        self.st = st
        self.path = path
        self.add = add
        self.del = del
    }
    init(from decoder: Decoder) throws {
        var c = try decoder.unkeyedContainer()
        st = try c.decode(String.self)
        path = try c.decode(String.self)
        add = try c.decode(Int.self)
        del = try c.decode(Int.self)
    }
}

struct Commit: Decodable, Hashable, Identifiable {
    var id: String
    var day: String
    var tm: String
    var a: String
    var msg: String
    var chat: String?
    var files: [FileChange]
}

struct DiffLine: Decodable, Hashable {
    var kind: String           // "@", " ", "+", "-"
    var text: String
    init(kind: String, text: String) {
        self.kind = kind
        self.text = text
    }
    init(from decoder: Decoder) throws {
        var c = try decoder.unkeyedContainer()
        kind = try c.decode(String.self)
        text = try c.decode(String.self)
    }
    static func generic(path: String, add: Int, del: Int) -> [DiffLine] {
        var out = [DiffLine(kind: "@", text: "@@ -1,\(max(del, 1)) +1,\(max(add, 1)) @@")]
        out += (0..<min(del, 3)).map { DiffLine(kind: "-", text: "old line \($0 + 1) of \(path)") }
        out += (0..<min(add, 5)).map { DiffLine(kind: "+", text: "new line \($0 + 1) of \(path)") }
        if add > 5 { out.append(DiffLine(kind: "+", text: "…（还有 \(add - 5) 行）")) }
        return out
    }
}

struct FileBody: Decodable, Hashable {
    var kind: String           // html, md, code
    var blocks: [Block]?
    var lines: [String]?
}

/// Selected before dispatch, including the folder admissions displayed by
/// the directory. Only the provider-facing path drops the personal grant ID.
struct FileLocation: Equatable, Sendable {
    let target: MachineTarget
    let path: [String]
    let read: String?
    let write: String?

    init?(_ computer: Computer?, path: [String]) {
        guard let computer, let target = computer.target else { return nil }
        self.target = target
        self.path = path
        read = path.first.flatMap { computer.readAdmissions[$0] }
        write = path.first.flatMap { computer.writeAdmissions[$0] }
        if target.kind == .device, !path.isEmpty, read == nil { return nil }
    }

    var relativePath: String { path.dropFirst(target.kind == .device ? 1 : 0).joined(separator: "/") }
}
