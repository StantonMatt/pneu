# Pneu wire protocol v1

This document is normative for independent Kotlin and Rust implementations. MUST,
SHOULD and MAY have their usual RFC 2119 meanings. The protocol crate implements
syntax and framing; certificate verification, clocks, retry queues, durable
storage and these state machines belong to the applications.

## Transport and discovery

The TCP initiator is the **dialer**; the listener is the **acceptor**, independent
of device role. Computers listen on TCP port **47821** by default and, for mesh
links, also dial other computers. The Android phone only dials. One bidirectional,
long-lived TLS connection per peer carries that peer's frames.
Disable Nagle (`TCP_NODELAY`); do not buffer a whole file before transmitting it.
Use bounded buffering, stream hashing and
backpressure. Control frames SHOULD be scheduled between chunks. Concurrent
writers MUST serialize entire frames; never interleave their bytes.

TLS **1.3 only**, mutual authentication, no plaintext fallback. Both endpoints
use self-signed certificates with ECDSA **secp256r1 / P-256** keys (not Ed25519).
Use the TLS 1.3 `ecdsa_secp256r1_sha256` signature scheme and normal TLS 1.3 AEAD
cipher suites. Each endpoint presents one leaf certificate. Its fingerprint is
SHA-256 of the exact DER certificate bytes, represented as 64 lowercase hex
characters without colons. Pin the whole certificate, not SPKI. Renewing or
replacing a certificate requires re-pairing. Keep private keys in platform secure
storage and restrict PC key/config permissions to their owner.

No CA-chain or DNS-hostname validation is performed: addresses are routing hints,
and the certificate fingerprint is the identity. Dialers MUST verify the expected
acceptor pin; acceptors check dialer fingerprint admission immediately after TLS. Both MUST
verify the P-256 public key, certificate self-signature, current certificate
validity dates, and the TLS CertificateVerify signature. A custom Android TrustManager or rustls
verifier MUST NOT bypass CertificateVerify. Disable TLS 0-RTT and session
resumption in v1 so every connection presents and checks both certificates.
An absent certificate or a mismatching acceptor pin fails TLS before protocol traffic.
The acceptor completes TLS for any dialer certificate that passes all cryptographic and
structural checks. Immediately after TLS, before reading any protocol frame, it
checks the client fingerprint. Unless it is paired or admissible under an active
pairing invitation and admission quotas, the acceptor sends `ERROR unauthorized` with a
short message and closes within the 2 s fatal-close bound. Unknown clients count
toward the same total connection and handshake limits. During pairing only,
admitted unknown clients enter the restricted provisional state specified below.
On plain direct links, dialers treat `ERROR unauthorized` from an acceptor
authenticated against the stored pin as a revocation signal ("Pairing lost"),
subject to the readiness fences below. On setup-scoped links it is only a
connection refusal; see Setup membership. It never revokes setup membership.

Each computer advertises mDNS service `_pneu._tcp.local.` (service type `_pneu._tcp`), SRV
port and TXT keys `v=1`, `fp=<computer fingerprint>`. Instance name is for display only.
Android phones discover computers through this advertisement using NsdManager;
computers do not browse mDNS. For each computer peer, the dialer tries: (1) the
last-good LAN endpoint, (2) HELLO address hints learned from that peer, (3)
invitation addresses, (4) Tailscale addresses. The persisted route cache keeps
last-good first, then HELLO hints before invitation fallbacks. Tailscale addresses
always fall in the final category, even when last-good. Preserve candidate order
within a category, trying each once before the next category. mDNS TXT is
untrusted and cannot change a phone's stored pin.
Tailscale `100.64.0.0/10` addresses, including the planned `100.67.144.28`, route
through the phone's Tailscale app. LAN addresses can be IPv4, IPv6 or DNS names.
PC selects QR and mDNS advertisement addresses from the same prioritized
shortlist: Tailscale IPv4, interfaces carrying a default route, then other
physical LAN interfaces.
Exclude Docker/bridge/veth/virbr, loopback, unspecified, multicast and link-local
addresses before applying the eight-address limit. DNS A/AAAA records have no
ordering guarantee; priority governs the selected shortlist. Local interface
discovery failure MUST NOT prevent the TCP daemon from running.

Per endpoint, TCP connect timeout is at most 5 s (1 s for secondary LAN
hints and invitation fallbacks) and TLS handshake timeout is 10 s. A computer
dial sweep has a fixed 30 s deadline including admission waits, DNS, TCP, TLS and
HELLO; reaching it ends the sweep and releases the candidate's socket and permits. After all
candidates fail or the sweep deadline expires, retry after 2, 4, 8, 16, 32, then
60 s, with uniform ±20% jitter. Network changes and user-initiated sends MAY trigger an immediate retry.
Never run parallel connection races to the same peer; independent peer dial loops
may run concurrently. Mesh trust, queues, capabilities, sessions and binding
generations are scoped by peer device ID. Pairing a new device MUST NOT remove or
invalidate any other pairing, receipt, queue or pending action. Re-pairing the
same device replaces only that peer's binding. Saved files remain.
Only one active READY connection per peer is retained. For two computers, if two
authenticated READY connections to the same peer coexist, both endpoints MUST
keep the connection dialed by the lexicographically lower device ID (compare the
32 lowercase hex strings bytewise), and close the other with
`ERROR connection_replaced`. Never close a lone connection merely because the
higher device ID dialed it. Do not deduplicate provisional/pairing connections
before authentication, binding persistence and READY. If duplicates have the same
dialer (including phone reconnects), the newest authenticated READY connection
wins. Registration/replacement MUST be serialized per peer. On a replaced
connection suppress subsequent connection events and pending side effects;
reschedule unacknowledged deliveries on the retained connection. Duplicate close
is not revocation: it MUST NOT delete trust, receipts, settings or queued work.
For a connection without negotiated `mesh`, retain the legacy phone/PC wire and
single-connection replacement behavior for that peer. An old implementation may
still support only one paired device; a mesh implementation MUST NOT evict its
other peers to imitate that local limitation.
An ordinary disconnect does not revoke completed-transfer desktop actions or
admitted clipboard text history; these remain allowed unless the pairing is
revoked or a newer connection is admitted.
While unpairing, refuse new connection registrations for that peer only. Work
admitted under an older pairing MUST NOT mutate the replacement pairing's state
or initiate desktop actions after replacement/unpair completes, even if the
device ID is reused. A failed lifecycle transaction MUST NOT announce successful
pairing or unpairing; report the failure, retain the durable binding and permit
reconnect. The old connection may be closed. Completed files remain untouched.

## Pairing invitation URI

Canonical example (shown on one line in the vectors):

```text
pneu://pair?v=1&name=Office%20PC&fp=<64-lowercase-hex>&addr=192.168.1.10%3A47821&addr=100.67.144.28%3A47821&token=<64-lowercase-hex>&exp=1800000300000
```

Scheme MUST be `pneu`, authority MUST be `pair`; no userinfo, port, path, fragment
or trailing `/`. URI length is at most 8192 UTF-8 bytes. Query fields:

| Key | Cardinality | Meaning |
| --- | --- | --- |
| `v` | exactly 1 | Decimal integer protocol version, currently `1` |
| `name` | exactly 1 | PC display name, 1–128 UTF-8 bytes, no U+0000 |
| `fp` | exactly 1 | PC DER certificate SHA-256, 64 lowercase hex |
| `addr` | 1–8 | Ordered candidate endpoint, `host:port` or `[IPv6]:port` |
| `token` | exactly 1 | Cryptographically random 256-bit secret, 64 lowercase hex |
| `exp` | exactly 1 | Token expiry, Unix UTC milliseconds |

Encode each key/value with UTF-8 percent encoding; canonical spaces are `%20`.
Parsers also accept `+` as a space for form-query compatibility. Reject malformed
percent escapes, invalid UTF-8, unknown keys and duplicate singleton keys.
Addresses have ASCII IPv4, DNS names (labels 1–63 characters, ASCII alphanumeric
with interior hyphens, total at most 253 characters), or bracketed IPv6 literals;
ports are decimal 1–65535. All-numeric/dotted-numeric hosts must parse as IPv4
literals; they are not treated as DNS names. No zones, paths, schemes, credentials
or whitespace.
Do not resolve DNS while parsing. Repeated identical `addr` values are invalid.
Version/expiry parsing is syntactic; the application MUST reject unsupported
versions and locally expired brand-new invitations before dialing. A syntactically
valid unsupported invitation shows **"Update required"**; malformed links remain
invalid. A persisted
pending pairing attempt is recovery, not a brand-new invitation, and MUST be
retried even after its original `exp` has passed. PC's clock is decisive
for token expiry; explain a clock disagreement to the user.

PC generates a token with an OS CSPRNG, keeps it only in memory, and sets `exp`
to creation time + **300000 ms**. Closing the pairing window, expiry, PC restart,
or first successful use invalidates it. A new invitation invalidates the old
one. Do not log tokens or invitation URIs. The invitation is the trust channel
for the computer pin: scan its QR from the actual computer's screen, or copy the
unchanged `pneu://pair` link through a user-trusted channel and paste it in the
joining device's UI. A device with a camera MAY scan the QR, including a computer.
For computer-to-computer pairing the joiner is the dialer and runs exactly the
same invitation/token/pin/expiry flow as the phone. An invitation MUST NEVER be
passed as a command-line argument (including a shell command containing the URI);
a CLI MUST read it from stdin, or use a UI paste field. A bare short numeric code
is forbidden: it would require a separately designed PAKE protocol. Transitive
trust is permitted only by negotiated, locally authorized setup membership below; it is never supplied by an invitation extension or discovery.
Discovery never supplies a trusted replacement fingerprint.

## Mesh (capability `mesh`)

Framing, protocol version (`1`), TLS, pairing invitations and all existing type
numbers remain v1. A connection negotiates mesh semantics **only if both HELLOs
advertise `mesh`**. New senders MUST NOT send PEER_SETTINGS or ordering fields to
a non-mesh peer; they retain the existing v1 clipboard, file, pairing and timer
wire behavior on that connection. Optional HELLO hints are safe to ignore, but
do not by themselves negotiate mesh. Codecs validate syntax; applications enforce
negotiation, authenticated identities, clocks and settings.

Mesh uses direct connections to each selected peer, originator-only fan-out,
device-wide clipboard ordering and synced per-pair settings specified below.
Received content MUST NOT be forwarded automatically, including through a clipboard
watcher. An explicit user-initiated send of previously received content is a new
operation originated by the sending device, with a new `transfer_id` and `hlc`,
and `source_device` set to that device. It excludes the device from which the
content was received. Origin markers plus a bounded recent-content hash set SHOULD
suppress automatic OS echoes.

A version or capability mismatch MUST NEVER unpair a peer, change its binding
generation, or discard queued work. Unsupported versions close with
`ERROR version_mismatch` and show **"Update required"**. Missing `mesh` continues
legacy-compatible features; an attempted mesh-only feature shows **"Update
required"** and waits for an update, rather than sending an unknown type or
reporting pairing lost. `connection_replaced` is never pairing lost.

Existing pairings migrate without re-pairing: preserve device IDs, certificates,
pins, receipts and queued deliveries. Trust is per device, with a **per-peer
binding generation** fencing work admitted under that peer's old binding.
Replacing/revoking one binding advances only its generation; old work cannot
mutate that peer's replacement state or perform clipboard/desktop effects.
Capability/version negotiation does not advance any generation. Unpairing one
peer preserves all other peers and deliveries; local identity MUST remain stable
while any other pairing exists. Re-pairing the same peer preserves pair switches.

## Setup membership (capability `setup`)

`setup` adds **pair once, join your setup** to v1. It requires `mesh`; advertise
both only when the complete membership receive/persistence machinery exists.
It introduces MEMBERS (`22`), not a new pairing handshake, invitation key, shared
secret, administrator or signature. Any locally authorized setup member may
introduce another member or remove one. Trust propagates over existing pinned,
authenticated connections; clipboard/file content still travels directly and is
never automatically forwarded. A legacy peer retains its ordinary direct link.
The detailed wire and lifecycle rules are in MEMBERS below; implementation notes
and shared test inputs are in [setup-membership.md](setup-membership.md).

Each binding has a durable **local setup scope**: `enabled`, `disabled`, or `ask`
(migrated, undecided). It is independent of PEER_SETTINGS, never synchronized as
a sharing switch, and never inferred from a name, address or capability alone.
The pairing confirmation offers **Also link with your other devices**, on by
default; freeze that choice in the existing in-memory attempt. The inviter's
local choice defaults on when opening the invitation. Switching off creates a
plain direct link. Cancellation/recovery retain the existing pairing fences and
NEVER send UNPAIR. Same-binding recovery preserves scope subject to setup-ID
compatibility below. Introduced bindings are locally setup-enabled.

Each device holds one optional random 128-bit `setup_id` (the existing `Id`
format) alongside its roster. It is not a secret, admin or authority: admission
stays by pin. Matching IDs never bypass consent, tombstones, pin uniqueness or
pairing fences; MEMBERS still requires an authenticated, mutually enabled link.

HELLO gains optional `setup`, required when advertising `setup`:

```json
{"scope":"enabled","setup_id":"0123456789abcdef0123456789abcdef"}
```

`scope` is the local decision, never authority to change the receiver's flag.
Omit `setup_id` when unassigned or locally disabled on this link; never send null.
Advertising `setup` without `mesh`, `role` or this object is malformed. Common
nested JSON rules apply; ignore the object unless both negotiate `setup`.
No invitation URI changes are permitted.

After pairing authority and mutual consent, both endpoints evaluate the same
authenticated HELLO pair symmetrically:

| Local/remote persisted setup IDs | Result |
| --- | --- |
| absent / absent | Token pairing: found after mutual opt-in; migration: wait for an advertised ID |
| absent / S (either direction) | The unassigned device joins S after mutual opt-in |
| S / S | Synchronize |
| S / T, S ≠ T | Keep the direct link; exchange no roster |

Apply this to token pairings and existing-link activation: **Link existing
device**, migration offer and Allow. Check compatibility before offering; Allow
refreshes authenticated HELLO and rechecks before enabling. S/T disables this
link's local scope on each end, resolves prompts and reports
**Direct link kept; separate setups not linked**. Compatible same-device repair
or replacement retains scope; reconnect preserves consent but checks IDs before synchronization.
A disabled scope needs explicit local opt-in and a new HELLO before its ID
participates.

For a token pairing with absent/absent and both scopes enabled, the lower
authenticated device ID endpoint generates a fresh random setup ID and
atomically persists it with self and the first other member from the
authenticated binding, then reconnects. The non-proposer waits unassigned
without MEMBERS, retaining consent across
restart until that next authenticated HELLO advertises the persisted ID. It
adopts via the absent/S join transaction (ID, self and first other member), then
reconnects. Synchronize only once both advertise the same persisted ID. The
proposer has no continuing role. Never derive the ID from device IDs, names,
addresses or roster, or reuse a retired ID when founding again.

Serialize one activation at a time device-wide in the lifecycle transaction:
only unassigned → S or idempotent S → S, never automatic S → T. Recheck assignment,
consent, authenticated binding and connection at commit. Concurrent S/T joins:
first durable assignment wins, the other link stays direct. Hold the gate only
for the short local transaction, never over remote exchanges or user prompts.
Persist a local setup generation, advancing on assignment, dissolution and
withdrawal. Bind pending prompts, queued snapshots and receipts to it and recheck
at commit/use, fencing stale work after leave/rejoin even to the same ID.
Reconnect on assignment; the MEMBERS ID backstop rejects any residual race.

Migrate bindings to `ask`, preserving identity, binding generations, settings,
queues and receipts. Both-ask sends no MEMBERS; expose **Link existing device**
to enable an ask/disabled local scope explicitly and reconnect. A compatible
authenticated enabled/ask HELLO offers linking without a roster. The ask
receiver retains one durable prompt per binding/setup generation:
**<name> wants to link your devices. Allow?** Allow refreshes HELLO, rechecks
compatibility and atomically enables; Deny disables. Dismissal retains
the prompt across restart. Capability changes never reset consent; fresh token
pairing after removal creates a new decision. A disabled remote requires its
own explicit opt-in; HELLO or MEMBERS never prompts it. These migration
prompts/actions exclude all re-admission records described below.

Migration Link and Allow are device-wide consent; re-admission Allow below is
per exact key and never enables other bindings. **Link existing device** enables
every local `ask` binding; Allow on any migration prompt does the same and
resolves this device's other pending migration prompts as allowed. `disabled`
bindings are never enabled in bulk. Each binding still activates on its own: the compatibility
table applies per link (an S/T link alone stays direct), its remote endpoint
needs its own enabled scope, and activations serialize as above. Thus a fully
paired phone, PC and Mac need one Link and one Allow on each other device.

