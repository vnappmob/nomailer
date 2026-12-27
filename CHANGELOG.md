# Changelog

All notable user-visible changes. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- **Word, Excel and PowerPoint attachments open in NoMailer.** They open for reading in a window of their own, with Find, zoom, sheets and slides, so no other program is needed. Macros never run. To use another program, choose Open in default app in the file's menu, or change Open Office files in under Settings, General. Older files such as `.doc` and `.xls` open in the default app as before.

### Fixed

- **Closing the last window asks before quitting.** With the menu bar icon off, closing the main window first and a message, composer or Settings window after it quit NoMailer without asking, although mail was still waiting to be sent. It now asks, and Cancel opens the main window again.

## [0.1.38] - 2026-12-25

### Added

- **Addresses in a message open with a click.** Web and email addresses written as plain text are now links, in plain-text and formatted messages, with the same warning for suspicious ones. Copied text, replies and forwards stay as they were. To switch it off, use Turn addresses into links in Settings, Appearance.

### Changed

- **An email address in a message opens a new message in NoMailer.** The recipient, and a subject or text the link carries, are filled in, from the account the message belongs to. Nothing is sent until you press Send. Before, the address went to the computer's default mail program, and on a Mac a link in a formatted message did nothing.

## [0.1.37] - 2026-12-23

### Fixed

- **Windows: the snooze times of an event notification can be read.** Its buttons were cut to "Snooze" without the time. The times are now in a menu, with the buttons Snooze and Dismiss below it.
- **Pictures that are not what their name says open for the recipient.** Some files named `.jpg` hold a JPEG XL picture, which your computer may show but many others cannot. NoMailer now attaches them as a real JPEG. Your own file is not changed.

## [0.1.36] - 2026-12-23

### Changed

- **Pictures from the internet in Sent and Drafts ask first.** They load on their own only in a reply or forward of a message whose pictures you allowed. Other messages there offer Show images, unless you chose Always show in Settings, Privacy.

### Fixed

- **Pictures stay in mail you forward or reply to.** Pictures that a message loads from the internet were missing from the copy your recipients got. They are now sent along as links, as in the original; tracking pixels are not. While you write, a picture you have not allowed shows as an "image blocked" box and nothing is loaded.
- **The action buttons of a message row go away with the pointer.** After a click on a message, its Delete, Archive, Flag and Mark as read buttons stayed over the row until you clicked outside the list.
- **Large pictures fit the reading pane.** A photo wider than the pane was shown at its full size and had to be scrolled sideways; it now takes the width of the pane and follows it when you resize.
- **A dropped picture is never ignored.** A file named like a picture but saved in another format, such as JPEG XL under the name `.jpg`, did nothing when dropped on a new message; it is now attached.
- **Files dropped on or pasted into a message you write in the main window are attached.** It worked only in a separate message window.
- **Windows: a dropped picture that is attached shows its file name** instead of its whole path.

## [0.1.35] - 2026-12-23

### Changed

- **Messages you read stay in the Unread list** until you leave it, so the list no longer jumps while you read through it. This applies to Unread, to a folder filtered by Unread or Read, and to search results filtered by Unread. Opening the list again shows only unread mail, and so does Sync (F9), which keeps the message you have open.

## [0.1.34] - 2026-12-22

### Fixed

- **Windows: the mouse wheel scrolls lists again.** With a recent WebView2 the wheel did nothing over the message list and other panes.
- **Deleted mail no longer comes back for a moment.** Messages you delete, move, archive or mark stay that way while mail is being synced, also right after emptying a folder or marking it all as read, and folder counts stay right.
- **Several deleted messages leave the list together**, and the next message opens once. A message opened while it is being deleted no longer stays in the reading pane.
- **Mark all as read reaches every message.** A message moved out of the folder between two uses of the command could stay unread on the server.
- **Long lists keep their place.** A list scrolled past 500 messages no longer jumps up when new mail arrives, and All Inboxes, Unread and Flagged scroll to their end. Search results found on the server stay when mail is synced. A list filtered by Unread or Read no longer leaves out a message as you scroll on.

## [0.1.33] - 2026-12-22

### Added

- **Download speed** in Settings, Offline mail, Advanced: Fast, Standard or Slow for each account. Standard is the default; Fast fills a new account sooner, and some mail servers may limit it.

### Changed

- **Search shows mail as you type.** Results from this computer appear with each key; the server is still asked only when you stop typing.
- **A new account is ready sooner.** The newest mail of the Inbox comes first, and on JMAP servers that support it the contents of messages are fetched several at a time.
- **Folders open faster**, also when they hold pinned messages: up to 25 ms less for a page of a 50,000-message folder.
- **Less work while idle.** An open window no longer redraws or checks for a hovered link when nothing changed.

### Fixed

- **Links in mail open on Windows.** A click showed "This content is blocked" in place of the message; it now opens your browser, and suspicious links ask first, as on macOS.
- **Search finds "đ" when you type "d"**, as it already did for other accented letters. After the update, older mail is brought up to date in the background.

### Security

- Problem reports and the log remove more kinds of addresses and server names, among them names with accented letters and IPv6 addresses.
- Libraries with known vulnerabilities were updated, and every change is now checked for them.

## [0.1.32] - 2026-12-12

### Changed

- **My Day on hover.** Resting the pointer on the My Day button shows My Day over the content; pin it to keep it open beside the reading pane. The Calendar button on the rail shows the same agenda, in place of the old calendar peek.
- The README and the website describe the current release.

## [0.1.31] - 2026-12-11

### Added

- **Report a problem.** One dialog sends a short description and the problem report to your support contact, as an ordinary message from your own account: it waits in the Outbox when you are offline and a copy is kept in Sent Items. Open it from More, the tray menu, an account that cannot sign in, a message that was not sent, or the Report a problem button in Calendar and Contacts. You see the report before it is sent, and nothing is sent without Send. Without a support contact, the dialog saves the report to a file.
- **Support contact** in Settings, Diagnostics: the address problem reports go to, filled in by whoever sets up the app.

### Changed

- **Errors in the app's windows are written to the log**, redacted and limited to 20 lines a minute per window, so they appear in the problem report.
- "Save problem report…" in More is replaced by "Report a problem…"; saving to a file stays in the dialog and in Settings.

## [0.1.30] - 2026-12-11

### Changed

- **Clicking an account in the folder pane opens its Inbox.** Click, Enter or Space on an account's name selects its Inbox, and opens the account if it was collapsed; only the arrow beside the name collapses and expands it. An account without an Inbox opens its first folder.
- **Expand and collapse a whole folder tree.** Right-click an account for "Expand all folders in <account>" and "Collapse all folders in <account>", or a folder with subfolders for "Expand all subfolders" and "Collapse all subfolders". An item is dimmed when it would change nothing.
- **Outlook's colour buttons in the composer.** Text colour is the letter A and Highlight a highlighter pen, each over a bar in the last colour chosen.
- **My Day's month name sits beside its collapse arrow.**

