# What Windows will not let Lumen do

Lumen looks like a Mac in the places Windows lets it. These are the places it does not, and
what it does instead. We would rather you read this than be surprised.

1. **No global application menu.** A Mac app puts its menu in the bar at the top; Windows has no
   such thing, and reading other programs' menus fails for Office, Chrome, Electron and Qt apps.
   Lumen's bar shows the clock and status icons and a few Lumen commands under the front app's
   name. It is a status bar, not a menu bar.
2. **Other programs' insides keep their look.** Restyling buttons and scroll bars in every app
   would need to patch Windows' theme engine, which breaks with updates. Lumen colours title bars,
   rounds corners, sets dark frames and optionally Mica on other windows — that is all.
3. **The window buttons are an overlay, and experimental.** The red-yellow-green buttons are drawn
   over a window's title bar and press the real close/minimize/maximize commands. Some programs
   will flicker. They are off by default and Ctrl+Alt+Shift+T turns them off.
4. **Alt+Tab belongs to Windows.** Windows does not allow another program to register it. Lumen's
   switcher uses **Alt+`**; there is an opt-in setting that watches the keyboard to take over
   Alt+Tab itself, which some anti-cheat software dislikes, so it is off.
5. **Desktops ("Spaces") are limited.** Windows keeps its virtual-desktop interface private and
   changes it between releases. Lumen uses only the public parts: switching and adding desktops
   works; moving other programs' windows between desktops does not. On Windows 11 24H2 with more
   than one desktop Lumen cannot tell which desktop is which, so it hides the Spaces bar and Mission
   Control shows the current desktop only.
6. **Mission Control is not 3D.** Windows' thumbnails can be shown but not freely transformed.
   Lumen's pictures are taken when it opens, not live.
7. **System fonts stay.** Replacing Segoe UI breaks programs; Lumen's own surfaces use their own
   font and nothing else changes.
8. **The sign-in screen, lock screen, boot screen and the Alt+Tab chrome are Windows'.**
9. **Games and full-screen programs.** Overlays and keyboard watching upset anti-cheat software.
   Lumen hides its surfaces while a full-screen program is in front and installs no keyboard hook
   unless you turn Alt+Tab takeover on.
10. **Notifications need a signed package.** Windows only shows other apps' notifications to a
    program with package identity. Until Lumen ships a properly signed package, the notification
    list says so in plain words and the rest keeps working.
11. **Touchpad gestures need a precision touchpad.** Without one they switch themselves off.
12. **Lumen is for Windows 11.** Windows 10 is not supported.