Migration MUST NOT found through an absent/absent pair. Only **Link existing
device** founds during migration: if the device has a pending prompt, Link acts
as Allow on it and joins instead of founding. Otherwise, if unassigned, Link
atomically enables local consent on the bindings it covers (including a
`disabled` one the user selected) together with a durable pending-Link record,
reconnects them and waits a bounded time for refreshed authenticated HELLOs.
Discovery is separate from adoption: if any refreshed HELLO, `enabled` or `ask`,
advertises an ID S, Link does not found; it keeps the pending-Link record and
joins S through the absent/S transaction once that peer's scope is enabled (the
UI shows it waiting for that device's Allow). Only when the window ends with no
covered peer advertising an ID does it atomically persist a fresh random setup
ID S with a self-only roster, advance the setup generation and clear the
record, then reconnect advertising S; its offers therefore carry S. After a
restart, a surviving pending-Link record resumes discovery from the start. A
peer that was unreachable during the window and later advertises a different ID
yields S/T and a direct link, as for any other independently founded setup. A self-only Link-founded setup is a normal assigned
setup, with no special replaceability; dissolution rules are unchanged.
Allow, bulk enable and migration offers only join: after mutual opt-in, an
unassigned device may adopt S from whichever authenticated, enabled member first
advertises it, using the absent/S transaction above, then reconnect. There is no
designated migration proposer; loss of the founder does not block adoption via
another enabled member advertising S. An absent/absent migration link does
nothing until one endpoint advertises an ID; S/S synchronizes as usual.
Independent Link taps on two devices with no pending prompts found two setups;
this is the intended no-merge boundary.

Token pairing still enables only its own new link and retains the two-party
absent/absent founding rule. A token pairing completing at the same moment as a
migration join commits on the same device can still race: serialized activation
and the MEMBERS ID backstop keep conflicting assignments as a direct link,
never a merge.

Send MEMBERS only in READY after binding persistence, negotiated `setup`, both
HELLO scopes enabled and matching persisted IDs. Pending/disabled receivers NACK
`unsupported_kind` (`retryable=false`), without merge, clock observation, receipt
or prompt. Before READY or without `setup`, use `ERROR unexpected_message`.
Keepalive/direct traffic continue. Export a binding only after reciprocal enabled
scope and compatible assignment; ask/disabled/legacy pins alone grant no export.
Independently retained members remain in their assigned setup even when their
direct link is ask. Exported trust requires explicit removal to revoke.

## Common types and JSON rules

Folder entry paths are structurally checked relative paths, not FILE_BEGIN
basenames and never filesystem authority. Folder kind remains `file`. Content
identity includes every known content field including `folder`, preserving
existing absent/default semantics, and excludes `resume` and unknown fields.

JSON control payloads are UTF-8 objects without BOM. Required fields listed
below MUST be present; optional fields MUST be omitted when absent (not `null`).
Unknown object fields and unknown HELLO capability strings are ignored. Reject
duplicate known fields, wrong types, invalid values, invalid UTF-8, trailing
non-whitespace, and non-object payloads. JSON field ordering/whitespace is not
significant. Strings have their byte limits after JSON unescaping, in UTF-8.
Message and setting object member names MUST be valid Unicode strings, including
unknown names (escaped unpaired surrogates are invalid).
Known integer fields are unsigned and MUST use JSON integer tokens (decimal
digits, with no minus sign, fraction or exponent). In particular, `-0` is invalid.
For example `1.0` and `1e0` are invalid even though JSON
Schema treats their numeric values as integers. No JSON compression, file
compression or base64 layer exists.

* `Id`: exactly 32 lowercase hex digits, representing 16 random bytes. Device IDs
  persist across launches; transfer IDs are freshly generated with 128 bits of
  CSPRNG entropy per logical operation, then persist until ACK. Reinstallation
  generates a new device ID and requires pairing. The TLS pin is bound to one
  device ID at pairing; a different HELLO ID for a known pin is unauthorized.
  A remote HELLO claiming the receiver's own device ID is always unauthorized,
  regardless of role, certificate or pairing token. Reject it before accepting
  PAIR_REQUEST, installing trust, or changing peer/settings state. Invitation
  previews reject the local certificate fingerprint; the remote device ID is
  checked when HELLO arrives, before sending PAIR_REQUEST.
* `Hash`: exactly 64 lowercase hex digits, SHA-256 of original file bytes.
* `Timestamp`: integer Unix UTC milliseconds in `0..9007199254740991` (JSON's
  exactly representable integer range). Use a wall clock for metadata, a monotonic
  clock for timers; timestamps are never trusted for authorization. Clipboard
  text uses `created_at` for legacy ordering only; mesh keeps it for display.
* `Hlc`: an unsigned 64-bit JSON integer token in `0..18446744073709551615`.
  It is a scalar millisecond hybrid logical clock: wall milliseconds and logical
  increments occupy the **same integer**, with no bit shift, epoch change or
  separately packed counter. One increment means one scalar tick, not necessarily
  one elapsed millisecond. Implementations MUST parse/compare all 64 bits exactly
  (Kotlin must not narrow to signed Long or Double). It is distinct from Timestamp.
* `Nonce`: exactly 16 lowercase hex digits (8 random bytes). It is a string to
  avoid unsigned 64-bit JSON/Kotlin interoperability problems.
* `Kind`: `screenshot`, `photo`, `recording`, `file`, `clipboard_image`. `file` is anything sent
  through the share sheet that is not text.
* No known protocol string field may contain U+0000. Empty clipboard text is valid and clears the
  clipboard. Filenames are 1–255 UTF-8 bytes, never `.` or `..`, and contain no
  `/` or `\`. Receiver MUST choose a safe local basename, reject path traversal,
  and avoid overwrite/symlink attacks regardless of what the sender supplies.

## Frame layout and limits

The 64-GiB stream ceiling includes exact manifest bytes and file content together.
A folder consumes one file slot and one receipt; its offsets address that complete
stream. The 8-MiB manifest cap is a streamed-byte limit, independent of the 64-KiB
control payload cap. Binary chunk layout remains unchanged.

Every frame starts with an unsigned 32-bit **big-endian** length `L`, followed by
exactly `L` bytes. `L` includes the type byte, excludes the four-byte prefix.
There are no delimiters, padding, flags, checksums or alignment requirements.
TCP/TLS reads may split or combine frames arbitrarily.

| Absolute byte offset | Size | Value |
| --- | --- | --- |
| 0 | 4 | `L`, u32 big-endian |
| 4 | 1 | Message type |
| 5 | `L - 1` | Payload |

* Control JSON payload: at most **65536 bytes** (so control `L <= 65537`).
* Chunk data: **1..262144 bytes** (256 KiB); all but the final chunk SHOULD be
  256 KiB. Small chunks are permitted. Empty files use zero chunk frames.
* Maximum frame `L`: **262169** = type (1) + transfer ID (16) + offset (8) +
  chunk data (262144). Maximum complete wire frame: **262173 bytes**.
* `L=0`, oversized frames, unknown type bytes and malformed payloads are fatal.
  Check the length before allocation. Never allocate based on the file's size.
* File size: **0..68719476736 bytes** (64 GiB). MIME: 1–255 UTF-8 bytes.
* Clipboard text: at most **16384 UTF-8 bytes**, additionally subject to encoded
  JSON payload limit (escaping can increase size).
* `source_media_id`: optional nonempty string, at most 256 UTF-8 bytes.
* Exactly one outgoing and one incoming file transfer may be in progress per
  connection. Control traffic, including clipboard text, may interleave. Wait
  for ACK/NACK before the next outgoing FILE_BEGIN. At most one unacknowledged
  clipboard text operation per direction (wait for ACK/NACK before sending the
  next; newer unsent text replaces older unsent text). FILE_CHUNK belongs to its direction's
  active file transfer, never to another connection or device.

256 KiB amortizes framing/TLS/syscall costs for photos and recordings while
keeping memory bounded and allowing frequent control scheduling; per chunk wire
overhead is 29 bytes, about 0.011%. It does not force TLS records to be that size.
Read/write deadlines belong to the caller, not the protocol codec. An I/O error,
truncated frame, canceled mid-frame read/write or deadline while in a frame makes
that connection unusable: close it and reconnect, never continue with that stream.

## Message registry and payload schemas

All messages except FILE_CHUNK have JSON payloads. Type names in vector `decoded`
objects are lowercase snake_case; these names are not carried on the wire.

| Hex ID | Name | Purpose |
| --- | --- | --- |
| `01` | HELLO | Identity/version/capabilities |
| `02` | PAIR_REQUEST | Dialer presents one-time secret |
| `03` | PAIR_RESULT | Acceptor accepts/rejects pairing |
| `04` | PING | Keepalive challenge |
| `05` | PONG | Echo challenge |
| `06` | STATUS | Sender state changed (phone pause) |
| `07` | UNPAIR | Sender forgot this peer |
| `10` | FILE_BEGIN | File metadata, opens receive slot |
| `11` | FILE_CHUNK | Raw binary file bytes |
| `12` | FILE_END | Sender finished bytes |
| `13` | ACK | Durable verified receipt |
| `14` | NACK | Receipt failed |
| `15` (21) | FILE_READY | Resumable transfer starting offset |
| `16` (22) | CANCEL | Cancel sender-owned incomplete transfer |
| `20` | CLIPBOARD | Clipboard text operation |
| `21` | PEER_SETTINGS | Synced directional pair switches (`mesh` only) |
| `22` | MEMBERS | Full setup membership snapshot (`setup` only) |
| `23` | SMS | Ephemeral Android SMS (`sms_v2` + `mesh` only) |
| `30` (48) | BATTERY_STATE | Phone battery sample or clear |
| `31` (49) | RING | Computer start/stop command |
| `32` (50) | RING_STATE | Phone ringing state |
| `33` (51) | NOTIFICATION_EVENT | Phone clear/upsert/remove |
| `7f` | ERROR | Fatal error or graceful close; then close TLS |

The following JSON Schema (2020-12) defines the control payloads. Select the
matching `$defs` entry by message type. `additionalProperties` is allowed for
forward-compatible unknown fields. The common rules and cross-field constraints
in this document also apply (JSON Schema alone cannot enforce UTF-8 byte limits,
unique known fields or filename safety).

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "$defs": {
    "id": {"type":"string","pattern":"^[0-9a-f]{32}$"},
    "hash": {"type":"string","pattern":"^[0-9a-f]{64}$"},
    "timestamp": {"type":"integer","minimum":0,"maximum":9007199254740991},
    "nonce": {"type":"string","pattern":"^[0-9a-f]{16}$"},
    "hello": {
      "type":"object","required":["version","device_id","name","capabilities"],
      "properties": {
        "version":{"type":"integer","minimum":1,"maximum":4294967295},
        "device_id":{"$ref":"#/$defs/id"},
        "name":{"type":"string","minLength":1},
        "capabilities":{"type":"array","maxItems":16,"uniqueItems":true,"items":{"type":"string","minLength":1}},
        "paused":{"type":"boolean"},"sms_activated":{"type":"boolean"},
        "role":{"enum":["phone","computer"]},
        "addresses":{"type":"array","maxItems":8,"uniqueItems":true,"items":{"type":"string","minLength":1}},
        "setup":{"$ref":"#/$defs/setup_hello"}
      }
    },
    "status": {
      "type":"object","required":["paused"],
      "properties":{"paused":{"type":"boolean"}}
    },
    "unpair": {"type":"object"},
    "pair_request": {
      "type":"object","required":["token"],
      "properties":{"token":{"$ref":"#/$defs/hash"}}
    },
    "pair_result": {
      "type":"object","required":["accepted"],
      "properties": {
        "accepted":{"type":"boolean"},
        "code":{"enum":["invalid_token","expired_token","pairing_closed","already_paired","storage_failed"]},
        "message":{"type":"string"}
      },
      "if":{"properties":{"accepted":{"const":false}}},
      "then":{"required":["code"]},
      "else":{"not":{"anyOf":[{"required":["code"]},{"required":["message"]}]}}
    },
    "ping": {
      "type":"object","required":["nonce"],
      "properties":{"nonce":{"$ref":"#/$defs/nonce"}}
    },
    "pong": {"$ref":"#/$defs/ping"},
    "file_begin": {
      "type":"object","required":["transfer_id","file_name","mime","size","sha256","kind","created_at"],
      "properties": {
        "transfer_id":{"$ref":"#/$defs/id"},
        "file_name":{"type":"string","minLength":1},
        "mime":{"type":"string","minLength":1},
        "size":{"type":"integer","minimum":0,"maximum":68719476736},
        "sha256":{"$ref":"#/$defs/hash"},
        "kind":{"enum":["screenshot","photo","recording","file","clipboard_image"]},
        "created_at":{"$ref":"#/$defs/timestamp"},
        "source_media_id":{"type":"string","minLength":1},
        "hlc":{"$ref":"#/$defs/hlc"},
        "source_device":{"$ref":"#/$defs/id"},
        "sensitive":{"type":"boolean"},
        "resume":{"type":"boolean"},
        "folder":{"$ref":"#/$defs/folder"}
      },
      "dependentRequired":{"hlc":["source_device"],"source_device":["hlc"]}
    },
    "folder": {
      "type":"object","required":["manifest_len"],
      "properties":{"manifest_len":{"type":"integer","minimum":1,"maximum":8388608}}
    },
    "file_ready": {
      "type":"object","required":["transfer_id","offset"],
      "properties":{"transfer_id":{"$ref":"#/$defs/id"},"offset":{"type":"integer","minimum":0,"maximum":68719476736}}
    },
    "cancel": {
      "type":"object","required":["transfer_id"],
      "properties":{"transfer_id":{"$ref":"#/$defs/id"}}
    },
    "battery_state": {
      "type":"object","properties":{"level":{"type":"integer","minimum":0,"maximum":100},"charging":{"type":"boolean"}},
      "dependentRequired":{"level":["charging"],"charging":["level"]}
    },
    "ring": {"type":"object","required":["action"],"properties":{"action":{"enum":["start","stop"]}}},
    "ring_state": {"type":"object","required":["ringing"],"properties":{"ringing":{"type":"boolean"}}},
    "notification_event": {
      "type":"object","required":["action"],
      "properties": {
        "action":{"enum":["clear","remove","upsert"]},"key":{"$ref":"#/$defs/id"},
        "app_package":{"type":"string","minLength":1,"maxLength":255},
        "app_label":{"type":"string","minLength":1,"maxLength":128},
        "time":{"$ref":"#/$defs/timestamp"},"title":{"type":"string","maxLength":1024},
        "text":{"type":"string","maxLength":8192},"icon_png":{"type":"string","minLength":2,"maxLength":16384,"pattern":"^([0-9a-f]{2})+$"}
      },
      "oneOf": [
        {"properties":{"action":{"const":"clear"}},"not":{"anyOf":[{"required":["key"]},{"required":["app_package"]},{"required":["app_label"]},{"required":["time"]},{"required":["title"]},{"required":["text"]},{"required":["icon_png"]}]}},
        {"properties":{"action":{"const":"remove"}},"required":["key"],"not":{"anyOf":[{"required":["app_package"]},{"required":["app_label"]},{"required":["time"]},{"required":["title"]},{"required":["text"]},{"required":["icon_png"]}]}},
        {"properties":{"action":{"const":"upsert"}},"required":["key","app_package","app_label","time"]}
      ]
    },
    "file_end": {
      "type":"object","required":["transfer_id"],
      "properties":{"transfer_id":{"$ref":"#/$defs/id"}}
    },
    "ack": {
      "type":"object","required":["transfer_id","deduplicated"],
      "properties":{"transfer_id":{"$ref":"#/$defs/id"},"deduplicated":{"type":"boolean"}}
    },
    "nack": {
      "type":"object","required":["transfer_id","code","retryable"],
      "properties": {
        "transfer_id":{"$ref":"#/$defs/id"},
        "code":{"enum":["hash_mismatch","size_mismatch","storage_failed","disk_full","not_writable","unsupported_kind","id_conflict","clipboard_unavailable"]},
        "retryable":{"type":"boolean"},
        "message":{"type":"string"}
      }
    },
    "clipboard": {
      "type":"object","required":["transfer_id","text","created_at"],
      "properties":{"transfer_id":{"$ref":"#/$defs/id"},"text":{"type":"string"},"created_at":{"$ref":"#/$defs/timestamp"},"origin":{"enum":["clipboard","share"]},"hlc":{"$ref":"#/$defs/hlc"},"source_device":{"$ref":"#/$defs/id"},"sensitive":{"type":"boolean"}},
      "dependentRequired":{"hlc":["source_device"],"source_device":["hlc"]}
    },
    "sms": {
      "type":"object","required":["transfer_id","sender","text","received_at"],
      "properties":{"transfer_id":{"$ref":"#/$defs/id"},"sender":{"type":"string"},"text":{"type":"string"},"received_at":{"$ref":"#/$defs/timestamp"}}
    },
    "hlc":{"type":"integer","minimum":0,"maximum":18446744073709551615},
    "peer_setting": {
      "type":"object","required":["key","enabled","hlc","writer_device"],
      "properties": {
        "key":{"type":"string","pattern":"^[0-9a-f]{32}/[0-9a-f]{32}/(clipboard|automatic_media|sms)$"},
        "enabled":{"type":"boolean"},
        "hlc":{"$ref":"#/$defs/hlc"},
        "writer_device":{"$ref":"#/$defs/id"}
      }
    },
    "peer_settings": {
      "type":"object","required":["transfer_id","settings"],
      "properties": {
        "transfer_id":{"$ref":"#/$defs/id"},
        "settings":{"type":"array","minItems":1,"maxItems":4,"items":{"$ref":"#/$defs/peer_setting"}}
      }
    },
    "setup_hello": {
      "type":"object","required":["scope"],
      "properties":{"scope":{"enum":["enabled","disabled","ask"]},"setup_id":{"$ref":"#/$defs/id"}}
    },
    "member_reach": {
      "type":"object","required":["addresses","relay","hlc","writer_device"],
      "properties": {
        "addresses":{"type":"array","maxItems":8,"uniqueItems":true,"items":{"type":"string","minLength":1}},
        "relay":{"type":"array","maxItems":0},
        "hlc":{"$ref":"#/$defs/hlc"},
        "writer_device":{"$ref":"#/$defs/id"}
      }
    },
    "member_readmits": {
      "type":"object","required":["hlc","writer_device"],
      "properties": {
        "hlc":{"$ref":"#/$defs/hlc"},
        "writer_device":{"$ref":"#/$defs/id"}
      }
    },
    "member": {
      "type":"object","required":["device_id","fingerprint","role","name","status","hlc","writer_device"],
      "properties": {
        "device_id":{"$ref":"#/$defs/id"},
        "fingerprint":{"$ref":"#/$defs/hash"},
        "role":{"enum":["phone","computer"]},
        "name":{"type":"string","minLength":1},
        "status":{"enum":["member","removed"]},
        "hlc":{"$ref":"#/$defs/hlc"},
        "writer_device":{"$ref":"#/$defs/id"},
        "reach":{"$ref":"#/$defs/member_reach"},
        "readmits":{"$ref":"#/$defs/member_readmits"}
      }
    },
    "members": {
      "type":"object","required":["transfer_id","setup_id","members"],
      "properties": {
        "transfer_id":{"$ref":"#/$defs/id"},
        "setup_id":{"$ref":"#/$defs/id"},
        "members":{"type":"array","minItems":1,"maxItems":64,"items":{"$ref":"#/$defs/member"}}
      }
    },
    "error": {
      "type":"object","required":["code"],
      "properties": {
        "code":{"enum":["version_mismatch","unauthorized","unexpected_message","malformed_message","frame_too_large","unknown_message","timeout","busy","connection_replaced","closing"]},
        "message":{"type":"string"},
        "supported_version":{"type":"integer","minimum":1,"maximum":4294967295}
      }
    }
  }
}
```

