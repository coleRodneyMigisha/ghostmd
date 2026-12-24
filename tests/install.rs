//! `make install` / `uninstall` into a temporary prefix, and the default-app script
//! against a temporary config home. Nothing here touches the real home directory.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ghostmd-install-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn has(cmd: &str) -> bool {
    Command::new("sh").args(["-c", &format!("command -v {cmd}")]).output().map(|o| o.status.success()).unwrap_or(false)
}

fn make(prefix: &Path, target: &str) {
    let out = Command::new("make")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .arg(target)
        .arg(format!("PREFIX={}", prefix.display()))
        .arg("CARGO=true") // skip the build; use the binary cargo already made for this test
        .arg(format!("BINARY={}", env!("CARGO_BIN_EXE_ghostmd")))
        .output()
        .expect("make");
    assert!(out.status.success(), "make {target}: {}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

#[test]
fn install_and_uninstall_in_temp_prefix() {
    let prefix = tmp("prefix").join("with space");
    make(&prefix, "install");
    let bin = prefix.join("bin/ghostmd");
    let desktop = prefix.join("share/applications/dev.ghostmd.app.desktop");
    let icon = prefix.join("share/icons/hicolor/scalable/apps/ghostmd.svg");
    assert!(bin.is_file() && desktop.is_file() && icon.is_file());
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(fs::metadata(&bin).unwrap().permissions().mode() & 0o111, 0o111, "binary is executable");

    let text = fs::read_to_string(&desktop).unwrap();
    // the prefix contains a space, so the spec requires the path to be quoted
    assert!(text.contains(&format!("Exec=\"{}/bin/ghostmd\" %F", prefix.display())), "absolute Exec: {text}");
    assert!(text.contains("MimeType=text/markdown;text/x-markdown;"));
    assert!(text.contains("Icon=ghostmd") && text.contains("Categories=Utility;TextEditor;"));
    assert!(fs::read_to_string(&icon).unwrap().contains("<svg"));

    // the installed binary runs
    let v = Command::new(&bin).arg("--version").output().unwrap();
    assert!(v.status.success());
    assert!(String::from_utf8_lossy(&v.stdout).starts_with("ghostmd "));

    make(&prefix, "uninstall");
    assert!(!bin.exists() && !desktop.exists() && !icon.exists());
    fs::remove_dir_all(prefix.parent().unwrap()).unwrap();
}

#[test]
fn repo_desktop_file_is_valid() {
    if !has("desktop-file-validate") {
        eprintln!("desktop-file-validate not installed, skipping");
        return;
    }
    let out = Command::new("desktop-file-validate").arg(concat!(env!("CARGO_MANIFEST_DIR"), "/dev.ghostmd.app.desktop")).output().unwrap();
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

fn script(env_home: &Path, arg: &str) -> String {
    let out = Command::new("sh")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/mime-default.sh"))
        .arg(arg)
        .env("HOME", env_home)
        .env("XDG_CONFIG_HOME", env_home.join("config"))
        .env("XDG_STATE_HOME", env_home.join("state"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{arg}: {}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn set_and_unset_default_roundtrip() {
    if !has("xdg-mime") {
        eprintln!("xdg-mime not installed, skipping");
        return;
    }
    let home = tmp("home");
    fs::create_dir_all(home.join("config")).unwrap();
    let list = home.join("config/mimeapps.list");

    // a previous explicit default for one type, none for the other
    fs::write(&list, "[Default Applications]\ntext/x-markdown=other.desktop\ntext/html=keep.desktop\n").unwrap();
    script(&home, "set");
    let after = fs::read_to_string(&list).unwrap();
    assert!(after.contains("text/markdown=dev.ghostmd.app.desktop") && after.contains("text/x-markdown=dev.ghostmd.app.desktop"), "{after}");
    let state = fs::read_to_string(home.join("state/ghostmd/previous-defaults")).unwrap();
    assert!(state.contains("text/x-markdown=other.desktop"), "{state}");

    // a second `set` must not overwrite the record with ghostmd itself
    script(&home, "set");
    assert!(fs::read_to_string(home.join("state/ghostmd/previous-defaults")).unwrap().contains("other.desktop"));

    script(&home, "unset");
    let restored = fs::read_to_string(&list).unwrap();
    assert!(restored.contains("text/x-markdown=other.desktop"), "{restored}");
    assert!(!restored.contains("text/markdown=dev.ghostmd.app.desktop"), "{restored}");
    assert!(restored.contains("text/html=keep.desktop"), "unrelated entries untouched");
    assert!(!home.join("state/ghostmd/previous-defaults").exists());
    fs::remove_dir_all(&home).unwrap();
}

#[test]
fn unset_gives_back_what_was_there() {
    use std::os::unix::fs::PermissionsExt;
    if !has("xdg-mime") {
        eprintln!("xdg-mime not installed, skipping");
        return;
    }
    let home = tmp("linked");
    fs::create_dir_all(home.join("config")).unwrap();
    // a dotfile link, a spaced entry holding a list of two apps, a list in another section
    let real = home.join("dotfiles.list");
    fs::write(&real, "[Added Associations]\ntext/markdown=x.desktop;\n[Default Applications]\ntext/markdown = a.desktop;b.desktop;\ntext/html=keep.desktop\n").unwrap();
    let conf = home.join("config/mimeapps.list");
    std::os::unix::fs::symlink(&real, &conf).unwrap();
    script(&home, "set");
    script(&home, "set");
    fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
    script(&home, "unset");
    assert!(fs::symlink_metadata(&conf).unwrap().file_type().is_symlink(), "the link was replaced");
    assert_eq!(fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o600);
    let after = fs::read_to_string(&real).unwrap();
    assert!(!after.contains("ghostmd"), "{after}");
    for keep in ["text/markdown=a.desktop;b.desktop;", "text/markdown=x.desktop;", "text/html=keep.desktop"] {
        assert!(after.contains(keep), "{keep}: {after}");
    }

    // a choice made after the first "set" is the one that comes back
    fs::write(&real, "").unwrap();
    script(&home, "set");
    fs::write(&real, "[Default Applications]\ntext/markdown=c.desktop\n").unwrap();
    script(&home, "set");
    script(&home, "unset");
    let after = fs::read_to_string(&real).unwrap();
    assert!(after.contains("text/markdown=c.desktop") && !after.contains("ghostmd"), "{after}");
    fs::remove_dir_all(&home).unwrap();
}