### Fixed

- **Layouts with scroll bars that always show** (a Mac with a mouse): the calendar list of the event editor no longer reaches past the dialog, and the day headings and all-day row of the calendar line up with the day columns.
- **The Font and Size boxes of the composer show "System font" and "11" in full.**
- **A cancelled meeting's line reads "… · still in your calendar"** with a space before the dot.
- **A new event waiting for its title stays when you come back to the window.** In the calendar, a block or bar made by dragging on empty time, or a selected slot or day, was dropped when the window regained the focus or the calendar settings changed, even though the days shown were the same.

## [0.1.29] - 2026-12-10

### Added

- **Click empty time to create an event.** In the calendar, click a free slot to select it ("Type to add an event"), Shift+click to extend it within the day, then start typing or press Enter to name the event in place. Right-click free time (or press Shift+F10 or the Menu key) for New event, New all-day event and New meeting. The all-day row and Month work the same way; typing on a day in Month makes an event at 09:00.
- **The calendar inside Mail.** Point at the rail's Calendar button for a peek with a small month, today, the next day and the day after, and Open Calendar. My Day (View, My Day, or Shift+Cmd+Y) opens the day's agenda and a small month beside your mail: docked to the right when the window is wide enough, and over the content when it is narrower.
- **A menu on the New button.** New message, New event and New contact have an arrow that opens a menu of every new item: message, message from a template, event, meeting, contact and contact group. Cmd+N creates the first item of the open module, so it now makes a new contact in Contacts.

### Changed

- **Calmer calendar while changes are saved.** An event waiting to reach the server is marked only after two seconds, and resize handles show when you point at an event or drag it, not merely when it is selected.
- **The command bar's last group sits at the right edge**, as in the approved layout, with My Day there in Mail.

### Fixed

- **The calendar no longer loses its columns during a drag.** On macOS, dragging on empty time could widen every day column, move them away from their headers and hide the column lines until the view was reopened.
- **My Day stays on when the window narrows.** Turned on and then made narrower, the pane now opens over the content instead of disappearing, and docks again when the window is widened.
- **The info button at the foot of the Calendar and Contacts lists** now sits at the same place in both, and its explanation is no longer covered by the calendar grid.
- **Account names in the calendar list are left-aligned** after their colour bar, as in Mail.
- **No empty button at the foot of an account's Server settings.**

## [0.1.28] - 2026-12-09

### Added

- **Drag to create, resize, move and copy in the calendar.** In the time grid (Day, Work week and Week), drag on empty time to make an event and type its title in place (Enter saves, Esc cancels, More options opens the editor); drag an event's top or bottom edge to change its length; move it with a dashed ghost where it was and a label with the new time; hold Option (Ctrl on Windows and Linux) to copy it, also out of a read-only calendar into your own. All steps are 15 minutes. A read-only event says why it can't move. A meeting you organise asks "Send the update?" with the new and old time. Every change has an Undo notice and Cmd (Ctrl)+Z for a minute. Month and the all-day row take the same drags by days: drag an event to another day (it keeps its time of day or its length; Option or Ctrl copies), drag across days on empty space to make an all-day event with its title typed in place, and in the all-day row drag a bar's left or right edge to extend or shorten it, or the bar itself to move it. Moving or changing one occurrence of a recurring event changes only that occurrence, and the notice says so. The keyboard does the same: Tab or the arrow keys reach an event, Option+Up and Down move it 15 minutes (a week in Month), Cmd+Option+Left and Right (Ctrl+Alt on Windows and Linux) move it a day, and Shift+Option+Up and Down change its end; the change is shown at once and saved once when you stop pressing keys, with one Undo, and Esc puts the event back. On the time grid the arrow keys also move a cursor over free time, and Enter or typing starts an event there. A screen reader hears the new time after each key.
- **Right-click menus for calendar events and contacts.** Right-click an event (or press Shift+F10) for Open, your answer to an invitation, Show as, Categorize, Private, Email attendees and Delete. Right-click a contact for New message, Edit, Add to group, Export card and Delete.

### Changed

- **Right-click menus are grouped.** The menus of messages, folders, accounts, attachments and recipients now put related commands together between thin lines, with Delete last and in red, and rarely used commands under More. Follow up, Move to, Categorize, Snooze, Junk and an account's colours open beside the menu instead of replacing it, and an account's eight colours sit in one Colour submenu. Archive is now in the menu of a single message, Junk has Block sender beside it, and the menu of several messages starts with a line such as "4 messages".
- **Quieter Calendar, Contacts and Favourites panes.** The explanation lines are gone from the side lists. "Create a calendar…" and "Create an address book…" are one row under their account, a read-only calendar shows a lock instead of the word, and what the faint lines at the foot of the list said is behind an info button stuck to the foot of the pane, which takes the accent colour while an account is hidden from the list. An empty Favourites shows only its header with a [?] that explains how to add a folder. Sync errors and progress stay where they were.

## [0.1.27] - 2026-12-08

### Added

- **Press and drag to select messages.** Press on a message and move the pointer up or down to select every message from there to the pointer; the list scrolls when you reach its top or bottom edge. Moving sideways still drags the message to a folder. Hold Cmd (Ctrl) to add the range to the selection, or to take it out when you start on a selected message; hold Shift to extend from where the selection started; press Escape to keep the selection you had. The reading pane changes only when you let go.
- **More keys to extend a selection.** In the message list, Shift+Home and Shift+End extend the selection to the first or last loaded message, and Shift+Page Up and Shift+Page Down by a page, alongside Shift+Up and Shift+Down.

### Changed

- **macOS asks for notification permission earlier.** The system prompt now appears when the app starts with an account set up, after you add an account, or when you turn on notifications or the Dock badge, instead of only when the first new message arrives, which on a new install could be never. The Dock badge is set again once you answer.
- **Selected messages are easier to tell apart.** Messages selected next to each other now form one block with rounded ends and a thin line between them, instead of running together. A selected message you point at turns a shade darker.

### Fixed

- **Background pictures whose address has a query string now show after Show images.** Pictures such as post thumbnails in social network notifications, placed as backgrounds with addresses that contain `&`, were removed from the message even after Show images. Known tracking addresses stay blocked.
- **Rows in the message list no longer stay highlighted after the pointer leaves them.** After dragging messages onto a folder, cancelling a drag, scrolling or pressing on the list, a row could keep its hover background and quick actions. Now only the row under the pointer shows them, none does while messages are dragged, and the highlight follows the rows when the list scrolls under a resting pointer.

## [0.1.26] - 2026-12-08

### Added