HELLO name is 1–128 UTF-8 bytes and is the device's display name shown by the
other side. HELLO `paused` (phone only, default false when omitted) reports
whether the phone's automatic sending is paused. Optional phone-only
`sms_activated` is a boolean, advertised only as an authenticated UI hint alongside
`sms_v2`: true once the phone has enabled SMS at least once, retained after disabling
it. It makes the desktop SMS settings section visible; it grants no delivery
permission and does not change the pair's SMS register. Missing means false for
this visibility hint. Old HELLO decoders ignore this optional field.
`name` remains required; it is already the display hint, so no second optional
name is added. Optional `role` is `phone` or `computer`; mesh implementations
MUST send it and require it from a mesh peer. It controls applicable pair settings
and dial/listen behavior, never trust or authorization. For legacy peers infer
the existing phone/computer role from the legacy link context, not a universal
"absent means phone" default.
Do not act on new `role`/`addresses` hints until both HELLOs negotiate mesh.

Optional `addresses` is an ordered list of 0–8 distinct endpoint strings using
the invitation `addr` grammar. Computers SHOULD send their current listening
endpoints so a paired computer can later dial them; phones omit it. An empty
list advertises no current endpoints. Apply the same interface exclusions and
shortlist policy as discovery. Only accept these hints after authenticating the
HELLO ID/certificate binding (or persisting a successful pairing). Hints refresh
routing candidates, never pins, device IDs or trust; absence preserves cached
addresses, and an empty list does not erase invitation or last-good caches.

STATUS (`06`) carries the sender's current `paused` state; the phone sends it in
READY whenever the user pauses or resumes. It has no receipt. A PC MAY send it
with `paused=false` but v1 PCs never do.

UNPAIR (`07`), payload `{}`, means the sender has deleted its pairing with the
receiver. On a setup-scoped link it invokes local withdrawal without reciprocal
global tombstones; see Admission, readiness and removal below. Otherwise the
receiver deletes the peer's pin, device binding and dedupe records,
shows the unpaired state only after durable removal succeeds, and closes the
connection; the sender sends UNPAIR only after its own durable removal succeeds,
then closes too
(best-effort `ERROR closing` first). Either side may send it in READY. If the peer
is offline, it learns of the unpairing on its next connection attempt (pin
mismatch or `unauthorized`).

CLIPBOARD `origin` (default `clipboard` when omitted) is `share` when the text or
link came from the share sheet rather than the clipboard; receivers treat both
the same except for labelling.

`disk_full` and `not_writable` NACKs mean the receiver could not store the file
in its configured folder. The receiver does not keep a copy; the sender retries. Each capability is 1–64 UTF-8 bytes; at most 16
unique entries. Defined capabilities are `files`, `clipboard_text`,
`clipboard_image`, `mesh`, `setup`, `file_resume_v1`, `folder_v1`,
`battery_v1`, `ring_v1`, `notifications_v1`, `sms_v2`. Advertising `clipboard_image` requires `files`;
`setup` requires `mesh` and the HELLO setup object above. Capabilities
mean ability/willingness to receive that feature, not permission to bypass local
settings. Send a feature only if the receiving HELLO advertises it. Both sides
always implement ACK/NACK, HELLO, ERROR and keepalive. Unknown capabilities are
ignored; local policy MAY NACK an advertised feature (for example after disabling
clipboard in settings). `message` strings in PAIR_RESULT/NACK/ERROR are optional
human-readable diagnostics, at most 512 UTF-8 bytes; never branch on them.
`version_mismatch` ERROR MUST include `supported_version`; other ERROR codes MUST
omit it. Future HELLO versions must retain the v1 HELLO envelope for negotiation.
The phone advertises the existing `files` capability only once its file receive
state machine is implemented; this enables FILE_BEGIN/CHUNK/END in that direction
without new message types. Codec support alone is not receive capability.

| Capability | Advertiser and exact gate |
|---|---|
| `file_resume_v1` | Both endpoints, requires `files`; bilateral support enables `resume:true`, READY and CANCEL. Capability alone never makes a BEGIN resumable. |
| `folder_v1` | Receiver, requires `files` + `file_resume_v1`; folder sending also requires bilateral resume. Sender need not advertise folder reception. Android gate: Folder streams below. |
| `battery_v1` | Receiving computer; phone sends only to that computer. |
| `ring_v1` | Phone advertises only while global Allow ringing is on; computer advertises to declare RING_STATE receive support. Commands and state require bilateral support. This prevents broadcasting a new message type to legacy computers. |
| `notifications_v1` | Receiving computer; never grants phone-side access by itself. |

Current authenticated HELLO governs emission. Cached capabilities only label offline
queues: without a fresh HELLO, connect to check support. Missing support requires
an update and does not revoke trust. Codec support alone never advertises a capability.

FILE_CHUNK payload is binary, with these **absolute frame offsets**:

| Offset | Size | Meaning |
| --- | --- | --- |
| 0 | 4 | `L = 25 + data_length` |
| 4 | 1 | `0x11` |
| 5 | 16 | Transfer ID bytes, decoded from FILE_BEGIN's 32 hex digits |
| 21 | 8 | Unsigned u64 big-endian byte offset into original file |
| 29 | 1–262144 | Raw bytes, no encoding |

Offset starts at zero and equals bytes already received for this transfer.
FILE_READY offset is an unsigned integer token in 0..active BEGIN.size; invalid
range is malformed_message. It is not required to align to chunks. Legacy transfers
start at zero; resumable chunks start at the authorized READY offset.

Offset plus chunk data length MUST be at most 64 GiB (check `offset <= MAX_FILE`
and `data_length <= MAX_FILE - offset`, without overflowing addition). Non-contiguous offsets, wrong IDs or chunk data beyond
declared size are fatal `unexpected_message` violations. FILE_END carries only
the transfer ID; the final byte count and digest are already declared in BEGIN.
An END with fewer bytes produces `NACK size_mismatch`, not an ACK.

CLIPBOARD represents text (including links). Images use FILE_BEGIN with
`kind=clipboard_image`, a MIME beginning with `image/` and a nonempty subtype,
and ordinary FILE_CHUNK/FILE_END/ACK. ACK for
an image means the verified file and dedupe record are durable, even if setting
the system clipboard is optional or fails afterwards. A text ACK means the text
was applied and its bounded dedupe history committed, or it was stale/duplicate.
OS denial produces `clipboard_unavailable` and retains no pending text. Clipboard
application is a best-effort side effect, not an exactly-once OS guarantee.
Suppress clipboard watchers for received operations; never echo them with new IDs.

CLIPBOARD and FILE_BEGIN with `kind=clipboard_image` MAY carry an optional boolean
`sensitive` (default false). Senders MUST include `"sensitive":true` when the
source clipboard is marked sensitive and MUST omit the field otherwise. Computer
senders MUST continue to skip sensitive local clipboard content entirely.
Receivers MUST apply a sensitive item as usual, MUST NOT retain it in user-visible
clipboard history, and SHOULD mark the resulting clipboard sensitive where the
platform permits it: KDE `x-kde-passwordManagerHint=secret`, macOS
`org.nspasteboard.ConcealedType`, Windows exclusion formats, and Android
`ClipDescription.EXTRA_IS_SENSITIVE`. The field has no meaning for other file
kinds. Older peers ignore this additive field under the unknown-field rule.

## Connection and pairing state machines

Battery, ring and notification messages require READY, authenticated `mesh` roles,
the negotiated capability, and the specified phone/computer direction. Ring requires
bilateral support. They are forbidden in provisional pairing, on phone-to-phone
links and as forwarded traffic. Recognized unnegotiated/wrong-direction frames
are fatal `unexpected_message`; malformed payloads are `malformed_message`;
unassigned types remain fatal `unknown_message`. Changes to HELLO capabilities
require reconnect, never a second HELLO. Dispatch readiness, final receipts and
cancellation by phase; receipt waiters never hold the writer while waiting.

1. **DISCONNECTED → TCP → TLS.** Dialer authenticates acceptor against invitation/stored pin.
   The acceptor requires a cryptographically valid client certificate and completes TLS
   before checking fingerprint admission. An unknown fingerprint outside an
   active pairing window, or denied by admission quotas, receives
   `ERROR unauthorized` and closes before the acceptor reads any frame. During a pairing window,
   admitted unknown clients may proceed only into a restricted provisional state.
   Limit provisional connections to one and rate-limit admission/token failures
   locally; total connection and handshake limits also cover unknown clients.
2. **HELLO exchange.** Dialer sends HELLO first within 10 s of TLS completion. The acceptor
   replies with HELLO within 10 s of receiving it. No other message is allowed
   before both HELLOs except ERROR. Each endpoint sends HELLO exactly once.
   A version other than 1 yields `ERROR version_mismatch` with
   `supported_version=1`, then close; no downgrade and no queued work is lost.
3. **Known dialer → READY.** The acceptor verifies the HELLO device ID matches its stored
   certificate binding. Dialer verifies the acceptor's HELLO ID matches the stored binding
   after the first pairing. Failure is `unauthorized`. Neither side sends
   PAIR_REQUEST/PAIR_RESULT for a normal authenticated reconnect.
4. **Unknown dialer → PAIRING.** Only the dialer may send PAIR_REQUEST and only the acceptor may
   send PAIR_RESULT. Request must arrive within 10 s after HELLO exchange; no
   application frames or keepalives are allowed in this restricted state. Dialer
   waits at most 10 s for the result. The acceptor checks window/expiry and compares the
   secret in constant time. The acceptor binds the TLS-presented fingerprint to HELLO
   device ID and durably stores it, then atomically consumes the invitation
   before returning `{"accepted":true}`. Storage failure rejects without
   consuming the token; never report success before persistence. A valid invitation
   replaces only the binding for the same peer device ID, including when its
   certificate changed; it MUST NOT affect other pairings. Concurrent attempts cannot both consume an invitation.
   `already_paired` remains a recognized v1 code for compatibility, but the acceptor
   does not use it to reject replacement pairing.
5. **PAIR_RESULT accepted → READY.** Dialer durably stores the acceptor's pin, HELLO device
   ID and addresses. The acceptor may send application data immediately after success;
   dialer processes it only once its own pairing state is persisted. Rejection
   sends accepted=false plus code, then closes TLS. The acceptor checks failures in order:
   closed window, expiry, token mismatch, storage.
   Lost success response is recoverable: the phone reconnects with the same cert
   and repeats PAIR_REQUEST from its in-memory attempt as specified below. The
   already-bound acceptor returns accepted=true without requiring a new token.
6. **READY → CLOSED.** Either endpoint may send ERROR, then orderly TLS close;
   peer does not reply with ERROR. ERROR is legal in every post-TLS state. On
   fatal decode/I/O failures, best-effort ERROR is optional; never wait to drain
   an attacker-supplied length. Close within 2 s. EOF without ERROR is normal
   network loss and triggers reconnect for pending work.

A dialer cannot distinguish known/unknown admission from HELLO alone.

**Phone dialer.** A phone dialer holds one app-scoped, in-memory pairing attempt
with a unique attempt ID, invitation, and frozen per-peer install fence. At scan it
captures the prior binding by pin (or absence) and its lifecycle revision; at the
first authenticated HELLO it fixes the remote device ID and the prior binding and
revision for that ID. Retries never refresh this fence. Installation requires both
captured targets to be unchanged; changes to unrelated peers do not invalidate the
attempt. Starting a repair also invalidates older connection outcomes for its
target. Explicit unpair cancels an attempt targeting that device; connection loss
never cancels an attempt.

If PAIR_RESULT is lost, the phone keeps this attempt and reconnects using its pin
and sends PAIR_REQUEST again, even after the invitation's `exp`. Only a brand-new
attempt is subject to the local expiry check. Activity or service recreation within
the process preserves the attempt; process death abandons it and requires a
re-scan. Rejection or local cancellation ends the attempt. Cancellation invalidates
its ID before closing transport, sends no UNPAIR, and does not undo acceptance by
the computer. Re-scanning can recover the computer's retained binding using the
known-certificate recovery exception below. Accepted=true durably installs the
binding before processing application data. Any outstanding delivery cleanup is
journaled with the installation and resumes after a crash without reinstalling or
advancing its generation again. The old binding remains until installation.

A re-scan with the same pin and device ID is idempotent: retain the generation,
queue, receipts and switches, and clear pairing loss. A different certificate for a
known device ID may replace that binding only if the prior is lost, under the
frozen fence, using its existing capacity slot and preserving switches. Otherwise
the phone requires the user to unpair it first; there is no replacement prompt
during the handshake. A known certificate claiming a different device ID fails
closed without automatic replacement.

**Computer joiner.** A computer joiner holds its attempt in memory only. Only one
unresolved computer join is allowed, including a preview awaiting confirmation. A
new join MUST fail with a pairing-in-progress error until the existing attempt
completes, is definitively rejected, or is cancelled locally. Display errors,
including TLS or fingerprint mismatch, MUST NOT replace the attempt.

If PAIR_RESULT is lost, the joiner reconnects using the same token and pin and
sends PAIR_REQUEST again, even after the invitation's `exp`. Only a brand-new
invitation is subject to the local expiry check. A definitive rejected result ends
the attempt; storage failures, missing rejection codes and generic admission denials
remain retryable. A computer joiner restart abandons its in-memory attempt; the
user pairs again with a fresh invitation.

At the first PAIR_REQUEST, once HELLO is known, a computer joiner captures the
acceptor's device ID, its local pairing tombstone generation, and the current
admission entry for the invitation fingerprint. Retries MUST NOT refresh this
per-peer install fence. At accepted=true, under the pairing gate, the joiner
installs only if all three remain unchanged. Otherwise it finishes without
installing: report paired if that fingerprint is now bound to that device ID,
and cancelled otherwise. Other peers' pairing changes do not invalidate this fence.
Cancellation is local and immediate; a computer join attempt NEVER sends UNPAIR.
An unconfirmed inviter binding is harmless: the next pairing reuses it through the
known-certificate recovery exception, and the user can remove it. It has no
time-based expiry.

A newly accepted computer binding MUST survive speculative reverse-dial admission
failures while its joiner may still be persisting or recovering PAIR_RESULT.
Destructive handling of reverse-dial unauthorized is deferred until there is proof
that the joiner persisted its binding: joiner-initiated READY-loop PING traffic on
a session after PAIR_RESULT, or a reverse dial accepted by the joiner's acceptor
(which accepts only known certificates outside pairing). A PONG on the pairing
connection is not evidence: the joiner may answer PING before persisting.
Readiness evidence is durable and scoped to the pairing generation.

For a certificate already bound to the same HELLO device ID, the acceptor MUST answer
PAIR_REQUEST with PAIR_RESULT accepted=true, without rechecking the token, expiry
or pairing window, then enter (or remain in) READY. This is an idempotent recovery
exception, also legal after a normal known-client HELLO; a second PAIR_REQUEST on
the same connection is unexpected_message. A mismatched device ID remains
unauthorized. A paired dialer without a pending attempt sends no PAIR_REQUEST.
No duplicate HELLO is required. Application frames arriving during recovery must
wait until the dialer's binding has been persisted.

## Mesh clipboard ordering

On a mesh connection CLIPBOARD MUST include both `hlc` and `source_device`.
The latter MUST equal the authenticated sending peer's device ID: there is no
automatic content forwarding. `created_at` stays a Timestamp for display, never the mesh
ordering key. The same optional fields are carried on image FILE_BEGIN messages
to order deferred clipboard effects; these fields occur together or are both
absent, and require a MIME beginning with `image/` and a nonempty subtype.
They are mandatory for `kind=clipboard_image` on mesh and SHOULD be supplied on
other image transfers so existing optional copy-received-image actions work.
All syntax codecs accept
legacy messages without either field. On a negotiated mesh link, an unstamped
CLIPBOARD or clipboard-image BEGIN is a fatal `ERROR malformed_message` (retain
trust and queues); MUST NOT silently fall back to `created_at` ordering. On a
non-mesh link send neither field and use the legacy rules.

