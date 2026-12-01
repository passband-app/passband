# Changelog

<!-- GENERATED FILE. Every note here is written in
     passband/Sources/Passband/Lib/ReleaseNotes.swift, which is what
     the app's own What's New card reads. Edit that table and re-run
     passband/make-changelog.sh; an edit made here is lost on the
     next release. -->

What each version of Passband brought, on the Mac, on the phone, and
in the daemon behind both. The three ship separately: the Mac app
updates itself, the phone comes through TestFlight, and the daemon is
rolled onto hosted accounts or pulled as an image on a self-host box,
so every note says which one it landed in.

## 0.0.22 (2026-12-01)

The Visual Update

### Mac

- **Meet your new Home.** The sitrep is now called Home. Your mail comes first, with your calendar, packages, bills and receipts beside it
- **A new icon.** Look for the envelope in your Dock
- **See your contacts' photos.** Allow access to Contacts to see photos next to mail from people you know. Contacts stay on your Mac
- A new dark mode in charcoal and steel
- More companies show their logos
- In chat view, the To line over your messages sits on the right
- Usage no longer shows AI costs on hosted accounts
- UI improvements
- Bug fixes

## 0.0.21 (2026-11-19)

Retention Update

### Mac

- Back at your desk, a banner says how much of your mail five minutes would clear, and opens just those
- Passband can be your default mail app
- Copying a sign-in code closes the code panel
- New accounts are named after their address
- In the sitrep, t teaches Passband about all your mail
- Passband downloads as a disk image
- Bug fixes

### Daemon

- Works out which mail is a quick read and which needs real work
- No sign-in alert for a sign-in you just made with a code you copied
- If you stop opening Passband, one short note about the mail it handled for you
- Reaching back through old mail with huge attachments no longer runs out of memory
- Security and dependency updates
- Bug fixes

## 0.0.20 (2026-11-11)

November Update

### Mac

- **Teach Passband in your own words.** Press `t` and say what you want, like never show me policy updates
- **Answer invites and join calls from the calendar.** Reply yes, no or maybe, join the meeting, or add a Google Meet
- **Deeper search.** Ask a question in search and the answer fills the screen once you stop typing
- Press `c` or Enter on a day to make a new event
- ⌘K opens its own chat
- Passband opens on startup
- Reply drafts reopen with their thread
- Discover has been retired
- Smoother scrolling in Reading
- UI improvements
- Bug fixes

### iPhone

- A morning brief on your iPhone about what today holds
- Teach, calendar replies and deeper search

### Daemon

- eBay orders and orders from any store show up on Shipments
- Drop-off receipts are no longer counted as packages
- Events mailed by different senders are matched more carefully
- A new account skips old newsletters on its first sync
- Drafts Claude writes come with a button that opens them in Passband
- Bug fixes

## 0.0.19 (2026-11-04)

First-Run Update

### Mac

- Your first open shows your real inbox while it catches up
- The assistant can take you straight to a page
- Click a guest on an event to open their contact card
- Event pictures arrive with the event
- Smoother flow mode and faster scrolling in All mail
- UI improvements
- Bug fixes

### Daemon

- One calendar entry per event, even when several senders mail about it
- Multi-night tickets read as nights
- Bought tickets go on your calendar, not For your eyes
- Account setup and security mail reach For your eyes when it matters
- A new account's Reading board starts with the last week
- Bug fixes

## 0.0.18 (2026-11-03)

Ashley's Update

### Mac

- Click an email address to write to it
- Logos for more senders
- Copying a login code on the Mac clears it from your phone
- UI improvements
- Bug fixes

### Daemon

- Reply-To warnings only when a known contact's mail fails its checks
- Tells your phone when a login code has been copied
- Security and dependency updates
- Bug fixes

## 0.0.17 (2026-10-31)

Stella's Update

### Mac

- **Sign in with Outlook.** Outlook and Hotmail accounts work alongside Gmail
- A warning when mail is not really from who it says
- Opens from security scanners are no longer counted
- Opens to your last board instantly
- Smaller download
- Incredible speed improvements
- Bug fixes

### Daemon

- Amazon packages show up on Shipments, one per box
- Flags mail sent on someone else's behalf
- Notifies you about more of the mail that matters
- Recovers faster when the model is busy
- Outlook support
- IMAP support for self-host
- Sealed mail is never added to search vectors
- Self-host: the calendar is off until you set SQUELCH_FEATURES=calendar
- Bug fixes

## 0.0.15 (2026-10-27)

Tokyo Update

### Mac

