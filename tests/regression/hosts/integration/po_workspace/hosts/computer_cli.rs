use super::*;
use crate::workspace::hosts::testing::{FOLDER, fake};

#[tokio::test]
async fn only_the_selected_alias_and_current_turn_can_execute() {
    let root = tempfile::tempdir().unwrap();
    let cloud = fake(root.path().to_owned());
    let hosts = Hosts::new(cloud.clone());
    let device = hosts.catalog().await.unwrap().remove(0);
    let target = Target::resolve(&device, FOLDER).unwrap();
    let lease = Lease::open(hosts, target, "CNM".into()).await.unwrap();
    let dir = Path::new(&lease.reference.executable)
        .parent()
        .unwrap()
        .to_owned();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        invoke(&dir, &["list".into()], &mut out, &mut err)
            .await
            .unwrap(),
        0
    );
    assert_eq!(out, b"CNM\n");
    let mut args = ["exec", "other", "--", "echo", "ok"].map(str::to_owned);
    assert_eq!(invoke(&dir, &args, &mut out, &mut err).await.unwrap(), 2);
    assert!(cloud.tunnels.lock().unwrap().is_empty());
    args[1] = "CNM".into();
    #[cfg(unix)]
    {
        assert_eq!(invoke(&dir, &args, &mut out, &mut err).await.unwrap(), 0);
        assert_eq!(out, b"CNM\nok\n");
    }
    drop(lease);
    assert!(invoke(&dir, &args, &mut out, &mut err).await.is_err());
}