An authenticated peer claiming a different `source_device`, or a mesh HELLO
without `role`, is `ERROR malformed_message`, not a revocation signal.

Each device maintains one HLC `last_seen` and **one applied register for the whole
device**, `(hlc, source_device)`, initially empty. Do not use one applied register
per peer. For each local clipboard copy (text or image) or explicit originating
text-share action, atomically assign
`hlc = max(now_ms, last_seen + 1)`, set `source_device` to the local device ID,
and advance both `last_seen` and the applied register before originating fan-out.
`now_ms` is nonnegative Unix UTC milliseconds. Persist the clock/register so a
restart or clock rollback cannot reuse an older local stamp. Checked addition is
required; at u64 exhaustion stop originating new stamped operations and report a
clock error, never wrap. Every recipient of one operation receives the same
stamp; retries preserve it.

Before observing any incoming HLC, reject `hlc > now_ms + 60000` with fatal
`ERROR malformed_message` and report clock disagreement; use overflow-safe
comparison. **Reject**, do not clamp, so a given operation has the same ordering
key everywhere. Do not advance `last_seen`, the register, receipts or settings on
this error. A syntactically valid u64 can therefore fail session clock validation.
After identity, negotiation and skew validation, advance
`last_seen = max(last_seen, incoming_hlc)`, even for stale valid operations. The
next local operation increments this observed maximum with the formula above.

Compare keys lexicographically by unsigned HLC, then by the lowercase hex device
ID; **greater wins**, including the greater device ID on equal HLC. An incoming
clip is eligible only if its key is strictly greater than the applied register
(or the register is empty). Retained-ID conflicts still NACK `id_conflict`.
Stale text ACKs `deduplicated=true` without an OS effect. An eligible copy identical
to the known current content also ACKs `deduplicated=true` without an OS write,
while advancing the register and recording its receipt. New eligible
text retains the existing reserve/apply/finalize/ACK transaction and bounded
recent-ID history, with `hlc`/`source_device` included in metadata equality.
Failure NACKs `clipboard_unavailable`, does not advance the applied register and
does not leave pending text. Observed `last_seen` need not roll back on failure.

The eligibility, current pair setting and binding-generation checks MUST run
again **immediately before the OS clipboard side effect**, serialized with local
copies and all other incoming clipboard effects. A queued older operation cannot
apply after a newer local or remote one. Advance the register only for an applied
incoming value; a stale queued effect is dropped. A file-based clipboard image
uses its BEGIN stamp when its deferred action runs, not FILE_END time or file
mtime. File placement and file ACK remain durable even when its clipboard action
is stale, disabled or fails. An image without an ordering stamp MUST NOT bypass
this register by triggering an automatic clipboard write on a mesh link;
non-clipboard file saving and notifications continue. This missing-stamp rule
applies to images; ordinary files may be offered as local file references without
a sender stamp. A Linux received-file group retains its first file's ordering
key (the BEGIN stamp, or receive-start time for an unclocked regular file).
On mesh links, the receive-start clock is reserved above both the applied register
and clocks of previously accepted clipboard operations still in flight, including
SMS codes.
Expanding that same group is allowed at the same key only while it remains the
current clipboard value; it must never overwrite a newer local or remote copy.
For an image file that did
not originate as a local clipboard copy, assign its stamp once at operation
creation using the local HLC formula, advancing `last_seen` but not the local
applied clipboard register. This includes automatic screenshots/photos. It does
not create a local clipboard effect on the sender.
The global applied register survives unpairing any one peer; only that peer's
receipts/history are cleared, so another peer's old clip cannot overwrite it.

Legacy incoming text on a mixed mesh/legacy device first passes its existing
per-peer `created_at` gate. If applied, serialize it through the same global OS
effect boundary and assign a local observation stamp with the local HLC formula
and authenticated legacy peer ID. Do the same at the effect boundary for legacy
file-based image clipboard effects. It is not forwarded or restamped on the wire.
This fences queued mesh actions behind a later legacy effect without claiming
mesh convergence with a legacy endpoint. Clipboard delivery is latest-only, in
memory and connected-only for all peers, including legacy peers. A disconnect
or restart drops unsent clipboard content; a reconnect does not replay it.
Legacy wire messages strip the stamp and set `created_at` to the operation's HLC.
Old durable legacy clipboard rows are discarded at migration/startup.

## SMS (`23`, decimal 35)

The `sms_v2` capability identifies this frame assignment. Earlier main-only builds used unversioned `sms` with frame `22`, which is already MEMBERS on installed setup clients. Do not negotiate SMS with an unversioned peer; ordinary clipboard/file features remain available. The directional preference key stays `sms`.

```json
{"transfer_id":"00112233445566778899aabbccddeeff","sender":"BancoEstado","text":"Tu clave dinámica es 482913.","received_at":1800000000000}
```

SMS is valid only in READY from an authenticated phone to a computer when both HELLOs advertise `sms_v2` and `mesh`, after the directional settings have synchronized. Both implementations understand it, but computers never originate or relay SMS. Never send SMS to an older peer or use CLIPBOARD/FILE_BEGIN as a fallback. `transfer_id` is an Id, sender is 1–256 UTF-8 bytes, text is 0–16,384 UTF-8 bytes, and `received_at` is the phone arrival time in Unix milliseconds (Timestamp). Strings and timestamps use the existing strict control rules. Unknown fields are ignored; known duplicates, nulls, invalid Unicode and oversized fields are rejected.

When SMS keeps an Android connection alive on mobile data while ordinary mobile
transfers are disabled, its HELLO omits `files`, `clipboard_text` and
`clipboard_image`; it still advertises `mesh` and `sms_v2`. It reconnects when that
route policy changes. Thus peers must not send ordinary content on the SMS-only
connection, and outgoing non-SMS frames retain the ordinary cost gate.

Android joins multipart PDUs from one SMS_RECEIVED broadcast by sender, in order. It requires the global SMS preference, RECEIVE_SMS grant, unpaused state, current pairing and enabled pair SMS register at admission and again before transmission. SMS uses the available paired connection regardless of mobile-data/queue-offline preferences. It is held only in memory, per original recipient and pairing generation, for at most 120 seconds from arrival. Pause, disabling or losing permission/pairing revokes pending messages. No SMS sender/text/code enters durable queues, transfer receipts, Recent or diagnostics.

ACK acknowledges SMS delivery rather than a durable receipt. Retries keep the same transfer ID and are deduplicated in a bounded in-memory receiver window. Disabled pair settings return unsupported_kind; no content is shown. Messages at least 120 seconds old are silently acknowledged and dropped. A timestamp over 60 seconds ahead is also dropped. Reconnect/restart does not create a durable SMS backlog. Receiver code detection, notification masking, lock checks and secret clipboard ownership are local desktop policies. SMS is never forwarded over a computer mesh or written to the phone clipboard.

## PEER_SETTINGS (`21`, decimal 33)

Battery, ringing and notification consents are local phone settings; they introduce
no PEER_SETTINGS keys, defaults or snapshots. A computer cannot enable its own
notification access. Reinstall replacement copies only applicable ordinary
switches through fresh local edits under the existing authority below.

This is the next unassigned control ID after CLIPBOARD (`20`); it remains inside
v1 and is legal only in READY with negotiated `mesh`. No extra ACK message type
is introduced. Payload example, with A and B replaced by real 32-hex device IDs:

```text
{"transfer_id":"<fresh Id>","settings":[
  {"key":"<A>/<B>/clipboard","enabled":true,"hlc":1800000000001,"writer_device":"<A>"},
  {"key":"<B>/<A>/clipboard","enabled":true,"hlc":1800000000002,"writer_device":"<B>"},
  {"key":"<phone>/<computer>/automatic_media","enabled":true,"hlc":1800000000003,"writer_device":"<A>"}
]}
```

`settings` has 1–4 entries with unique keys (at most 3 without negotiated `sms_v2`). Key grammar is exactly
`<from_device_id>/<to_device_id>/<feature>`: two distinct lowercase 32-hex IDs,
two literal `/` separators, and feature `clipboard`, `automatic_media` or (only with negotiated `sms_v2`) `sms`. No
"you/me", names, whitespace, aliases or suffixes. Both IDs MUST be the two
authenticated members of this pair. Each entry has a required boolean `enabled`,
Hlc `hlc`, and Id `writer_device` naming either member of that pair. Known nested
fields obey the same strict duplicate-field/type/null rules as top-level fields;
unknown object fields remain ignored. A malformed key is fatal
`ERROR malformed_message`; a key referring to another pair or a role-inapplicable
direction is `ERROR unexpected_message`. Do not merge any part of an invalid
snapshot. The syntax codecs check key shape, distinct IDs, feature and writer
membership; authenticated pair membership and roles are application checks.

The full state is both clipboard directions, plus exactly one
`<phone>/<computer>/automatic_media` entry for a phone/computer pair. Computer
pairs have just the two clipboard entries. A phone/computer pair with `sms_v2`
negotiated adds exactly one `<phone>/<computer>/sms` entry, default enabled.
Never send this key or a four-entry snapshot to a peer without `sms_v2`; that
peer retains the original three-entry snapshot, even after a capability downgrade. `clipboard` gates text and clipboard
images. `automatic_media` gates that pair's automatic screenshots, photos and
recordings together. This matches the pair's single Automatic sending / Receive
automatic photos switch. The phone's existing global per-kind `screenshots`,
`photos` and `recordings` toggles still decide which kinds exist; they are not
copied into per-pair state. A kind is sent only when its global toggle **and** the
pair switch permit it. The automatic gate applies to `screenshot`, `photo` and
`recording` file kinds, not manual `file` or `clipboard_image` operations.
No per-pair files switch is added: manual file sends use
the recipient's `files` capability and existing local receive/storage policy.
Pause, global sharing mode, privacy rules and OS permissions remain additional
local gates, not settings that one peer can relax remotely.
A snapshot missing any applicable key is `ERROR unexpected_message`; syntax
decoding alone does not establish a complete pair snapshot.

Either member may edit either direction. Every field is an independent LWW
register: compare `(hlc, writer_device)`, with the greater tuple winning. A local
edit uses the HLC advancement formula above and its own device ID; received field
clocks obey the same 60 s rejection rule and advance `last_seen`. Preserve the
original writer when retransmitting merged state; settings synchronization is
control state, not content forwarding. An equal tuple MUST have the same boolean;
an equal tuple with a different value is malformed. A snapshot does not give its
fields a shared timestamp. Merge/persist all winning fields atomically; a change
takes effect locally as soon as it is persisted, even offline. Both the sender
before sending and the receiver before applying MUST check current settings;
recheck at the OS boundary for deferred effects. Turning a switch off suppresses
queued unsent content in that direction; it does not revoke saved files/receipts.
Text arriving in a disabled clipboard direction NACKs `unsupported_kind` without
applying. A mesh text replay matching a retained receipt ACKs `deduplicated` before
checking the disabled direction; conflicting retained metadata still NACKs `id_conflict`.
A disabled automatic-media direction drains file bytes and NACKs
`unsupported_kind` at END. A disabled clipboard direction still allows ordinary
file saving, but suppresses every deferred image clipboard effect. Queued file
deliveries blocked by settings remain paused until enabled or explicitly
discarded; unsent clipboard text is dropped rather than queued.

After every HELLO exchange and binding persistence (after PAIR_RESULT for a new
pair), both endpoints MUST send full applicable state before sending content.
Until peer state is received and durably merged, hold outgoing content; continue
servicing keepalive/control and accept in-flight content only under current local
policy. After every local change send full state again; if a merge contributes
winners the peer did not send, send the resulting full state until both converge.
Do not echo an unchanged state indefinitely. Allow one unacknowledged settings
snapshot per direction; coalesce subsequent edits into the next full snapshot.

Use a fresh `transfer_id` in the shared sender operation-ID namespace for each
changed full stamped state, distinct from file/text IDs. Persist the exact
outgoing snapshot until ACK and retain the acknowledged snapshot across restart.
On reconnect, replay that same snapshot and ID if the full stamped state is
unchanged; mint a new ID only when the state changes. Pending snapshots always
replay before any newer coalesced state. Receiver persists the merged state and
a receipt keyed by
`(authenticated sender device_id, transfer_id)` including snapshot metadata,
then sends ordinary ACK (`deduplicated=false` for a newly recorded snapshot,
`true` for identical retained replay). Settings receipts MAY use a bounded recent
window (PC: latest 4,096 recorded snapshots per authenticated sender, ordered by
local insertion sequence). Prune older receipts atomically with the merge and
new receipt; this is a recoverable window, not a lifetime admission quota.
A retained ID with different metadata NACKs `id_conflict`;
persistence failure NACKs `storage_failed` without a partial merge. ACK/NACK must
match that peer/connection's pending snapshot. The existing 120 s receipt timer
and 60 s storage retry apply; on disconnect retry the exact pending snapshot
before sending a changed full state. Replaying an evicted snapshot safely merges
its fields again under LWW and records a new receipt (`deduplicated=false`);
subsequent retained replay ACKs `deduplicated=true`. Its older tuples cannot
replace newer fields, and equal tuples with conflicting values remain malformed.
ID conflict detection for evicted settings receipts is limited to the retained
window; file receipt retention is unchanged. Lost ACK is safe, and older replay
never replaces newer fields. A settings failure holds content until synchronization
succeeds; keepalive remains live.

For a newly paired pair, both clipboard directions and the pair automatic-media
switch default **on**, each stamped `(0, lower_device_id)` until the first edit.
The phone's existing per-kind defaults remain screenshots on, photos off,
recordings off. This enables everything that worked before without enabling a
previously disabled kind. Migrations seed phone→computer clipboard on (there is
no legacy direction-disable switch), computer→phone from the phone's
`clipboardFromPc` receive switch, and pair automatic media on. Preserve the
computer's existing `clipboard_sync_to_phone` as a local automatic-sharing gate,
its image inclusion/copy preferences, the phone's global kind toggles, and all
other local gates. Hiding a manual clipboard entrypoint is not a direction-disable
switch and MUST NOT disable the pair. Initial disabled imported values use
`(1, owning_device_id)`; initial enabled values use the default `(0, lower_id)`.
This makes a disabled legacy setting win the bootstrap merge. Later user edits
use normal clocks. Preserve saved pair state during re-pairing; defaults never
overwrite an existing field. Legacy peers exchange none of this message.

## MEMBERS (`22`, decimal 34)

`22` is the next free control ID after PEER_SETTINGS (`21`) in both registries;
it shares v1 framing and ordinary ACK/NACK. Capability dependencies:

| Capability | Requires | Additional semantics |
| --- | --- | --- |
| `mesh` | v1 HELLO and role | Direct mesh, HLC ordering, PEER_SETTINGS |
| `setup` | `mesh`, HELLO setup object, local consent | MEMBERS and transitive trust |
| `relay` (reserved, not implemented) | Future specification | Never implied by `setup`; no relay routes usable in v1 |

### Snapshot and entry validation

Example (A is a phone, B and C computers; full literal vectors are in the test
plan). A forwards C's original self-written reach record, not its own route guess:

```text
{"transfer_id":"<fresh Id>","setup_id":"<setup Id>","members":[
  {"device_id":"<A>","fingerprint":"<A pin>","role":"phone","name":"Phone","status":"member","hlc":1800000000001,"writer_device":"<A>"},
  {"device_id":"<B>","fingerprint":"<B pin>","role":"computer","name":"Office PC","status":"member","hlc":1800000000002,"writer_device":"<A>"},
  {"device_id":"<C>","fingerprint":"<C pin>","role":"computer","name":"Laptop","status":"member","hlc":1800000000003,"writer_device":"<A>","reach":{"addresses":["192.168.1.12:47821"],"relay":[],"hlc":1800000000004,"writer_device":"<C>"}}
]}
```

* Required `setup_id` identifies this snapshot's setup; it is not authority.
* `members` is the complete retained roster for that setup, including self and
  its tombstones, never settings, content, tokens or private keys. Retired setup
  state is never relabeled or exported under a new ID; retained deny history
  still blocks local resurrection. Omission is NOT removal. Retain local
  entries omitted by the sender and send the merged full
  state back. A local unscoped pairing is never the basis for exporting a
  binding; independently learned setup entries may be relayed without promoting
  that existing direct link's local scope.
* Entry key is `(device_id, fingerprint)`. Both are required Id/64-lowercase-hex
  DER pin. Duplicate keys in one snapshot are malformed. Different fingerprints
  under one device ID are allowed only to retain old removed incarnations,
  including for the sender's or receiver's own ID. Historical `removed` entries
  are barriers for their exact key only, never assertions of current identity;
  at most one `member` fingerprint per device ID, and no member fingerprint may
  appear under multiple IDs in a snapshot. All entry fields are required except
  `reach` and `readmits`; `role` is phone/computer, `name` is 1–128 UTF-8 bytes
  without U+0000.
* `hlc` and `writer_device` stamp the entire membership value (ID, pin, role,
  name, status), excluding reach and readmits. Preserve the original writer/stamp
  on gossip.
  Writer is an Id, not necessarily the authenticated forwarder or still active;
  it is provenance for ordering/future signatures, not a signature in v1.
