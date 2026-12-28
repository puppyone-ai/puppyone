use super::*;
use std::fs;

#[test]
fn app_install_and_upgrade_preserve_the_profile_and_resolve_one_command() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("Mary's $files");
    let bin = home.join("Applications/PuppyOne.app/Contents/MacOS");
    fs::create_dir_all(&bin).unwrap();
    let exe = bin.join("puppy-one-rust");
    std::os::unix::fs::symlink("/usr/bin/true", bin.join("puppyone")).unwrap();
    for (shell, profile) in [("/bin/zsh", ".zshrc"), ("/bin/bash", ".profile")] {
        let path = home.join(profile);
        fs::write(&path, "# existing no newline").unwrap();
        for _ in 0..2 {
            install(&home, &exe, shell, Channel::Stable).unwrap();
        }
        let body = fs::read_to_string(&path).unwrap();
        assert!(body.starts_with("# existing no newline\n"));
        assert_eq!(body.matches("# PuppyOne CLI (").count(), 1);
        let out = std::process::Command::new(shell)
            .args([
                "-c",
                r#". "$1"; . "$1"; command -v puppyone; printf '%s' "$PATH""#,
                "sh",
            ])
            .arg(path)
            .env_clear()
            .env("HOME", &home)
            .env("PATH", "/usr/bin:/bin")
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            format!("{0}/puppyone\n/usr/bin:/bin:{0}", bin.display())
        );
    }
}

#[test]
fn skips_mounted_bundles_dev_builds_and_symlink_profiles() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let exe = home.join("Applications/PuppyOne.app/Contents/MacOS/puppy-one-rust");
    fs::create_dir_all(exe.parent().unwrap()).unwrap();
    let cli = exe.with_file_name("puppyone");
    fs::write(&cli, "original").unwrap();
    install(home, &exe, "zsh", Channel::Dev).unwrap();
    install(Path::new("/Users/other"), &exe, "zsh", Channel::Stable).unwrap();
    std::os::unix::fs::symlink(&cli, home.join(".zshrc")).unwrap();
    assert!(install(home, &exe, "zsh", Channel::Stable).is_err());
    assert_eq!(fs::read_to_string(cli).unwrap(), "original");
}
