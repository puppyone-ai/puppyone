use super::*;

/// A project with a wide folder open (`node_modules`-like) and a few
/// nested ones: what one watcher burst costs the foreground.
/// `cargo test --release -p po-contracts --features perf-bench model::perf_bench_tests::tree_refresh_cost -- --nocapture`
#[test]
fn tree_refresh_cost() {
    let entries = |base: &Path, count: usize| -> Vec<Node> {
        (0..count)
            .map(|i| {
                let name = if i % 3 == 0 {
                    format!("package-{i}")
                } else {
                    format!("file-{}.{}", i / 2, if i % 2 == 0 { "md" } else { "js" })
                };
                Node {
                    path: base.join(&name),
                    folder: i % 3 == 0,
                    name,
                    ..Default::default()
                }
            })
            .collect()
    };
    let mut tree = Tree {
        visibility: Visibility {
            show_hidden: false,
            patterns: DEFAULT_EXCLUDE_PATTERNS.map(String::from).to_vec(),
        },
        ..Tree::new()
    };
    tree.roots = entries(Path::new(""), 40);
    tree.roots.push(Node {
        name: "node_modules".into(),
        path: "node_modules".into(),
        folder: true,
        ..Default::default()
    });
    tree.rebuild();
    let wide = PathBuf::from("node_modules");
    tree.attach_children(&wide, entries(&wide, MAX_DIRECTORY_ENTRIES));
    let nested: Vec<PathBuf> = (0..30)
        .map(|i| wide.join(format!("package-{}", i * 3)))
        .collect();
    for path in &nested {
        tree.attach_children(path, entries(path, 200));
    }
    let listings: Vec<(PathBuf, Vec<Node>)> = tree
        .loaded_folders()
        .into_iter()
        .map(|path| {
            let count = match path.as_os_str().len() {
                0 => 40,
                _ if path == wide => MAX_DIRECTORY_ENTRIES,
                _ => 200,
            };
            let mut nodes = entries(&path, count);
            if path.as_os_str().is_empty() {
                nodes.push(Node {
                    name: "node_modules".into(),
                    path: wide.clone(),
                    folder: true,
                    ..Default::default()
                });
            }
            (path, nodes)
        })
        .collect();
    let started = std::time::Instant::now();
    tree.rebuild();
    let rebuild = started.elapsed();
    let started = std::time::Instant::now();
    tree.refresh_folders(listings, vec![]);
    let refresh = started.elapsed();
    println!(
        "rows {} · rebuild {rebuild:?} · refresh of {} folders {refresh:?}",
        tree.rows.len(),
        nested.len() + 2
    );
}