* Optional `reach` is a separate register with required `addresses`, `relay`,
  `hlc`, `writer_device`. Its writer MUST equal the entry device ID. Only that
  device may originate/update it. A trusted intermediary may retransmit it
  unchanged; it MUST NOT stamp its own observed endpoints as another device's
  reach. `addresses` uses exactly the existing HELLO/invitation grammar and
  0–8 distinct endpoints, each at most 259 ASCII bytes. Phone reach has empty
  addresses; removed entries MUST omit reach. Absence preserves cached reach.
  `relay` is reserved opaque future route data: in this version it MUST be `[]`.
  Nonempty relay is malformed without a future separately negotiated relay
  specification; never interpret it as addresses, commands or an authorization.
* Optional `readmits` is a separate tuple-max register with required `hlc` and
  `writer_device`: the removal tuple this key knowingly supersedes, not the
  claim author's stamp. Its writer is an Id, with no subject/sender equality
  requirement. Only fresh local token pairing may originate a claim, using the
  retained removal tuple for that exact key (denied or cleared high-water).
  Gossip, Allow, inherited follow and metadata edits preserve it without minting
  a claim. Removed entries MUST omit it. Absence on a member preserves a cached
  claim; becoming removed drops it. Validate, then ignore an incoming claim on
  the authenticated sender's own member row: a device cannot vouch for itself.
  This does not erase an independently retained claim for that row.
  Encode the object canonically as `{"hlc":<unsigned decimal>,"writer_device":"<Id>"}`,
  with no whitespace or leading zeroes; omit an absent claim, never encode null.
  Decoders accept other JSON field orders/whitespace under the common rules.
  Receipt metadata equality includes the claim (absence differs from presence),
  independent of JSON representation, even on a sender's own row; membership
  equal-stamp conflict checking excludes it, just as it excludes reach.
  The `setup` capability has not shipped, so no version negotiation is added.
  Peers without this field treat member values as unclaimed.
* Common strict JSON rules apply recursively to known entry/reach/readmits fields.
  Unknown fields are ignored for semantic equality, never copied into routes.
  Unknown enum values, nulls, duplicate known fields, invalid strings, unsigned
  integer token violations and equal stamps with different known values are
  fatal `ERROR malformed_message`; reject the entire snapshot.
* Bound the payload to **65536 encoded UTF-8 bytes**, including unknown fields
  and JSON escaping, as for every control frame. At most **17 active members
  including self**, **64 total entries including tombstones**, **4 distinct
  fingerprints per device ID**, and **16 local direct peers** (setup and unscoped
  combined). The per-ID cap permits one member plus at most three historical
  tombstones, or at most four removed entries if none is active. Phone peers'
  membership records count toward 17 even though no phone–phone transport is
  created. Retained tombstones consume these budgets; there is no automatic
  age-based GC or tombstone eviction, even at capacity. Retired deny history
  still consumes local tombstone budgets, but is not a new setup's wire roster.
  A sender MUST NOT truncate a full snapshot or silently evict trust/tombstones
  to fit. Before a local setup add or metadata/reach edit, check that the new
  full state fits; fail the edit visibly if not. Removal replaces an active entry
  and omits reach/readmits, so it needs no new entry slot. Existing direct-only
  peers
  exceeding these limits migrate intact but setup remains unavailable until the
  user reduces the roster. Introducing a new incarnation needs another slot for
  its retained old tombstone. Capacity never authorizes deleting other peers.
  A received snapshot itself exceeding 17 active/64 total entries or four
  fingerprints for one ID is malformed; a valid snapshot whose union exceeds
  any local limit NACKs storage_failed below. Refuse an additional incarnation
  before local replacement commits if it would exceed either tombstone budget;
  never drop an old barrier to admit it or permit resurrection.

### Ordering, terminal removals and local pairing authority

For eligible values of the same key, use exactly PEER_SETTINGS' unsigned
`(hlc, writer_device)` lexicographic comparison, greater wins. Equal tuple with
a different membership value is malformed, even if it would otherwise be stale.
Reach is compared independently by its own tuple; equal reach stamp with a
different address list/order is malformed. Validate every incoming membership
and reach/readmits HLC against `now_ms + 60000` before any mutation, including
stale values and ignored self claims; observe valid HLCs through the existing
durable clock authority. Local membership
edits use `max(now_ms, last_seen + 1)` with checked u64 arithmetic. HLCs order
entries only; they NEVER expire trust, authorize a replacement or prove consent,
reachability, token use or readiness. No TTL is attached to membership.

**Terminal removal is an eligibility rule before LWW**, not a larger clock that
can eventually be outvoted. Compare removal values with each other by the tuple
rule. A member is a **knowing re-admission** of retained removal R only when its
independently merged `readmits` register is at least R by that same tuple order.
Without a sufficient claim, removal defeats every introduction of that exact
`(id, pin)`, even a newer member or rename; retain/gossip R, never the suppressed
member. This applies to unknown or absent bindings too. An equal member/removal
tuple with different membership values is still malformed, regardless of claims.
Merge claims by tuple max independently of membership and reach; equal claims
are identical, and claim changes alone do not cause a membership-stamp conflict.

An incoming removal at/below an accepted member's retained claim is superseded:
retain the removal metadata as tuple-max high-water without denying, revoking,
dismissing readiness or prompting; continue gossiping the member. This applies
even if that removal was previously unseen. Otherwise apply terminal removal,
drop the claim and establish a deny. Retaining a pending/kept candidate is not
accepting it: a claimed candidate cannot bypass an authored barrier's decision.
Claims are unsigned assertions by scoped members, not signatures or token proofs.

A **fresh, successful local token pairing** under the existing install fences
or an explicit local **re-admission Allow**, or a **knowing re-admission at an
inherited barrier** below, can clear that endpoint's deny record for that key.
For token pairing, allocate its new member stamp strictly after all locally
observed stamps, including the retained removal, and set `readmits` to that
removal tuple when present. Retain a durable removal high-water mark and its
metadata for conflict checking. A removal greater than the member's claim
establishes a new deny. Here fresh local token pairing
means a newly user-confirmed local attempt created after the removal and fenced
to that removal revision, or a newly validated token on the acceptor. The normal
known-certificate response to that new attempt is unchanged. Retransmission or
recovery of a pre-removal attempt, a token-independent reconnect without a new
local confirmation, HELLO or clock changes cannot clear it. A fresh pairing
without knowledge of R produces no claim for R: a newer member stamp alone
cannot suppress that unseen removal. It establishes a deny without retroactively
prompting from the earlier observation; only a subsequent knowing re-admission
can follow or ask. A changed certificate still cannot replace a locally known ID
by introduction.

Persist local barrier origin bits atomically with the removal: `authored` means
this installation committed **Remove from all devices** for the key;
`revoked_binding` means applying the removal deleted a trust row or active
roster membership here. These are local facts, never inferred from the unsigned
`writer_device`. Replays do not reclassify origin. While the deny remains,
carry these facts across a newer removal (adding only newly committed local
facts); clearing the deny ends that origin episode. A later effective removal
starts a new episode. Missing origin in old persisted data counts as authored;
old member values without `readmits` are unclaimed.

**Re-admission asks once per authored removal barrier.** In an otherwise eligible
MEMBERS merge (all validation, scope, setup ID, receipt and sender-deny checks
below), a knowing re-admission for a locally denied exact key at an authored
barrier records the local question below. At an inherited barrier
(`authored=false`, regardless of `revoked_binding`), clear the deny, retain R as
high-water and install the value through the ordinary introduction path, with
the authenticated sender as introducer and **<name> joined · Added via <introducer>**
(subject to the joining-device exception in step 10).
All conflict, attempt and capacity guards still apply atomically; failure leaves
the barrier intact. Never prompt or install a member without a sufficient claim,
however large its membership stamp. Never prompt for the receiver's own key, a
new pin lacking its own denied barrier, or a retained receipt replay.

Persist at most one record per `(id, pin, R tuple)` atomically with the merge:
the retained member value, authenticated immediate sender ID/name as introducer,
local setup generation and pending/decided state. Keep the first introducer;
merge later eligible observations by tuple-max membership value and the ordinary
independent reach/readmits rules, without reopening a decision or creating
another prompt.
Do not use `writer_device` as the introducer. Until Allow, retain/gossip R, never
the suppressed member. Recording/updating the observation or Keep removed changes
no wire roster and MUST NOT schedule unchanged MEMBERS resends. Dismissal leaves
pending state durable across restart. A newer removal replaces R and drops its
record; fresh local token pairing drops the record for the paired key. Retirement
on dissolution/withdrawal drops pending prompts but retains decisions with their
barriers across setup generations; a new generation cannot reopen a decision.

Show **{X} was removed from this {phone/computer}. {Y} added it again** with
**Keep removed** and **Allow**; X comes from R's retained name, Y from the
authenticated introducer. Keep removed has initial focus on computers. In-app
and notification actions carry the same key, R and setup-generation fences.
Coalesce the card/notification for that barrier across gossip and restart;
deciding, replacing or retiring it closes obsolete notifications.

* **Allow** is explicit local consent for this key only, never migration/bulk
  consent. Under the lifecycle gate, recheck assigned/not withdrawn state, the
  pending record's setup generation, its claim ≥ R, and the same still-denied R. Recheck steps
  5/6 below and all capacity limits at commit. For this exact-key Allow only, the
  step-5 deny check exempts R and historical barriers for other pins of this ID;
  those other denies remain intact. Atomically clear this key's deny, retain R as
  removal high-water, mark the decision allowed, and install the retained member
  value as an ordinary introduction, preserving its writer/stamp, reach and
  readmits; do not mint a local member stamp or claim. Use the retained introducer, one new
  binding generation, enabled scope and normal PEER_SETTINGS bootstrap; phone
  subjects remain metadata only. Publish workers/admission and gossip only after
  durable commit, with **no joined notice**. Repeated/stale actions are no-ops.
  A live matching attempt defers Allow until it ends; an identity/pin conflict
  blocks it with a visible diagnostic. Capacity/storage failure leaves the deny
  and pending record intact with a visible error; no partial install. An old R
  replay at/below its claim cannot undo Allow; a removal greater than its claim
  establishes a new deny.
* **Keep removed** durably decides this barrier, retains its deny and hides the
  prompt. It authors no membership/removal value and propagates nothing; ordinary
  snapshots still carry R. No newer member or different introducer re-asks for
  this R, including after restart or retirement/rejoin. Direct token pairing is
  the way back after this decision unless a newer removal replaces the barrier
  and a knowing re-admission claims that new removal. Holders of an accepted
  member with claim at least R ignore the keeper's gossiped R; inherited holders
  follow that claimed member. A keeper that departs cannot keep those devices split.

A `member` with no locally denied barrier for its exact key, but a locally denied
barrier under a **different pin** of the same ID, MUST NOT auto-install or offer
exact-key Allow. Keep the old barrier and show **{device} has a different
certificate · Pair with it directly**; direct pairing under the existing
replacement rules is required. If the exact key itself is denied, use the
re-admission rule above: historical barriers for other pins of that ID do not
veto its prompt, explicit Allow or inherited follow. Historical barriers whose
deny was already cleared do not impose the new-pin guard.

On setup assignment, create a local self member entry with a fresh local
stamp and, for a computer, a self-written reach record with its current listening
endpoints. Once a directly paired peer is eligible for export, create its member
entry from its authenticated ID/pin/role/name with a fresh local stamp; do not
invent its reach writer. Merge its self-written reach when received. A local
rename creates a newer self membership value; a local endpoint change creates a
newer self reach value. Forwarded HELLO/name observations alone do not mint an
edit in another device's name. A direct token certificate replacement retains
an old-key removal and creates a newer new-key member entry atomically when
setup-scoped, subject to capacity and the existing platform replacement rules.
Membership persistence belongs to the successful binding transaction; failure
uses the existing storage_failed result, without changing handshake sequencing.

### Receiver and reconciliation algorithm

Apply the following under the local lifecycle/pairing gate, fenced to the
current authenticated sender binding generation, connection and local setup
generation. Recheck these, assignment and consent inside the durable transaction;
concurrent unpair/withdrawal must win over obsolete received work. MEMBERS never
silently upgrades an `ask` link or refreshes a live attempt's captured fence.

1. Enforce READY, capability and scope rules above. Check required `setup_id`
   before any merge, clock observation or receipt (including replay). A joined
   receiver with a different ID NACKs `unsupported_kind` (`retryable=false`),
   without state change; report the link as direct/separate setups. An unassigned
   receiver can adopt only through the mutually enabled founding/join rule above,
   never from a stray snapshot; otherwise use the same NACK without mutation.
   If a terminal deny record is known for the authenticated sender's exact
   `(id, pin)`, ignore all its MEMBERS and close the stale session. Recheck ID,
   setup generation and deny inside the transaction. Fully decode and validate
   the complete snapshot and every HLC before observing clocks, changing a row,
   admitting a certificate, scheduling a dial or producing a success receipt.
2. Check the shared receipt namespace `(authenticated sender ID, transfer_id)`.
   Identical retained replay ACKs `deduplicated=true`, with no lifecycle effects.
   An ID retained for different metadata or another operation type NACKs
   `id_conflict` (`retryable=false`). Entry-array order and JSON representation
   do not affect metadata equality; address-array order does. Unknown fields
   are ignored. Metadata equality includes `setup_id`; recheck scope, setup ID
   and captured local setup generation even for a retained replay.
3. Stage the union of local and incoming membership/reach/readmits registers.
   Detect equal-tuple conflicts against retained state before applying terminal/LWW
   rules. The snapshot MUST contain a member entry for the authenticated sender.
   Its member self entry is only a description of its already authenticated
   `(id, pin)`; it MUST match that binding. Historical removed entries for its ID
   may bear older pins without changing that check. It can refresh matching
   metadata, never install itself, change its pin, or acquire trust from its own
   assertion. Ignore its incoming self claim without erasing a retained claim
   learned through another member.
4. A member entry matching the receiver's ID MUST match its own pin and role;
   it is a round-trip observation, never an identity/settings/name update.
   A removed entry for that ID with a different pin is historical: retain its
   exact-key barrier without checking its role against the current identity or
   withdrawing the current binding. An effective tombstone (not superseded by a
   retained claim) for the receiver's current exact `(id, pin)` invokes withdrawal
   below, never local key/ID replacement.
   A different-pin member for the receiver's ID or the receiver's current pin
   under another ID is malformed. All other member entries are introduction
   candidates.
5. For each winning candidate, insert a trust binding **only** if: no row exists
   for that device ID; its pin is not bound to another ID; no terminal deny record
   exists for that key or a different pin under that ID; and no live local direct
   pairing attempt targets that ID **or** fingerprint. A denied exact key with a
   sufficient claim follows silently only at an inherited barrier, clearing that
   deny in the same staged plan before the guard; at an authored barrier it
   records only the ask-once re-admission, not an installation. Without a
   sufficient claim, retain R without prompting. The exact-key path leaves other
   pins' historical barriers intact; it does not bypass the new-pin guard. A
   preview/unresolved attempt counts; match by pin even before HELLO reveals its
   ID. Recheck these conditions at commit. A known ID with a different pin, or a
   pin already owned by another ID, is a blocked
   introduction, never replacement, UNPAIR or a revocation error. Expose a
   conflict and do not dial it locally. Do not replace a retained
   active identity or publish two active pins for one ID; conflicting candidates
   are diagnostic records outside the accepted roster, not installable state.
   Retain attempt-blocked candidates and re-evaluate after the attempt finishes
   or is cancelled; receipt replay is not the only trigger for reconciliation.
   A removal cancels an attempt if either its resolved ID and target pin match
   the removed incarnation, or its invitation pin matches before ID resolution;
   it does not cancel an attempt with a known different replacement pin.
6. For a matching existing binding, update winning display/reach metadata in
   place. Preserve scope on existing disabled/ask links: a roster cannot opt them
   in or resolve their migration prompt. For an absent binding, create exactly
   one new generation, enabled scope, provenance, PEER_SETTINGS bootstrap state,
   and `established/readiness=0`. Phones store other phones as roster metadata
   only: never create a phone connection worker, dial, wait for phone settings,
   or make them eligible direct content recipients. Computers may dial introduced
   computers; phones may dial introduced computers; computers do not dial phones.
7. A removal at/below an accepted member's retained claim updates high-water
   only; do not revoke that binding, drop its claim or reset readiness. Otherwise
   apply every effective tombstone to a currently bound **matching `(id, pin)`**
   through the existing forget-pairing lifecycle: fence old work, drop only that
   peer's waiting deliveries/receipts/settings, close its
   sessions and cancel attempts targeting that key. It MUST NOT remove a newer
   different-pin binding under a reused ID. Record unknown removals too. A later
   snapshot lacking the removed entry cannot erase it. Persist origin and drop
   readmits atomically when the key becomes removed.
8. Check the resulting complete roster, local peer count and encoded full state
   against all limits. On capacity failure NACK `storage_failed` (`retryable=true`)
   with a bounded diagnostic, apply **none** of this snapshot and expose setup
   capacity in UI; retry on the normal 60 s storage cadence. On durable failure
   use the same NACK without partial merge. Do not report a capacity problem as
   unauthorized, evict entries, or partially install a prefix of the roster.
