# Data safety draft

For version 2.3.0 (8), using ZXing core 3.5.4 for on-device QR decoding. Sources checked 2026-10-25; feature scope rechecked 2026-12-03. These are proposed Console answers for the current implementation, not a Google approval.

## Scope and transfer content

[Google's Data safety guidance](https://support.google.com/googleplay/android-developer/answer/10787469#collection) defines collection as transmitting data off the device. It excludes end-to-end encrypted data readable only by its sender and recipient. Pneu transfers clipboard content, photos, recordings, files, folders, pairing metadata and optionally new SMS (sender and text), notifications from apps the user picks (app name, package name, icon, time, and the first line of the title and text), the phone's battery level and charging state, and ring commands between the user's own paired devices over direct, certificate-pinned mutual TLS 1.3 connections. No transfer content reaches the developer or a third party; there is no developer server, and only the paired devices hold the keys. These transfers therefore do not count as collection or sharing. Transfer content is encrypted in transit, including over LAN or Tailscale.

Local storage and on-device QR processing are also outside collection. ZXing core is pure Java, Apache-2.0 licensed, and has no network access or telemetry. Pneu has no analytics, advertising or telemetry SDK. User-directed opening/sharing to another app is an expected user action under Google's sharing exception. Tailscale is an optional separate app/service with its own policy.

## Collection and security questions

1. **Does your app collect or share any of the required user data types?** **No** — no data collected / no data shared.
2. **Is all collected user data encrypted in transit?** Not applicable after selecting No; Pneu's device-to-device transfer content is encrypted with pinned TLS 1.3.
3. **Which account-creation methods does the app support?** The app does not allow users to create an account. Pairing devices is not account creation.
4. **Can users request deletion of collected data?** Not applicable; no data is collected. Local deletion behavior is described in [PRIVACY.md](../../PRIVACY.md#storage-and-deletion).
5. **Account-deletion URL?** Not applicable; no Pneu accounts. Do not invent an account-deletion website.
6. **Independent security review / MASA badge?** No; no qualifying assessment has been performed.
7. **Other badges (payments, Families)?** None. This is not a payment app or a child-directed app.
8. **Privacy-policy URL?** https://github.com/StantonMatt/pneu/blob/main/PRIVACY.md — must be live before submission and accessible within the app.

## Data types and usage answers

Select no data types, collection/sharing purposes or retention claims. The No answer should skip those sections. No location, personal/contact/financial/health/calendar information, messages, photos/videos, audio, files/docs, installed-app inventory, browsing/search history, identifiers, diagnostics or app interactions are collected or shared.

## SMS access

SMS messages is off by default and uses `RECEIVE_SMS` only, with prominent disclosure before every permission request. Pneu reads only new SMS broadcasts, not SMS history, contacts, MMS or RCS. Queued SMS stay in memory for at most two minutes, with no message database, transfer history or message logs. The encrypted device-to-device exception above also applies to these messages. This Data safety assessment is separate from the restricted SMS permission declaration.

## Notification access

Show notifications is off by default. Turning it on asks the user to grant Pneu's notification listener in Android settings; access alone sends nothing. Pneu then reads notifications only from the apps the user picks and sends each new one's app name, package name, icon, time, and the first line of its title and text to the paired computers the user chooses, while they are connected. Only show app names omits title and text. If the user picks a messaging app, its notification text is sent like any other. It skips Pneu's own, ongoing, foreground-service, group-summary, silent and secret-visibility notifications and other profiles, never sends replies, actions or attachments, and keeps no notification content on disk on either device. Like other transfers, these go only between the user's own devices over the encrypted device-to-device connection above.

## Battery and ringing

Show battery level (on by default) sends the phone's battery percentage and charging state to connected computers, which keep it only in memory. Allow ringing (on by default) lets a paired computer ring the phone; the phone sends back only whether it is ringing.

## Before submitting

Compare the Console preview against this draft and the privacy policy: **No data collected / No data shared**. Recheck dependencies and their behavior after changes. Closed testing still requires this form.
