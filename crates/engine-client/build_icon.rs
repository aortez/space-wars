//! Builds a Win32 binary resource (`.res`) file embedding a multi-resolution
//! `.ico` image as `RT_ICON` entries plus `RT_GROUP_ICON` #1 so MSVC/LLD
//! linkers attach it directly to the PE `.rsrc` section with no external tool.

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const LANG_EN_US: u16 = 0x0409;
const MEM_MOVEABLE_PURE: u16 = 0x1010;
const MEM_MOVEABLE_PURE_DISCARDABLE: u16 = 0x1030;

/// Converts standard `.ico` bytes into a Win32 32-bit `.res` resource file.
pub fn build_icon_res(ico: &[u8]) -> Result<Vec<u8>, String> {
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
    out.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize for numeric TYPE + numeric NAME
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&type_id.to_le_bytes());
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&name_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    out.extend_from_slice(&memory_flags.to_le_bytes());
    out.extend_from_slice(&language_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // Version
    out.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
}

fn pad_dword(out: &mut Vec<u8>) {
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}
