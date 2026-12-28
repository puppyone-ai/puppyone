//! AST source spans for coverage, test-layer layout, and acceptance review.
//! Never infer production coverage or test boundaries from regex removal of
//! inline test bodies.
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
};
use syn::{
    Attribute, Meta, UseTree,
    spanned::Spanned,
    visit::{self, Visit},
};

fn is_verification_feature(name: &str) -> bool {
    matches!(
        name,
        "test-support"
            | "dev-capture"
            | "native-probes"
            | "live-tests"
            | "perf-bench"
            | "perf-fuzz"
    )
}

fn test_cfg(meta: &Meta) -> bool {
    match meta {
        Meta::Path(path) => path.is_ident("test"),
        Meta::NameValue(value) => {
            value.path.is_ident("feature")
                && matches!(&value.value, syn::Expr::Lit(lit) if matches!(&lit.lit, syn::Lit::Str(s) if is_verification_feature(s.value().as_str())))
        }
        Meta::List(list) if list.path.is_ident("cfg") || list.path.is_ident("any") => list
            .parse_args_with(syn::punctuated::Punctuated::<Meta, syn::Token![,]>::parse_terminated)
            .is_ok_and(|args| !args.is_empty() && args.iter().all(test_cfg)),
        Meta::List(list) if list.path.is_ident("all") => list
            .parse_args_with(syn::punctuated::Punctuated::<Meta, syn::Token![,]>::parse_terminated)
            .is_ok_and(|args| args.iter().any(test_cfg)),
        _ => false,
    }
}

fn collect_cfg_features(meta: &Meta, out: &mut BTreeSet<String>) {
    match meta {
        Meta::NameValue(value) if value.path.is_ident("feature") => {
            if let syn::Expr::Lit(lit) = &value.value
                && let syn::Lit::Str(s) = &lit.lit
            {
                out.insert(s.value());
            }
        }
        Meta::List(list)
            if list.path.is_ident("cfg")
                || list.path.is_ident("all")
                || list.path.is_ident("any") =>
        {
            if let Ok(args) = list.parse_args_with(
                syn::punctuated::Punctuated::<Meta, syn::Token![,]>::parse_terminated,
            ) {
                for arg in args {
                    collect_cfg_features(&arg, out);
                }
            }
        }
        _ => {}
    }
}

fn attrs_features(attrs: &[Attribute]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for attr in attrs {
        if attr.path().is_ident("cfg") {
            collect_cfg_features(&attr.meta, &mut out);
        }
    }
    out
}

fn test_attr_kind(attrs: &[Attribute]) -> Option<String> {
    for attr in attrs {
        if attr
            .path()
            .segments
            .last()
            .is_some_and(|s| s.ident == "test")
        {
            let joined = attr
                .path()
                .segments
                .iter()
                .map(|s| s.ident.to_string())
                .collect::<Vec<_>>()
                .join("::");
            return Some(joined);
        }
    }
    None
}

fn test_attribute(attrs: &[Attribute]) -> bool {
    test_attr_kind(attrs).is_some()
}

fn is_ignored(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| attr.path().is_ident("ignore"))
}

fn test_only(attrs: &[Attribute]) -> bool {
    test_attribute(attrs) || attrs.iter().any(|attr| test_cfg(&attr.meta))
}

