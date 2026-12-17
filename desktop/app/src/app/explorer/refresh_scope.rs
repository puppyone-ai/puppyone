//! `planExplorerRefresh`: refresh a loaded folder itself and its nearest
//! loaded ancestor. An unopened subtree reads fresh bytes when expanded.
use crate::workspace::contracts::RelativePath;
use std::path::PathBuf;

pub(super) fn folders(loaded: &[PathBuf], changed: Option<&[RelativePath]>) -> Vec<PathBuf> {
    let Some(changed) = changed else {
        return loaded.to_vec();
    };
    let mut result = Vec::new();
    for path in changed {
        if loaded.iter().any(|p| p == path.as_path()) {
            result.push(path.as_path().into());
        }
        let mut ancestor = path.as_path().parent();
        while let Some(path) = ancestor {
            if loaded.iter().any(|p| p == path) {
                result.push(path.into());
                break;
            }
            ancestor = path.parent();
        }
    }
    result.sort();
    result.dedup();
    result
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workspace/unit/po_app/app/explorer/refresh_scope.rs"]
mod unit_tests;