- **NoMailer in the menu bar.** An icon in the macOS menu bar (the notification area on Windows, the system tray on Linux) shows whether you have unread mail, and its menu lists the newest unread messages, today's remaining meetings, New message, New event and Sync now. With the icon on, closing the window keeps NoMailer running in the background so mail keeps syncing and notifications keep coming; quit from the icon's menu or with Cmd+Q. You can turn the icon off, or hide senders, subjects and meeting titles in its menu, in Settings, General.
- **Quitting with mail still to send asks first.** If the Outbox holds messages not yet sent, or NoMailer is holding messages you scheduled to send later, quitting (from the menu bar icon, Cmd+Q or the Dock) now asks before it quits. Cancel keeps NoMailer running; Quit anyway keeps every message as it is, to be sent the next time you open NoMailer. Messages your server holds for sending later are not affected, and logging out or shutting down never asks.
- **A short loading screen while NoMailer starts.** When opening takes more than a moment, the window shows the app icon with a thin progress bar on the app's background, and "Opening…" if it takes longer than three seconds. It follows the system's light or dark appearance, stays still when you have reduced motion on, and fades away once your folders and messages are drawn.

### Fixed

- **NoMailer no longer shows an empty window while it starts.** The main window now appears once your folders and message list are drawn, in the app's own background colour, instead of first showing a blank page.
- **The window no longer slides in when NoMailer starts maximized.** On macOS a window remembered as maximized was shown at its smaller size and then grew to the screen with an animation. It now appears at once in its final size.
- **Text in some messages no longer shows wrong characters.** Messages that claim to be plain ASCII but contain accented or non-Latin letters, and messages whose character set is named only inside the message's HTML, now show their letters correctly.
- **Hidden parts of a message stay hidden.** Content a sender marked as hidden, and fallback content meant for browsers without scripts, no longer appears in the message, so the code of tracking pictures no longer shows as text.
- **A newsletter's page title no longer shows above its text.** Messages written as a full web page showed the page's title as a line of text before the message.
- **Words no longer run together** where a message contained form fields, scrolling text or other elements NoMailer removes.
- **Pictures meant for phones show in a narrow reading pane.** Newsletters that show some pictures only on small screens no longer show their description text in place of the picture. These pictures load like any other picture from the internet, after Show images or for senders you trust; known tracking addresses stay blocked.

## [0.1.25] - 2026-12-07

### Added

- **Check that a download is genuine.** Each release now has a `SHA256SUMS.txt` and a build provenance attestation for every installer. The README, SECURITY.md and the website explain how to check them (`shasum -a 256 -c`, `Get-FileHash`, `gh attestation verify`).

### Fixed

- **Closing one new message no longer closes the others.** Each composer window now closes on its own, keeping the other drafts open. The same applies to Settings pages, menu commands and messages opened from a notification, which now reach only the window they are meant for.
- **New message windows no longer open on top of each other.** Each new composer or message window opens a little below and to the right of the last one, and starts again at the top left of the screen when it would not fit.

## [0.1.24] - 2026-12-07

### Added

- **A warning before a suspicious link in a message opens.** NoMailer asks "This link looks suspicious" when a link's text shows one site but the link opens another, when the link opens a numeric address, when the address imitates letters from another alphabet, when it hides a user name before an @, or when the message is in Junk Email. The warning shows where the link really goes and why it asks; Don't open is the default, Open anyway opens it in your browser, and Copy link copies the address. Other links still open straight away. Desktop app on macOS.
- **See where a link goes before you click it.** Pointing at a link in a message, or moving to it with Tab, shows its full address at the bottom left of the reading pane, the conversation or the message window, with the site's name in bold. A suspicious link adds "Check before opening".

### Fixed

- Links in received mail open in the system browser again on macOS, in builds that apply the application's Content Security Policy (card ux-100); Windows and Linux are unchanged.

## [0.1.23] - 2026-12-07

### Added

- **Answer a meeting invitation in the message's own window.** A message you open in its own window now shows the invitation card above the text, with Accept, Tentative, Decline, Propose new time, and Remove from calendar for a cancelled meeting. If the server refuses your answer, the card says so, as in the main window. The window stays open after you answer.
- **More table commands in the composer.** The Table menu, also on a right click in a table, can merge and split cells, shade cells, set borders, make the columns even, and open Table properties for the table's width, alignment, borders, cell padding and a header row. Drag a column's border to change its width, or double-click it to fit the text.
- **Find and replace in the message you're writing.** Cmd+F finds text in the message and the original you're replying to, with Match case and Whole words; Option+Cmd+F also replaces, keeping the formatting. Word count in the More menu counts words, characters and paragraphs, with or without the original.
- **Write a message in plain text.** "Switch to plain text" in the More menu removes the formatting after asking, keeps tables, lists and links as lines of text, and moves pictures to attachments. The message is sent as plain text only. "Switch to HTML" goes back, without the formatting that was removed.
- **@mention people.** Type @ and a few letters in the message to pick someone from your contacts or directory; their name becomes a link to their address and they are added to To, with Undo.
- **Mark a message Personal, Private or Confidential.** Options in the composer has Sensitivity under Importance. Recipients see "Please treat this as Confidential" (or the level you chose), and a reply or forward keeps the level of the original. When you receive such a message, a bar above it says so. It is a label only: NoMailer does not stop anyone forwarding or printing the message.

### Changed

- **The message window's toolbar fits narrow windows.** Below 640 px wide it shows icons for Reply, Reply all, Forward, Flag and Delete, and a More menu with Mark as unread, Print and Save as…. The window can no longer be made smaller than 480 × 480.

## [0.1.22] - 2026-12-06

### Changed

- **Replies and forwards include the original message in the body, as in Outlook.** Below your signature comes a line, a block with From, Sent, To, Cc and Subject of the original, and the original itself. You can type anywhere in it to answer between its paragraphs, or change it before forwarding. Pictures inside the original are sent with it; pictures from the web are still left out. A newsletter or other message whose layout the editor can't keep stays in a read-only frame below the block and is sent as it is; "Edit original" moves it into the editor after warning that its layout may change. Plain-text messages are included as text.

### Added

