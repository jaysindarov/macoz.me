//! Applying and undoing Lumen's look in Windows: theme, accent, cursors, sounds, wallpaper
//! (`plan.md` Phase 6). **Every write is recorded in the restore ledger first**, with the value it
//! replaces, so `lumen-restore` can put Windows back exactly.

use anyhow::{Context, Result};
use lumen_core::config::{Appearance, Config};
use lumen_core::look::{self, Write};
use lumen_core::restore::{Change, RegData};
use lumen_core::{paths, theme, RestoreLedger};
use tracing::{info, warn};

use crate::registry;

fn ledger_id(w: &Write) -> String {
    w.id.clone()
}

/// Make `desired` true. Returns whether anything changed.
fn apply(desired: &[Write], ledger: &mut RestoreLedger) -> Result<bool> {
    let mut changed = false;
    for w in desired {
        let now = registry::read_typed(&w.key, &w.value);
        if now.as_ref() == Some(&w.data) {
            continue;
        }
        // Before the change, so a crash in between still leaves us able to undo.
        ledger.record(
            ledger_id(w),
            Change::Registry {
                key: w.key.clone(),
                value: w.value.clone(),
                previous: now,
            },
        )?;
        registry::write_typed(&w.key, &w.value, &w.data)?;
        changed = true;
    }
    Ok(changed)
}

/// Put back everything recorded under ids that start with `prefix`. Returns whether anything
/// changed. An entry that cannot be reverted stays in the ledger.
pub fn revert_prefix(prefix: &str, ledger: &mut RestoreLedger) -> Result<bool> {
    let ids: Vec<String> = ledger
        .changes
        .keys()
        .filter(|k| k.starts_with(prefix))
        .cloned()
        .collect();
    let mut changed = false;
    for id in ids {
        let Some(Change::Registry {
            key,
            value,
            previous,
        }) = ledger.get(&id).cloned()
        else {
            continue;
        };
        let res = match &previous {
            Some(data) => registry::write_typed(&key, &value, data),
            None => registry::delete_value(&key, &value),
        };
        match res {
            Ok(()) => {
                ledger.forget(&id)?;
                changed = true;
            }
            Err(err) => warn!(id = %id, error = %err, "could not put a Windows setting back"),
        }
    }
    Ok(changed)
}

/// Tell Windows and every program that settings changed: colours, cursors, wallpaper.
pub fn broadcast() {
    use crate::wide::to_wide;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, SystemParametersInfoW, HWND_BROADCAST, SMTO_ABORTIFHUNG,
        SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_SETCURSORS, SPI_SETDESKWALLPAPER,
        WM_SETTINGCHANGE,
    };
    let wallpaper = registry::read_string(
        registry::Root::CurrentUser,
        r"Control Panel\Desktop",
        "WallPaper",
    )
    .unwrap_or_default();
    let mut wide = to_wide(&wallpaper);
    let immersive = to_wide("ImmersiveColorSet");
    // SAFETY: the buffers outlive the calls; SMTO_ABORTIFHUNG keeps a stuck window from
    // blocking us, and the timeout is short.
    unsafe {
        SystemParametersInfoW(SPI_SETCURSORS, 0, std::ptr::null_mut(), SPIF_SENDCHANGE);
        SystemParametersInfoW(
            SPI_SETDESKWALLPAPER,
            0,
            wide.as_mut_ptr() as *mut _,
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        );
        let mut result = 0usize;
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            immersive.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            300,
            &mut result,
        );
    }
}

fn look_dir() -> Result<std::path::PathBuf> {
    let dir = paths::data_dir()?.join("look");
    std::fs::create_dir_all(&dir).context("creating the look folder")?;
    Ok(dir)
}

fn write_assets_if_missing(dir: &std::path::Path) -> Result<()> {
    for (name, bytes) in look::cursor_files(32) {
        let p = dir.join(name);
        if !p.exists() {
            std::fs::write(&p, bytes).with_context(|| format!("writing {}", p.display()))?;
        }
    }
    for (name, bytes) in look::sound_files() {
        let p = dir.join(name);
        if !p.exists() {
            std::fs::write(&p, bytes).with_context(|| format!("writing {}", p.display()))?;
        }
    }
    let wp = dir.join("lumen-wallpaper.png");
    if !wp.exists() {
        std::fs::write(
            &wp,
            look::encode_png(&look::wallpaper(1920, 1080), 1920, 1080),
        )?;
    }
    Ok(())
}