fn classify_path_segments(segments: &[String], signals: &mut BTreeSet<String>) {
    let joined = segments.join("::");
    let last = segments.last().map(String::as_str).unwrap_or("");
    let first = segments.first().map(String::as_str).unwrap_or("");

    if matches!(
        last,
        "TestAppContext" | "VisualTestContext" | "TestWindowHandle"
    ) {
        signals.insert("gpui_test".into());
    }
    if first == "tempfile"
        || first == "cap_std"
        || first == "rusqlite"
        || matches!(last, "TempDir" | "NamedTempFile" | "tempdir")
        || joined.contains("std::fs")
        || joined.contains("tokio::fs")
        || joined.contains("cap_std::")
        || joined.contains("rusqlite::")
    {
        signals.insert("fs_io".into());
    }
    if first == "portable_pty"
        || joined.contains("std::process::Command")
        || joined.contains("tokio::process::Command")
        || joined.contains("process::Command")
        || joined.contains("portable_pty::")
        || joined.contains("native_pty_system")
    {
        signals.insert("process".into());
    }
    let is_reqwest_pure_type = first == "reqwest"
        && segments
            .get(1)
            .is_some_and(|s| matches!(s.as_str(), "Method" | "StatusCode" | "Version" | "header"));
    if (first == "reqwest" && !is_reqwest_pure_type)
        || first == "russh"
        || first == "tokio_tungstenite"
        || first == "webrtc"
        || matches!(last, "TcpListener" | "UdpSocket" | "TcpStream")
        || joined.contains("std::net::")
        || joined.contains("tokio::net::")
        || (joined.contains("reqwest::") && !is_reqwest_pure_type)
        || joined.contains("russh::")
        || joined.contains("tokio_tungstenite::")
        || joined.contains("webrtc::")
    {
        signals.insert("network".into());
    }
    if first == "pdfium_render"
        || first == "webview2_com"
        || matches!(last, "Pdfium" | "WebViewBuilder" | "WebView")
        || joined.contains("wry::WebView")
        || joined.contains("pdfium_render::")
    {
        signals.insert("native_engine".into());
    }
}

fn walk_use_tree(prefix: &mut Vec<String>, tree: &UseTree, signals: &mut BTreeSet<String>) {
    match tree {
        UseTree::Path(path) => {
            prefix.push(path.ident.to_string());
            walk_use_tree(prefix, &path.tree, signals);
            prefix.pop();
        }
        UseTree::Name(name) => {
            prefix.push(name.ident.to_string());
            classify_path_segments(prefix, signals);
            prefix.pop();
        }
        UseTree::Rename(rename) => {
            prefix.push(rename.ident.to_string());
            classify_path_segments(prefix, signals);
            prefix.pop();
        }
        UseTree::Glob(_) => {
            classify_path_segments(prefix, signals);
        }
        UseTree::Group(group) => {
            for item in &group.items {
                walk_use_tree(prefix, item, signals);
            }
        }
    }
}

