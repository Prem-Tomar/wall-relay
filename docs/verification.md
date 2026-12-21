# Desktop verification

Results from 21 December 2026 follow the [desktop roadmap](https://github.com/Prem-Tomar/wall-relay/issues/29). The Windows host ran Windows 11 x64 build 26300. The default regression suite leaves live wallpapers, display modes and sign-in preferences unchanged. A separate opt-in Windows test temporarily replaces one wallpaper, then restores it.

## Release targets

| Target | What ran | Remaining checks |
| --- | --- | --- |
| Intel Mac (#20) | Packaging script passed a shell syntax check on Windows | Build on macOS, verify the bundle and run both renderers and the hardware checklist |
| Windows x64 (#21) | Release build, architecture check, temporary installation, installed file comparison, uninstall, in-place upgrade, launch, second-instance activation and clean shutdown | Windows 10, additional CPU and GPU models, live changes and login |
| Apple silicon (#22) | Packaging script passed a shell syntax check on Windows | Build natively, confirm arm64 with lipo, repeat the Mac tests, check scaled modes |
| Windows 11 ARM64 (#23) | Cross-compiled the desktop app, checked the ARM64 PE machine type and packaged it | Install and run on ARM64 hardware, verify driver behavior and both renderers |

The isolated x64 install test used a temporary folder and a separate installer ID with optional shortcuts and startup disabled. The installed executable matched the release file byte for byte and uninstalled cleanly. An in-place upgrade preserved the existing Start menu shortcut, settings file and sign-in preference. After reopening, the window showed all four displays and the original close-to-tray preference was restored. Windows executables and installers are unsigned. The installer contains the desktop app and license. The Go CLI has its own development and verification path.

## Reproduce the automated checks

Run `python scripts/regression.py` in a graphical session. The runner builds with the locked dependencies and writes logs, a summary and JSON metrics under `target/regression`. UI snapshots go to `target/ui-test`. On this x64 host 33 Rust tests passed. On Windows and macOS the test script uses FFmpeg, when available, to create a one-second H.264 clip and two JPEGs in a mixed folder. The desktop app uses native decoders. The four checks that need an interactive Windows desktop run separately.

Run `cargo test --release --locked check_wallpaper_host -- --ignored --nocapture` to check the desktop animation layer's lifecycle. Run `cargo test --release --locked visible_desktop_frames -- --ignored --nocapture` with exposed wallpaper to verify actual output. A temporary 24 × 16 patch checks that the old color stays visible when the new layer is inserted underneath it. It then compares the colors at 0%, 25%, 50%, 75% and 100% of the fade, after the old layer is removed, during a wipe and during card and video updates. Set `WALLRELAY_VIDEO_FIXTURE` to the generated `target/Mixed Media/B.mp4` to include the clip's changing colors. On the Dell U2725QE and PG32UCDM the original layer was hidden by Explorer. Both monitors passed the visible test after the fix. The test does not replace the system wallpaper. The offscreen Windows layer passed a video repaint and letterbox check. Both displays passed the ordered fade and decoded MP4 color checks. These checks use temporary layers and leave the saved wallpaper alone. The real Explorer handoff needs a separate test.

### Live wallpaper handoff on Windows

Only use a monitor where temporary wallpaper changes are acceptable. Leave part of the desktop visible and avoid other wallpaper changes during the test. Set `WALLRELAY_HANDOFF_MONITOR` to the exact name of one extended monitor with an existing wallpaper file. Run `cargo test --release --locked live_wallpaper_handoff -- --ignored --nocapture`. The default test fades from a flat color to a pattern with thin stripes. Set `WALLRELAY_HANDOFF_CURRENT=1` to fade back to the monitor's current photo instead. Both modes restore and verify the original wallpaper.

The test samples a 64-pixel row of exposed wallpaper through a three-second crossfade and for about four seconds afterward. It checks for an early flash, missing intermediate frames, a reversal during the fade and changes after the fade. Only timing and color differences appear in the log.

On the PG32UCDM at 3840 × 2160, a solid-color test missed the difference between WallRelay's temporary image and Explorer's rendering. With a 7680 × 4320 photo, the previous build differed from the final desktop by more than six color levels in 218 of 472 samples after the fade. The image changed again about two seconds after the animation. WallRelay now sets the Windows wallpaper behind the outgoing image before the animation and reveals the native desktop directly. Both retests matched the final desktop exactly across 473 and 474 post-fade samples. The last run also verified that the fade showed intermediate frames and never reversed.

To test the driver without applying a layout, run `cargo test --release --locked validate_attached_rotations_without_applying -- --ignored --nocapture` in an interactive Windows session with extended screens. This uses [SetDisplayConfig with SDC_VALIDATE](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setdisplayconfig) and compares the live layout before and after. All 16 combinations of four angles and four attached displays passed on this host. Physical rotation, persistence after sign-out and rollback on real hardware still need a live test.

| Renderer | First preview | Longest interval on a 300 ms timer | Peak working set |
| --- | ---: | ---: | ---: |
| Software | 355 ms | 348 ms | 95.8 MiB |
| FemtoVG | 508 ms | 348 ms | 191.9 MiB |

These single-run measurements include startup and loading generated photos. They describe this host only. Twelve 8K JPEGs supplied the image workload. The mixed-folder test added a generated MP4 and reused two of those photos. A separate color pattern checked that the renderer cropped both sides of a 16∶9 image in a 16∶10 frame without stretching it.

| Area | Expected and observed in the passing run |
| --- | --- |
| Discovery and recovery (#1–4) | Real enumeration found a 3840 × 2400 laptop panel and three 3840 × 2160 external monitors. Simulations rejected duplicate identities, restored rejected previews and rolled back an expired preview. |
| Modes and layouts (#5–10) | Simulated checks distinguished HiDPI variants, detected substituted refresh rates, invalid spacing and missing modes, preserved an independent third screen during mirror preview and rejected an incompatible mirror. |
| Rotation | On the Dell U2725QE, Windows reported a 3840 × 2160 source and a 2160 × 3840 desktop at 90°. The test checked both dimensions, the rotation and the original fractional refresh timing. In the simulated desktop, choosing 90° produced a portrait tile and a 2160 × 3840 draft. Clicking Apply changes started the countdown. Clicking Keep changes retained the portrait layout. See `rotation.png` and `rotation-confirm.png`. |
| Arrangement (#8) | The four-display test selected display 2, clicked Arrange and checked the selection against the map. Dragging the 3840 × 2160 screen 890 pixels into a 3840 × 2400 laptop snapped it to the laptop’s right edge. Occupied sides and invalid nudges were disabled. Undo, row layout, Cancel, Done and Revert preserved the expected positions. Compare `stacked.png` and `arrange.png` in the snapshot folder. |
| Window behavior (#15) | On both renderers, the Windows title bar allowed minimizing and resizing. The maximize command and title bar double-click left the window at normal size on launch, after tray restore and inside Arrange. The packaged x64 app also stayed windowed when launched with `SLINT_FULLSCREEN=1`. |
| Playback and profiles (#11–16) | Simulations exercised orientation filtering, previous and next, pause, close and reopen, shortcut assignment, profile persistence, Work → Gaming → Work, loss of a saved photo during confirmation and reconnect after device reordering. |
| Image fit and transitions | Both renderers opened Image fit and selected Fit in the simulated window. Automated tests checked the clipping and alpha curves at portrait and landscape ratios and both endpoints of the card animation. The transition preview is captured in `transition.png`. |
| Mixed folders and video | The decoder returned 12 upright frames with increasing presentation times. Both renderers loaded a JPEG, MP4 and JPEG in that order. The MP4 paused and resumed, finished in the tray, advanced to the last photo and restored its timer. Next returned to the first photo. Single mode looped the clip. Only the photos appeared in the collage scan. |
| Collages | From a folder of generated portrait and landscape photos, the simulated app composed 5–9 tiles, prepared and switched batches, then dragged and resized one tile. A fixed layout resisted both Next and the global skip action. Saved profiles reserve their rendered images. See `collage.png`, `automatic.png` and `manual.png`. |
| Desktop commands (#24) | The packaged x64 app served 11 simultaneous discovery requests and rejected a detached target. The session marker disappeared on exit. Simulations covered malformed data, version errors and expiry after a client left a preview. |
| Hardware investigations (#17–18) | Windows reported HDR available on two displays and unsupported on two. The brightness query is opt-in and was not exercised on hardware. Neither control writes a hardware setting. |

## Native hardware checklist

1. Record the OS build, CPU architecture, GPU, driver, connector, dock, screen IDs, modes, scaling, arrangement and existing wallpaper choices. Use a test account. Save the starting setup and confirm the OS display settings are accessible.
2. Install the package, check the optional shortcuts and open at login. Verify a second launch reopens the running instance. Exercise minimize, close, restore and Quit. Sign out and back in to verify the selected startup behavior.
3. Identify each monitor and compare its number with the map. Test a supported temporary mode with no confirmation. After 15 seconds, compare every position, rate and orientation to the baseline. Repeat with Keep and Revert. Test a mirror pair beside a third independent screen where supported.
4. Assign different photos and slideshows. Try a video on one display with a photo on another. Check playback, pause, lock and unlock, icon movement, Explorer restart, sleep, quitting and reopening. Check portrait phone footage and codecs on each target OS. Apply an automatic collage on one monitor and a fixed layout on another. Watch two batch changes, verify the desktop icons stay interactive and check that the fixed photos do not move after a restart. Test motion disabled, Span, and changing the fit. Inspect fill on a physical 8K display if available. Rotate, extend, sleep, wake and reconnect. Check that a partial dock never restores the full setup and that the correct full setup prompts once.
5. Verify global shortcut registration and conflict handling from another application. Repeat the [command examples](desktop-commands.md) with the optional client once available.
6. Restore the original display, wallpaper, shortcut and login settings. Record unsupported combinations and any manual recovery required. Keep the related issue open until the expected behavior has been observed on its target hardware.
