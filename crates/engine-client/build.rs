mod build_icon;

fn main() {
    // Source archives may inject an identity; never mistake a runtime checkout
    // or a machine's installed git for the version of this executable.
    println!("cargo:rerun-if-env-changed=SPACEWARS_BUILD_REVISION");
    let manifest_dir =
        std::env::var_os("CARGO_MANIFEST_DIR").expect("Cargo sets CARGO_MANIFEST_DIR");
    let manifest_path = std::path::PathBuf::from(&manifest_dir);
    let root = manifest_path.join("../..");
    let git = |args: &[&str]| {
        // An archive inside another checkout must not inherit its identity.
        if !root.join(".git").exists() {
            return None;
        }
        std::process::Command::new("git")
            .args(args)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .current_dir(&root)
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| String::from_utf8(output.stdout).ok())
            .map(|text| text.trim().to_owned())
    };
    // Resolve these via git as .git can be a worktree indirection file. Watch
    // refs recursively: advancing a packed branch creates a loose ref without
    // necessarily changing HEAD, the index, or packed-refs. This also covers
    // newly created nested branch/tag paths without watching all Git objects.
    for path in ["HEAD", "index", "packed-refs", "refs"] {
        if let Some(path) = git(&["rev-parse", "--git-path", path]) {
            watch_existing(root.join(path));
        }
    }
    if let Some(reference) = git(&["symbolic-ref", "-q", "HEAD"])
        && let Some(path) = git(&["rev-parse", "--git-path", &reference])
    {
        watch_existing(root.join(path));
    }
    // Track source edits too, so a clean build followed by an unstaged edit is
    // not accidentally labelled as a clean commit. Keep the normal root-level
    // target/data directories out of this conservative source-root watch list.
    for path in ["Cargo.toml", "Cargo.lock", "crates", "scenarios", "vendor"] {
        watch_existing(root.join(path));
    }
    let revision = std::env::var("SPACEWARS_BUILD_REVISION")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            // `describe --dirty` refreshes the index that this script watches,
            // invalidating its own build. Read the identity and status without
            // rewriting Git metadata instead.
            let revision = git(&["describe", "--always", "--abbrev=12"])?;
            let status = git(&["status", "--porcelain", "--untracked-files=no"])?;
            Some(if status.is_empty() {
                revision
            } else {
                format!("{revision}-dirty")
            })
        })
        .unwrap_or_else(|| "unknown (source archive)".into());
    println!("cargo:rustc-env=SPACEWARS_BUILD_REVISION={revision}");

    let icon_ico = manifest_path.join("ui/icons/space-wars.ico");
    let icon_png = manifest_path.join("ui/icons/space-wars.png");
    watch_existing(&icon_ico);
    watch_existing(&icon_png);
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        let ico = std::fs::read(&icon_ico).expect("read ui/icons/space-wars.ico");
        let res = build_icon::build_icon_res(&ico).expect("build Windows icon .res");
        let out_dir =
            std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
        let res_path = out_dir.join("space-wars-icon.res");
        std::fs::write(&res_path, res).expect("write space-wars-icon.res");
        println!(
            "cargo:rustc-link-arg-bin=engine-client={}",
            res_path.display()
        );
    }

    // Slint recursively compiles the UI tree. The Windows build-script main
    // stack is too small for this UI, so give compilation its own bounded stack.
    std::thread::Builder::new()
        .name("slint-compiler".into())
        .stack_size(16 * 1024 * 1024)
        .spawn(|| slint_build::compile("ui/main.slint").expect("slint compile failed"))
        .expect("start slint compiler")
        .join()
        .expect("slint compiler thread panicked");
}

fn watch_existing(path: impl AsRef<std::path::Path>) {
    let path = path.as_ref();
    // Cargo treats a missing watched path as stale on every invocation. Git's
    // packed refs and loose current-branch ref are both optional; the existing
    // refs directory detects creation of a loose ref when a packed branch moves.
    if path.exists() {
        println!("cargo:rerun-if-changed={}", path.display());
    }
}