9. Commit winning state, deny/high-water/origin and re-admission records, clock
   observation, introduced bindings, provenance, generation changes, teardown/reset
   intents and the receipt atomically. Where Android DataStore and Room cannot
   share a transaction,
   persist an idempotent recovery intent with the authoritative binding update;
   fence removed generations immediately and finish dependent cleanup before ACK.
   Startup MUST finish committed intents before enabling affected workers/content.
   Rollback leaves old state authoritative; retries after commit finish intents
   without advancing generations or repeating user notifications.
10. Publish admission-map and worker changes only from committed state, then
    ACK `deduplicated=false`. A crash after commit but before ACK replays safely.
    Except for re-admission Allow, notify once per newly installed binding,
    except on the joining device for members already there: **<name> joined**,
    **Added via <introducer>**, with Remove. Persist the authenticated immediate
    introducer's ID and display-name hint for the device page, including
    third-device gossip;
    this is how it arrived here, not an authenticated original signer. Never
    change it on unchanged replay. Schedule full snapshots to other enabled,
    capable links when the union changes; do not echo unchanged state indefinitely.

This is an **idempotent membership reconciliation** operation. It MUST NOT call
an installer that deletes/reinserts an unchanged peer (desktop
`pair_then_hello`) or invokes Android's new-pair reset for an existing binding.
An unchanged replay or higher metadata stamp never changes generation, queues,
file/text/settings receipts, pair switches, readiness or provenance. A new binding
counts as a new pair for PEER_SETTINGS: applicable directions default on at
`(0, lower_device_id)`, with all existing local/global gates retained. Never
transport another pair's settings in MEMBERS. On its first direct READY session,
hold content until the ordinary full PEER_SETTINGS bootstrap/merge succeeds.
No new peer is added retroactively to a frozen content recipient set. Immediate
MEMBERS after PAIR_RESULT follows the existing settings recovery rule: bound and
defer it until the dialer's own install succeeds, with at most one 65536-byte
membership payload buffered. Overflow closes for retry, without cancelling the
attempt, refreshing its fence or applying the roster early.

### Send, replay and receipts

After each successful HELLO/binding persistence with matching setup IDs and
mutually enabled scope, send the full roster alongside PEER_SETTINGS; neither
control sender waits for the other's ACK. Coalesce and send full state after
each local edit or contributing merge. Permit one unacknowledged MEMBERS snapshot
per direction, separate from PEER_SETTINGS, using the **same operation-ID namespace**
as files, text and settings. Bind pending state and receipts to the local setup
generation; obsolete generations are ineligible for send, replay or receipt
effects. Persist exact pending state and ID before sending; retain the
acknowledged snapshot across restart. Replay unchanged state with the same ID;
use a fresh Id for changed known stamped state. Replay pending snapshots before
a newer coalesced state. A terminal tombstone always suppresses
installation even from a pending older add snapshot.

Use PEER_SETTINGS receipt rules: durable metadata receipt per authenticated
sender/ID, ACK false for a new recorded snapshot, ACK true for identical retained
replay, `id_conflict` for conflicting retained metadata, `storage_failed` for
atomic persistence/capacity failure. A bounded window MAY keep the latest 4096
membership receipts per sender, pruned atomically on insertion. Evicted replay
merges again and records ACK false; terminal deny records and high-water marks
are **not receipts** and MUST NOT be pruned with that window or by unpair cleanup.
Use the 120 s receipt deadline and 60 s storage retry, exact-state retry after
disconnect, and ordinary unsolicited-receipt errors. Match ACK/NACK by peer,
connection, binding/setup generations and pending operation kind/ID. Membership
synchronization failure does not block healthy existing pairs' content or
PEER_SETTINGS; it delays new introductions/removals. Keepalive remains live.

### Admission, readiness and removal

Local reinstall replacement confirms exact old/new identities after normal pairing,
then invokes existing removal and ordinary settings edits. It creates no new trust
authority or message. Removal cancels old queued deliveries and purges incomplete
receive state under binding fences; completed user files remain. See Local
reinstall replacement below.

Both prospective endpoints must learn each other's bindings from a common
member **before** their direct connection succeeds. Desktop admission continues
to reject unknown certificates immediately after TLS and before HELLO. No new
unknown-client exception, invitation token recovery path or admission quota is
added. If only one side learned, its pinned dial may receive unauthorized (or a
provisional pairing refusal while a window is open); retain the introduced row,
retry with the existing network backoff and continue gossip through any member.
Do not send PAIR_REQUEST unless a real local attempt exists. Do not infer consent
or capabilities of an introduced peer until its direct HELLO is authenticated.
Internal `participating`/`negotiated` flags on introduced bindings remain
protection flags against destructive failure handling, not connection evidence.
Expose a separate **HELLO-seen** signal scoped to the current binding generation;
UI participation/capability claims require that authenticated evidence. **Also
linked** MUST include a device only after its direct link reached READY in the
current binding generation; roster installation, HELLO alone and intermediary
ACKs do not qualify. A silent or never-connected row uses neutral status such as
**Hasn't connected · Open Pneu on {device}, or pair with it directly**. Silence
cannot establish Keep removed, refusal or a need to update, even when a peer
actually keeps this device removed; do not claim that decision remotely.

An authenticated `unauthorized` from an introduced peer, before or after READY,
shows **{device} doesn't recognize this {phone/computer} · Pair with it directly**
without deleting trust, clearing scope or authoring a removal. Fence that status
to the captured binding generation; clear it on a successful direct READY.
Timeouts, route/TLS failures and unauthenticated refusals MUST NOT produce this
diagnostic. Without authenticated refusal, retain ordinary connection status;
there is no new admission exception to obtain one.

Readiness evidence starts at zero for introductions and is durable per generation.
Establish it only by proof of the remote binding's persistence: a known-client
incoming READY session (not provisional token acceptance), or a successful pinned
outgoing connection through the peer's known-binding admission and HELLO. An
ACK on the intermediary's snapshot, its PONG, address reachability or elapsed
time is never readiness evidence. Preserve the existing post-PAIR_RESULT PING
and reverse-admission evidence rules for ordinary direct pairing. Capture evidence
before each dial; a delayed failure cannot upgrade its authority afterwards.
For **all setup-scoped links**, even established ones, unauthorized/route/TLS
failures do not remove membership or initiate setup-wide removal. Before
readiness they are expected propagation races; afterwards show a connection
problem and retry. Plain direct links retain existing loss handling. Neither a
future relay's refusal nor transport error is a peer revocation signal.

For every active member of the local roster, whatever the scope of any direct
binding to it (enabled, `ask`, `disabled`, or none), the user action is
**Remove from all devices**, with confirmation. Atomically replace its member
entry by a newer locally stamped removed entry, dropping readmits and recording
`authored=true` plus the actual `revoked_binding` fact atomically, and, if a
direct binding exists,
perform today's local unpair; keep the tombstone outside peer-cascade deletion.
On success send snapshots to remaining eligible members, and best-effort UNPAIR
on the captured removed peer's existing connection, if any. On failure report
it; do not claim removal. Peers that are not roster members (direct-only links)
retain plain Unpair and are not exported. A received UNPAIR on a scoped link is a notification that
**the receiver was removed**, and invokes only local withdrawal as below. It
MUST NOT author or propagate tombstones against the sender or other devices.
A separate user-initiated removal remains valid: B may remove A while B has not
itself withdrawn or been removed. ERROR/EOF is not UNPAIR; received removals
reuse the forget path without restamping or UNPAIR echoes on replay.
Keep `setup_id` while any other active member remains, including independently
learned members without enabled direct bindings. Last-other-member removal
atomically dissolves the setup: clear ID/positive roster, advance setup generation,
retain tombstones/deny history and high-water marks outside peer-cascade deletion.
Retired history stays local, never exported under a new ID; exact-key barriers
remain. The device may join or found again; v1 has no **Leave setup** UI.
Only fresh local token pairing, a local re-admission Allow, or knowing
re-admission at an inherited barrier as defined above clears a deny; all retain
the removal high-water mark. None extends
known-certificate recovery to an absent/removed binding.

If a still-authorized, authenticated member delivers an effective tombstone naming the
receiver's current exact identity, or UNPAIR on a scoped link, the receiver
clears `setup_id` and the positive roster, advances the setup generation, and
disables/forgets scoped links atomically through the same fenced lifecycle,
preserving unscoped links, saved files and local identity. Keep all
tombstones/deny history and high-water marks, including a received own-key
tombstone; never relabel/export retired state under a new ID. Do not synthesize
removals for forgotten peers, echo UNPAIR or send pending MEMBERS on withdrawal.
It stops exporting membership, authoring removals or accepting introductions until
a fresh local token pairing under the withdrawal fence and a new mutually
consented setup assignment; create its self record at a newer stamp. It returns
to first-run UI only if no direct links remain. Notification is best-effort:
a removed device whose pin is absent from every reachable member is rejected
before HELLO and cannot receive its own tombstone. v1 MUST NOT promise that such
a device will forget everyone merely by reconnecting. No special revoked-client admission is introduced.

Offline members learn removals/additions from **any** current scoped member,
not only the original introducer. A device that has not received the tombstone
still trusts the removed device. An authorized compromised member can introduce
more devices until its removal arrives; v1 has no signatures or admin veto.
A removal is visible and reversible by fresh pairing, re-admission Allow at an
authored barrier, or knowing re-admission at an inherited barrier; it is not
instantaneous global revocation or rollback of
previously shared content. A per-link MEMBERS ACK
proves durable receipt by that endpoint only, not delivery to every device or
that a forwarded entry has reached its subject. The UI MAY show waits for known
unacknowledged members, but MUST NOT claim globally completed removal from those
ACKs alone; v1 carries no transitive per-member delivery attestation.

## Resumable transfers and CANCEL

### Wire and machines

BEGIN adds optional `resume:boolean` (absent/false = unchanged legacy flow). A new receiver rejects `resume:true` without bilateral capability with `unexpected_message`. With `true` and bilateral capability the receiver sends **one FILE_READY or early NACK**, and only then may the sender send chunks/END. READY is not a receipt. Offset is authoritative, arbitrary byte aligned, and may regress to zero after eviction. Chunks are strictly contiguous from that offset. A full retained completion returns READY(size), then END → ACK(deduplicated=true), without inspecting the published user file. Empty files follow READY(0) → END. Wrong ID, duplicate/unsolicited READY, chunks before readiness, chunks after READY(size), or out-of-phase receipts are `unexpected_message`. Invalid offset range is malformed. No prefix hash or restart flag exists.

Sender: `QUEUED → validate immutable spool → BEGIN(true) → WAIT_READY → seek(offset) → SEND_SUFFIX → END → WAIT_RECEIPT → SENT/retry/pause`. Register readiness and receipt phases separately before sending; never hold the writer while awaiting a reader-dispatched response. Each recipient has independent offset, receipt, cancellation and retry budget; shared source artifacts live until all deliveries are terminal. Logical progress may go backwards on resume.

Receiver: `IDLE → BEGIN → completion/conflict/policy/checkpoint lookup → READY(offset) → RECEIVE → END → verify whole size/SHA → durable publish+receipt → ACK → IDLE`. A retained ID with different semantic metadata returns early `id_conflict,false`. Equality includes every known content field (size/hash/name/MIME/kind/created_at/source-media/order/sensitivity and `folder` if present), using existing absent/default identity semantics; it excludes `resume` and unknown fields. New bytes/metadata require a new ID. For a legacy BEGIN, send no READY, discard any incomplete matching prefix and start at zero; retained completions/conflicts retain today's drain-to-END behavior. Sensitive clipboard images remain connected-only, nonretained and sent without resume.

Receiver rehashes retained prefix locally to seed the whole-file digest, then appends suffix; it must never hash only the suffix. Local checkpoint checksums may detect corruption but are not on the wire. Hash/count mismatch at END destroys the incomplete stage and checkpoint: next attempt gets zero under the same ID. Sender uses existing initial attempt plus at most **three** mismatch retries, rechecking its spool; after that pause visibly. Do not reset the budget by changing IDs. Normal network retries/eviction do not consume it. Storage errors after READY drain through END and NACK as today, unless CANCEL ends the transfer first; purge failed stages.

Phase deadlines: sender waits ≤120 s for READY/early NACK; receiver has ≤90 s to reopen/rehash, otherwise discard the candidate and prepare offset zero or NACK storage failure. Receiver allows 120 s from READY to first chunk/END; thereafter existing 60 s file-progress and 120 s final-receipt deadlines apply. Keepalive stays live throughout hashing/publication; move Android work off the socket reader into a bounded, ordered file worker. Queue backpressure remains bounded. Deadline/failure mid-frame closes TLS.

CANCEL is sent by the content sender for its own incoming transfer at the receiver, including a retained inactive partial from an earlier connection. At a frame boundary, fence further chunks, send CANCEL and send no END; receiver promptly cancels ongoing reopen/hash work, serializes against the publication fence, deletes matching incomplete data/catalogue, releases that slot and sends **no receipt**. Do not leave it queued behind a long hash/publication worker that has not acquired that fence. Missing/already-canceled ID is a no-op; a different active ID is unaffected. Completed/publication-committed content and receipts remain. CANCEL never retracts user files. Cancel racing commit may lose to commit. Sender consumes an already-in-flight READY/receipt for that canceled operation without changing the canceled UI state; do not reuse that ID on this connection. Do not accept arbitrary unmatched receipts. CANCEL is not a remote-erasure acknowledgment.

Cancel in the middle of a frame closes the unusable lane; on the next authenticated capable connection send CANCEL for the old ID before new file work. A task-owned durable pending-cancel intent may retain ID/binding until the frame is flushed (or unpair); delivery failure can still leave a partial until TTL. Offline cancel cannot promise immediate purge. Retry after cancellation is explicit; Send again uses a fresh ID. Receiver local discard purges its own incomplete data. Other recipients continue independently.

### Persistence, recovery and errors

Persist a partial catalogue keyed by exact trust binding + transfer ID: semantic metadata, anchored destination identity, private stage identities, durable contiguous offset, optional local checksum, last durable progress/expiry, generation/lease; folders also store exact manifest and mapped paths (Folder streams). Flush/fsync complete-frame bytes before committing their checkpoint. Default checkpoint after 4 MiB or 5 s of progress, plus clean disconnect if possible. Recovery truncates uncheckpointed tails; missing/short/corrupt/identity-changed storage discards that candidate and returns zero. Retained digest is recomputed; no serialized SHA implementation state. Ordinary disconnect/replaced transport preserves eligible prefixes; integrity failure, receiver discard, unpair/revoke or unsafe destination purges incomplete state. Policy disable cannot be bypassed by a retained prefix.

Expire after **24 h without durable byte progress**, or detected wall-clock rollback. BEGIN/reconnect alone never renews expiry. Use monotonic clocks within a run and persist wall progress plus a last-observed wall high-water mark; rollback expires questionable partials. No extra hard-age deadline. Default inactive-byte budgets: desktop 16 GiB, Android 2 GiB; 64 partial jobs globally, 8 per peer. A folder is one job, all its stored bytes count. Apply existing free-space reserves; evict expired then least-recent-progress inactive jobs, never a live lease or completion receipt. Oversized inactive prefixes may be evicted entirely; READY(0) is always valid. Retention is best effort.

Startup performs catalogue reconciliation before admission into each root: verify private/no-follow ownership and stored identities, bind to still-current trust, truncate tails, retain valid rows, remove only positively identified Pneu orphans/expired stages. Do not chmod user directories or sweep live leases. Defer inaccessible old roots; reconcile before using them. Changing save folder affects new jobs; an old job reopens its anchored root or restarts safely. Stage Drop must relinquish to durable ownership rather than unlink retained bytes. Ordinary Android resume can use an app-private seekable spool + Room checkpoint, then existing verified MediaStore publication journal; budget both copies. Do not advertise resume until recovery works.

Reuse NACKs: `hash_mismatch,true` / `size_mismatch,true` (bounded mismatch budget, destroy stage); `disk_full,true`, `not_writable,true`, `storage_failed,true` (60 s ±20% retry); `unsupported_kind,false` (policy/capability/unsupported folder); `id_conflict,false` (metadata/operation namespace conflict). Early NACK is legal only for `resume:true`; it releases the slot and no END follows. Existing final NACK behavior remains for legacy or post-READY failures. No new NACK code or machine-readable free-space field is added.

## Folder streams

### BEGIN, manifest schema and limits

BEGIN adds optional `folder:{manifest_len:integer 1..8388608}`. Folder BEGIN requires `resume:true`, `kind:"file"`, `file_name` = requested root basename, `mime:"application/vnd.pneu.folder"`; omit `source_media_id`, `hlc`, `source_device`, `sensitive`. `folder` participates in content equality. Stream bytes are **exact captured manifest JSON bytes followed by regular-file bytes in manifest array order**, with no separators/compression/archive headers. BEGIN size and SHA cover that complete concatenation. Directories contribute zero bytes. Freeze manifest bytes and all file spools before queueing; serialization is not canonicalized on retry.

Manifest schema (2020-12; common strict parsing and byte/path constraints below are additionally normative):

```json
{"$schema":"https://json-schema.org/draft/2020-12/schema","type":"object","required":["entries"],"properties":{"entries":{"type":"array","maxItems":10000,"items":{"oneOf":[{"type":"object","required":["path","type"],"properties":{"path":{"type":"string","minLength":1},"type":{"const":"directory"}},"not":{"anyOf":[{"required":["size"]},{"required":["sha256"]}]}},{"type":"object","required":["path","type","size","sha256"],"properties":{"path":{"type":"string","minLength":1},"type":{"const":"file"},"size":{"type":"integer","minimum":0,"maximum":68719476736},"sha256":{"type":"string","pattern":"^[0-9a-f]{64}$"}}}]}}}}
```

