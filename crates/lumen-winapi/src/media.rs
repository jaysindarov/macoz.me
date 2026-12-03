//! Media tags (title, artist, album, length) from the shell's property system, for the Spotlight
//! preview of audio files. Needs a COM apartment on the calling thread.

use windows::core::{Interface, HSTRING, PCWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_Media_Duration, PKEY_Music_AlbumTitle, PKEY_Music_Artist, PKEY_Title,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{IShellItem, IShellItem2, SHCreateItemFromParsingName};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MediaTags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub seconds: Option<u64>,
}

fn string(item: &IShellItem2, key: &PROPERTYKEY) -> Option<String> {
    // SAFETY: the returned string is CoTaskMem-allocated and freed right after the copy.
    unsafe {
        let p = item.GetString(key).ok()?;
        if p.is_null() {
            return None;
        }
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.filter(|s| !s.trim().is_empty())
    }
}

/// The tags of the media file at `path`, if the shell can read any.
pub fn tags(path: &str) -> Option<MediaTags> {
    // SAFETY: `path` outlives the call; interfaces are reference counted.
    let item: IShellItem =
        unsafe { SHCreateItemFromParsingName(PCWSTR(HSTRING::from(path).as_ptr()), None).ok()? };
    let item: IShellItem2 = item.cast().ok()?;
    // SAFETY: plain property read.
    let seconds = unsafe { item.GetUInt64(&PKEY_Media_Duration).ok() }.map(|t| t / 10_000_000);
    let tags = MediaTags {
        title: string(&item, &PKEY_Title),
        artist: string(&item, &PKEY_Music_Artist),
        album: string(&item, &PKEY_Music_AlbumTitle),
        seconds: seconds.filter(|s| *s > 0),
    };
    (tags != MediaTags::default()).then_some(tags)
}
