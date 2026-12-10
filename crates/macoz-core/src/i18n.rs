//! Translations (`plan.md` Phase 6: localisation plumbing proven with one extra language).
//!
//! A flat table of `(key, English, Uzbek)`. `tr` falls back to English and then to the key
//! itself, so a missing translation shows English instead of nothing. Uzbek (Latin script) is
//! the proof language; its strings have not been reviewed by a native speaker.

/// A language Macoz can show its own text in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    Uz,
}

impl Lang {
    /// From `config.general.language` (`auto`, `en`, `uz`) and Windows' locale name
    /// (`uz-Latn-UZ`, `en-US`, empty when unknown).
    pub fn pick(setting: &str, windows_locale: &str) -> Lang {
        let code = if setting.is_empty() || setting == "auto" {
            windows_locale
        } else {
            setting
        };
        match code.get(..2).map(str::to_ascii_lowercase).as_deref() {
            Some("uz") => Lang::Uz,
            _ => Lang::En,
        }
    }
}

/// The text for `key` in `lang`.
pub fn tr(lang: Lang, key: &str) -> &str {
    match TABLE.iter().find(|(k, _, _)| *k == key) {
        Some((_, en, uz)) => match lang {
            Lang::Uz if !uz.is_empty() => uz,
            _ => en,
        },
        None => key,
    }
}

