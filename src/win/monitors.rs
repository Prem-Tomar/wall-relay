//! Use the active display paths as a reversible transaction. Enumeration never applies changes.
use crate::layout::{Capabilities, Layout, Mode};
use std::collections::{BTreeSet, HashMap};
use windows::{
    Win32::{
        Devices::Display::*, Foundation::*, Graphics::Gdi::*, UI::Shell::GetScaleFactorForMonitor,
    },
    core::{PCWSTR, Result},
};

fn text(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())])
}

fn rotation(target: &DISPLAYCONFIG_PATH_TARGET_INFO) -> u32 {
    (target.rotation.0 - 1).max(0) as u32 * 90
}

fn millihz(rate: DISPLAYCONFIG_RATIONAL) -> u32 {
    (u64::from(rate.Numerator) * 1000)
        .checked_div(u64::from(rate.Denominator))
        .unwrap_or(0) as u32
}

// CCD stores the source dimensions before target rotation. GDI modes,
// wallpaper rectangles and every WallRelay layout use desktop dimensions.
fn desktop_mode(
    source: DISPLAYCONFIG_SOURCE_MODE,
    target: &DISPLAYCONFIG_PATH_TARGET_INFO,
) -> Mode {
    Mode {
        width: source.width,
        height: source.height,
        pixels: None,
        millihz: millihz(target.refreshRate),
    }
    .rotated(0, rotation(target))
}

