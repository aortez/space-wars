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
    if std::env::var("CARGO_PKG_NAME").as_deref() == Ok("engine-client")
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        let ico = std::fs::read(&icon_ico).expect("read ui/icons/space-wars.ico");
        let res = build_icon_res(&ico).expect("build Windows icon .res");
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

/// Converts standard `.ico` bytes into a Win32 32-bit `.res` binary resource
/// (`RT_ICON` 1..=N + `RT_GROUP_ICON` #1) so MSVC/LLD linkers attach it
/// directly to the PE `.rsrc` section with no external tool.
fn build_icon_res(ico: &[u8]) -> Result<Vec<u8>, String> {
    const RT_ICON: u16 = 3;
    const RT_GROUP_ICON: u16 = 14;
    const LANG_EN_US: u16 = 0x0409;
    const MEM_MOVEABLE_PURE: u16 = 0x1010;
    const MEM_MOVEABLE_PURE_DISCARDABLE: u16 = 0x1030;

    if ico.len() < 6 {
        return Err("ICO file is truncated (missing ICONDIR header)".into());
    }
    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let ico_type = u16::from_le_bytes([ico[2], ico[3]]);
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    if reserved != 0 || ico_type != 1 || count == 0 {
        return Err(format!(
            "Invalid ICO header: reserved={reserved}, type={ico_type}, count={count}"
        ));
    }
    let dir_end = 6usize
        .checked_add(usize::from(count) * 16)
        .ok_or("ICO directory size overflow")?;
    if ico.len() < dir_end {
        return Err("ICO file is truncated inside ICONDIRENTRY table".into());
    }

    let mut out = Vec::with_capacity(ico.len() + usize::from(count) * 64 + 128);
    // Win32 .res files start with a 32-byte sentinel header (DataSize=0, HeaderSize=32, Type=0, Name=0).
    write_resource_header(&mut out, 0, 0, 0, 0, 0);

    let mut group_dir = Vec::with_capacity(6 + usize::from(count) * 14);
    group_dir.extend_from_slice(&0u16.to_le_bytes());
    group_dir.extend_from_slice(&1u16.to_le_bytes());
    group_dir.extend_from_slice(&count.to_le_bytes());

    for idx in 0..usize::from(count) {
        let base = 6 + idx * 16;
        let width = ico[base];
        let height = ico[base + 1];
        let color_count = ico[base + 2];
        let entry_reserved = ico[base + 3];
        let planes = u16::from_le_bytes([ico[base + 4], ico[base + 5]]).max(1);
        let bit_count = u16::from_le_bytes([ico[base + 6], ico[base + 7]]);
        let bytes_in_res =
            u32::from_le_bytes([ico[base + 8], ico[base + 9], ico[base + 10], ico[base + 11]]);
        let image_offset = u32::from_le_bytes([
            ico[base + 12],
            ico[base + 13],
            ico[base + 14],
            ico[base + 15],
        ]);
        let start = usize::try_from(image_offset).map_err(|_| "ICO offset overflow")?;
        let len = usize::try_from(bytes_in_res).map_err(|_| "ICO entry size overflow")?;
        let end = start.checked_add(len).ok_or("ICO entry bounds overflow")?;
        if end > ico.len() || len == 0 {
            return Err(format!(
                "ICO entry {} out of bounds (offset={start}, len={len}, total={})",
                idx + 1,
                ico.len()
            ));
        }

        let icon_id = u16::try_from(idx + 1).map_err(|_| "ICO entry ID overflow")?;
        write_resource_header(
            &mut out,
            bytes_in_res,
            RT_ICON,
            icon_id,
            MEM_MOVEABLE_PURE,
            LANG_EN_US,
        );
        out.extend_from_slice(&ico[start..end]);
        pad_dword(&mut out);

        group_dir.push(width);
        group_dir.push(height);
        group_dir.push(color_count);
        group_dir.push(entry_reserved);
        group_dir.extend_from_slice(&planes.to_le_bytes());
        group_dir.extend_from_slice(&bit_count.to_le_bytes());
        group_dir.extend_from_slice(&bytes_in_res.to_le_bytes());
        group_dir.extend_from_slice(&icon_id.to_le_bytes());
    }

    let group_len = u32::try_from(group_dir.len()).map_err(|_| "RT_GROUP_ICON size overflow")?;
    write_resource_header(
        &mut out,
        group_len,
        RT_GROUP_ICON,
        1,
        MEM_MOVEABLE_PURE_DISCARDABLE,
        LANG_EN_US,
    );
    out.extend_from_slice(&group_dir);
    pad_dword(&mut out);
    Ok(out)
}

