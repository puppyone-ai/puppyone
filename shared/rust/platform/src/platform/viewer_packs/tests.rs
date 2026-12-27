use super::*;
use core::prelude::v1::test;
use flate2::{Compression, write::GzEncoder};

fn make_tar_gz(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
    {
        let mut tar = tar::Builder::new(&mut gz);
        for (path, data) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            tar.append_data(&mut header, path, *data).unwrap();
        }
        tar.finish().unwrap();
    }
    gz.finish().unwrap()
}

#[path = "../../../../../../tests/regression/release/integration/po_platform/viewer_packs/tests.rs"]
mod integration_tests;

#[cfg(feature = "native-probes")]
#[path = "../../../../../../tests/regression/release/native/po_platform/viewer_packs/tests.rs"]
mod e2e_native_tests;