- **Smart clear.** One press clears Reading mail that has run its course
- **Auto-translate.** Mail in another language arrives with an English version
- **Search a year back.** Find mail from before you joined Passband
- **Auto-done.** Mail that is no longer important is cleared automatically
- See opens under mail you sent
- Search mail you wrote with `in:sent` and `from:me`
- Login and security mail is better sorted
- Security notices land in For Your Eyes, not Auth
- Sealed mail opens full height
- Instant account switching, and you stay on the same page
- Much faster
- Bug fixes

### Daemon

- Search reaches a year back
- Translates mail in other languages
- Smart clear
- Closes event mail once the event is over
- Treats breach and security notices as important mail, not sign-ins
- Login codes are never added to the search index
- Your agent works in your timezone
- Your agent can search mail you sent
- Faster and steadier
- Bug fixes

## 0.0.14 (2026-10-08)

Hands Free

### Mac

- **Login codes come to you.** A sign-in code floats over the app you are in. Copy it without opening Passband
- **Agent MCP can write.** Your agent drafts, you send. Choose how much it may do in Settings, under Agents
- **Smart unsubscribe.** `u` now gets through preference pages and forms on its own
- Profile photo
- Delete drafts
- Better reply composer
- Better toasts
- Muse support
- UX improvements
- Bug fixes

### Daemon

- Reads PINs and passcodes as login codes
- Lets your agent draft and send, when you allow it
- Finishes unsubscribes that need a form
- Bug fixes

## 0.0.13 (2026-10-05)

Cleanup Time

### Mac

- **Connect your agents.** Hosted accounts can sign Claude or ChatGPT in to their mailbox from Settings, under Agents
- **Smart block.** When a sender ignores your unsubscribe, block just the mail you did not want
- Ask ⌘K how Passband works
- `⌘F` to find text in an email
- E and S walk Reading from one sender to the next
- Better rule writing
- Auto update
- Better UX
- Bug fixes

### iPhone

- Bug fixes

### Daemon

- Suggests a smart block for senders who ignore an unsubscribe
- Bug fixes

## 0.0.12 (2026-10-01)

Philipp's Update

### Mac

- **"All Mail" overhaul.** Subjects, dates, day headings, filters
- **Flow mode.** Press `space` and clear your inbox faster
- **Zero-effort Unsubscribe.** Pressing `u` handles 98% of unsubscribing
- **Clear a stack.** Hold `e` to clear every email in a Reading stack
- Reading puts articles above promotions
- Better logos in Reading cards
- j and k wrap around on the sitrep. Arrow keys work on Rules and Groups
- Backspace removes a recipient in a reply
- Name an account Personal, Work or anything else
- Click a sender to view their sender profile
- Bug fixes

### iPhone

- All mail has day headings and filters, and finished mail stays visible
- Reading puts articles above promotions
- Reading shows every sender, folded after 8
- Name an account Personal, Work or anything else
- Bug fixes

### Daemon

- Unsubscribes for you
- Triage sorts Reading into articles and promotions
- Writes the sitrep headline, and only ever good news
- Cards carry the sender's real name
- Bug fixes

## 0.0.11 (2026-09-29)

Ethan's Update

### Mac

- Schedule an email for later
- Better draft email UI
- Forwards are kept as drafts too
- Click a sender to see their contact card
- To, Cc and Bcc show in the reader
- Opening an email is instant
- Click a rule to edit it. A half-written rule survives Esc
- Drag a recipient from To to Cc or Bcc
- Space opens the first thing that needs you
- e while hovering a package clears it until its next update
- Wide emails fit the window
- UI improvements
- Bug fixes

### iPhone

- Schedule an email for later
- Keep as many drafts as you want
- Wide emails fit the screen
- One chip for autopay bills

### Daemon

- Scheduled emails wait in the daemon and send on time
- Triage runs on Opus 5.5
- New accounts get triaged while the first sync is still running
- Suggests a rule for a sender from how you treat their mail
- Contact details for the contact card
- Bug fixes

## 0.0.10 (2026-09-27)

The iPhone catches up.

### Mac

- Visual Improvements
- Email subheaders are displayed better
- Search experience tuning
- Bug Fixes

### iPhone

- New intro
- Attach files to emails
- Undo send for 5s
- Search remembers recent searches and finds partial matches
- "Newsletters" is now named "Reading"
- Chat-style emails are bubbles
- Notifications show a readable name and your login code
- Tapping a login-code notification opens your codes
- Settings overhaul

## 0.0.8 (2026-09-25)

Biggest update by far. Now we're a real product?

### Mac

- Rebuilt onboarding
- Attach files to emails
- Undo send for 5s
- New email composer
- Completely overhauled search functionality
- Automatic agentic search
- "Newsletters" is now named "Reading"
- Better reading experience
- New compose and search buttons
- Better package tracking
- Zoom with Cmd+, Cmd- and Cmd-0
- Audit log is moved to settings

### Daemon