- **Default font for new messages, replies and forwards (Settings > Mail > Compose).** The default is the system font at 11 pt; pick any font, size and colour, separately for replies and forwards if you like. A message is sent in your font only when you chose one, so the default adds no formatting to what you send. The original in a reply or forward keeps its own look. Also in Compose: put your name in brackets at the start of your comments inside the original, and choose their colour (blue by default).
- **Discard asks first, and the composer has a Signature menu and previews attachments.** Discard on a draft where you typed text, added a recipient, a subject or a file asks "Discard this draft?" (Cancel is the default, Esc cancels); a draft you haven't touched is discarded at once. The new Signature button lists your address's signatures, the signatures of your other addresses, No signature and Signatures…, and replaces the one in the message instead of adding another. Click an attachment in the composer to preview a picture, PDF or text file; its arrow offers Preview and Remove, and for a picture Show in message, which moves it into the text of the message.
- **A formatting toolbar like Outlook's.** The composer's toolbar now stays on one row: Undo and Redo, Styles (Normal, Heading 1 to 3, Quote), Font and Size, Bold, Italic, Underline, text colour and highlight, lists and an Align menu, Insert link, picture and table, and Insert template and Quick text as icons. What doesn't fit in a narrow window moves into the More (…) menu, which also holds Strikethrough (Shift+Cmd+X), Clear formatting (Cmd+\\), Format painter, indent, Horizontal line and Emoji. Font sizes are points from 8 to 36, as in Outlook. In a table, a Table menu holds the row and column commands.
- **Paste options.** After you paste formatted text, a small button at its end lets you choose Keep source formatting, Match destination formatting or Keep text only (Option+Shift+Cmd+V). Text pasted from Word or Outlook no longer brings Word's hidden markup into your message.
- **Resize pictures and add alt text.** Click a picture in a message to drag its handles, or choose Small, Medium, Large, Fit to message width or Original size. Alt text… describes the picture for screen readers, or marks it as decorative. Size and alt text are sent with the message.
- **Insert link dialog.** Cmd+K or Insert link opens a dialog with Display as and Web address; with the cursor in a link it changes or removes the link.
- **Emoji.** Emoji in the More menu opens the macOS Emoji & Symbols viewer (also Control+Cmd+Space).
- **Recipient chips work like Outlook's.** Double-click a recipient (or press Return on it, or choose Edit) to turn it back into text and change it. Drag a recipient between To, Cc and Bcc, or within a field to reorder; hold Option to copy instead of move. Right-click a recipient for Edit, Copy, Remove, Move to Cc or Bcc, and Add to contacts or Open contact. With a recipient chosen, the arrow keys move between them, Delete removes, and Cmd+C and Cmd+X copy and cut it.
- **Check names when you send.** A name you typed without choosing a suggestion is looked up when you press Send: one match becomes the recipient, several open a Check names box to choose from. The shortcut Cmd+K stays Insert link.
- **Remove a suggestion.** Hover a row in the Recent group of the recipient suggestions and click × (or press Shift+Delete) to stop suggesting that address until you write to it or it writes to you again. The Recent group now also offers people you only wrote to, and lists the people you write to most first.
- **Warning for recipients outside your organization.** For an account with an organization directory, a bar above the recipients names the recipients whose address is not at one of your own addresses' domains, and offers Remove them. It never blocks Send. A Hide Cc/Bcc link hides the two fields again when they are empty.

### Fixed

- **Forward now carries the original's attachments.** A forward starts with the attachments of the message as attachment chips, each with an × to remove it, as in Outlook. Pictures shown inside the message are not listed. If together they are over the limit, as many as fit are added and the composer says which one did not. Reply and Reply all carry none. Before, a forward dropped them and only Forward as attachment kept them.
- **Files other than pictures dropped on the composer, or pasted into it, are attached.** Drop a file anywhere on the message window, header or body, and it becomes an attachment; a file pasted from the Finder does too. A file over the size limit is refused with the usual message. Pictures dropped on the body still go into the message.
- **A file dropped on a message window no longer reaches the main window.** Dropping a file on a New Message window used to make the main window say it only opens .eml files. Each window now handles only its own drops. A picture dropped on the header or the attachment area is attached; on the body it is still placed in the message.
- **Cmd+Shift+B (Ctrl+Shift+B) in the message window only opens Select recipients.** With the cursor in the body it also turned the line into a quote.

## [0.1.21] - 2026-12-05

### Added