Unknown fields are ignored but count in manifest length; duplicate known fields, nulls, bad types and integer tokens reject. Files require size/hash; directories omit both.

Parse the manifest as a stream: reject the 10,001st entry before deserializing it and consume unknown members without constructing their value trees. Every value, including unknown values and scalars, has JSON depth at most **64**: the root object has depth 1; each object member value or array element has its parent's depth plus 1. Member names do not add depth; empty containers still have their own depth. Thus a scalar inside 62 nested arrays in an unknown root member is at depth 64 and is allowed; one further array is rejected. All bytes must be valid UTF-8 JSON, and every string and member name, including discarded unknown members, must contain valid Unicode scalar values (escaped lone surrogates such as `\ud800` are invalid). Unknown null values are allowed; the null prohibition applies to known fields.

Root is implicit. Every non-root ancestor directory appears exactly once **before** its descendants; exact wire paths are unique and a file cannot be an ancestor. `entries:[]` is valid (empty root); empty files have size 0 and empty SHA. No per-entry transfer IDs, MIME, receipt, timestamps or skip markers.

Ceilings: 10,000 files+directories; depth ≤32 components; path ≤4,096 UTF-8 bytes; each component 1..255 bytes; exact encoded manifest ≤8,388,608 bytes. Let M=`manifest_len`, T=sum(file sizes), using checked addition: **BEGIN.size = M+T ≤MAX** (so content T≤MAX−M). This preserves the existing 64-GiB stream limit. Enforce M≤BEGIN.size before allocation; bound parse memory/count/depth independently. Before manifest completion receiver can only preflight declared stream size/free space, not validate the tree. There is no second READY/manifest ACK. Invalid manifest/path/limit → drain remaining stream, NACK `unsupported_kind,false` at END, purge; storage/capacity refusal uses existing storage NACK. Never allocate from an unchecked length or let malformed file-data framing bypass checks.

### Capture, paths and collision mapping

Reject structural escape before mapping: leading/trailing `/`, empty components, `.`/`..`, any backslash/NUL, absolute/drive/UNC/device-prefix paths and drive-shaped components such as `C:`. Never percent-decode. Root uses existing basename validation. Map a reserved save-root control name (including `.pneu-staging`) to a safe root; that spelling inside the private tree is ordinary data. After structural validation apply existing per-platform basename mapping (Windows devices/ADS/forbidden characters/trailing dots/spaces, Unix ordinary names). Never open raw peer path strings as authority.

At manifest acceptance, calculate and persist **one complete entry-index → local relative path map**. In manifest order, within each mapped parent, keep a free mapped basename or add ` (2)`, ` (3)`, … before a file extension (directories: after entire name), scalar-safe truncating the stem to the component limit. Compare using actual destination case/normalization equivalence; descendants follow their ancestor's chosen mapping. Number until unique, including names that already contain suffixes. Valid mapped-name collisions never reject the folder or overwrite a sibling. Persist mapping before creating children; reuse on resume, never recompute against a partial tree. A platform path-length/representation limit still produces `unsupported_kind`; suffixing cannot make every structurally valid path representable.

Capture via anchored no-follow filesystem handles; check opened identities and parent identities against enumeration, including Windows reparse/junction swaps. Skip symlinks, reparse points, special files and multiply-linked regular files rather than following them. Skip unreadable/disappeared/changed files **during capture**, report count + bounded local names/reasons to sender UI, and exclude them from the final manifest. Failed directory enumeration skips that subtree with a local diagnostic; don't claim an unknown descendant count. Directory/root identity replacement invalidates the affected capture; if the root cannot be safely captured, fail the send. Pre/post file identity/size/mtime checks are race evidence, not content identity; hash the captured bytes. SAF tree sending uses provider identities/names and bounded/cancelable reads; it may hash in place during Preparing, then must fail clearly if the source changes; never follow provider display names as host paths. It is a captured set, not a point-in-time backup.

All skipping ends before manifest/hash/ID freeze. A later spool failure pauses/fails that delivery; no midstream omission or changed metadata under the same ID. Local skip counts/details are not on wire; receiver reports what the manifest actually contains. An empty surviving manifest is valid on wire even if UX declines an empty selection.

### Stream offsets and receiver tree

Let regular files, in manifest order, be f0…fn−1, with size si and start Bi=M+Σ(j<i)sj. Offset q<M resumes exact manifest bytes at q; do not create children until all M bytes parse/validate. Offset q≥M covers the first q−M content bytes: files with Bi+si≤q are complete, the first file with Bi≤q<Bi+si resumes at local offset q−Bi, all later files start at zero. Zero-size files consume no stream bytes and are created from the accepted manifest. q=M starts content; q=BEGIN.size requires only END, including empty trees. Chunks can cross M or any file boundary; split them locally without changing their binary offset. If a checkpoint lies inside the manifest, retain those exact bytes separately.

Receiver: `BEGIN → READY(checkpoint) → accumulate/validate manifest → persist mapping → create private tree → route contiguous stream ranges → END → verify stream + every file + exact tree → publish → one durable receipt/ACK`. A manifest invalidity/storage failure after READY enters existing bounded drain mode. On checkpoint, fsync every affected file and directory plus exact manifest bytes before committing q; no checkpoint may claim uncreated directory/empty-file entries. Recovery validates all identities, truncates the file intersecting q and resets later file data to zero while retaining/recreating the exact declared directory/empty-file structure; rehashes exact manifest plus the stored content prefix in order. Missing/checksum-bad pieces invalidate the **whole** checkpoint: purge the tree and resume at zero. No per-child receipt or recovery inventory exists.

Create the staging root privately on the destination filesystem under anchored `.pneu-staging`, with no-follow component traversal, exclusive child creation and identity validation on reopen. Create manifest-declared directories/zero-byte files; refuse unexpected tree entries or identity/type swaps. Whole-stream SHA and each entry SHA must match before publication (empty files too); a per-entry mismatch is `hash_mismatch` for the whole transfer. EOF/truncated stream is not an END or a success. CANCEL/eviction discards the whole job, never selected children.

### Publication, receipts and replay

Desktop: fsync files and tree directories; recheck binding/policy/root under the publication fence; publish the **one root** by anchored atomic rename-no-replace; sync destination parent; persist the ordinary verified completion receipt and path; ACK the transfer ID. Never merge with, replace or delete an existing root. Use original mapped root if free, otherwise `name (2)`, `name (3)`, …; choose safely against final-rename races, preserving component/path limits. Root suffix may change at publication if another job wins; internal mapping stays fixed. Require actual directory no-replace primitives on Linux/macOS/Windows/filesystem; cross-device copy is not atomic publication.

A crash before publish exposes no partial desktop folder. Preserve the current narrow rename-before-receipt trade-off: crash after rename but before receipt may leave a complete root and replay may create a second complete root. Never delete uncertain user-visible folders to repair it. A durable completion returns READY(size) → END → deduplicated ACK with no second folder or notices, independent of later user edits/deletion. One folder uses one transfer slot, retention job, receipt and Recent/notification entry; no child success UI. Sender uses the resumable machine once for the whole stream and retains its frozen artifacts per recipient.

Legacy boundary: if current authenticated receiver lacks `folder_v1`, send **no folder BEGIN or bytes**, even if it has `files`/resume; show “{device} needs a Pneu update”. Never fall back to a disguised ordinary file or loose child sends. Mixed recipients have independent capability failures.

### Android receive capability gate

Android sending via SAF is supported independently of receive advertisement. **Default until evidence exists: do not advertise `folder_v1`; send-only in v1.** Do not substitute v1's app-owned ReceivedFolders destination for the decided public Download destination.

Advertise only on a supported configuration after an API-34 device test demonstrates the intended MediaStore backend can: create owned pending rows under `Download/Pneu/{mapped root}/…`; reopen `rw`, seek and truncate across process death (including shortening a partially written last file); preserve bytes and identities; create/preserve a genuinely empty root and nested empty directories with no placeholder user files; honor mapped sibling/root collision reservations without merging another user's folder; and recover publication after process death. Test with normal app grants, no broad storage permission, `_data` writes, adb-created directories or privileged path bypass. Record device/build/provider/test evidence; API number or successful ordinary file receipt alone is insufficient. If required behavior fails or is unproven, Android does **not** advertise the capability in v1.

Passing branch: persist manifest, map, per-entry owned URIs/identities and contiguous checkpoint in Room; hold bytes in pending rows as the private receive set (manifest privately stored); implement the same seek/truncate/routing/hash rules. Keep every file pending until **all** stream/entry verification succeeds. Durably journal a single verified folder plus the exact publication set, then flip pending rows, finish directory materialization as proven by the test, and commit the one folder receipt only after every entry is published. Recovery queries the exact URIs and finishes that verified publication set idempotently; never recaptures/reallocates roots after publication began. Unknown or replaced URIs stop recovery with a visible storage failure. Cancel/revoke before verified publication purges owned pending data; once any row is public preserve public content and recover conservatively. Retention cleanup must never delete published rows. Reserve root naming without replacement/merge and include pending roots in collision allocation; if the backend cannot do so, use the no-advertisement branch.

**Platform limit:** MediaStore pending-row flips are not an atomic root rename.
All bytes are verified before any row becomes public; a crash during publication
may expose a verified, incompletely published set until recovery finishes it.
Seek/truncate/empty-directory tests do not prove multi-row atomicity.

## Phone battery and ringing

### Battery

Phone global Show battery level defaults **on**. No per-computer permission/sync switch. `BATTERY_STATE {level,charging}` is a sample; `{}` clears for disabled/unavailable (one optional alone is malformed). `charging` means charging or full on external power. Send fresh on eligible READY, level/charging changes and every 5 min; coalesce samples (≤1/s). Off, unavailable or pause sends clear to connected capable computers; no timestamp field or persistent sample. Machine: phone `OFF/UNAVAILABLE ↔ SAMPLED → send latest to eligible READY`; computer `EMPTY → SAMPLE → replace/clear → EMPTY on disconnect/unpair`. Store only RAM per authenticated phone/session; clear immediately on disconnect, also expire locally after 10 min without sample. Reconnect sends fresh state, never restores disk state. Invalid payload → fatal malformed; OS sample failure → clear. No ACK, queued retries or new failure code.

### Ring

Allow ringing is one phone-global switch, default **on**. Phone HELLO includes `ring_v1` only while it is on. Computer support advertisement is independent of the phone's preference. Re-advertise capability changes by orderly reconnect, never a second HELLO; turning off first stops audio, sends false to negotiated computers and suppresses in-flight starts immediately. Until that reconnect, an otherwise valid command denied by local off/pause receives current false state; it never grants permission or launches a system grant dialog.

Computer: `UNKNOWN/OFF → current RING_STATE → IDLE/RINGING`; user start/stop writes one RING, never queues/retries it across disconnect. Phone: `IDLE + start → RINGING(deadline=now+30s)`; `RINGING + start → reset deadline=now+30s`; `stop from any capable paired computer / tap in Pneu's ringing surface or notification Stop / screen off / timeout / disable / pause / revoke / service stop → IDLE`. No owner, request IDs, result/status codes, duration field or outcome cache. Broadcast RING_STATE on each actual change, and a current snapshot on eligible READY; a same-state command returns current state to its sender (no extra result type). Any computer can stop; all connected negotiated computers see state. A disconnecting computer clears its own display; phone's global ring continues to its fixed deadline unless another stop condition occurs. After 5 s without a useful state response UI may say “{phone} didn't respond”; state is observation, not proof that a particular command succeeded.

Use alarm stream at maximum alarm volume while ringing; snapshot previous alarm volume once before the first increase, **do not resnapshot on repeated start**, and restore it on every exit. Phone owns a monotonic 30-s deadline and bounded service/audio/wake resources. Persist only a minimal volume-restoration journal before changing shared volume, clear after restore; on process/service restart perform restoration and remain IDLE (never replay a start). Audio/service failure stops/releases/restores and sends `ringing:false`; no refusal reason exists. DND total silence is not handled in v1. Do not add DND access. Process death stops audio; restoration after abrupt death happens when Pneu restarts, not by a nonexistent post-crash finally block.

Phone-local stopping means a tap on Pneu's ringing screen, the notification's
Stop action, or the power button's screen-off broadcast. Pneu does not intercept
touches in other apps. Any connected capable computer may stop it, and the 30 s
timeout always applies.

## Phone notification mirroring

### Exact payload and consent

`NOTIFICATION_EVENT` actions:

| Action | Required fields | Optional fields |
|---|---|---|
| `clear` | `action:"clear"` | none |
| `remove` | `action:"remove"`, `key:Id` | none |
| `upsert` | `action:"upsert"`, `key:Id`, `app_package:string 1..255`, `app_label:string 1..128`, `time:Timestamp` | `title:string 0..1024`, `text:string 0..8192`, `icon_png:string` |

A key is random 128-bit CSPRNG per notification **per connection/recipient**, RAM mapping from local Android key; stable across that connection's updates/removal, fresh on reconnect. Never transmit raw Android keys/tags/account identifiers. TCP order plus current session ownership supplies ordering; no stream IDs, sequence fields or HMAC. Missing title/text is intentional app-name-only content, not an error. Only-show-app-names omits **both**; no hidden/sensitive wire flag is needed. Never send VISIBILITY_SECRET (remove an earlier mirror if it becomes secret). Otherwise send selected apps' available content: per-app opt-in supplies consent; don't suppress VISIBILITY_PRIVATE solely for that classification. Honor OS redaction as given; never recover redacted text from another source. No replies/actions/intents/deep links/attachments or dismiss request.

Optional `icon_png` is lowercase hex encoding of a sanitized static PNG, 1..8,192 decoded bytes, ≤64×64 pixels, ≤16,384 decoded RGBA bytes; no URI/path/resource lookup. Send on the first upsert for that app per connection, cache thereafter (clear resets active notices, not app icon cache). Invalid bounded PNG may fall back to generic icon; wrong type/nonhex/oversize field is malformed. Bound icon cache to 128 apps/1 MiB per connection; once full omit new icons/use generic, without resending icons. Text is plain, trim to a paragraph; escape platform markup. Total escaped JSON still ≤65,536 bytes: drop icon then scalar-safe truncate text/title. No generic base64 layer.

Persist **only phone-local** master (off), per-computer binding selection and per-app/profile allow list (empty). During explicit notification setup, preselect currently paired computers and show the user that selection; user can change it. Computers paired later start unselected. Actual emission needs master + selected current computer + selected app + OS listener access + remote capability + allowed profile + not paused. OS access alone is not consent. Computer cannot enable access with any message or PEER_SETTINGS edit; setup introductions/replacement never copy notification grants. No battery/ring grant is copied either (both have global settings). Master off retains local choices; unpair deletes that binding's selection.

Exclude Pneu's own notices, ongoing/foreground-service notifications, group summaries and silent/minimized events; eligible posts/alerting updates use current app content. No lock-screen-private filter from other UI wording overrides the decided app consent. Recheck all eligibility at frame emission; revoke queued content before cleanup. App opt-out emits removes for its mirrored keys; master/computer/listener disable emits clear and stops upserts. Cleanup contains no content and remains legal after opt-out. A partially started frame may finish or force connection close; no new content frame starts after revoke commits.

### Machines, bounds, recovery and failures

Phone per computer: `DISALLOWED → AUTHORIZED_READY → clear → LIVE latest-per-key upsert/remove → clear/close`. On each connection/reconnection, send clear, then only eligible live posts, alerting updates and removals; never replay notifications that were already active before the connection. An eligible live update to a pre-connection notification sends a fresh upsert with a new connection-local key, even if its content/time is unchanged. Removing a notification that has no mirrored key on this connection sends nothing. One actor serializes listener deltas, rechecks a key is still active before emission and coalesces intermediate updates, preventing resurrection after remove. At most 128 active and 128 pending keys per computer; select newest 128 by time (tie: local key ordering), remove an evicted key before adding its replacement. Overflow discards stale pending data and coalesces further live changes instead of unbounded rebuilds; it never triggers an active-notification replay. ≤10 events/s, burst 20 per recipient and globally, fair scheduling; prioritize clear/removes/keepalive. No disk payload queue.

Computer: `EMPTY → clear → LIVE(key→OS handle) → upsert replace/remove → EMPTY on clear/disconnect/unpair`. First event on a connection must be clear; remove missing key is a no-op. Same-key upsert replaces regardless of `time` (display only). Limit 128 active handles per phone and bounded OS dispatch; reject a violating stream with unexpected_message rather than allocate indefinitely. Old-session callbacks cannot remove/post new-session notices. No OS grant/post failure: drop locally, expose local diagnostic, keep ordinary file transport alive; no ACK/replay. A local desktop dismissal never signals the phone; an updated phone post may show again.

Keys/content/icon caches and OS handles are RAM only. Disconnect/revoke clears that phone's active OS notices and RAM; restart clears the dedicated mirror notification group, waits for fresh clear/live events. No titles/bodies/icons/keys in Pneu SQL, Recent/history, logs or telemetry. The OS notification center may retain already-posted content after a process crash; this is not remote-erasure proof. Keep mirror grouping separate from Pneu transfer/pairing notices. Battery/ring also remain independent of file receipts/outbox.

## Local reinstall replacement