/// Windows' locale name, `en-US`, `uz-Latn-UZ`; empty when unknown.
pub fn locale_name() -> String {
    use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
    let mut buf = [0u16; 85];
    // SAFETY: the buffer length matches what is passed.
    let n = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    if n <= 1 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..(n - 1) as usize])
}

/// Today's sunrise/sunset in local minutes, and the minutes since midnight now.
fn clock_and_sun(config: &Config) -> (i32, Option<(i32, i32)>) {
    use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    let t = crate::clock_power::local_now();
    let now = i32::from(t.hour) * 60 + i32::from(t.minute);
    let (Some(lat), Some(lon)) = (config.general.latitude, config.general.longitude) else {
        return (now, None);
    };
    // SAFETY: a plain out-struct we own.
    let bias = unsafe {
        let mut tz: TIME_ZONE_INFORMATION = std::mem::zeroed();
        let id = GetTimeZoneInformation(&mut tz);
        // Bias is minutes to add to local time to get UTC; daylight time adds its own.
        -(tz.Bias
            + if id == 2 {
                tz.DaylightBias
            } else {
                tz.StandardBias
            })
    };
    (
        now,
        theme::sun_times(
            lat,
            lon,
            i32::from(t.year),
            u32::from(t.month),
            u32::from(t.day),
            bias,
        ),
    )
}

/// Is Windows set to dark apps right now?
pub fn system_is_dark() -> bool {
    !registry::read_u32(
        registry::Root::CurrentUser,
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "AppsUseLightTheme",
    )
    .map_or(true, |v| v == 0)
}

/// Bring Windows in line with `config`: apply what is switched on, put back what was switched
/// off. Safe to call often; nothing is written when it already matches.
pub fn sync(config: &Config) -> Result<()> {
    let mut ledger = RestoreLedger::load()?;
    let mut changed = false;
    let g = &config.general;

    // Theme and accent.
    let fixed = matches!(
        g.appearance,
        Appearance::Light | Appearance::Dark | Appearance::Schedule
    );
    if g.apply_to_windows && (fixed || !g.accent.is_empty()) {
        let (now, sun) = clock_and_sun(config);
        let dark = theme::wants_dark(g.appearance, system_is_dark(), now, sun);
        let accent = theme::parse_hex(&g.accent);
        let mut writes = Vec::new();
        if fixed {
            writes.extend(look::theme_writes(dark, accent));
        } else if let Some(rgb) = accent {
            // Accent only: leave light/dark alone.
            writes.extend(look::theme_writes(dark, Some(rgb)).into_iter().skip(2));
        }
        changed |= apply(&writes, &mut ledger)?;
        if accent.is_none() {
            changed |= revert_prefix("look.theme.Accent", &mut ledger)?
                | revert_prefix("look.theme.DWM", &mut ledger)?;
        }
    } else {
        changed |= revert_prefix("look.theme", &mut ledger)?;
    }

    let dir = look_dir()?;
    let dir_text = dir.to_string_lossy().to_string();
    if g.system_cursors || g.system_sounds || g.wallpaper {
        write_assets_if_missing(&dir)?;
    }
    if g.system_cursors {
        changed |= apply(&look::cursor_writes(&dir_text), &mut ledger)?;
    } else {
        changed |= revert_prefix("look.cursor", &mut ledger)?;
    }
    if g.system_sounds {
        changed |= apply(&look::sound_writes(&dir_text), &mut ledger)?;
    } else {
        changed |= revert_prefix("look.sound", &mut ledger)?;
    }
    if g.wallpaper {
        let wp = dir
            .join("lumen-wallpaper.png")
            .to_string_lossy()
            .to_string();
        changed |= apply(&look::wallpaper_writes(&wp), &mut ledger)?;
    } else {
        changed |= revert_prefix("look.wallpaper", &mut ledger)?;
    }

    if changed {
        info!("Windows look updated");
        broadcast();
    }
    Ok(())
}

/// Put back everything Lumen changed: the Windows look (through [`sync`]) and the Full Shell
/// Mode registration (`shellreg`). Used by `lumen-restore`. Returns how many entries came back.
pub fn revert_all(ledger: &mut RestoreLedger) -> Result<usize> {
    let before = ledger.changes.len();
    if revert_prefix("look.", ledger)? {
        broadcast();
    }
    revert_prefix("shell.", ledger)?;
    Ok(before - ledger.changes.len())
}

#[allow(dead_code)]
fn _types(_: RegData) {}