#[derive(Default)]
struct SignalCollector {
    signals: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for SignalCollector {
    fn visit_item_use(&mut self, node: &'ast syn::ItemUse) {
        let mut prefix = Vec::new();
        walk_use_tree(&mut prefix, &node.tree, &mut self.signals);
        visit::visit_item_use(self, node);
    }

    fn visit_path(&mut self, node: &'ast syn::Path) {
        let segments: Vec<String> = node.segments.iter().map(|s| s.ident.to_string()).collect();
        classify_path_segments(&segments, &mut self.signals);
        visit::visit_path(self, node);
    }
}

struct ModuleEdge {
    candidates: Vec<PathBuf>,
    excluded: bool,
    mod_name: String,
    mod_names: Vec<String>,
    features: Vec<String>,
}

#[derive(Default)]
struct Index {
    excluded: Vec<Value>,
    tests: Vec<Value>,
    depth: usize,
    explicit_base: PathBuf,
    implicit_base: PathBuf,
    module_stack: Vec<String>,
    feature_stack: Vec<BTreeSet<String>>,
    /// Direct `use` signals scoped to each enclosing module block.
    use_signal_stack: Vec<BTreeSet<String>>,
    modules: Vec<ModuleEdge>,
    client_references: Vec<Value>,
    pushes: Vec<Value>,
    push_bindings: Vec<Value>,
}

fn explicit_path_attr(attrs: &[Attribute]) -> Option<PathBuf> {
    attrs.iter().find_map(|attr| match &attr.meta {
        Meta::NameValue(value) if value.path.is_ident("path") => match &value.value {
            syn::Expr::Lit(lit) => match &lit.lit {
                syn::Lit::Str(path) => Some(PathBuf::from(path.value())),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    })
}

// Keep expressions structural: an added flag/refspec or a different dynamic
// argument cannot disappear behind whitespace or a source-text regex.
fn argument(expr: &syn::Expr) -> Value {
    match expr {
        syn::Expr::Lit(lit) => match &lit.lit {
            syn::Lit::Str(text) => json!(text.value()),
            _ => json!({"dynamic": true}),
        },
        syn::Expr::Reference(reference) => json!({"borrow": argument(&reference.expr)}),
        syn::Expr::Path(path) => {
            json!({"path": path.path.segments.iter().map(|s| s.ident.to_string()).collect::<Vec<_>>().join("::")})
        }
        syn::Expr::Macro(mac) => {
            json!({"macro": mac.mac.path.segments.last().unwrap().ident.to_string(), "tokens": mac.mac.tokens.to_string()})
        }
        _ => json!({"dynamic": true}),
    }
}

impl Index {
    fn exclude(&mut self, node: &impl Spanned, reason: &str) {
        let span = node.span();
        self.excluded
            .push(json!({"start":span.start().line,"end":span.end().line,"reason":reason}));
    }

    fn push_array<'a>(&mut self, line: usize, args: impl Iterator<Item = &'a syn::Expr>) {
        let args: Vec<_> = args.map(argument).collect();
        if args.iter().take(4).any(|v| v == "push") && !args.iter().any(|v| v == "stash") {
            self.pushes.push(json!({"line":line,"args":args}));
        }
    }

    fn current_features(&self, extra: &BTreeSet<String>) -> Vec<String> {
        let mut all = BTreeSet::new();
        for frame in &self.feature_stack {
            all.extend(frame.iter().cloned());
        }
        all.extend(extra.iter().cloned());
        all.into_iter().collect()
    }

    fn current_use_signals(&self) -> BTreeSet<String> {
        let mut all = BTreeSet::new();
        for frame in &self.use_signal_stack {
            all.extend(frame.iter().cloned());
        }
        all
    }
}

impl<'ast> Visit<'ast> for Index {
    // Record actual Rust names, including grouped and renamed imports.
    // The consumer applies exemptions for verified fixtures and entry points.
    fn visit_ident(&mut self, ident: &'ast proc_macro2::Ident) {
        let symbol = ident.to_string();
        let symbol = symbol.strip_prefix("r#").unwrap_or(&symbol);
        if matches!(
            symbol,
            "ApiRequest"
                | "po_transport"
                | "po_server_runtime"
                | "po_server_screen"
                | "puppyone_server"
                | "request_scoped"
                | "request_scoped_with_headers"
                | "server_tunnel"
                | "server_tunnel_with_headers"
        ) {
            self.client_references
                .push(json!({"line":ident.span().start().line, "name":symbol}));
        }
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        // Other UI request() helpers take a boolean or no arguments.
        if call.method == "request"
            && call.args.len() == 2
            && matches!(call.args.first(), Some(syn::Expr::Reference(_)))
        {
            self.client_references
                .push(json!({"line":call.method.span().start().line, "name":"request"}));
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_file(&mut self, node: &'ast syn::File) {
        let file_feats = attrs_features(&node.attrs);
        self.feature_stack.push(file_feats);
        let mut top_uses = BTreeSet::new();
        for item in &node.items {
            if let syn::Item::Use(u) = item {
                let mut prefix = Vec::new();
                walk_use_tree(&mut prefix, &u.tree, &mut top_uses);
            }
        }
        self.use_signal_stack.push(top_uses);
        visit::visit_file(self, node);
        self.use_signal_stack.pop();
        self.feature_stack.pop();
    }

    fn visit_expr_array(&mut self, node: &'ast syn::ExprArray) {
        self.push_array(node.span().start().line, node.elems.iter());
        visit::visit_expr_array(self, node);
    }

    fn visit_expr_macro(&mut self, node: &'ast syn::ExprMacro) {
        if node.mac.path.is_ident("vec") {
            use syn::parse::Parser;
            let parser = syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated;
            if let Ok(args) = parser.parse2(node.mac.tokens.clone()) {
                self.push_array(node.span().start().line, args.iter());
            } else if node.mac.tokens.to_string().contains("\"push\"") {
                self.pushes.push(json!({"line":node.span().start().line,"args":[{"unreviewedMacro":node.mac.tokens.to_string()}]}));
            }
        }
        visit::visit_expr_macro(self, node);
    }

    fn visit_local(&mut self, node: &'ast syn::Local) {
        if let syn::Pat::Ident(name) = &node.pat
            && matches!(name.ident.to_string().as_str(), "lease" | "refspec")
            && let Some(init) = &node.init
        {
            self.push_bindings.push(json!({"line":node.span().start().line,"name":name.ident.to_string(),"value":argument(&init.expr)}));
        }
        visit::visit_local(self, node);
    }

    fn visit_item_const(&mut self, node: &'ast syn::ItemConst) {
        if node.ident == "DESTINATION_REF" {
            self.push_bindings.push(json!({"line":node.span().start().line,"name":node.ident.to_string(),"value":argument(&node.expr)}));
        }
        visit::visit_item_const(self, node);
    }

    fn visit_item_impl(&mut self, node: &'ast syn::ItemImpl) {
        let excluded = test_only(&node.attrs);
        if excluded {
            self.exclude(node, "test support implementation");
            self.depth += 1;
        }
        visit::visit_item_impl(self, node);
        if excluded {
            self.depth -= 1;
        }
    }

    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        let excluded = test_only(&node.attrs);
        let mod_feats = attrs_features(&node.attrs);
        let explicit = explicit_path_attr(&node.attrs);
        let mod_name = node.ident.to_string();
        if excluded {
            self.exclude(node, "test module");
            self.depth += 1;
        }
        if node.content.is_none() {
            let mut mod_names = self.module_stack.clone();
            mod_names.push(mod_name.clone());
            let features = self.current_features(&mod_feats);
            let candidates = if let Some(rel) = explicit.as_ref() {
                vec![self.explicit_base.join(rel)]
            } else {
                vec![
                    self.implicit_base.join(&mod_name).with_extension("rs"),
                    self.implicit_base.join(&mod_name).join("mod.rs"),
                ]
            };
            self.modules.push(ModuleEdge {
                candidates,
                excluded: self.depth > 0,
                mod_name: mod_name.clone(),
                mod_names,
                features,
            });
        }
        let prev_explicit = self.explicit_base.clone();
        let prev_implicit = self.implicit_base.clone();
        if node.content.is_some() {
            let next_dir = if let Some(rel) = explicit {
                self.explicit_base.join(rel)
            } else {
                self.implicit_base.join(&mod_name)
            };
            self.explicit_base = next_dir.clone();
            self.implicit_base = next_dir;
        }
        self.module_stack.push(mod_name);
        self.feature_stack.push(mod_feats);
        let mut mod_uses = BTreeSet::new();
        if let Some((_, items)) = &node.content {
            for item in items {
                if let syn::Item::Use(u) = item {
                    let mut prefix = Vec::new();
                    walk_use_tree(&mut prefix, &u.tree, &mut mod_uses);
                }
            }
        }
        self.use_signal_stack.push(mod_uses);
        visit::visit_item_mod(self, node);
        self.use_signal_stack.pop();
        self.feature_stack.pop();
        self.module_stack.pop();
        self.explicit_base = prev_explicit;
        self.implicit_base = prev_implicit;
        if excluded {
            self.depth -= 1;
        }
    }

    fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
        if let Some(attr) = test_attr_kind(&node.attrs) {
            let fn_feats = attrs_features(&node.attrs);
            let features = self.current_features(&fn_feats);
            let mut collector = SignalCollector::default();
            collector.visit_item_fn(node);
            // Include scoped `use` signals from enclosing test modules only
            // (avoid attributing production top-level `use std::fs` to a pure
            // inline `#[cfg(test)] mod unit_tests` unless imported inside it).
            if self.module_stack.is_empty() {
                collector.signals.extend(self.current_use_signals());
            } else if let Some(inner_uses) = self.use_signal_stack.last() {
                collector.signals.extend(inner_uses.iter().cloned());
            }
            if attr == "gpui::test" {
                collector.signals.insert("gpui_test".into());
            }
            let signals: Vec<String> = collector.signals.into_iter().collect();
            self.tests.push(json!({
                "name": node.sig.ident.to_string(),
                "start": node.span().start().line,
                "end": node.span().end().line,
                "modulePath": self.module_stack,
                "attr": attr,
                "ignored": is_ignored(&node.attrs),
                "features": features,
                "signals": signals,
            }));
        }
        if self.depth == 0 && test_only(&node.attrs) {
            self.exclude(node, "test function");
        }
        visit::visit_item_fn(self, node);
    }

    fn visit_impl_item_fn(&mut self, node: &'ast syn::ImplItemFn) {
        if self.depth == 0 && test_only(&node.attrs) {
            self.exclude(node, "test support method");
        }
        visit::visit_impl_item_fn(self, node);
    }
}

fn walk(root: &Path, directory: &Path, files: &mut Vec<Value>) {
    if !directory.exists() {
        return;
    }
    let mut children = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    children.sort();
    for path in children {
        if path.is_dir() {
            walk(root, &path, files);
            continue;
        }
        if path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
        let syntax =
            syn::parse_file(&text).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let name = path.file_stem().unwrap().to_string_lossy();
        let file_dir = path.parent().unwrap().to_path_buf();
        let module_root = if matches!(name.as_ref(), "mod" | "main" | "lib") {
            file_dir.clone()
        } else {
            path.with_extension("")
        };
        let mut index = Index {
            explicit_base: file_dir,
            implicit_base: module_root,
            ..Default::default()
        };
        index.visit_file(&syntax);
        let modules = index
            .modules
            .iter()
            .flat_map(|edge| {
                let mod_name = edge.mod_name.clone();
                let mod_names = edge.mod_names.clone();
                let features = edge.features.clone();
                let excluded = edge.excluded;
                edge.candidates
                    .iter()
                    .filter(|p| p.is_file())
                    .map(move |p| {
                        json!({
                            "path": p
                                .canonicalize()
                                .unwrap()
                                .strip_prefix(root)
                                .unwrap()
                                .to_str()
                                .unwrap()
                                .replace('\\', "/"),
                            "excluded": excluded,
                            "modName": mod_name,
                            "modNames": mod_names,
                            "features": features,
                        })
                    })
            })
            .collect::<Vec<_>>();
        let dedicated = path.components().any(|part| part.as_os_str() == "tests")
            || matches!(
                name.as_ref(),
                "tests" | "testing" | "live_tests" | "tests_support" | "bench"
            )
            || name.ends_with("_tests")
            || name.starts_with("tests_");
        if dedicated {
            index.excluded.push(
                json!({"start":1,"end":text.lines().count(),"reason":"dedicated test source"}),
            );
        }
        // Collect module-level signals for dedicated test files (e.g. helper fns
        // inside a `*_tests.rs` file that create TempDir or TcpListener and are
        // called by test functions in the same file).
        let file_signals: Vec<String> = if dedicated {
            let mut sc = SignalCollector::default();
            sc.visit_file(&syntax);
            sc.signals.into_iter().collect()
        } else {
            Vec::new()
        };
        files.push(json!({
            "path": path
                .strip_prefix(root)
                .unwrap()
                .to_str()
                .unwrap()
                .replace('\\', "/"),
            "lines": text.lines().count(),
            "excluded": index.excluded,
            "tests": index.tests,
            "modules": modules,
            "verificationOnly": dedicated,
            "fileSignals": file_signals,
            "clientReferences": index.client_references,
            "pushes": index.pushes,
            "pushBindings": index.push_bindings,
        }));
    }
}

fn main() {
    let root = env::args().nth(1).expect("source root");
    let root = Path::new(&root).canonicalize().unwrap();
    let mut files = Vec::new();
    // Desktop crates also compile Rust modules from styles/ via #[path].
    // src/ and crates/ are the old one-tree layout.
    for directory in [
        "cli/native",
        "desktop",
        "styles",
        "client",
        "shared/rust",
        "agent",
        "server",
        "mobile/bridge",
        "mobile/bindgen",
        "src",
        "crates",
        "tests",
    ] {
        walk(&root, &root.join(directory), &mut files);
    }
    loop {
        let mut excluded = std::collections::HashSet::new();
        for file in &files {
            for module in file["modules"].as_array().unwrap() {
                if file["verificationOnly"] == true || module["excluded"] == true {
                    excluded.insert(module["path"].as_str().unwrap().to_owned());
                }
            }
        }
        let mut changed = false;
        for file in &mut files {
            if file["verificationOnly"] != true && excluded.contains(file["path"].as_str().unwrap())
            {
                file["verificationOnly"] = json!(true);
                let end = file["lines"].clone();
                file["excluded"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"start":1,"end":end,"reason":"test or development-only module"}));
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({"files":files})).unwrap()
    );
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn client_inventory_distinguishes_actual_calls_from_text_and_unrelated_helpers() {
        let syntax = syn::parse_file(
            r#"
            // ApiRequest and po_transport are only documentation here.
            use library::{other, ApiRequest as Wire};
            fn production() {
                let _ = "po_server_runtime";
                view.request(false, cx);
                broker.request(&binding, &request);
                broker.request_scoped(&binding, &request, &cancel);
                po_server_runtime::example();
            }
        "#,
        )
        .unwrap();
        let mut index = Index::default();
        index.visit_file(&syntax);
        let names: Vec<_> = index
            .client_references
            .iter()
            .map(|item| item["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "ApiRequest",
                "request",
                "request_scoped",
                "po_server_runtime"
            ]
        );
    }

    #[test]
    fn push_inventory_uses_syntax_and_retains_flags_refs_and_test_spans() {
        let source = r#"
fn send() {
    // ["push", "--force"] is a comment, not a command.
    let explanation = "[\"push\", \"--force\"]";
    call(&["push", "--force", "+HEAD:main"]);
    let lease = format!("--force-with-lease={DESTINATION_REF}:");
    let refspec = format!("{}:{DESTINATION_REF}", oid);
    let args = vec!["-c", config, "push", &lease, &refspec];
    call(&["stash", "push"]);
}
#[test]
fn fixture() { call(&["push", "--force"]); }
"#;
        let mut index = Index::default();
        index.visit_file(&syn::parse_file(source).unwrap());
        assert_eq!(index.pushes.len(), 3);
        assert_eq!(
            index.pushes[0]["args"],
            json!(["push", "--force", "+HEAD:main"])
        );
        assert_eq!(index.pushes[1]["args"][2], "push");
        assert_eq!(index.push_bindings.len(), 2);
        assert!(
            index
                .excluded
                .iter()
                .any(|span| span["start"].as_u64().unwrap()
                    <= index.pushes[2]["line"].as_u64().unwrap()
                    && span["end"].as_u64().unwrap() >= index.pushes[2]["line"].as_u64().unwrap())
        );
    }

    #[test]
    fn cfg_logic_does_not_exclude_production_enabled_alternatives() {
        for (source, expected) in [
            ("cfg(test)", true),
            ("cfg(any(test, feature = \"test-support\"))", true),
            ("cfg(any(test, unix))", false),
            ("cfg(all(test, unix))", true),
            ("cfg(not(test))", false),
            ("cfg(feature = \"dev-capture\")", true),
            ("cfg(feature = \"native-probes\")", true),
            ("cfg(feature = \"live-tests\")", true),
            ("cfg(feature = \"perf-bench\")", true),
            ("cfg(feature = \"perf-fuzz\")", true),
        ] {
            assert_eq!(
                test_cfg(&syn::parse_str::<Meta>(source).unwrap()),
                expected,
                "{source}"
            );
        }
    }

    #[test]
    fn nested_test_modules_and_gpui_tests_have_real_source_spans() {
        let source = "fn production() { let _ = \"#[cfg(test)] mod fake {}\"; }\n#[cfg(test)]\nmod component_tests {\n #[gpui::test]\n fn behavior() {}\n}\n";
        let mut index = Index::default();
        index.visit_file(&syn::parse_file(source).unwrap());
        assert_eq!(
            index.excluded,
            vec![json!({"start":2,"end":6,"reason":"test module"})]
        );
        assert_eq!(index.tests.len(), 1);
        assert_eq!(index.tests[0]["name"], "behavior");
        assert_eq!(index.tests[0]["modulePath"], json!(["component_tests"]));
        assert_eq!(index.tests[0]["attr"], "gpui::test");
        assert_eq!(index.tests[0]["ignored"], false);
        assert_eq!(index.tests[0]["signals"], json!(["gpui_test"]));
    }

    #[test]
    fn extracts_features_ignored_and_ast_signals_without_comment_false_positives() {
        let source = r#"
use std::fs;
fn prod() { let _ = fs::read_to_string("a"); }

#[cfg(test)]
mod unit_tests {
    // std::fs::write and TcpListener in a comment are NOT signals!
    #[test]
    fn pure_rule() {
        let s = "Command::new(\"git\")";
        assert!(!s.is_empty());
    }
}

#[cfg(all(test, feature = "native-probes"))]
mod e2e_native_tests {
    use std::process::Command;
    #[test]
    #[ignore = "old style"]
    fn probe() {
        let _ = Command::new("echo");
    }
}
"#;
        let mut index = Index::default();
        index.visit_file(&syn::parse_file(source).unwrap());
        assert_eq!(index.tests.len(), 2);
        assert_eq!(index.tests[0]["name"], "pure_rule");
        assert_eq!(index.tests[0]["signals"], json!([]));
        assert_eq!(index.tests[0]["ignored"], false);
        assert_eq!(index.tests[1]["name"], "probe");
        assert_eq!(index.tests[1]["modulePath"], json!(["e2e_native_tests"]));
        assert_eq!(index.tests[1]["features"], json!(["native-probes"]));
        assert_eq!(index.tests[1]["ignored"], true);
        assert_eq!(index.tests[1]["signals"], json!(["process"]));
    }

    #[test]
    fn resolves_inline_path_modules_and_preserves_ancestor_mod_names() {
        let source = r#"
#[cfg(test)]
#[path = "git"]
mod integration_tests {
    mod status_tests;
}

#[cfg(test)]
#[path = "."]
mod unit_tests {
    #[path = "git_tests.rs"]
    mod git_tests;
}
"#;
        let mut index = Index {
            explicit_base: PathBuf::from("src/platform"),
            implicit_base: PathBuf::from("src/platform/git"),
            ..Default::default()
        };
        index.visit_file(&syn::parse_file(source).unwrap());
        assert_eq!(index.modules.len(), 2);
        assert_eq!(
            index.modules[0].candidates,
            vec![
                PathBuf::from("src/platform/git/status_tests.rs"),
                PathBuf::from("src/platform/git/status_tests/mod.rs"),
            ]
        );
        assert_eq!(
            index.modules[0].mod_names,
            vec!["integration_tests", "status_tests"]
        );
        assert!(index.modules[0].excluded);
        assert_eq!(
            index.modules[1].candidates,
            vec![PathBuf::from("src/platform/./git_tests.rs")]
        );
        assert_eq!(index.modules[1].mod_names, vec!["unit_tests", "git_tests"]);
        assert!(index.modules[1].excluded);
    }

    #[test]
    fn pure_reqwest_http_value_types_do_not_trigger_network_signal() {
        let source = r#"
#[cfg(test)]
mod unit_tests {
    use reqwest::Method;
    #[test]
    fn checks_method() {
        let _ = Method::GET;
    }
}

#[cfg(test)]
mod integration_tests {
    use reqwest::Client;
    #[test]
    fn uses_client() {
        let _ = Client::new();
    }
}
"#;
        let mut index = Index::default();
        index.visit_file(&syn::parse_file(source).unwrap());
        assert_eq!(index.tests[0]["signals"], json!([]));
        assert_eq!(index.tests[1]["signals"], json!(["network"]));
    }
}
