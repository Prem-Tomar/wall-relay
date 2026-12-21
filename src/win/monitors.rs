//! Match hardware names and internal panels to the shell's wallpaper device IDs.
use std::collections::HashMap;
use windows::{Win32::Devices::Display::*, core::Result};

fn text(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

pub(super) fn names() -> Result<HashMap<String, (String, bool)>> {
    let mut names = HashMap::new();
    let (mut count, mut mode_count) = (0, 0);
    unsafe {
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut count, &mut mode_count).ok()?;
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        )
        .ok()?;
        for path in &paths[..count as usize] {
            let target = path.targetInfo;
            let mut info = DISPLAYCONFIG_TARGET_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                    size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                    adapterId: target.adapterId,
                    id: target.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&mut info.header) != 0 {
                continue;
            }
            let internal = matches!(
                target.outputTechnology,
                DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL
                    | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED
                    | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED
                    | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS
            );
            names.insert(
                text(&info.monitorDevicePath).to_ascii_lowercase(),
                (text(&info.monitorFriendlyDeviceName), internal),
            );
        }
    }
    Ok(names)
}