- Rebuilt triage from the ground up
- Instant notifications for important emails only
- For Your Eyes is ranked with importance AND recency
- Shipments record the item name, merchant and order numbers
- Login-code emails produce "Your <service> login code is <code>" pushes when the code appears verbatim in the email
- get_inbox_updates and get_thread include the sender's standing instruction (your sender rule's text) with the mail it applies to
- Plus substantial performance improvements and plenty of bug fixes!

## 0.0.7 (2026-09-08)

Deeper search, gmail spam, and 2FA codes the moment they land.

### Mac

- View gmail spam - now you can see your gmail spam tab directly. gmail categorizes this, not Passband
- Better spoof sender protection
- Fun usage page
- The greeting knows your name
- Auth mail arrival is instant. Get 2FA codes without waiting for an LLM to see it
- The dock icon shows how many things are due today
- Rules are grouped by what they do, then by domain
- Groups no longer report a delivery shortfall on individual sends
- Page headers have a subtitle
- Rules, audit and groups pages fill the window again
- Deeper search. When keywords aren't enough, the agent searches alongside the results and points at the answer. Automatic, on request, or off in Settings
- Type from: in search to pick from the people who write to you
- Search results say why they matched
- Search-this-sender moved from s in the reader to f in the list

### iPhone

- New email button in the top right
- Auth page button moved to quick look
- A live login code shows at the top of sitrep
- The composer has been redesigned for better ios usage
- The tracking-pixel switch is desktop only. The account default still decides and review still names a tracked send.
- Push banners for auth mail happen right away
- The app icon shows how many things are due today. Turn on Badges in Settings if you don't see it
- Small UX improvements
- All mac improvements above

### Daemon

- Notifications arrive when the mail does
- A fast lane decides buzz or no-buzz at ingest on Haiku 4.5. The deliberate lane still owns the rest of triage.
- Sealed mail gets a body-free notification path, kind-derived phrase only
- A re-ingest can no longer undo a seal you set by hand.
- Provider spam exists locally now and is structurally excluded from every Passband triage feature
- Empty bodies are no longer stored when a sender's plain-text part is blank beside a full HTML part. This leads to better triage
- Extractors refuse an empty body instead of guessing an amount from the subject, with their own skip stamp.
- Receipt totals parse the whole number and round it
- Better deterministic 2FA detection
- Newsletters don't show in FYE just because you emailed support once
- Support for usage page
- Bills get the same total parsing fix as receipts
- Long bank names are no longer dropped
- Messages skipped for an empty body get extracted once the body arrives
- Sealing a message removes its receipt
- Search finds the best partial match instead of nothing. Exact matches still win
- Search matches word forms. password finds passwords
- Subject words count more than body words in search
- Quoted phrases search for the exact phrase
- Search no longer stalls the daemon on a big mailbox
- Various bug fixes

## 0.0.6 (2026-08-27)

Move through emails faster, better search, and notifications to your phone.

### Mac

- Recency is a factor in search. Old mail is demoted. A clearly better old match still wins. Configurable.
- Settings has a search field.
- Shift-E (and Shift-D) finish the email and open the next one. Plain e and d finish it and close.
- Immediately see new emails for a thread you have open
- CC and BCC everywhere an email is written
- When your mailbox is catching up after a week away, the re-triage screen says so and counts (1,240 of 4,500 messages) rather than telling you the counter has not moved in a while.
- Cmd-Enter saves a rule
- The check now chip is gone from Shipments. Carriers are polled on a schedule.
- No more goddam emdashes

### iPhone

- Mobile notifications finally!!
- Switch accounts, and add one
- Mark emails as done in the thread
- Conversational threads look like message bubbles
- CC and BCC in the composer and the inline reply
- Send to groups that you made in the desktop app
- Attachments open in Quick Look and can be saved to Files.
- All desktop updates

### Daemon

- More easily send mail to yourself
- A CC you emptied stays empty rather than being refilled from the parent.
- Better metrics reporting
- Push notifications have account names, so a phone with two mailboxes never shows one mailbox's business under the other's name
- Better semantic search embedding
- Clearer shipment item names determined by the triage model

## 0.0.5 (2026-08-25)

Groups you can address as one, and a mailbox that says so when it stops working.

### Mac

- Address a group by name. Groups sits at the bottom of the rail on Cmd-6, holds a named audience, and a Groups button beside the To line puts one into an email.
- How a group is addressed is settled once, when you make it: everybody on the To line, everybody blind, or one separate email per person. The review before you send says which of the three you are about to do.
- A group shows what has already gone to it, including the mail you sent those people before the group existed.
- The composer has a Bcc row, on the messages you want one on.
- When your mailbox stops working, Passband says so. An expired Google sign-in used to look exactly like nobody writing to you; now a banner says what broke and since when, and on a hosted account it carries the link that repairs it.
- Re-triage runs in front of you with the queue counting down, instead of a toast over a board still showing the old verdicts.
- One click on a row in Auth opens the mail the code arrived in.
- Shipment cards read as one line, and asking one to check now no longer takes the app down with it.
- The assistant's Opus setting is Opus 5, and a preference saved on the older model moves forward by itself.
- Inviting a friend hands them the waitlist for now. An invite cannot be redeemed until Google's review clears, so the sheet says so rather than minting a code that would bounce.

