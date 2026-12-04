//! Reading other apps' notifications (`UserNotificationListener`), dismissing them, and the
//! counts the dock shows as badges.
//!
//! Needs package identity (`package::current_package_full_name`) and the user's consent; both
//! are reported through `Access`, never as an error, so the panel can explain itself.

use std::time::Duration;

use macoz_core::notifications::{Access, Notification};

/// Run on a short-lived MTA thread with a limit (the listener's async calls block).
fn on_thread<T: Send + 'static>(
    limit: Duration,
    job: impl FnOnce() -> Option<T> + Send + 'static,
) -> Option<T> {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("macoz-notify".into())
        .spawn(move || {
            // SAFETY: balanced by `CoUninitialize` below on this thread.
            let ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
            let answer = job();
            if ok {
                // SAFETY: matches the successful `CoInitializeEx` above.
                unsafe { CoUninitialize() };
            }
            let _ = tx.send(answer);
        })
        .ok()?;
    rx.recv_timeout(limit).ok().flatten()
}

fn convert(
    status: windows::UI::Notifications::Management::UserNotificationListenerAccessStatus,
) -> Access {
    use windows::UI::Notifications::Management::UserNotificationListenerAccessStatus as S;
    match status {
        S::Allowed => Access::Allowed,
        S::Denied => Access::Denied,
        _ => Access::Unspecified,
    }
}

/// The current permission, without asking.
pub fn access() -> Access {
    if crate::package::current_package_full_name().is_none() {
        return Access::Unavailable;
    }
    on_thread(Duration::from_secs(2), || {
        use windows::UI::Notifications::Management::UserNotificationListener;
        UserNotificationListener::Current()
            .ok()?
            .GetAccessStatus()
            .ok()
            .map(convert)
    })
    .unwrap_or(Access::Unavailable)
}

/// Ask for permission. Windows may show its own consent prompt.
pub fn request_access() -> Access {
    if crate::package::current_package_full_name().is_none() {
        return Access::Unavailable;
    }
    on_thread(Duration::from_secs(60), || {
        use windows::UI::Notifications::Management::UserNotificationListener;
        UserNotificationListener::Current()
            .ok()?
            .RequestAccessAsync()
            .ok()?
            .get()
            .ok()
            .map(convert)
    })
    .unwrap_or(Access::Unavailable)
}

/// FILETIME-style `UniversalTime` (100 ns since 1601) to Unix seconds.
fn unix_seconds(universal_time: i64) -> i64 {
    universal_time / 10_000_000 - 11_644_473_600
}

/// Toast notifications currently in Windows' notification history.
pub fn list() -> Vec<Notification> {
    on_thread(Duration::from_secs(4), || {
        use windows::UI::Notifications::Management::UserNotificationListener;
        use windows::UI::Notifications::NotificationKinds;
        let listener = UserNotificationListener::Current().ok()?;
        let all = listener
            .GetNotificationsAsync(NotificationKinds::Toast)
            .ok()?
            .get()
            .ok()?;
        let mut out = Vec::new();
        for n in all {
            let Ok(id) = n.Id() else { continue };
            let info = n.AppInfo();
            if let Err(err) = &info {
                tracing::debug!(id, error = %err, "notification has no app info");
            }
            let (app_id, app_name) = info
                .ok()
                .map(|info| {
                    let id = info
                        .AppUserModelId()
                        .map(|s| s.to_string())
                        .unwrap_or_default();
                    let name = info
                        .DisplayInfo()
                        .and_then(|d| d.DisplayName())
                        .map(|s| s.to_string())
                        .unwrap_or_default();
                    tracing::debug!(aumid = %id, %name, "notification app info");
                    (id, name)
                })
                .unwrap_or_default();
            let mut texts: Vec<String> = Vec::new();
            if let Some(binding) = n
                .Notification()
                .and_then(|t| t.Visual())
                .and_then(|v| v.Bindings())
                .ok()
                .and_then(|b| b.into_iter().next())
            {
                if let Ok(elements) = binding.GetTextElements() {
                    texts = elements
                        .into_iter()
                        .filter_map(|t| t.Text().ok())
                        .map(|s| s.to_string())
                        .collect();
                }
            }
            let title = texts.first().cloned().unwrap_or_default();
            let body = texts.iter().skip(1).cloned().collect::<Vec<_>>().join(" ");
            let time = n
                .CreationTime()
                .map(|t| unix_seconds(t.UniversalTime))
                .unwrap_or(0);
            out.push(Notification {
                id,
                app_name: if !app_name.is_empty() {
                    app_name
                } else if !app_id.is_empty() {
                    app_id.clone()
                } else {
                    "Other".to_string()
                },
                app_id,
                title,
                body,
                time,
            });
        }
        Some(out)
    })
    .unwrap_or_default()
}

/// Dismiss one notification.
pub fn remove(id: u32) -> bool {
    on_thread(Duration::from_secs(3), move || {
        use windows::UI::Notifications::Management::UserNotificationListener;
        UserNotificationListener::Current()
            .ok()?
            .RemoveNotification(id)
            .ok()
            .map(|_| true)
    })
    .unwrap_or(false)
}

/// Dismiss every notification.
pub fn clear() -> bool {
    on_thread(Duration::from_secs(3), || {
        use windows::UI::Notifications::Management::UserNotificationListener;
        UserNotificationListener::Current()
            .ok()?
            .ClearNotifications()
            .ok()
            .map(|_| true)
    })
    .unwrap_or(false)
}

/// The file the dock reads its badge counts from: `{ "<app id>": count, ... }`.
pub fn badge_file() -> Option<std::path::PathBuf> {
    macoz_core::paths::data_dir()
        .ok()
        .map(|d| d.join("badges.json"))
}

/// Write the per-app counts for the dock (atomically, so a reader never sees half a file).
pub fn write_badges(counts: &std::collections::BTreeMap<String, u32>) -> anyhow::Result<()> {
    let Some(path) = badge_file() else {
        return Ok(());
    };
    let text = serde_json::to_string(counts)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

/// Read the counts the panels process wrote.
pub fn read_badges() -> std::collections::BTreeMap<String, u32> {
    badge_file()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}