fn write_resource_header(
    out: &mut Vec<u8>,
    data_size: u32,
    type_id: u16,
    name_id: u16,
    memory_flags: u16,
    language_id: u16,
) {
    out.extend_from_slice(&data_size.to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&type_id.to_le_bytes());
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&name_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&memory_flags.to_le_bytes());
    out.extend_from_slice(&language_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
}

fn pad_dword(out: &mut Vec<u8>) {
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

#[cfg(test)]
mod icon_res_tests {
    use super::build_icon_res;

    #[test]
    fn windows_icon_res_embeds_all_duck_icon_sizes_with_valid_headers() {
        let path = std::env::var("SPACEWARS_TEST_ICO").expect("SPACEWARS_TEST_ICO");
        let ico = std::fs::read(path).expect("read space-wars.ico");
        let res = build_icon_res(&ico).expect("valid .res");
        assert!(res.len().is_multiple_of(4));
        assert_eq!(u32::from_le_bytes(res[0..4].try_into().unwrap()), 0);
        assert_eq!(u32::from_le_bytes(res[4..8].try_into().unwrap()), 32);
        assert_eq!(u16::from_le_bytes(res[8..10].try_into().unwrap()), 0xFFFF);
        assert_eq!(u16::from_le_bytes(res[10..12].try_into().unwrap()), 0);

        let mut pos = 32usize;
        let mut icon_ids = Vec::new();
        let mut group_payload = None;
        while pos < res.len() {
            let data_size = u32::from_le_bytes(res[pos..pos + 4].try_into().unwrap()) as usize;
            let header_size =
                u32::from_le_bytes(res[pos + 4..pos + 8].try_into().unwrap()) as usize;
            assert_eq!(header_size, 32);
            let type_id = u16::from_le_bytes(res[pos + 10..pos + 12].try_into().unwrap());
            let name_id = u16::from_le_bytes(res[pos + 14..pos + 16].try_into().unwrap());
            let payload = &res[pos + 32..pos + 32 + data_size];
            match type_id {
                3 => {
                    assert_eq!(&payload[..8], b"\x89PNG\r\n\x1a\n");
                    icon_ids.push(name_id);
                }
                14 => {
                    assert_eq!(name_id, 1);
                    group_payload = Some(payload);
                }
                other => panic!("unexpected Win32 resource type {other}"),
            }
            pos += header_size + data_size;
            while !pos.is_multiple_of(4) {
                assert_eq!(res[pos], 0);
                pos += 1;
            }
        }
        assert_eq!(icon_ids, vec![1, 2, 3, 4, 5, 6, 7]);
        let group = group_payload.expect("RT_GROUP_ICON present");
        assert_eq!(u16::from_le_bytes(group[0..2].try_into().unwrap()), 0);
        assert_eq!(u16::from_le_bytes(group[2..4].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(group[4..6].try_into().unwrap()), 7);
        assert_eq!(group.len(), 6 + 7 * 14);
        let dims: Vec<u16> = (0..7)
            .map(|i| {
                let entry = &group[6 + i * 14..6 + (i + 1) * 14];
                let w = if entry[0] == 0 {
                    256
                } else {
                    u16::from(entry[0])
                };
                let planes = u16::from_le_bytes([entry[4], entry[5]]);
                let nid = u16::from_le_bytes([entry[12], entry[13]]);
                assert_eq!(planes, 1);
                assert_eq!(nid, (i + 1) as u16);
                w
            })
            .collect();
        assert_eq!(dims, vec![16, 24, 32, 48, 64, 128, 256]);
    }
}