type Names = HashMap<String, (String, bool, Capabilities)>;
#[derive(Clone)]
struct Snapshot {
    paths: Vec<DISPLAYCONFIG_PATH_INFO>,
    modes: Vec<DISPLAYCONFIG_MODE_INFO>,
    devices: Vec<DISPLAYCONFIG_TARGET_DEVICE_NAME>,
}
impl Snapshot {
    fn query(
        flags: QUERY_DISPLAY_CONFIG_FLAGS,
    ) -> Result<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>)> {
        unsafe {
            let (mut count, mut mode_count) = (0, 0);
            GetDisplayConfigBufferSizes(flags, &mut count, &mut mode_count).ok()?;
            let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); count as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
            QueryDisplayConfig(
                flags,
                &mut count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                None,
            )
            .ok()?;
            paths.truncate(count as usize);
            modes.truncate(mode_count as usize);
            Ok((paths, modes))
        }
    }
    fn read() -> Result<Self> {
        unsafe {
            let (paths, modes) = Self::query(QDC_ONLY_ACTIVE_PATHS)?;
            let mut devices = Vec::new();
            for path in &paths {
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
                WIN32_ERROR(DisplayConfigGetDeviceInfo(&mut info.header) as u32).ok()?;
                devices.push(info);
            }
            Ok(Self {
                paths,
                modes,
                devices,
            })
        }
    }

    fn ids(&self) -> Vec<String> {
        self.devices
            .iter()
            .map(|d| text(&d.monitorDevicePath).to_ascii_lowercase())
            .collect()
    }

    fn send(&self, flags: SET_DISPLAY_CONFIG_FLAGS) -> std::result::Result<(), String> {
        let status = unsafe {
            SetDisplayConfig(
                Some(&self.paths),
                Some(&self.modes),
                SDC_USE_SUPPLIED_DISPLAY_CONFIG | flags,
            )
        };
        if status != 0 {
            return Err(format!(
                "Windows rejected this layout: {}",
                std::io::Error::from_raw_os_error(status)
            ));
        }
        Ok(())
    }

    fn proposed(&self, draft: &Layout) -> std::result::Result<Self, String> {
        let ids = self.ids();
        let mut next = self.clone();
        if ids.len() != draft.len() {
            return Err("Display count changed.".into());
        }
        let mut sources = HashMap::new();
        let mut preserve_timing = vec![false; self.paths.len()];
        let mut reserved: Vec<_> = self.paths.iter().map(|p| p.sourceInfo).collect();
        next.modes.clear();
        for (index, path) in self.paths.iter().enumerate() {
            let (key, p) = draft
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(&ids[index]))
                .ok_or("Display disconnected.")?;
            let mut src = path.sourceInfo;
            let idx = unsafe { src.Anonymous.modeInfoIdx } as usize;
            let mut mode = *self.modes.get(idx).ok_or("Missing display source.")?;
            if mode.infoType != DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE {
                return Err("Unsupported source mode.".into());
            }
            if p.mirror.is_none() {
                if sources.values().any(|s: &DISPLAYCONFIG_PATH_SOURCE_INFO| {
                    s.id == src.id && s.adapterId == src.adapterId
                }) {
                    // A clone shares a scan-out source. Extending it needs a free
                    // source that the driver actually routes to this target.
                    let (paths, _) = Self::query(QDC_ALL_PATHS).map_err(|e| e.to_string())?;
                    let candidate = paths
                        .into_iter()
                        .find(|candidate| {
                            let a = candidate.targetInfo;
                            let b = path.targetInfo;
                            let s = candidate.sourceInfo;
                            a.adapterId == b.adapterId
                                && a.id == b.id
                                && a.targetAvailable.as_bool()
                                && !reserved
                                    .iter()
                                    .any(|r| r.id == s.id && r.adapterId == s.adapterId)
                        })
                        .ok_or("The driver has no available source for this display.")?;
                    src = candidate.sourceInfo;
                    reserved.push(src);
                    mode.id = src.id;
                    mode.adapterId = src.adapterId;
                }
                src.Anonymous.modeInfoIdx = next.modes.len() as u32;
                sources.insert(key, src);
                let source = unsafe { &mut mode.Anonymous.sourceMode };
                let native = p.mode.rotated(p.rotation, 0);
                preserve_timing[index] = src.id == path.sourceInfo.id
                    && src.adapterId == path.sourceInfo.adapterId
                    && (source.width, source.height) == (native.width, native.height)
                    && millihz(path.targetInfo.refreshRate) == p.mode.millihz;
                source.width = native.width;
                source.height = native.height;
                source.position.x = p.x;
                source.position.y = p.y;
                next.modes.push(mode);
            }
        }
        let mut priorities = Vec::new();
        for (index, path) in next.paths.iter_mut().enumerate() {
            let (key, p) = draft
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(&ids[index]))
                .ok_or("Unknown display.")?;
            path.sourceInfo = *sources
                .get(p.mirror.as_ref().unwrap_or(key))
                .ok_or("Missing mirror source.")?;
            priorities.push((p.x != 0 || p.y != 0, p.mirror.is_some(), index));
            let t = &mut path.targetInfo;
            t.rotation = DISPLAYCONFIG_ROTATION(1 + (p.rotation / 90) as i32);
            // Preserve the exact scan timing for rotations and moves. Asking
            // Windows to choose again can change a fractional refresh rate.
            let timing = unsafe { t.Anonymous.modeInfoIdx } as usize;
            if preserve_timing[index]
                && let Some(mode) = self.modes.get(timing)
                && mode.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_TARGET
            {
                t.Anonymous.modeInfoIdx = next.modes.len() as u32;
                next.modes.push(*mode);
                continue;
            }
            t.Anonymous.modeInfoIdx = u32::MAX;
            t.refreshRate = DISPLAYCONFIG_RATIONAL {
                Numerator: p.mode.millihz,
                Denominator: if p.mode.millihz == 0 { 0 } else { 1000 },
            };
            t.scanLineOrdering = DISPLAYCONFIG_SCANLINE_ORDERING_UNSPECIFIED;
        }
        priorities.sort_unstable();
        next.paths = priorities.iter().map(|&(_, _, i)| next.paths[i]).collect();
        next.devices = priorities
            .iter()
            .map(|&(_, _, i)| next.devices[i])
            .collect();
        Ok(next)
    }
}