pub const TABLE: &[(&str, &str, &str)] = &[
    ("app.title", "Macoz Settings", "Macoz sozlamalari"),
    ("page.general", "General", "Umumiy"),
    ("page.appearance", "Appearance", "Koʻrinish"),
    ("page.dock", "Dock", "Dok"),
    ("page.menubar", "Menu Bar", "Menyu paneli"),
    ("page.spotlight", "Search & Apps", "Qidiruv va ilovalar"),
    ("page.windows", "Windows & Gestures", "Oynalar va imo-ishoralar"),
    ("page.panels", "Control Centre", "Boshqaruv markazi"),
    ("page.restore", "Restore Windows", "Windowsni tiklash"),
    ("f.enabled", "Turn on", "Yoqish"),
    ("f.start_at_login", "Start when I sign in", "Tizimga kirganda ishga tushirish"),
    ("f.language", "Language", "Til"),
    ("f.animations", "Animations", "Animatsiyalar"),
    ("f.appearance", "Appearance", "Koʻrinish"),
    ("f.accent", "Accent colour (#rrggbb)", "Urgʻu rangi (#rrggbb)"),
    ("f.apply_to_windows", "Apply to Windows too", "Windowsga ham qoʻllash"),
    ("f.latitude", "Latitude (for sunset)", "Kenglik (quyosh botishi uchun)"),
    ("f.longitude", "Longitude (for sunset)", "Uzunlik (quyosh botishi uchun)"),
    ("f.system_cursors", "Macoz cursors", "Macoz kursorlari"),
    ("f.system_sounds", "Macoz sounds", "Macoz tovushlari"),
    ("f.wallpaper", "Macoz wallpaper", "Macoz fon rasmi"),
    ("f.macoz_icons", "Macoz app icons", "Macoz ilova belgilari"),
    (
        "f.folder_icons_everywhere",
        "Macoz folder icons in Explorer (admin, all users)",
        "Explorer'da Macoz papka belgilari (administrator, barcha foydalanuvchilar)",
    ),
    (
        "folders.restart",
        "File Explorer restarts now to show the folder icon change. Open folder windows will close.",
        "Papka belgilari oʻzgarishini koʻrsatish uchun Explorer hozir qayta ishga tushadi. Ochiq papka oynalari yopiladi.",
    ),
    (
        "folders.declined",
        "Folder icons were not changed: Windows' administrator prompt was declined.",
        "Papka belgilari oʻzgartirilmadi: administrator so'rovi rad etildi.",
    ),
    ("f.finder", "Open folders in Finder", "Papkalarni Finder'da ochish"),
    ("f.icon_size", "Icon size", "Belgi hajmi"),
    ("f.magnification", "Magnify on hover", "Ustiga borganda kattalashtirish"),
    ("f.magnified_size", "Magnified size", "Kattalashgan hajm"),
    ("f.autohide", "Hide automatically", "Avtomatik yashirish"),
    ("f.show_recents", "Show recent apps", "Oxirgi ilovalarni koʻrsatish"),
    ("f.monitor", "Show on", "Qaysi ekranda"),
    ("f.tray_mirror", "Show other apps' tray icons", "Boshqa ilovalar belgilarini koʻrsatish"),
    ("f.hotkey", "Search shortcut", "Qidiruv tugmalari"),
    ("f.launchpad_hotkey", "Apps shortcut", "Ilovalar tugmalari"),
    ("f.web_search_url", "Web search address", "Internet qidiruv manzili"),
    ("f.currency_rates", "Currency rates (goes online)", "Valyuta kurslari (internetga chiqadi)"),
    ("f.clipboard_history", "Remember copied text", "Nusxalangan matnni eslab qolish"),
    ("f.learn_from_usage", "Learn what I open", "Ochganlarimni oʻrganish"),
    ("f.snap_hotkeys", "Snap with shortcuts", "Tugmalar bilan joylashtirish"),
    ("f.drag_to_snap", "Snap by dragging to an edge", "Chetga sudrab joylashtirish"),
    ("f.gap", "Gap between windows", "Oynalar orasidagi masofa"),
    ("f.recolor_titlebars", "Match title bars", "Sarlavha satrlarini moslash"),
    ("f.backdrop", "Title bar material", "Sarlavha materiali"),
    ("opt.mica", "Mica", "Mica"),
    ("opt.acrylic", "Acrylic", "Acrylic"),
    ("opt.tabbed", "Mica Alt", "Mica Alt"),
    ("f.traffic_lights", "macOS window buttons", "macOS oyna tugmalari"),
    ("f.switcher", "Window switcher", "Oyna almashtirgich"),
    ("f.takeover_alt_tab", "Use it for Alt+Tab", "Alt+Tab uchun ishlatish"),
    ("f.gestures", "Touchpad gestures", "Sensorli panel imo-ishoralari"),
    ("f.corner_top_left", "Top-left corner", "Yuqori chap burchak"),
    ("f.corner_top_right", "Top-right corner", "Yuqori oʻng burchak"),
    ("f.corner_bottom_left", "Bottom-left corner", "Pastki chap burchak"),
    ("f.corner_bottom_right", "Bottom-right corner", "Pastki oʻng burchak"),
    ("opt.auto", "Automatic", "Avtomatik"),
    ("opt.light", "Light", "Yorugʻ"),
    ("opt.dark", "Dark", "Qorongʻu"),
    ("opt.schedule", "Sunset to sunrise", "Quyosh botishidan chiqishigacha"),
    ("opt.english", "English", "Inglizcha"),
    ("opt.uzbek", "Oʻzbekcha", "Oʻzbekcha"),
    ("opt.on", "Always", "Doim"),
    ("opt.off", "Never", "Hech qachon"),
    ("opt.primary", "Main display", "Asosiy ekran"),
    ("opt.focused", "Display in use", "Ishlatilayotgan ekran"),
    ("opt.none", "Nothing", "Hech narsa"),
    ("opt.mission_control", "Mission Control", "Mission Control"),
    ("opt.expose", "App windows", "Ilova oynalari"),
    ("opt.launchpad", "Apps", "Ilovalar"),
    ("opt.search", "Search", "Qidiruv"),
    ("ui.reset_page", "Reset this page", "Bu sahifani asl holiga qaytarish"),
    ("ui.restart_note", "Applies the next time Macoz starts", "Macoz keyingi safar ishga tushganda qoʻllanadi"),
    ("ui.live_note", "Applies right away", "Darhol qoʻllanadi"),
    ("ui.close", "Close", "Yopish"),
    ("ui.on", "On", "Yoqilgan"),
    ("ui.off", "Off", "Oʻchiq"),
    ("ui.next", "Next", "Keyingisi"),
    ("ui.back", "Back", "Orqaga"),
    ("ui.done", "Done", "Tayyor"),
    ("ui.invalid", "Not saved", "Saqlanmadi"),
    ("restore.title", "Restore Windows defaults", "Windows sozlamalarini tiklash"),
    ("restore.body", "Puts back every change Macoz made to Windows: theme, accent colour, cursors, sounds, wallpaper and the taskbar. Your files and Macoz's own settings are not touched.", "Macoz Windowsga kiritgan barcha oʻzgarishlarni qaytaradi: mavzu, urgʻu rangi, kursorlar, tovushlar, fon rasmi va vazifalar paneli. Fayllaringiz va Macozning oʻz sozlamalari oʻzgarmaydi."),
    ("restore.button", "Restore Windows defaults", "Windows sozlamalarini tiklash"),
    ("restore.confirm", "Restore Windows now?", "Windowsni hozir tiklaymi?"),
    ("fullshell.body", "Full Shell Mode replaces Windows Explorer as your desktop at the next sign-in, so Macoz's bar, dock and desktop are all you see. A watchdog starts Explorer again if Macoz cannot start, and Ctrl+Alt+Shift+L always gets Explorer back. Quitting Macoz turns the mode off.", "Toʻliq qobiq rejimi keyingi kirishda Windows Explorer oʻrniga Macozni ish stoli qiladi. Macoz ishga tushmasa, qoʻriqchi Explorerni qayta ishga tushiradi, Ctrl+Alt+Shift+L esa Explorerni har doim qaytaradi. Macozdan chiqish rejimni oʻchiradi."),
    ("fullshell.button", "Full Shell Mode: turn on or off…", "Toʻliq qobiq rejimi: yoqish yoki oʻchirish…"),
    ("restore.nothing", "Macoz has not changed anything in Windows.", "Macoz Windowsda hech narsani oʻzgartirmagan."),
    ("onb.welcome", "Welcome to Macoz", "Macozga xush kelibsiz"),
    ("onb.welcome_body", "A minute to set things up. Everything here can be changed later in Settings.", "Sozlash uchun bir daqiqa. Hammasini keyin Sozlamalarda oʻzgartirish mumkin."),
    ("onb.look", "Light or dark?", "Yorugʻmi yoki qorongʻu?"),
    ("onb.dock", "Where should the dock go?", "Dok qayerda boʻlsin?"),
    ("onb.dock_body", "The dock sits at the bottom. It can hide until you touch the screen edge.", "Dok pastda turadi. Ekran chetiga tegmaguningizcha yashirinib turishi mumkin."),
    ("onb.notifications", "Notifications", "Bildirishnomalar"),
    ("onb.notifications_body", "To show Windows notifications in Macoz's notification centre, allow access in Windows Settings. You can skip this.", "Windows bildirishnomalarini Macoz markazida koʻrsatish uchun Windows sozlamalarida ruxsat bering. Buni oʻtkazib yuborish mumkin."),
    ("onb.safety", "You can always get out", "Doim chiqib ketish mumkin"),
    ("onb.safety_body", "Press Ctrl+Alt+Shift+L at any time to quit Macoz and get Windows back exactly as it was. The Restore page undoes every change.", "Istalgan vaqtda Ctrl+Alt+Shift+L bosing: Macoz yopiladi va Windows avvalgidek qaytadi. Tiklash sahifasi barcha oʻzgarishlarni qaytaradi."),
    ("onb.open_notifications", "Open Windows notification settings", "Windows bildirishnoma sozlamalarini ochish"),
    ("onb.dock_autohide", "Hide the dock automatically", "Dokni avtomatik yashirish"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings_model::{Kind, Page, FIELDS};

    #[test]
    fn language_choice() {
        assert_eq!(Lang::pick("auto", "uz-Latn-UZ"), Lang::Uz);
        assert_eq!(Lang::pick("auto", "en-US"), Lang::En);
        assert_eq!(Lang::pick("auto", ""), Lang::En);
        assert_eq!(Lang::pick("uz", "en-US"), Lang::Uz);
        assert_eq!(Lang::pick("en", "uz-UZ"), Lang::En);
        assert_eq!(Lang::pick("xx", ""), Lang::En);
    }

    #[test]
    fn missing_keys_fall_back() {
        assert_eq!(tr(Lang::Uz, "no.such.key"), "no.such.key");
        assert_eq!(tr(Lang::En, "ui.close"), "Close");
        assert_eq!(tr(Lang::Uz, "ui.close"), "Yopish");
    }

    #[test]
    fn keys_are_unique_and_complete() {
        for (i, (k, en, uz)) in TABLE.iter().enumerate() {
            assert!(!en.is_empty() && !uz.is_empty(), "{k} has an empty text");
            assert!(
                TABLE[i + 1..].iter().all(|(o, _, _)| o != k),
                "{k} is listed twice"
            );
        }
    }

    #[test]
    fn everything_the_settings_model_shows_is_translated() {
        let known = |k: &str| TABLE.iter().any(|(t, _, _)| *t == k);
        for p in Page::ALL {
            assert!(known(p.label()), "{}", p.label());
        }
        for fld in FIELDS {
            assert!(known(fld.label), "{}", fld.label);
            if let Kind::Choice(opts) = fld.kind {
                for (_, label) in opts {
                    assert!(known(label), "{label}");
                }
            }
        }
    }
}
