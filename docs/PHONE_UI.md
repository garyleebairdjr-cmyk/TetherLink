# The phone app as a full app: plan and status

Branch `feature/phone-ui`, made from `feature/video-calls`. Local commits only; each phase stops
for a "go".

## What was decided (December 2026)

- **A companion, not the default texting or phone app.** Tether Link reads the phone's texts, call
  log, contacts and notifications, sends texts and places calls through Android, and leaves
  Google Messages and the Phone app as the defaults. So, as on the computer: RCS is answered
  through Google Messages' notification, new groups go as group MMS, "read" and "deleted" are kept
  by Tether Link (it also presses Mark as read on the chat's notification), and ordinary phone
  calls ring in the Phone app, not in Tether Link.
- **Five tabs, as on the computer:** Chats, Calls, Contacts, Video, Notifications. What used to be
  the main screen (pairing with a computer, permissions, call audio) moves to **Settings**, the
  gear at the top.
- **Reuse, not reinvent:** the same wording, icons (`Ico.kt` is `desktop/src/Icon.svelte`'s
  drawings), rules (`protocol/Ui.kt` ports `desktop/src/lib.js`, tested with the same cases),
  demo fixture and screenshot scripts as the desktop. The data comes from the code that already
  feeds the computer (`Messages`, `Sender`, `ContactBook`, `NotifService`, `Video`).
- Nothing new to install; no new libraries.

## Phases

1. **Tabs, Settings, Chats.** The tab bar; Settings with everything the old main screen had;
   the Video tab is the existing video-calls screen. Chats: list with search and All/Unread,
   threads with days, runs, pictures and links, send by SMS, group MMS or through Google Messages'
   notification, new chat with recipients from contacts, call from a chat, open in Google
   Messages, mark read or unread, hide chats from Tether Link, select several.
2. **Calls and Contacts.** Call log with filters, call back, text, video for Tether Link
   contacts, dial pad. Contacts: search, details, add, edit, delete, pictures, merge duplicates.
3. **Notifications.** The phone's notifications sorted into kinds (the desktop's `kinds.rs`
   rules), reply, open, dismiss, auto-dismiss rules and suggestions, a history kept on the phone.
4. **Finish.** Demo scenes and screenshots for every screen, tests, accessibility pass, docs.

## Status

**Phase 1 built** (December 2026): tabs, Settings, Video tab, Chats. Run on the Android emulator
with test texts and in every demo scene; not yet run on a real phone with real chats (that is the
self-test in TESTING.md §12). Calls, Contacts and Notifications tabs say they come next.

Files: `Home.kt` (tabs), `SettingsScreen.kt` (the old main screen), `Chats.kt` and `ChatData.kt`
(Chats), `DemoChats.kt`, `Widgets.kt` (avatars, dates), `Ico.kt`, `Theme.kt`;
`protocol/Ui.kt` with `UiTest`.
