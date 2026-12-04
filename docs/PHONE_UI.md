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

**Phase 1 built** (December 2026): tabs, Settings, Video tab, Chats.

**Phase 2 built** (December 2026): Calls and Contacts.
- Calls: the call log with Recent, Missed and Contacts, search, days; a tap shows Call, Message,
  Video (for a Tether Link video contact with the same name), Open contact or Add to contacts,
  Copy number; a dial pad (long-press 0 for +) that shows the contact a number belongs to.
- Contacts: favorites, then A to Z; search by name, company, e-mail or number; All, Google, Phone
  and Apps; a contact's page with call, message and video, numbers and e-mails, favorite, edit,
  delete, add, change or remove a picture, copy or move between the phone and Google; new and edit
  forms as on the computer (including "add this number to someone you already have"); find and
  merge duplicates (shown as one, as the phone's own Merge does; nothing deleted).
- The changes go through `ContactBook`, the code that already changes contacts for the computer.

Both phases were run on the Android emulator (test texts, a test call, test contacts) and in every
demo scene; not yet on a real phone with real data (the self-tests in TESTING.md §12 and §13).

**Phase 3 built** (December 2026): Notifications.
- The phone's notifications sorted into the computer's kinds (`protocol/Notifs.kt` ports
  `kinds.rs`, `patterns.rs` and the rules and links in `lib.js`, with their tests), with filters,
  reply (the notification's own reply), the links the computer shows (open chat, call back,
  text, Calls) plus **Open in the app** itself, dismiss, dismiss all.
- **Auto-dismiss rules made on the phone**, kept on the phone and applied by the phone's
  listener, so they work with the computer off. The computer's own rules still apply when it is
  connected; the two sets are not merged or shown in each other's lists.
- **Suggestions** from counts per app and kind (never words), as on the computer; on the phone,
  Android says whether a notification was tapped, swiped away or withdrawn, so "opened on the
  phone" counts as opened, which the computer cannot tell.
- **History**: notifications that have gone, how they went, for 7 days and at most 300, in the
  app's private files (not backed up); sign-in codes are kept without the code; a switch turns it
  off and Clear deletes it.

Phase 3 was run on the emulator with test notifications from the shell and a test text; not yet
on a real phone (TESTING.md §14).

**Phase 4, finish** (December 2026):
- Calls and Contacts know your video contacts from the start (their names are read from the
  app's private file; nothing starts listening until a call or the Video tab), and Video from
  there starts the video side first.
- Accessibility pass on the emulator (TESTING.md §15): every tappable control has a label; each
  switch reads with its label, including six on the video screens; the notification title is no
  longer a small second tap target (the same link is a full-size button); at the largest text
  size the tab bar shows the chosen tab's label and names every icon, initials and dial keys keep
  their size, filters scroll instead of wrapping, and Dismiss all moves into the menu.
- README, LIMITS and the release notes describe the phone app; both people need Tether Link for
  a call; the iPhone version is coming (not built).

Not done in this project, and not hidden: Export and Import pictures for contacts on the phone;
TalkBack was not driven by hand (labels were checked from the screen's accessibility tree); no
real-phone run of any of the four tabs yet.

Not in Phase 2, and why:
- In-call controls (mute, speaker, keypad, hold) are the Phone app's: a companion app cannot take
  over an ordinary phone call's screen. Tether Link's own video and audio calls have their screen.
- Export to vCard or CSV and Import pictures, which the computer has, are not on the phone (the
  phone's own Contacts app exports); they can be added if wanted.
- The Video button on Calls and Contacts appears only for people who also have Tether Link and
  are paired with you as a video contact (both people must have Tether Link); it matches the
  video contact by name.

Files: `Home.kt` (tabs), `SettingsScreen.kt` (the old main screen), `Chats.kt` and `ChatData.kt`
(Chats), `People.kt` and `PeopleData.kt` (Calls and Contacts), `NotifsTab.kt` and `NotifCenter.kt`
(Notifications), `DemoChats.kt`, `Widgets.kt`
(avatars, dates), `Ico.kt`, `Theme.kt`; `protocol/Ui.kt` with `UiTest`, `protocol/Notifs.kt` with `NotifsTest`.
