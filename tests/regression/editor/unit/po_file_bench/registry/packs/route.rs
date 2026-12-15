use super::*;
use core::prelude::v1::test;

pub(crate) fn pack(id: &str, extensions: &[&str], mimes: &[&str]) -> PackContribution {
    PackContribution {
        plugin_id: id.into(),
        publisher: "test".into(),
        version: "1.0.0".into(),
        label: format!("{id} viewer"),
        enabled: true,
        content_hash: "0".repeat(64),
        viewer: PackViewer {
            entry: "viewer.html".into(),
            source: "range-resource".into(),
            runtime: vec![],
        },
        formats: vec![PackFormat {
            id: "f".into(),
            label: format!("{id} viewer"),
            extensions: extensions.iter().map(|e| e.to_string()).collect(),
            mime_types: mimes.iter().map(|m| m.to_string()).collect(),
            category: "binary".into(),
            default_viewer: format!("plugin:{id}"),
        }],
    }
}

mod unit_tests {
    use super::*;

    #[test]
    fn only_local_placeholder_documents_reach_packs() {
        let snapshot = Snapshot {
            sequence: 1,
            contributions: vec![pack("a.glb", &[".glb"], &[])],
        };
        let local = EditorDocument::local("scene/model.glb");
        assert!(
            matches!(route_for_document(&local, &snapshot), Route::Plugin(c) if c.plugin_id == "a.glb")
        );
        let cloud = EditorDocument {
            source_kind: SourceKind::Cloud,
            ..local.clone()
        };
        assert_eq!(
            route_for_document(&cloud, &snapshot),
            Route::Unsupported(Unsupported::CloudSource)
        );
        // A format with a preset viewer never routes to a pack.
        let png = EditorDocument::local("a.png");
        let snapshot = Snapshot {
            sequence: 2,
            contributions: vec![pack("a.png", &[".png"], &[])],
        };
        assert!(matches!(
            route_for_document(&png, &snapshot),
            Route::Core {
                viewer: "image-preview",
                ..
            }
        ));
        assert_eq!(
            route_for_document(&local, &Snapshot::default()),
            Route::Unsupported(Unsupported::NoMatch)
        );
    }

    #[test]
    fn the_longest_extension_wins_and_ties_ask_the_user() {
        let snapshot = Snapshot {
            sequence: 1,
            contributions: vec![
                pack("b.gz", &[".gz"], &[]),
                pack("a.targz", &[".tar.gz"], &[]),
                pack("c.targz", &[".tar.gz"], &[]),
                pack("d.mime", &[".zzz"], &["application/x-thing"]),
            ],
        };
        let candidates = find_candidates(&candidate_extensions("x.tar.gz"), &[], &snapshot);
        assert_eq!(
            candidates
                .iter()
                .map(|c| c.plugin_id.as_str())
                .collect::<Vec<_>>(),
            ["a.targz", "c.targz"]
        );
        let route = resolve(
            "document-placeholder",
            Capability::Placeholder,
            &candidate_extensions("x.tar.gz"),
            &[],
            &snapshot,
            SourceKind::Local,
            None,
        );
        assert!(matches!(route, Route::Chooser(ref c) if c.len() == 2));
        let chosen = resolve(
            "document-placeholder",
            Capability::Placeholder,
            &candidate_extensions("x.tar.gz"),
            &[],
            &snapshot,
            SourceKind::Local,
            Some("c.targz"),
        );
        assert!(matches!(chosen, Route::Plugin(c) if c.plugin_id == "c.targz"));
        let by_mime = find_candidates(
            &[".bin".into()],
            &["Application/X-Thing; v=1".into()],
            &snapshot,
        );
        assert_eq!(by_mime.len(), 1);
        assert_eq!(
            candidate_extensions("Archive.TAR.GZ"),
            vec![".tar.gz", ".gz"]
        );
    }
}