pub(super) fn details() -> Result<Names> {
    let shot = Snapshot::read()?;
    let ids = shot.ids();
    let mut sources = HashMap::new();
    let mut names = HashMap::new();
    for (idx, path) in shot.paths.iter().enumerate() {
        let src = path.sourceInfo;
        let target = path.targetInfo;
        let info = &shot.devices[idx];
        let key = ids[idx].clone();
        let mode_index = unsafe { src.Anonymous.modeInfoIdx };
        let Some(mode) = shot.modes.get(mode_index as usize) else {
            continue;
        };
        if mode.infoType != DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE {
            continue;
        }
        let source = unsafe { mode.Anonymous.sourceMode };
        let current = desktop_mode(source, &target);
        let mut modes = BTreeSet::from([current]);
        let mut device = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: src.adapterId,
                id: src.id,
            },
            ..Default::default()
        };
        let mut color = AdvancedColor {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(15),
                size: size_of::<AdvancedColor>() as u32,
                adapterId: target.adapterId,
                id: target.id,
            },
            ..Default::default()
        };
        let (color, scale) = unsafe {
            if DisplayConfigGetDeviceInfo(&mut device.header) == 0 {
                for n in 0..4096 {
                    let mut dm = DEVMODEW {
                        dmSize: size_of::<DEVMODEW>() as u16,
                        ..Default::default()
                    };
                    if !EnumDisplaySettingsExW(
                        PCWSTR(device.viewGdiDeviceName.as_ptr()),
                        ENUM_DISPLAY_SETTINGS_MODE(n),
                        &mut dm,
                        Default::default(),
                    )
                    .as_bool()
                    {
                        break;
                    }
                    if dm.dmBitsPerPel == 32 && dm.dmDisplayFrequency > 1 {
                        modes.insert(Mode {
                            width: dm.dmPelsWidth,
                            height: dm.dmPelsHeight,
                            pixels: None,
                            millihz: dm.dmDisplayFrequency.saturating_mul(1000),
                        });
                    }
                }
            }
            let color = if DisplayConfigGetDeviceInfo(&mut color.header) == 0 {
                hdr_status(color.flags, color.active)
            } else {
                "HDR unknown"
            };
            let monitor = MonitorFromPoint(
                POINT {
                    x: source.position.x,
                    y: source.position.y,
                },
                MONITOR_DEFAULTTONULL,
            );
            (
                color.to_string(),
                GetScaleFactorForMonitor(monitor).ok().map(|v| v.0 as u32),
            )
        };
        let builtin = matches!(
            target.outputTechnology,
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL
                | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED
                | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED
                | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS
        );
        let mirror = sources.get(&mode_index).cloned();
        sources.entry(mode_index).or_insert(key.clone());
        names.insert(
            key,
            (
                text(&info.monitorFriendlyDeviceName),
                builtin,
                Capabilities {
                    current,
                    modes: modes.into_iter().collect(),
                    rotation: rotation(&target),
                    mirror,
                    color,
                    scale,
                },
            ),
        );
    }
    Ok(names)
}

pub struct Transaction {
    original: Snapshot,
    active: bool,
}

// DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2 from the Windows 11 SDK.
// Older APIs cannot distinguish HDR from wide color gamut.
#[repr(C)]
#[derive(Default)]
struct AdvancedColor {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    flags: u32,
    encoding: u32,
    bits: u32,
    active: u32,
}

fn hdr_status(flags: u32, active: u32) -> &'static str {
    if active == 2 {
        "HDR active"
    } else if flags & 8 != 0 {
        "HDR restricted"
    } else if flags & 16 != 0 {
        "HDR available"
    } else {
        "HDR unsupported"
    }
}
impl Transaction {
    pub fn begin(draft: &Layout) -> std::result::Result<Self, String> {
        let original = Snapshot::read().map_err(|e| e.to_string())?;
        let proposed = original.proposed(draft)?;
        proposed.send(SDC_VALIDATE | SDC_ALLOW_CHANGES)?;
        let guard = Self {
            original,
            active: true,
        };
        proposed.send(SDC_APPLY | SDC_ALLOW_CHANGES)?;
        Ok(guard)
    }
    pub fn keep(&mut self) -> std::result::Result<(), String> {
        let live = Snapshot::read().map_err(|e| e.to_string())?;
        if !self.same_devices(&live) {
            return Err("Connected screens changed.".into());
        }
        live.send(SDC_APPLY | SDC_SAVE_TO_DATABASE)?;
        self.active = false;
        Ok(())
    }
    fn same_devices(&self, live: &Snapshot) -> bool {
        let mut a = live.ids();
        let mut b = self.original.ids();
        a.sort();
        b.sort();
        a == b
    }
    pub fn revert(&mut self) -> std::result::Result<(), String> {
        if !self.active {
            return Ok(());
        }
        if Snapshot::read().is_ok_and(|live| self.same_devices(&live))
            && self.original.send(SDC_APPLY).is_ok()
        {
            self.active = false;
            return Ok(());
        }
        let code = unsafe { SetDisplayConfig(None, None, SDC_APPLY | SDC_USE_DATABASE_CURRENT) };
        if code != 0 {
            return Err(
                "Windows could not restore the saved layout. Check Display Settings.".into(),
            );
        }
        self.active = false;
        Ok(())
    }
}
impl Drop for Transaction {
    fn drop(&mut self) {
        let _ = self.revert();
    }
}