No new message, capability or pairing exception. The trusted confirming device, after **fresh normal pairing succeeds**, finds a different paired entry with same authenticated role and normalized name (Unicode case-insensitive, trimmed whitespace) that is not connected. If multiple candidates, offer the most recently seen, deterministic ID tie-break. Name ranks a suggestion only. Pair Again from that exact old entry implies Replace only if the new pairing still meets the same-role/name/offline checks; otherwise normal pairing completes and no silent removal occurs. A name match alone never authorizes removal. Never change pins or treat a reinstall as the old binding.

Local machine: `NEW_PAIR_COMMITTED → candidate → OFFER/explicit Pair Again choice → revalidate exact old/new pins, generations, role, name, old offline → existing remove transaction + local ordinary switch edits → DONE`. Decline/esc keeps both, including the successful new pairing; persist a local suppression for that exact pair so reconnect/restart doesn't reprompt. Failure leaves the new pairing intact and reports replacement incomplete. Do not hold the pairing handshake across a prompt, merge setup IDs or bypass member capacity/removal barriers. If the old entry comes online or changes identity before commit, abort the implied choice/re-evaluate; never silently remove the now-online device.

Use existing setup-wide removal when scoped, otherwise existing direct unpair. Copy the confirming device's applicable **ordinary** pair-switch values (both clipboard directions and phone→computer automatic photos) as local edits for the new endpoint IDs, allocating fresh ordinary HLCs/writer IDs. Do not copy old register keys/stamps blindly or modify PEER_SETTINGS schema. New pairing defaults remain until the local edits commit; serialize with bootstrap/policy emission to avoid a temporary default-on send. Other members learn existing MEMBERS removal/ordinary settings under existing authority, not a portable replacement attestation. No promise of immediate partition-wide revocation.

Persist a small **local UI operation intent** containing exact old/new bindings, selected ordinary values and phase before removal. Make removal+settings edits one store transaction where possible; across Android stores use existing binding/reset journal with idempotent phases. Recovery finishes the captured authorized edits/removal or reports incomplete if authority changed; never picks a new candidate on recovery. No wire request/result or replacement outcome table. A crash cannot authorize a different old identity. Declined intent/suppression lives only while these exact entries exist; completed intent can be deleted once edits/reset cleanup are durable.

Cancel old binding's outgoing deliveries visibly and keep them resendable via Send again to a newly chosen recipient with new IDs. Do not migrate deliveries, receipt records, resume stages, clipboard data, notification grants or source-media mappings to the new installation. Purge old incomplete receive jobs and fence active workers through ordinary remove/reset paths; preserve other recipients/shared artifacts and already received user files. The remote old installation's unsent queue cannot be erased. Local storage failures use existing UI errors; remote MEMBERS/PEER_SETTINGS errors remain their existing `storage_failed`/`id_conflict`/`unsupported_kind` NACKs. There is no replacement-specific failure code.

## Transfer and delivery state machines

For mesh, the originator freezes the selected recipient set when creating the
operation. Resolve "connected devices" at that instant, not on later reconnects.
Automatic media defaults to connected eligible computers only; queueing for
offline computers requires the existing explicit offline-queue policy. A manual
send to a named offline device may wait for that device. A newly connected or
newly paired device is never retroactively added. Clipboard is connected-only.

Stage one immutable artifact, then create one independent delivery per recipient:
separate ACK/NACK, retry budget/timer, queue state and progress. One recipient's
failure or unpairing MUST NOT affect another's delivery. The same `transfer_id`
MAY be used across recipients for the same operation/metadata. This remains safe:
receipts already use `(authenticated sender device_id, transfer_id)` at each
receiver, and outgoing receipts MUST match `(recipient device_id, transfer_id)`
on that recipient's authenticated connection. Never match by transfer ID alone
across connections. Received content is never re-enqueued as originated content.

File sender persists its queue entry, ID, exact bytes and metadata before sending.
Clipboard text instead retains only the latest pending value as described below.
It may hash while preparing the queue but must know size/SHA-256 before BEGIN.
Changing bytes (including compression), filename, kind, timestamps or other
metadata is a new logical transfer with a new ID. Retrying preserves everything.

**Legacy sender:** QUEUED → FILE_BEGIN → contiguous FILE_CHUNK frames → FILE_END →
WAIT_RECEIPT → ACK removes queue entry; NACK retains/marks it as specified below.
Empty files go directly BEGIN → END with SHA-256 of empty bytes. ACK/NACK may be
sent for CLIPBOARD immediately; for files they are sent only after END, so the
sender can pipeline chunks without a per-chunk RTT. Matching ACK/NACK can
interleave with reverse-direction traffic. An unsolicited receipt (no matching
pending operation on that connection) is fatal `unexpected_message`.

**Legacy receiver:** IDLE → BEGIN (reserve slot, inspect dedupe/policy) → RECEIVING or
DRAINING → END → VERIFY → COMMIT → ACK/NACK → IDLE. Hash incrementally and write
to an owner-only temporary file in the destination filesystem. Check declared
size, final count and digest while receiving, so FILE_END processing does not
require another pass over the complete file. Commit in this order: fsync staging
file contents, rename-noreplace into the destination folder, fsync that folder and newly created
ancestors, insert the `(authenticated sender device_id, transfer_id)` completion
receipt and metadata in one durable database transaction, then ACK. Completion
receipt commits MUST survive crashes and power loss before ACK. On save error,
delete staging and NACK; never keep staging for recovery. Staging lives in a
private disposable `.pneu-staging` directory per destination folder. Persist the
list of ever-used staging folders before creating a stage. For legacy transfers, wipe
disposable staging at startup, independently of the current save configuration;
for opted-in resumable transfers, reconcile and retain eligible catalogue-owned
stages as specified under Resumable transfers and CANCEL. Cleanup
of unavailable/read-only historical folders is best-effort: log and defer errors,
retry on first use or a later startup, and do not block daemon startup. Before admitting a new transfer to
a deferred folder, cleanup MUST succeed; never sweep a root holding live stages.
Cleanup MUST NOT chmod existing directories. A save path change affects new transfers only; existing transfers retain their folder
handles and configuration. Never chmod a user-selected folder.

The legacy transfer flow has no rollback intents, persisted inode identities, or
recovery of placed files. Resumable transfers persist private stage/root identities
as required by their catalogue; this does not authorize deleting uncertain placed
user files. **Accepted trade-off:** a crash (or receipt persistence failure) in the
short window between rename and receipt commit can leave a visible file without
a receipt; replay can create a second visible copy. Never delete an uncertain
user file to repair this window. An ACK still means file placement and receipt
are durable. File display and notifications happen only for newly completed
operations, not duplicates; optional desktop action failure does not undo ACK.

**Accepted behaviours:**

- Changing the PC listening port requires restarting pneud.
- Lifecycle persistence failures are reported; durable state stays authoritative.
  The user retries or restarts, and the old connection may be closed.
- If the best-effort UNPAIR frame cannot be sent, the phone learns of the unpair
  on its next connection attempt.
- HEIF/HEIC and AVIF are saved as files, not copied as clipboard images; explicit
  clipboard-image requests for these formats report an unsupported action.
- Automatic desktop actions are best-effort and coalesced to the latest pending
  image; bounded notifications may be dropped. Explicit clipboard-image requests
  are kept separately in a bounded queue; overflow reports a copy failure and
  a best-effort notification without undoing the saved-file ACK. Optional actions
  never backpressure file delivery.
- A crash between final rename and receipt commit may duplicate a visible file
  on replay, as described above.
- OS desktop actions already submitted before an unpair may still become visible.

A completed duplicate with identical known metadata fields (semantic equality of
decoded values, ignoring JSON order/whitespace and unknown fields) consumes chunks in DRAINING mode,
validating ID/offset/count but without rewriting or replaying side effects, then
ACKs with `deduplicated=true` at END. Stored digest is authoritative; it need not
rehash discarded bytes. New success returns `deduplicated=false`. Reusing the
same ID for different metadata (or text vs file) drains and returns `id_conflict`.
Transient storage failures or unsupported local policy likewise drain to END,
then NACK. Still enforce all framing/size/offset limits while draining. Retain
this small drain state even if a disk write failed; sender finishes normally.
Do not accept a second FILE_BEGIN until the first END and receipt are processed.

File completion IDs MUST be retained durably for as long as the device remains paired;
v1 has no garbage-collection horizon. Explicit unpairing clears trust/dedupe and
requires a fresh device identity or user-approved fresh transfer IDs. Capacity
policy may reject new transfers with storage_failed instead of evicting dedupe
records. `source_media_id` is an opaque, optional sender-local media identity
(e.g. `external_primary:images:12345`). The sender persists its own media-ID →
logical transfer mapping to avoid enqueueing the same MediaStore event twice.
The authoritative receiver key is always `(device_id, transfer_id)`; neither
media IDs nor SHA alone collapse intentional sends of the same content.

**Disconnect at any stage:** close the stream and release active slots. Legacy
transfers delete incomplete staging and retry from zero. Opted-in resumable
transfers relinquish eligible private stages to the durable catalogue described
above. Keep completed dedupe records. A lost ACK produces READY(size) for a
retained resumable completion, then END and deduplicated ACK; legacy replay still
drains the complete stream before its receipt. Serialize file placement/receipt transactions against
unpair and other commits so revoked work cannot write into a replacement pairing.
Obsolete connections cannot publish progress, status or desktop actions.

The following text ordering rules apply only without negotiated `mesh`; mesh
uses the device-wide register specified above. Text CLIPBOARD shares the
transfer-ID namespace but is **last-writer-wins**,
not a durable FIFO. Receiver keeps one last-applied `created_at` timestamp per
peer and a bounded history of the 64 most recently applied text IDs with SHA-256,
timestamp and origin for metadata equality. It stores no clipboard plaintext.
An identical recent replay ACKs `deduplicated=true`; a conflicting retained ID
NACKs `id_conflict`. A new ID with `created_at` less than or equal to the last
applied timestamp ACKs `deduplicated=true` without applying. Otherwise reserve
that ID atomically against file commits before any clipboard effect, apply the
text, finalize timestamp/recent-ID history, then ACK `deduplicated=false`. A
failed or cancelled effect releases the reservation; a crash discards unfinished
reservations at startup. A reservation is not an applied receipt and cannot yield
a deduplicated ACK until finalized. The first
text is eligible even if its timestamp is zero. Equal timestamps keep the first
applied value. Senders SHOULD assign increasing timestamps to successive local
changes. File receipts retain their IDs permanently; text conflict detection has
only this bounded horizon. Unpair clears both timestamp and recent IDs.

A failed clipboard application NACKs `clipboard_unavailable` and retains nothing:
no pending operation or inbound barrier. Sender MAY retry, drop, or supersede
failed text. PC keeps only its latest pending outgoing text in memory for each connected peer,
replacing any older unsent value; an already-sent value may await its receipt. Concurrent local sends MUST preserve timestamp order: an older or equal
`created_at` MUST NOT overwrite a newer pending value.
Receiving an old receipt MUST NOT remove a newer pending value. A retained in-flight delivery across duplicate connection replacement preserves
its original ID, text and timestamp. A crash between clipboard application and history commit
can repeat that value; clipboard application is best effort. Files never block
clipboard text except for bounded transport backpressure.

## Timers, receipts and errors

In READY, the dialer sends PING after **60 s without transmitting any valid frame**.
Receiving traffic alone does not postpone this ping. The acceptor never initiates
periodic PING (either side still implements PING/PONG). Receiver replies with the
same nonce immediately, target within 1 s, scheduling ahead of queued chunks.
Only one outstanding PING is allowed; only a matching PONG clears it. Missing
matching PONG after **30 s** closes the connection even if other traffic arrived.
Receivers apply TCP backpressure when bounded queues fill; a storage stall that
delays reading PING beyond the PONG deadline closes the connection for retry.
The acceptor closes after **180 s without any valid received frame**. This gives idle
phones about one wakeup per minute and tolerates scheduling jitter; actual
Samsung background/Doze behavior still requires device testing.

Resumable sender waits at most 120 s for READY or early NACK. Receiver has
at most 90 s to reopen/rehash before restarting at zero or refusing storage, then
allows 120 s after READY for first chunk/END. Early NACK is legal only for
`resume:true`; it releases the slot with no END. Post-READY failures retain the
normal drain-to-END rule. Battery/ring/notifications have no receipts or durable
queue. All these deadlines use monotonic clocks and leave keepalive live.

File sender has a 60 s write-progress timeout; receiver has a 60 s timeout between
BEGIN/chunks/END (keepalives do not extend file progress). After END/text, sender
waits at most 120 s for receipt. Receiver must produce a receipt within that
window, or close; expensive storage must not block keepalive handling except
while applying TCP backpressure. PING and receipt timers use monotonic time.
On timeout close and retry all pending work.

| NACK code | `retryable` | Handling |
| --- | --- | --- |
| `hash_mismatch` | true | Recheck local queued bytes; retry at most 3 times, then pause and expose error |
| `size_mismatch` | true | Same bounded retry rule; never change ID/metadata to hide an error |
| `storage_failed` | true | Retry after 60 s (±20% jitter); user can free space |
| `disk_full` | true | As `storage_failed`; show "PC disk is full" |
| `not_writable` | true | As `storage_failed`; show "PC can't save files" |
| `unsupported_kind` | false | Pause operation until configuration/capability change or explicit discard |
| `id_conflict` | false | Implementation/security error; pause and expose diagnostic |
| `clipboard_unavailable` | true | May retry after 60 s, drop or supersede text; expose OS restriction |

These retryable values are mandatory for each code. File NACK never silently
removes a queue entry. Clipboard text may be dropped or superseded on NACK. Reset automatic mismatch retry counts only with explicit user
retry. No per-chunk ACK exists. ACK/NACK IDs refer to operations sent by the
recipient; directions disambiguate identical IDs. NACK detail strings are not
machine-readable. ERROR has no receipt and always closes the connection.

| ERROR code | Meaning |
| --- | --- |
| `version_mismatch` | HELLO version unsupported; include supported_version |
| `unauthorized` | Identity/pin binding failed or forbidden provisional activity |
| `unexpected_message` | Invalid state, duplicate HELLO, invalid transfer sequence/offset |
| `malformed_message` | Invalid JSON, values or binary chunk structure |
| `frame_too_large` | Control or total frame limit exceeded |
| `unknown_message` | Unassigned type byte (never skip it) |
| `timeout` | Handshake, pairing, progress, receipt or liveness timer expired |
| `busy` | Connection/admission quota exhausted |
| `connection_replaced` | Another READY connection to this same peer supersedes this one; retain trust/queues |
| `closing` | Deliberate normal shutdown/unpairing; retain sender queue |

## Security and implementation notes

Folder sinks use anchored private trees, no-follow handles, persisted collision
maps and no-replace root publication. Android receive support requires the actual
MediaStore gate above and has the documented non-atomic publication boundary.
Phone notification access comes only from phone-local consent and OS access;
remote parser capability never grants it. CANCEL cannot erase a committed user
file or prove purge while offline; setup removals cannot promise immediate
partition-wide revocation. All asynchronous work captures device ID, fingerprint,
binding generation and connection generation, rechecked before admission,
first-frame emission and commit. Stale work must not affect a newer session.

Authenticate before creating files or applying clipboard content. Treat names,
MIME, timestamps, DNS/mDNS, source IDs and diagnostics as untrusted. MIME is a hint,
not executable permission; no automatic launching of executable attachments.
Enforce byte limits before large allocations, impose disk/queue quotas, and use
one streaming hash/file buffer rather than accumulating files. Never send file
bytes, clipboard text, pairing secrets or keys to logs. Avoid acknowledging data
before durable storage: this is what protects offline delivery after crashes.
User content and pins remain encrypted on the wire, including over Tailscale.
Protocol syntax validation does not provide certificate/authorization checks.
Setup membership deliberately extends trust to introductions from any authorized
member; unsigned writer/reach provenance is not cryptographic proof. Bound hints
and keep the existing pin, lifecycle and no-content-forwarding checks intact.
`setup_id` is a stable correlation identifier, not a secret or authorization.
It travels only inside pinned TLS, but HELLO precedes token validation, so a
provisional pairing client can see it. Never include it in invitation URIs,
mDNS advertisements or future relay rendezvous identifiers.

Paired computers' address hints can trigger outbound TCP/TLS attempts to arbitrary
host:port destinations, including loopback. The certificate pin prevents application
data exchange with an untrusted endpoint, but does not prevent TCP connection or
TLS ClientHello traffic. This residual routing risk is accepted; hints are bounded
to sixteen persisted routes per peer and twenty-four dial candidates. Computer
peers do not consume mDNS routing hints. The advertisement retains its eligible
interface allowlist, eight-address shortlist and periodic refresh for phones.

`docs/protocol-vectors/v1.json` is the interoperability fixture for currently
implemented messages. MEMBERS literal inputs and frame prefixes are in
[setup-membership.md](setup-membership.md#cross-language-json-vectors); port them
into the shared executable fixture when implementing `setup`. `frames` contains
exact full wire hex plus typed `decoded` meanings for its registered IDs. Control encoders
need not reproduce its JSON field order or whitespace; decoders must accept its
bytes. `transfers` references frame names and declares reconstructed bytes, count
and hash, including a valid two-chunk transfer and an empty file. `pairing_uris`
contains canonical URI text and decoded fields. `invalid_frames` and
`invalid_pairing_uris` must be rejected. Rust unit tests load all entries. The
crate intentionally does not implement TLS, connection/transfer states or a daemon.