- **Collapse all, hide an account from the folder pane, and Go to folder in every account.** The menu of an account header has Expand all accounts and Collapse all accounts, and Hide from folder pane. A hidden account disappears from the folder pane without a trace, but it still syncs, still counts in All Inboxes and keeps its icon on the rail; the first time, a notice says how to get it back, with Undo. Show it again from the pane's right-click menu ("Show hidden accounts"), from its rail icon's menu, or in Settings › Accounts › General. Go to folder now lists the folders of every account, finds them by Outlook's name or the server's, and says which accounts the folder pane hides; it is also in More, so it can be opened on a Mac.
- **Unread Mail in Search folders, and Outlook's names for special folders.** Every account has an Unread Mail search folder before Flagged: its unread mail, leaving out Junk Email, Deleted Items, Sent Items and Drafts. Special folders are now called Inbox, Drafts, Sent Items, Archive, Junk Email and Deleted Items, whatever your server calls them (a Gmail account's Trash and Spam too); the server's name shows in the folder's tooltip, and Move to folder and Go to folder find a folder by either name. Only the names shown change; nothing is renamed on the server. Folders you made keep their names.
- **Outlook for Mac keys on macOS.** Mark as read is ⌘T, Mark as unread ⇧⌘T (⌘U still works), Mark all as read ⌥⌘T, Move to folder ⇧⌘M (⇧⌘V still works), Delete permanently ⇧⌫, and ⌃] and ⌃[ go to the next and previous message. Flag with no date is ⌃5, Today to Next week are ⌃1 to ⌃4, a custom date ⌃6, Add reminder ⌃= and Mark complete ⌃0. Menus and tooltips show them. The new keys work only with the focus in the folders, the message list or the reading pane. A new Settings page, Keyboard shortcuts, lists every key for macOS and Windows. Windows and Linux keys are unchanged.
- **Choose which calendar a new event starts in.** Settings › Calendar has a new block, "New events go to": "The calendar I used last" (the default) or one calendar of your choice, listed by account. The choice stays on this computer. The event editor now always shows the calendar beside the title, with its account when you have calendars in more than one account, and its list says why a calendar is chosen ("Used last", "Your choice in Settings", "Default on the server"), dims calendars you cannot add to, and ends with "Choose where new events go…". A calendar you have hidden in the calendar column can still be your choice; the editor then tells you it is hidden. If you double-click or drag on the grid while only one calendar is shown, the event starts in that calendar. The list opens above the dialog, never cut off by it.
- **Settings has a "Moving from Outlook" page under a new "Advanced" group.** It is meant for people moving from Outlook and the IT administrators who help them. Choose the account, then go straight to importing an Outlook data file (.pst), setting up your signature or recreating your rules, and set Density and the Reading pane the way Outlook looks (the same two settings as in Appearance). Steps an account or the web client cannot do are left out. Searching Settings for "outlook", "pst", "import" or "migrate" finds it. Nothing pops up after you add an account.
- **Choose which message opens with a folder.** Settings, Appearance has a new choice, "When a folder opens": show the newest message (the default), the first message in the list, the message you had open there (remembered between runs), or none. It applies to folders, Search folders and the combined views such as All Inboxes, never with the reading pane off, in search results or in an empty folder. A message opened this way is marked as read as "Mark as read" says, so with "Immediately" the newest message is read as soon as you open the folder. To keep the old behaviour, choose "Don't show a message".

### Fixed

- **Dropping a picture from the Finder into a message now works on macOS.** The picture is placed in the body where you drop it, and the body is outlined while you hold it over. Before, the drop was ignored.
- **No more CPU use from notifications left on screen (macOS).** While new-mail or reminder notifications stayed in Notification Centre, NoMailer used about 3 % of a CPU core and wrote about 100 lines a second to the system log, because it checked each notification twice a second until it was clicked or dismissed. Notifications now go through the system's current notification service, which tells the app about a click instead. macOS may ask once for permission to show notifications.

## [0.1.20] - 2026-12-05

### Fixed

- **Much less CPU while messages are downloaded in the background.** With a large mailbox, NoMailer used about 10 % of a CPU core while it downloaded the contents of recent messages for offline reading, and the cost grew as more messages were downloaded. Each step of that download no longer reads every stored message to find the next ones and to check the storage limit. What is downloaded, in which order, and the storage limit are unchanged.

## [0.1.19] - 2026-12-05

### Fixed

- **Much less CPU and battery use while the app is idle.** With a large mailbox, NoMailer used about 3 to 4 % of a CPU core while doing nothing, and woke the computer about a dozen times a second. Snoozed mail and event and follow-up reminders no longer check the whole mailbox every few seconds: the app works out when the next one is due and waits until then, and checks again at once when something changes. The window no longer re-reads the outbox and other lists every 3 seconds; it reads them when something changed. Idle use is now under 0.1 % of a core, and close to no wake-ups while the window is hidden.

## [0.1.18] - 2026-12-05

### Added

- **Calendar and contacts changes the server refused are now shown.** Until now, when a calendar or contacts server refused a change (saving or deleting an event or a contact, answering an invitation, changing a calendar's colour or sharing), the change was undone without a word. Calendar and Contacts now list each refused change with what it was, the item, the account and why, with Open to make the change again and Dismiss. The status bar's "changes not saved" counts them too and takes you to the right place, with a menu when several modules have refused changes. The list is kept until you dismiss it or make the change again. This covers calendars and contacts accounts without mail.
- **A refused answer to an invitation says so.** The invitation in the reading pane and the meeting's popover in Calendar show that your answer was not saved and that the organizer was not told, with the reason, so you can choose an answer again. An answer refused only because the meeting changed on the server at the same moment is tried once more on the server's version before it is reported.

## [0.1.17] - 2026-12-04

### Added

- **Create a calendar or an address book on an empty CalDAV and CardDAV server.** When the server of a calendars and contacts account has none yet, Calendar and Contacts say so under the account and offer Create a calendar… or Create an address book…, where the server allows it. The new calendar or address book shows at once and is created on the server when you are online; if the server refuses, the reason shows with Try again. Add account offers to create a "Calendar" and a "Contacts" when the server has none, ticked by default.
- **Pair a calendars and contacts account with a mail account at any time.** The account's General tab has Paired with: choose a mail account to show its calendars and contacts under it, take its colour and send invitations through it, or None to unpair. "Use the same password" is tried on the server before it is saved. Unpairing asks first only when it changes the password in use or leaves invitations without a mail account to send them. A mail account's details offer Pair for a calendars and contacts account with the same address, and adding one by server URL shows it under the mail account whose address is the user name.
- **Clearer first-sync errors for calendars and contacts accounts.** While such an account has nothing yet, a refused password, a server that cannot be reached and a server error each say what went wrong, with Update password…, Try again, Server settings… or Report a problem….

### Fixed

- **An updated meeting no longer looks applied when it is not.** When the organizer changes a meeting you already answered, the invitation now says "Updated … not in your calendar yet" and lists what changed (time, place, title, repeats, description), instead of "In your calendar · Accepted". Update calendar puts the new version in your calendar and keeps your answer without sending anything to the organizer; choosing the answer you already gave does the same, and another answer is sent as before. An update older than the one in your calendar offers no answers, only Open in Calendar. A cancellation of a meeting in your calendar says it is still there and offers Remove from calendar (or Remove this occurrence), which sends nothing. Nothing changes in your calendar until you choose. Meetings received by a mail account are now also found in a calendars and contacts account with the same address that is not paired with it.

- **Accepting an invitation or applying its update is no longer undone in JMAP accounts.** When the server had already put the invitation in your calendar, as Stalwart does, Accept, Tentative and Update calendar seemed to work and were then undone: the server refused the change, and the calendar and the invitation went back to how they were. The change now reaches the server.

- **Invitations from a calendar account added by server address are sent through the mail account with the same address.** Such an account is not paired with a mail account; sending, updating and cancelling meetings and answering invitations now use one of your own mail accounts that has an identity for the right address, as the paired mail account does.

- **Invitations sent as mail wait until the calendar server has the event.** For a calendar whose server sends no invitations (such as Radicale), invitations, updates and cancellations are now sent only after the change is saved on the calendar server. If the server refuses the change, nothing is sent, instead of attendees being invited to an event that is then gone.

- **Your answer to an invitation is sent only after your calendar has it.** Accept, Tentative and Decline, from the invitation or from the meeting in Calendar, now reach the organizer only once the calendar server has saved the answer. If the server refuses it, your calendar goes back to the earlier answer and nothing is sent, instead of the organizer being told an answer your calendar does not hold. Declining an invitation that is not in your calendar and proposing a new time are sent at once, as before.

### Changed

- A calendars and contacts account that is not paired with a mail account is named after its login address.

## [0.1.16] - 2026-12-04

### Fixed

- **Attachments show in the conversation view.** Each open message of a conversation now lists its attachments under its header, with Open, Save, Preview, Save all… and drag out, as when you read the message on its own.

## [0.1.15] - 2026-12-04

### Added

- **Calendars and contacts from a CalDAV and CardDAV server.** For mail accounts whose server brings no calendars or contacts, Settings, Add account, Calendars and contacts finds the calendar and contacts server from your email address, or takes its address and your user name, and adds an account that shows its calendars in Calendar and its address books in Contacts. You can create, edit, move and delete events and contacts, change a calendar's colour and import into new calendars; changes are sent when you are online, and a change made elsewhere to another detail of the same event or contact is kept. Changes made elsewhere arrive within 15 minutes, when you open Calendar or Contacts, or at once with Sync (F9). The password is kept in the system keychain and can be changed in the account's Server tab.
- **Calendars and contacts found for your mail account.** After you add a mail account whose server has no calendars or contacts, NoMailer looks for them on your provider's servers without sending your password, and offers to add them with the same password. They are shown under the mail account in Calendar, Contacts and Settings, Accounts. Account details of the mail account has Find calendars and contacts; changing the mail account's password offers to change theirs too, and removing the mail account offers to remove them. Their Server tab lets you change the server addresses (tested before they are saved) and check them against what your address publishes.
- **Meeting invitations from CalDAV calendars.** A meeting you organize in a calendar of a CalDAV account sends its invitation, updates and cancellation to the attendees: through the calendar server where it handles invitations, and otherwise as email from the mail account the calendars belong to. Meeting invitations in such a calendar can be accepted, tentatively accepted or declined from the event. When neither way is available, the event says that the attendees will not be told.

### Changed

- **Account headings in the folder pane are simpler.** Each account shows its name, or its address when the name is the address; pointing at a name shows the address. The mailbox space is a small ring at the end of the heading instead of a bar under it: pointing at it, or reaching it with Tab, shows the space used, and clicking it opens the account's details. The ring turns amber with "!" when the mailbox is almost full and red when it is full. Calendar and Contacts show account headings the same way, without the ring. The account setting is now called "Show mailbox space in the folder pane".
- **Dialogs have consistent sizes.** Every dialog uses one of four widths with the same margins and button row, so related dialogs such as Create rule and Edit rule look the same.

### Fixed

- **A long folder name no longer runs under Filter.** The heading of the message list cuts a folder name that does not fit with "…", and shows it in full when you point at it.

## [0.1.14] - 2026-12-03

### Added

- **Rules for IMAP accounts whose server keeps none, such as iCloud Mail.** Settings, Rules now works for these accounts: the rules are kept on this computer and run on new mail in the Inbox while NoMailer is open, and what they do (move, mark as read, flag, delete) is made on the server, so your phone and webmail show the result. Mail that arrived while NoMailer was closed is sorted the next time it opens, and the status bar says how many messages were moved. Run now… on the Rules page runs chosen rules on mail already in a folder. If the server later starts to keep rules, the rules on this computer stop running and are listed so you can add them again or delete them.

## [0.1.13] - 2026-12-03

### Fixed

- **The app no longer freezes when it opens after updating to 0.1.12 with a Gmail account.** The first start of 0.1.12 removes the old per-label copies of a Gmail account's messages; on a large mailbox this took many minutes, during which the app did not respond. It now takes seconds. Other large deletions, such as removing an account, are faster too.

## [0.1.12] - 2026-12-03

### Fixed

- **Gmail messages with several labels are shown once.** A Gmail account added over IMAP showed a message once for each of its labels, for example in the Inbox, in All Mail and in a label of yours, and counted it as many times in Unread, Flagged and search. Each message is now shown once, in every folder of its labels; moving it between those folders changes its labels, and Archive removes it from the Inbox. The first sync after the update downloads the account's message list again.

## [0.1.11] - 2026-12-02

### Fixed

- **The main window reopens at the size you left it.** A main window made to fill the screen, or put in full screen, was not remembered unless it had been resized or moved before, so it opened at the default size again. Window sizes and positions are now also written shortly after each change rather than only when the app quits, so they survive a crash or the restart after an update.
- **Starting the app no longer waits for an unreachable rules server.** On an IMAP account whose server does not answer on the rules port (4190), every start of the app held all accounts' mail back for 30 seconds, and the wait came back every 30 minutes. The check now runs beside the mail sync, gives up after 5 seconds, and its answer is remembered across restarts, so new mail of every account shows within seconds of starting. The log also records how long each account's sync took.
- **Unread counts drop as soon as you read a message.** The unread counts of folders, accounts, All Inboxes and the Dock badge could stay higher than the mail you had left to read, for example showing 1 while the Unread filter listed nothing, until the change had reached the server. They now follow your changes at once, also after a sync that runs before the change is sent and after marking messages of several accounts as read or unread in All Inboxes or Unread.

## [0.1.10] - 2026-12-02

### Added

- **Gmail and iCloud Mail accounts with an app password.** When the server found for your address belongs to Google or Apple, adding the account asks for an app password instead of your account password, explains why and links to the provider's page on creating one. If the server refuses it, the sheet stays open and says what to do; a saved app password that stops working is explained the same way in Account details. Spaces pasted with an app password are removed. Not yet checked against real Gmail or iCloud mailboxes.
- **What the server says about a refused sign-in.** When a mail server explains why it refused a password, its words are shown under the error as "Server says", with web addresses in it opening in your browser.
- **New folder on every account.** "New folder…" on an account's header menu, "New subfolder…" on a folder's menu and the shortcut (Cmd+Shift+N on macOS, Ctrl+Shift+E on Windows and Linux) now work on JMAP and IMAP accounts as well as POP. The folder appears at once and is created on the server when you are online. The "On this computer only" note is shown only for POP accounts.

### Changed

- **Switching accounts no longer syncs every account.** Opening another account shows its mail from this computer at once and syncs only that account, and only when it has not been brought up to date recently (within a minute, or five minutes while push is connected). Sync (F9) and start-up still sync every account. This saves about a second of network work per switch with three accounts and no longer holds back new-mail updates of the other accounts.
- **Less work in the background between syncs.** A sync that finds nothing new now brings only the mail up to date; identities, automatic replies, rules, templates, the mailbox quota, shared accounts, calendars and contacts are read when the server reports a change to them, after you change them, at Sync (F9) and start-up, and otherwise every 15 minutes. The five-minute check of IMAP folders other than the Inbox only opens folders whose state changed, also on servers without the `QRESYNC` extension. A change made elsewhere that the server does not report, such as a rule edited in webmail on an IMAP account, can take up to 15 minutes to show; press Sync to read it at once.
- **The outbox is not read while the window is hidden.** It is read again as soon as the window shows.

### Fixed

- **Code and quotes no longer make a message wider than the reading pane.** Code blocks, inline code and long strings without spaces now wrap inside the pane, also in quoted replies, in tables and when the message's own formatting asks for them not to wrap, so you no longer have to scroll a whole message sideways. Ordinary messages look as before.
- **Code pasted from an editor wraps, and a message that is still too wide scrolls sideways.** Code copied from Visual Studio Code and similar editors, and text formatted not to wrap, now also wraps inside the reading pane and keeps its indentation and colours. A message that is still wider than the pane, such as a newsletter with a fixed-width layout or a large picture, can now be scrolled sideways within that message instead of being cut off; scrolling up and down still moves the whole conversation.

## [0.1.9] - 2026-12-01

### Added

- **Window size and position are remembered.** The main window and Settings reopen where you left them, at the same size and, if you had it so, maximized or full screen. Message and composer windows reopen at the size you last used. If the display a window was on is no longer connected, it opens centred on the main display instead of off-screen.

### Fixed

- **A new version is found sooner.** The update check now always asks GitHub for a fresh copy of the release information instead of accepting an older cached one, runs every hour (it was every six hours) and when you come back to the window, and tries once more a minute after a failed attempt. Installing is still your choice.

## [0.1.8] - 2026-12-01

### Added

- **Mailbox space for IMAP and POP accounts.** NoMailer now reads the mailbox quota from IMAP servers that offer it, the same figure webmail such as Roundcube shows, so Account details and the line under the account name work for IMAP accounts as they do for JMAP. A POP account asks the IMAP server on the same host for the quota only, with the account's own sign-in, every few hours; if that does not work, nothing is shown and the account is not affected.

### Changed

- **"No limit set" for mailboxes without a quota.** When the server reports mailbox space but your mailbox has no limit, Account details now says "No limit set on the server" instead of "Not reported by the server", which is kept for servers that do not report it at all.

## [0.1.7] - 2026-12-01

### Added

- **Collapse and expand folders.** Folders with subfolders have an arrow in the folder pane and in Move to folder. Click it, or press Left and Right, to close or open the folder; NoMailer remembers which folders are closed. Hold a dragged message over a closed folder and it opens.
- **View webmail rules.** A rule made in webmail that NoMailer cannot edit, such as forwarding, can now be opened read-only to see what it does, with its Sieve text. Duplicate as new rule copies the parts NoMailer can edit into a new rule and says what was not copied; the original stays as it is.

### Changed

- **Mailbox space under each account name.** The folder pane shows a thin bar and the size of the mailbox under the account name, in place of the meter at the foot of the pane. Hover over it, or tab to it, for how much is used; click it for the account's details. It turns orange above 80 percent and red above 99, and stays visible when the account is collapsed from orange on. Turn it off per account in Account details, General, or from the account's context menu.
- **The name is written NoMailer.** The app, its installers, the website and the documents now write the name as NoMailer. Nothing changes for an installed copy: your accounts, passwords and settings stay where they are, and updates arrive as before. On a Mac the app you installed earlier keeps its file name in Applications.
- **Account details in one form.** The General tab now holds the offline mail settings, which no longer have a tab of their own. The Server, Sharing, Subscription and Remove tabs use the same form layout. On the Server tab, the result of Test, and the reason an account cannot sign in, are shown at the foot of the tab, where they stay visible while you scroll, with the field to fix outlined in red.
- **Sync button.** The Sync command no longer gets a background while it syncs or when you point at it.

### Fixed

- **One Dock icon after an update on macOS.** After installing an update, NoMailer reopened as a second copy while the old one was still quitting, so a second icon could appear in the Dock instead of the one you keep there. NoMailer now waits until the old version has quit and then opens the new one normally, in front of other windows.

## [0.1.6] - 2026-12-01

### Added

- **Rules for POP accounts.** POP accounts get the Rules dialog too. Their rules run on this computer when nomailer downloads mail, so a message lands in its folder, read or flagged, before it shows in the Inbox. They are not synced to webmail or other devices. If webmail filters on the server move mail out of the Inbox, which POP never downloads, the Rules page lists them so you know why that mail is missing.
- **Folders for POP accounts.** You can create your own folders and subfolders on a POP account (New folder, Shift+Cmd+N on a Mac, Ctrl+Shift+E elsewhere), and rename, move and delete them like other folders. They are kept on this computer only. Rules can file mail into them, and follow a folder you rename or move. Deleting a folder for good, or emptying Deleted Items, also deletes the copies left on the mail server.

### Changed

- **A bigger New message button, and a command bar that no longer scrolls.** In the Ribbon, New message (and New event in Calendar, New contact in Contacts) is now 40 px high with a 14 px label, so it stands up to the 52 px commands beside it; the Simplified bar keeps its smaller button. When the window is too narrow, the command bar no longer scrolls or cuts a button in half: the commands that do not fit move into More, from the right end one at a time, and come back as the window widens. More shows how many are inside and lists them first, with their icons and shortcuts. Their shortcuts keep working. Contacts gets a More button for the same purpose, shown only when commands have moved into it.
- **Rules stay in step with webmail.** nomailer now edits the rules webmail uses instead of keeping its own set, so rules made in nomailer show up in Roundcube by name and the other way round. Webmail rules nomailer cannot edit, such as forwarding, are kept exactly as they are; you can move them, switch most of them on or off, or delete them after confirming. If the rules changed in webmail while you were editing, nothing is overwritten: you choose to apply your changes again or keep the webmail version.

### Fixed

- **Version and updates in the title bar.** The version and the Update button promised in 0.1.5 did not appear in the main window, which was not allowed to read the update state. They now show, and the Update button appears when a newer version is available.
- **Help tips in dialogs.** A [?] near the bottom of a dialog showed its tip cut off; tips now float above the dialog and open upwards or leftwards when there is no room.
- **Rules list.** The move, Edit… and Delete buttons of each rule are the same height and line up with its switch.

## [0.1.5] - 2026-11-30

### Added

- **Rules for IMAP accounts.** Rules and Block sender now work for IMAP accounts whose server offers ManageSieve on port 4190. The rules run on the server, so they apply while nomailer is closed. A script another program already activated, for example webmail filters, is shown read-only and only replaced after you confirm; it is deactivated, never deleted.
- **Sync command.** A Sync button next to New message, in every module, syncs all your accounts and sends the Outbox. F9 does the same.
- **Version and updates in the title bar.** The title bar shows the app version, and an Update button when a newer version is available.

### Changed

- **Message list heading.** The folder name is always shown in full, with the account name on a second line, and the Filter and Sort buttons are the same height.

## [0.1.4] - 2026-11-30

### Added

- **Snooze and pin.** Snooze a message until later today, tomorrow, the weekend, next week or a time you choose: it moves to a Snoozed folder and comes back to the Inbox, unread, while nomailer is running. Pin a message or conversation to keep it at the top of its folder. Both are stored on the mail server, so they apply on every device.
- **Templates and quick text.** Save a message as a template, or write one in Settings > Templates, and insert it from the composer's Template button; quick text is a short piece of text inserted at the cursor from the Quick text menu (Ctrl or Cmd+J) or by typing its trigger and a space. They are kept on the server, so other devices and the web client have them, and can be exported and imported as `.eml` files.
- **More list filters.** The message list's Filter menu adds Flagged, To me and Has attachments next to Unread.
- **Trackers blocked and counted.** Remote images that only track opening are blocked, also after Show images, and the reading pane says how many were blocked.
- **Unsubscribe.** Mail from a mailing list shows Unsubscribe, which uses the list's one-click request, a message, or its page. It is not offered for junk mail.
- **Message importance.** High and Low importance are shown in the message list and the reading pane, and can be set in the composer's Options.
- **Save all attachments.** Saves every attachment of a message into a folder you choose.
- **Copy a folder to another account.** Copy a mail folder, optionally with its subfolders, into another of your accounts from the folder's menu or by dragging it there. Messages already in the target are skipped, and the copy can be stopped and resumed.
- **Address book picker.** The composer's To, Cc and Bcc labels, and Cmd+Shift+B (Ctrl+Shift+B), open a dialog to pick recipients from your contacts, contact groups and the organization directory.
- **Offline mail settings.** Settings shows, for each account, how far back message contents are kept on this computer and the storage limit, and lets you change both. The status bar shows the progress of the background download, and search says what it covered.
- **Search scope.** Search the current folder, this account or all accounts; results from several accounts show which account each message belongs to.
- **Sorting conversations.** With conversations on, the list can be sorted by date, sender, subject, size or flag, in either direction.

### Changed

- Settings > Accounts lists each account on one compact row. Everything about an account, including its server settings, password, Repair, offline mail and removal, is in one Account details sheet, opened by clicking the row; no second dialog opens on top of it.
- Adding an account from Settings opens a sheet over the Accounts page.
- When the default account is removed, the next account in the list becomes the default.

### Fixed

- After a repair of a folder's message list that does not fully match the server, the same repair is no longer repeated at every sync.

## [0.1.3] - 2026-11-28

### Added

- **Calendar subscriptions.** Subscribe to a published calendar from a `webcal:` or `https:` address, from the Calendar module or Settings > Accounts. The calendar is read-only, refreshed in the background, and its address is kept in the system's secret store.

### Changed

- Selecting several messages shows the stack of the other selected messages above the last one, where it is easier to see.
- A message whose content is still downloading keeps the reading pane's full height and shows a loading indicator when it takes more than a moment.

### Fixed

- If nomailer cannot open its data at start, it says why instead of closing; data from a newer version offers to download the latest release.
- The frame of the selected row in the message list is no longer cut by the lines between rows.

## [0.1.2] - 2026-11-28

### Added

- **Favourites and Search folders across accounts.** The folder pane lists the Favourites and Search folders of every account together; selecting an account in the rail narrows them to that account.
- **Read-state filter.** The Filter menu in the message list header shows all, unread or read messages of the current folder.
- **Background downloads.** Message bodies of recent mail are downloaded in the background within a per-account window and storage limit, older bodies are evicted first, and the work pauses on Low Power Mode and metered networks on macOS.
- **Repairing account settings.** Settings > Accounts compares an account's settings with those its address publishes and offers to apply them.
- **Selecting several messages** shows the last selected message with the others stacked below it.

### Fixed

- Clicking a new-mail notification opens that message.
- Deleting the open message selects the next one.
- Moving through the list with the arrow keys no longer loads every message passed over, and the mouse hover no longer sticks while the keys move the selection.
- Accounts can be reordered by dragging, in Settings and in the rail, and folders can be moved by dragging.
- Very long recipient lists are collapsed, with a control to show them all.
- An attachment opened from a message comes to the front.
- Switching between accounts in the rail no longer selects Mail on the way.
- POP3 accounts keep their "leave messages on the server" setting when repaired.

## [0.1.1] - 2026-11-25

The first public release. macOS is the primary platform; the Windows and Linux builds are previews that have not been tested by the maintainers yet.

### Added

- **Mail accounts.** Add a JMAP account from an email address, or an IMAP or POP3 account with its SMTP server, found automatically where the provider publishes its settings or entered by hand. Several accounts in one window, with All Inboxes, Unread and Flagged across them.
- **Reading and writing mail.** A conversation view with sanitized HTML and remote images blocked until you allow them; compose, reply, reply all and forward with attachments, drafts, signatures, send later and an optional undo-send delay; delivery and read receipts.
- **Organizing mail.** Folders, flags with due dates and reminders, categories, muted conversations, move, delete and junk; local and server search; rules stored on the server and automatic replies.
- **Working offline.** Changes are queued and sent when the connection returns; new mail arrives through the server's push stream.
- **Calendar.** Day, week and month views, recurring events, reminders, meeting invitations with a scheduling assistant, room booking, and replies to invitations from the reading pane.
- **Contacts.** Address books, groups, contact photos, the organization's directory, and autocomplete while composing.
- **Sharing.** Mailboxes, calendars and address books shared by others, sharing your own, and sending on behalf of a shared mailbox's owner.
- **Moving from Outlook.** Import mail from Outlook PST files, and calendars and contacts from `.ics`, `.vcf` and CSV files; save, open and export `.eml`, `.mbox`, `.ics` and `.vcf` files.
- **Updates.** The app checks for a new release from Settings > About and installs it after verifying its signature.

[Unreleased]: https://github.com/vnappmob/nomailer/compare/v0.1.28...HEAD
[0.1.28]: https://github.com/vnappmob/nomailer/compare/v0.1.27...v0.1.28
[0.1.27]: https://github.com/vnappmob/nomailer/compare/v0.1.26...v0.1.27
[0.1.26]: https://github.com/vnappmob/nomailer/compare/v0.1.25...v0.1.26
[0.1.25]: https://github.com/vnappmob/nomailer/compare/v0.1.24...v0.1.25
[0.1.24]: https://github.com/vnappmob/nomailer/compare/v0.1.23...v0.1.24
[0.1.23]: https://github.com/vnappmob/nomailer/compare/v0.1.22...v0.1.23
[0.1.22]: https://github.com/vnappmob/nomailer/compare/v0.1.21...v0.1.22
[0.1.21]: https://github.com/vnappmob/nomailer/compare/v0.1.20...v0.1.21
[0.1.20]: https://github.com/vnappmob/nomailer/compare/v0.1.19...v0.1.20
[0.1.19]: https://github.com/vnappmob/nomailer/compare/v0.1.18...v0.1.19
[0.1.18]: https://github.com/vnappmob/nomailer/compare/v0.1.17...v0.1.18
[0.1.17]: https://github.com/vnappmob/nomailer/compare/v0.1.16...v0.1.17
[0.1.16]: https://github.com/vnappmob/nomailer/compare/v0.1.15...v0.1.16
[0.1.15]: https://github.com/vnappmob/nomailer/compare/v0.1.14...v0.1.15
[0.1.14]: https://github.com/vnappmob/nomailer/compare/v0.1.13...v0.1.14
[0.1.13]: https://github.com/vnappmob/nomailer/compare/v0.1.12...v0.1.13
[0.1.12]: https://github.com/vnappmob/nomailer/compare/v0.1.11...v0.1.12
[0.1.11]: https://github.com/vnappmob/nomailer/compare/v0.1.10...v0.1.11
[0.1.10]: https://github.com/vnappmob/nomailer/compare/v0.1.9...v0.1.10
[0.1.9]: https://github.com/vnappmob/nomailer/compare/v0.1.8...v0.1.9
[0.1.8]: https://github.com/vnappmob/nomailer/compare/v0.1.7...v0.1.8
[0.1.7]: https://github.com/vnappmob/nomailer/compare/v0.1.6...v0.1.7
[0.1.6]: https://github.com/vnappmob/nomailer/compare/v0.1.5...v0.1.6
[0.1.5]: https://github.com/vnappmob/nomailer/compare/v0.1.4...v0.1.5
[0.1.4]: https://github.com/vnappmob/nomailer/compare/v0.1.3...v0.1.4
[0.1.3]: https://github.com/vnappmob/nomailer/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/vnappmob/nomailer/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/vnappmob/nomailer/releases/tag/v0.1.1