### Daemon

- Sending to a group one person at a time happens in the background, so a twelve person list goes out without the send timing out, and the Groups page watches it happen.
- A send that reached some of a group and not the rest says so, and says how many of each.
- Blind copies go out blind and are still recorded, so a bcc-only send lists in your sent mail with everyone it actually reached.
- A model outage no longer costs you the rest of the day. A call the gateway turns away for free is refunded to your triage budget, instead of burning the day's allowance in minutes and leaving mail unjudged until midnight.
- The assistant answers again on hosted accounts, whichever model you picked for it.
- A hosted mailbox that lost its Google consent is reconnected by the person who owns it, from the banner, rather than by somebody reaching into the cluster on their behalf.
- Your daemon notices the moment a mailbox loses its sign-in and remembers since when, which is what the banner in the app is reading.

## 0.0.4 (2026-08-24)

Forwarding, reminders, invites, and mail that renders like its sender meant it to.

### Mac

- Forward what you are reading. The f key in the reader opens a composer with the original already in it, quote and attachments and all, and shows you exactly what is going along before you send it.
- Park an email until later. The h key asks when, in the words you would use ("next tuesday", "the 24th"), and the thread comes back at the top of your board on the day you named.
- Invite a friend. The share sheet writes the mail, shows you exactly what is going out, and sends it from your own mailbox under your own name.
- Threads read the way you want them to. Email cards, chat bubbles, or Automatic, which picks per thread from how the conversation actually reads.
- Embedded images render where their sender put them, instead of collecting at the bottom as attachments.
- Notification banners carry the sender's own mark, a brand's logo or a correspondent's initials, so you know who wrote before you open it.
- The window reads as one bar. The email's subject sits up beside the traffic lights, and the mail bar stops shuffling when you switch pages.
- A long thread scrolls without stutter, however far back it goes.
- Unsubscribing or blocking a sender closes the email and moves you on, rather than leaving you holding the thing you just got rid of.
- The banking card clears once you have actually seen it, and stays cleared across a restart.
- The s key in the reader searches everything from that sender.
- This card. New versions say what they brought, once, and never again.

### Daemon

- Senders writing in Chinese, Japanese or Korean arrive as their names instead of a row of question marks.
- Login codes and 2FA mail stay sealed even when they are worded oddly enough to dodge the usual patterns.
- A triage outage no longer costs you mail. Rows stay queued when the model is unreachable and get judged when it comes back, instead of being filed on a guess.
- Reminders and forwarding are served by the daemon, so both work from any client you have paired.
- New mail reaches the screen in seconds. Gmail is polled every five seconds rather than every forty-five, so a login code is in front of you about as fast as it arrives.
- An invite you send goes out through your own Gmail, and the address you sent it to never leaves your machine.

## 0.0.3 (2026-08-18)

Updates that take one click, and a reader that holds still.

### Mac

- A new version arrives as a card in the window with a single Update button that installs it and relaunches, instead of two dialogs asking the same question twice.
- Attachments open in Quick Look, the same panel the Finder uses. Photos render in the column and open on a click.
- A thread reads oldest to newest with the newest parked at the top, and the rail beside it holds still while you scroll.
- Settings stamps the version in the corner, selectable, because that is the first thing any bug report asks for.

### Daemon

- Triage verdicts expire, so a sender you have since taught it about is judged again rather than on a months-old opinion.
- A pattern match no longer decides a tier by itself, and asking for a second opinion buys the model more context rather than just more time.
- Asking for a re-triage outranks the age cutoff, so an old thread can still be reconsidered.

## 0.0.2 (2026-08-14)

Packages that track themselves, and a gate that asks the right question first.

### Mac

- The connect screen asks where your mail should run before it asks for a credential, so the answer you give matches the install you have.
- Newsletter images load over plain HTTP, which is where a surprising amount of newsletter art still lives.
- The shipment card says what the carrier said, not just what the email claimed.

### Daemon

- Package tracking talks to four carriers directly, and a shipment goes quiet seven days after it lands.
- A failed sign-in no longer forfeits the message it was working on.

## 0.0.1 (2026-08-12)

The first build.

### Mac

- Passband, on your desk.

### Daemon

- squelchd, triaging your mail on a machine you control.