// Called only on a worker after an explicit user request. A read does not
// establish that the cable, dock or hardware is safe for brightness writes.
pub fn brightness(x: i32, y: i32) -> std::result::Result<(u32, u32, u32), String> {
    unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL);
        let mut count = 0;
        GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &mut count).map_err(|e| e.to_string())?;
        if count != 1 {
            return Err("Cannot isolate one physical monitor.".into());
        }
        let mut physical = [PHYSICAL_MONITOR::default()];
        GetPhysicalMonitorsFromHMONITOR(monitor, &mut physical).map_err(|e| e.to_string())?;
        let handle = physical[0].hPhysicalMonitor;
        let (mut flags, mut temperatures) = (0, 0);
        let (mut low, mut value, mut high) = (0, 0, 0);
        let ok = GetMonitorCapabilities(handle, &mut flags, &mut temperatures) != 0
            && flags & MC_CAPS_BRIGHTNESS != 0
            && GetMonitorBrightness(handle, &mut low, &mut value, &mut high) != 0;
        let _ = DestroyPhysicalMonitors(&physical);
        if !ok || low >= high || !(low..=high).contains(&value) {
            return Err(
                "Brightness unavailable. Check the monitor’s DDC/CI setting and connection.".into(),
            );
        }
        Ok((low, value, high))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout;

    #[test]
    fn quarter_turns_round_trip_without_changing_signal_or_timing() {
        let mut device = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
        device.monitorDevicePath[0] = b'A' as u16;
        let signal = DISPLAYCONFIG_SOURCE_MODE {
            width: 3840,
            height: 2160,
            ..Default::default()
        };
        let mut path = DISPLAYCONFIG_PATH_INFO::default();
        path.targetInfo.Anonymous.modeInfoIdx = 1;
        path.targetInfo.refreshRate = DISPLAYCONFIG_RATIONAL {
            Numerator: 30000,
            Denominator: 1001,
        };
        let mut source = DISPLAYCONFIG_MODE_INFO {
            infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
            ..Default::default()
        };
        source.Anonymous.sourceMode = signal;
        let target = DISPLAYCONFIG_MODE_INFO {
            infoType: DISPLAYCONFIG_MODE_INFO_TYPE_TARGET,
            ..Default::default()
        };
        let snapshot = Snapshot {
            paths: vec![path],
            modes: vec![source, target],
            devices: vec![device],
        };
        for angle in [0, 90, 180, 270] {
            let (width, height) = if angle == 90 || angle == 270 {
                (2160, 3840)
            } else {
                (3840, 2160)
            };
            let mode = Mode {
                width,
                height,
                millihz: 29970,
                pixels: None,
            };
            let layout = Layout::from([(
                "A".into(),
                layout::Placement {
                    mode,
                    rotation: angle,
                    ..Default::default()
                },
            )]);
            let proposed = snapshot.proposed(&layout).unwrap();
            let raw = unsafe { proposed.modes[0].Anonymous.sourceMode };
            let t = &proposed.paths[0].targetInfo;
            assert_eq!(raw, signal);
            assert_eq!(rotation(t), angle);
            assert_eq!(desktop_mode(raw, t), mode);
            assert_eq!(t.refreshRate.Denominator, 1001);
            assert_eq!(unsafe { t.Anonymous.modeInfoIdx }, 1);
        }
    }

    #[test]
    #[ignore = "requires an interactive Windows session with rotatable extended displays"]
    fn validate_attached_rotations_without_applying() {
        let screens = crate::platform::displays().unwrap();
        let snapshot = Snapshot::read().unwrap();
        let live = layout::current(&screens);
        for d in &screens {
            let p = &live[&d.key];
            if p.mirror.is_some() || live.values().any(|m| m.mirror.as_ref() == Some(&d.key)) {
                continue;
            }
            assert_eq!(
                (d.width, d.height),
                (p.mode.width, p.mode.height),
                "{}",
                d.name
            );
            for angle in [0, 90, 180, 270] {
                let mut draft = live.clone();
                let requested = draft.get_mut(&d.key).unwrap();
                requested.mode = p.mode.rotated(p.rotation, angle);
                requested.rotation = angle;
                layout::arrange::reconnect_after_rotation(&mut draft, &d.key, p.mode);
                layout::validate(&draft, &screens).unwrap();
                let proposed = snapshot.proposed(&draft).unwrap();
                let mode = draft[&d.key].mode;
                println!("{} {angle}° {}x{}", d.name, mode.width, mode.height);
                proposed.send(SDC_VALIDATE).unwrap();
            }
        }
        assert_eq!(layout::current(&crate::platform::displays().unwrap()), live);
    }

    #[test]
    fn hdr_is_not_inferred_from_wide_color() {
        assert_eq!(hdr_status(1 | 2 | 64, 1), "HDR unsupported");
        assert_eq!(hdr_status(16, 0), "HDR available");
        assert_eq!(hdr_status(16 | 8, 0), "HDR restricted");
        assert_eq!(hdr_status(16, 2), "HDR active");
    }
}
