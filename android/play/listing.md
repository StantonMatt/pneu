# Play listing draft

English (United States). Copy only each field's text, without the Markdown labels.

## App name

Pneu

## Short description

Send files, folders, clipboard and SMS codes between your phone and computers.

## Full description

Pneu connects your Android phone to your own computers so you can send clipboard content, photos, files and folders between them.

Works with the free Pneu app for your computer: Windows (Microsoft Store), macOS and Linux. Get it at https://stantonmatt.github.io/pneu/. Android 14 or later is required.

Pair each computer by scanning the QR code Pneu shows on it and confirming in Pneu. Connections go directly over your Wi-Fi or Tailscale, with TLS 1.3 encryption and pinned mutual authentication. Away from home, Pneu connects through Tailscale, a free app you install on each device. There is no Pneu server or account.

Send your phone's clipboard with a button, Quick Settings tile, notification action or the Android share sheet. Phone clipboard sending always requires your action. Receive clipboard content and files from paired computers. Optionally keep a searchable clipboard history with pinned items on the phone.

Automatically send new screenshots, photos and screen recordings to selected paired computers. Screenshots are on by default; photos and recordings are off until you enable them. Automatic sending needs photo/video access and runs in the background with a foreground-service notification. Pause sending or change the settings for each computer at any time.

Share files from other Android apps to Pneu, or send a whole folder. Interrupted transfers resume where they stopped, and file transfers can queue for offline computers when configured. Clipboard sending requires a live connection. Received files are saved in Pictures/Pneu, Movies/Pneu or Download/Pneu.

See your phone's battery level on your computers, and ring the phone from a computer to find it. It rings at full alarm volume for up to 30 seconds per ring.

Optional, off by default: show notifications from the apps you pick on the computers you choose, after you grant notification access. Forward new SMS to your computers, with one-time codes masked and copied to the clipboard. On Android 17 or later, getting codes also needs a one-time link to a computer through Android's Bluetooth chooser.

Pneu collects no data and shares no data with the developer or third parties. It has no ads, analytics or telemetry. QR scanning uses ZXing core entirely on your phone. Transfers stay between your own paired devices and are encrypted in transit.

## Console fields

- App or game: App.
- Category suggestion: Tools.
- Price: Free.
- Developer name suggestion: Matthew Stanton (must match verified account details).
- Website: https://stantonmatt.github.io/pneu/
- Support email: OWNER MUST PROVIDE a monitored public support address; GitHub issues cannot replace Play's required email field.
- Support URL / feedback URL where accepted: https://github.com/StantonMatt/pneu/issues
- Phone: optional; supply only if you want it public or Console requires it for your account.
- Privacy policy: https://github.com/StantonMatt/pneu/blob/main/PRIVACY.md (publish it first).

## Closed-test release

Release name: 2.3.0 (8) — closed test

Paste into the release-notes field for en-US:

```text
Pneu 2.3.0.
New: send folders; interrupted transfers resume; clipboard history; see the phone's battery and ring it from a computer; show phone notifications on your computers; forward SMS and one-time codes.
Please test pairing, background sending, notifications, ringing, SMS codes and file transfers. Report problems through GitHub issues without including private content or pairing codes.
```
